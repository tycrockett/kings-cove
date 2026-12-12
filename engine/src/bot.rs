//! A computer player, for seats the server plays. In setup it takes the
//! corners touching rich tiles and varied resources. On its turns it commands
//! its villagers, knights, mages, rams and summons, builds corner & specialist
//! tile buildings (trading with players or the bank), recruits villagers,
//! casts global spells and ends the turn. It never reads what a hidden item is.

use serde::{Deserialize, Serialize};

use crate::{
    Action, Answer, Blockade, BuildingKind, EdgeId, Event, Game, ItemKind, MageBranch, MageSpellTarget, Phase,
    PlayerId, Resource, Resources, Rng, RuleError, SetupPlacing, Spell, StructureKind, Target, TileBuildingKind,
    TileId, Unit, UnitKind, VertexId, balance,
};

const UPGRADE_BONUS: u32 = 3;
const NEW_RESOURCE_BONUS: u32 = 2;
const ITEM_BONUS: i64 = 12;
const RELIC_BONUS: i64 = 30;
const BANK_RELIC_BONUS: i64 = 60;
const WARD_UNIT: i64 = 6;
const STEP_COST: i64 = 3;
const BLOCKADE_MIN: i64 = 8;
const PAID_SPELL_MIN: i64 = 12;
const WINDFALL_PER_RESOURCE: i64 = 4;

/// How a bot treats the other players.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Friendly,
    #[default]
    Balanced,
    Ruthless,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Friendly, Style::Balanced, Style::Ruthless];

    pub fn label(self) -> &'static str {
        match self {
            Style::Friendly => "Friendly",
            Style::Balanced => "Balanced",
            Style::Ruthless => "Ruthless",
        }
    }

    fn opposes_points(self, g: &Game, mine: u32, theirs: u32) -> bool {
        match self {
            Style::Friendly => theirs + 1 >= g.victory_points,
            Style::Balanced => theirs > mine || theirs + 3 >= g.victory_points,
            Style::Ruthless => true,
        }
    }

    fn rival_weight(self, g: &Game, mine: u32, theirs: u32) -> i64 {
        if !self.opposes_points(g, mine, theirs) {
            return 0;
        }
        let weight = 1 + i64::from(theirs);
        if self == Style::Ruthless { 2 * weight } else { weight }
    }

    fn own_weight(self) -> i64 {
        if self == Style::Ruthless { 2 } else { 3 }
    }

    fn accepts(self, gain: u32, loss: u32) -> bool {
        match self {
            Style::Friendly => gain * 5 >= loss * 4,
            Style::Balanced => gain > loss,
            Style::Ruthless => gain * 2 >= loss * 3 && gain > loss,
        }
    }

    fn trades_with(self, g: &Game, me: PlayerId, other: PlayerId) -> bool {
        if g.is_inactive_player(other) {
            return false;
        }
        let theirs = g.points(other);
        let cutoff = match self {
            Style::Friendly => 1,
            Style::Balanced => 2,
            Style::Ruthless => 3,
        };
        theirs + cutoff < g.victory_points && (self != Style::Ruthless || theirs <= g.points(me))
    }

    fn desired_units(self) -> u32 {
        match self {
            Style::Friendly => 2,
            Style::Balanced => 2,
            Style::Ruthless => 3,
        }
    }

    fn preferred_branch(self) -> MageBranch {
        match self {
            Style::Friendly => MageBranch::Warden,
            Style::Balanced => MageBranch::Summoner,
            Style::Ruthless => MageBranch::Battlemage,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    Over,
    Waiting,
}

pub fn play_turn(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) -> Result<Turn, RuleError> {
    if g.is_inactive_player(player) {
        return Err(if g.is_eliminated(player) { RuleError::PlayerEliminated } else { RuleError::AlreadyForfeited });
    }
    if g.current != player {
        return Err(RuleError::NotYourTurn);
    }
    match g.phase {
        Phase::Setup { .. } => setup(g, player, rng),
        Phase::Playing => turn(g, player, style, rng),
        Phase::Finished { .. } => Err(RuleError::GameOver),
    }
}

pub fn answer_trade(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    // Also respond to any pending bilateral recurring trade proposal targeting this bot.
    if let Some(proposal) = g.pending_recurring_trade.as_ref().filter(|p| p.to == player).cloned() {
        let have = g.players[player.index()].resources;
        let (got, paid) = (worth(&have, &proposal.give), worth(&have, &proposal.want));
        let action = if style.trades_with(g, player, proposal.from) && style.accepts(got, paid) {
            Action::AcceptRecurringTrade
        } else {
            Action::DeclineRecurringTrade
        };
        let _ = g.apply(player, action, rng);
    }
    let Ok(offer) = g.trade_for(player) else {
        return;
    };
    if offer.answer(player).is_some() {
        return;
    }
    let (from, give, want) = (offer.from, offer.give, offer.want);
    let have = g.players[player.index()].resources;
    let theirs = g.players[from.index()].resources;
    let gain = |give: &Resources, want: &Resources| {
        let (got, paid) = (worth(&have, give), worth(&have, want));
        (have.covers(want) && theirs.covers(give) && style.accepts(got, paid)).then(|| i64::from(got) - i64::from(paid))
    };
    let action = if !style.trades_with(g, player, from) {
        Action::DeclineTrade
    } else if gain(&give, &want).is_some() {
        Action::AcceptTrade
    } else if let Some((give, want)) = counter(give, want, &theirs, gain) {
        Action::CounterTrade { give, want }
    } else {
        Action::DeclineTrade
    };
    let _ = g.apply(player, action, rng);
}

fn counter(
    give: Resources,
    want: Resources,
    theirs: &Resources,
    gain: impl Fn(&Resources, &Resources) -> Option<i64>,
) -> Option<(Resources, Resources)> {
    let steps = |(give, want): (Resources, Resources)| {
        let mut next = Vec::new();
        for r in Resource::TRADEABLE {
            if want.get(r) > 0 && want.total() > 1 {
                let mut fewer = want;
                *fewer.get_mut(r) -= 1;
                next.push((give, fewer));
            }
            if want.get(r) == 0 && theirs.get(r) > give.get(r) {
                let mut more = give;
                *more.get_mut(r) += 1;
                next.push((more, want));
            }
        }
        next
    };
    let least = |terms: &[(Resources, Resources)]| {
        terms.iter().filter_map(|&(g, w)| gain(&g, &w).map(|v| (v, (g, w)))).min_by_key(|&(v, _)| v).map(|(_, t)| t)
    };
    let one = steps((give, want));
    least(&one).or_else(|| least(&one.into_iter().flat_map(steps).collect::<Vec<_>>()))
}

fn settle_offer(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let Some(offer) = g.trade.as_ref().filter(|t| t.from == player) else {
        return;
    };
    let have = g.players[player.index()].resources;
    let mut waiting = false;
    let mut best: Option<(i64, PlayerId)> = None;
    for p in g.trade_recipients(offer) {
        let (give, want) = match offer.answer(p) {
            None => {
                waiting = true;
                continue;
            }
            Some(Answer::Decline) => continue,
            Some(Answer::Accept) => (offer.give, offer.want),
            Some(Answer::Counter { give, want }) => (give, want),
        };
        let (got, paid) = (worth(&have, &want), worth(&have, &give));
        let fits = have.covers(&give) && g.players[p.index()].resources.covers(&want) && style.accepts(got, paid);
        let value = i64::from(got) - i64::from(paid);
        if fits && best.is_none_or(|(v, _)| value > v) {
            best = Some((value, p));
        }
    }
    let action = match best {
        Some((_, with)) => Action::ConfirmTrade { with },
        None if !waiting => Action::CancelTrade,
        None => return,
    };
    let _ = g.apply(player, action, rng);
}

fn worth(have: &Resources, bundle: &Resources) -> u32 {
    Resource::TRADEABLE.iter().map(|&r| bundle.get(r) * 12 / (1 + have.get(r))).sum()
}

fn setup(g: &mut Game, player: PlayerId, rng: &mut Rng) -> Result<Turn, RuleError> {
    let touched = touched(g, player);
    if let Phase::Setup { placing: SetupPlacing::Building, .. } = g.phase {
        let spots = g.setup_vertices(player);
        let v = best(&spots, |&v| spot_value(g, &touched, v)).ok_or(RuleError::InvalidTarget)?;
        g.apply(player, Action::SetupBuilding(v), rng)?;
    }
    let edges = g.setup_edges(player);
    let e = best(&edges, |&e| road_value(g, player, &touched, e)).ok_or(RuleError::InvalidTarget)?;
    g.apply(player, Action::SetupRoad(e), rng)?;
    Ok(Turn::Over)
}

fn turn(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) -> Result<Turn, RuleError> {
    settle_offer(g, player, style, rng);
    if g.trade.as_ref().is_some_and(|t| t.from == player) {
        return Ok(Turn::Waiting);
    }
    upgrade_mages(g, player, style, rng);
    command_units(g, player, style, rng);
    loop {
        if g.winner().is_some() {
            return Ok(Turn::Over);
        }
        match build_one(g, player, style, rng) {
            Step::Done => {}
            Step::Offered => return Ok(Turn::Waiting),
            Step::Stuck => break,
        }
    }
    recruit(g, player, style, rng);
    cast_global_spell(g, player, style, rng);
    if g.winner().is_none() {
        g.apply(player, Action::EndTurn, rng)?;
    }
    Ok(Turn::Over)
}

struct Stakes {
    me: PlayerId,
    weights: Vec<i64>,
}

impl Stakes {
    fn new(g: &Game, me: PlayerId, style: Style) -> Stakes {
        let mine = g.points(me);
        let weights = g
            .players
            .iter()
            .map(|p| {
                if p.id == me {
                    -style.own_weight()
                } else if p.forfeited {
                    0
                } else {
                    style.rival_weight(g, mine, g.points(p.id))
                }
            })
            .collect();
        Stakes { me, weights }
    }

    fn yields(g: &Game, t: TileId) -> impl Iterator<Item = (PlayerId, i64)> + '_ {
        let tile = g.board.tile(t);
        let mult = i64::from(tile_richness(!tile.is_productive(), tile.rich));
        tile.vertices
            .iter()
            .filter_map(move |&v| g.building(v))
            .map(move |b| (b.owner, mult * i64::from(b.kind.yield_per_tile())))
    }

    fn harm(&self, g: &Game, t: TileId) -> i64 {
        Self::yields(g, t).map(|(owner, lost)| lost * self.weights[owner.index()]).sum()
    }

    fn collateral(&self, g: &Game, t: TileId) -> i64 {
        Self::yields(g, t).filter(|&(owner, _)| owner != self.me).map(|(_, lost)| lost).sum()
    }

    fn own(&self, g: &Game, t: TileId) -> i64 {
        Self::yields(g, t).filter(|&(owner, _)| owner == self.me).map(|(_, got)| got).sum()
    }

    fn bandit_score(&self, g: &Game, t: TileId) -> (i64, i64) {
        (self.harm(g, t), -self.collateral(g, t))
    }
}

enum Step {
    Done,
    Offered,
    Stuck,
}

fn build_one(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) -> Step {
    let plans = plans(g, player, style);
    let have = g.players[player.index()].resources;
    if let Some((action, _)) = plans.iter().find(|(_, cost)| have.covers(cost)) {
        return if g.apply(player, action.clone(), rng).is_ok() { Step::Done } else { Step::Stuck };
    }
    if !proposed_this_turn(g, player)
        && let Some(offer) = plans.iter().find_map(|(_, cost)| offer_for(g, player, style, cost))
        && g.apply(player, offer, rng).is_ok()
    {
        return Step::Offered;
    }
    match plans.iter().find_map(|(_, cost)| g.bank_step(player, &have, cost)) {
        Some((give, get)) => {
            let action = match g.market_tile_for(player, give) {
                Some(tile) => Action::TradeAtMarket { tile, get },
                None => Action::TradeWithBank { give, get },
            };
            if g.apply(player, action, rng).is_ok() { Step::Done } else { Step::Stuck }
        }
        _ => Step::Stuck,
    }
}

fn proposed_this_turn(g: &Game, player: PlayerId) -> bool {
    g.events
        .iter()
        .rev()
        .take_while(|e| !matches!(e.event, Event::TurnStarted { .. }))
        .any(|e| matches!(e.event, Event::TradeProposed { from, .. } if from == player))
}

fn offer_for(g: &Game, player: PlayerId, style: Style, cost: &Resources) -> Option<Action> {
    let have = g.players[player.index()].resources;
    let get = Resource::TRADEABLE
        .into_iter()
        .filter(|&r| cost.get(r) > have.get(r))
        .max_by_key(|&r| cost.get(r) - have.get(r))?;
    let give = Resource::TRADEABLE
        .into_iter()
        .filter(|&r| have.get(r) > cost.get(r))
        .max_by_key(|&r| have.get(r) - cost.get(r))?;
    let to = g
        .players
        .iter()
        .filter(|p| p.id != player && p.resources.get(get) > 0 && style.trades_with(g, player, p.id))
        .max_by_key(|p| p.resources.get(get))?
        .id;
    Some(Action::ProposeTrade { to: Some(to), give: Resources::one(give), want: Resources::one(get) })
}

fn plans(g: &Game, player: PlayerId, style: Style) -> Vec<(Action, Resources)> {
    let touched = touched(g, player);
    let open = |r: Result<(), RuleError>| matches!(r, Ok(()) | Err(RuleError::CannotAfford));
    let corners: Vec<VertexId> = g.board.vertices.iter().map(|v| v.id).collect();
    let upgrade = |to: BuildingKind| {
        let spots: Vec<VertexId> = corners.iter().copied().filter(|&v| open(g.can_upgrade(player, v, to))).collect();
        best(&spots, |&v| corner_value(g, &touched, v))
    };
    let mut plans = Vec::new();
    if let Some(v) = upgrade(BuildingKind::City) {
        let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
        plans.push((Action::UpgradeCity(v), cost));
    }
    if let Some(v) = upgrade(BuildingKind::Town) {
        let cost = g.upgrade_cost(BuildingKind::Outpost).map(|(_, c)| c).unwrap_or(balance::TOWN_UPGRADE_COST);
        plans.push((Action::UpgradeTown(v), cost));
    }
    // Consider building specialist tile buildings where locally unlocked (including Market).
    let want_kinds: &[TileBuildingKind] = match style {
        Style::Friendly => &[
            TileBuildingKind::Market,
            TileBuildingKind::Tower,
            TileBuildingKind::Arcanum,
            TileBuildingKind::Armory,
        ],
        Style::Balanced => &[
            TileBuildingKind::Market,
            TileBuildingKind::Armory,
            TileBuildingKind::Arcanum,
            TileBuildingKind::Tower,
        ],
        Style::Ruthless => &[
            TileBuildingKind::Armory,
            TileBuildingKind::Market,
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Arcanum,
        ],
    };
    for &kind in want_kinds {
        let has_kind = g.tile_buildings.iter().flatten().any(|tb| tb.owner == player && tb.kind == kind);
        if !has_kind {
            let spots: Vec<TileId> = g
                .tile_building_zone_for(player, kind)
                .into_iter()
                .filter(|&t| open(g.can_build_tile_building(player, kind, t)))
                .collect();
            if let Some(&tile) = spots.first() {
                plans.push((Action::BuildTileBuilding { kind, tile }, g.tile_building_cost(kind)));
                break;
            }
        }
    }
    let outposts: Vec<VertexId> = corners.iter().copied().filter(|&v| open(g.can_build_outpost(player, v))).collect();
    match best(&outposts, |&v| spot_value(g, &touched, v)) {
        Some(v) => plans.push((Action::BuildOutpost(v), g.outpost_cost())),
        None => {
            let best_road = g
                .board
                .edges
                .iter()
                .map(|e| e.id)
                .filter(|&e| open(g.can_build_road(player, e)))
                .filter_map(|e| {
                    let score = road_value(g, player, &touched, e);
                    (score > 0).then_some((e, score))
                })
                .reduce(|a, b| if b.1 > a.1 { b } else { a })
                .map(|(e, _)| e);
            if let Some(e) = best_road {
                plans.push((Action::BuildRoad(e), g.road_cost()));
            }
        }
    }
    plans
}

fn upgrade_mages(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let mages: Vec<crate::UnitId> =
        g.units.iter().filter(|u| u.owner == player && u.kind == UnitKind::Mage).map(|u| u.id).collect();
    for id in mages {
        let Some(u) = g.unit(id) else { continue };
        let branch = if u.mage_level == 1 { Some(style.preferred_branch()) } else { None };
        let _ = g.apply(player, Action::UpgradeMage { unit: id, branch }, rng);
    }
}

fn command_units(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let ids: Vec<crate::UnitId> = g.units.iter().filter(|u| u.owner == player && u.ap > 0).map(|u| u.id).collect();
    for id in ids {
        // Loop up to 6 iterations so Summer-boosted units (e.g. 5-AP Wolf) can spend all AP.
        for _ in 0..6 {
            if g.winner().is_some() {
                return;
            }
            let Some(unit) = g.unit(id).cloned() else { break };
            if unit.ap == 0 {
                break;
            }
            let stakes = Stakes::new(g, player, style);
            let Some(order) = unit_order(g, &stakes, style, &unit) else { break };
            if g.apply(player, order, rng).is_err() {
                break;
            }
        }
    }
}

fn structure_bonus(kind: Option<StructureKind>) -> i64 {
    match kind {
        Some(StructureKind::Shrine) => 40,
        Some(StructureKind::Mine) => 30,
        Some(StructureKind::LumberMill) => 25,
        None => 0,
    }
}

fn unit_order(g: &Game, stakes: &Stakes, style: Style, unit: &Unit) -> Option<Action> {
    match unit.blockade {
        Some(Blockade::Holding) => {
            return (stakes.harm(g, unit.tile) < BLOCKADE_MIN).then_some(Action::LiftBlockade { unit: unit.id });
        }
        Some(Blockade::Lifting { .. }) => return None,
        None => {}
    }

    // Villager: repair adjacent damaged structure.
    if unit.kind == UnitKind::Villager {
        if let Some(&target) = g.repair_targets(stakes.me, unit.id).first() {
            return Some(Action::Repair { unit: unit.id, target });
        }
    }

    // Mage: try casting a spell first if ready.
    if unit.kind == UnitKind::Mage
        && !unit.cast_this_turn
        && let Some(action) = best_mage_spell(g, stakes, unit)
    {
        return Some(action);
    }

    // Hold a structure tile unless carrying a relic to deliver.
    if unit.relics == 0 && g.structure_at(unit.tile).is_some() {
        return None;
    }

    // Evaluate combat attacks.
    let attack_value = |target: Target| -> i64 {
        match target {
            Target::Robber(r) => {
                g.robber(r).map_or(0, |r| stakes.own(g, r.tile) + structure_bonus(g.structure_at(r.tile)) + 2)
            }
            Target::Unit(u) => {
                let Some(enemy) = g.unit(u) else { return 0 };
                let weight = stakes.weights[enemy.owner.index()];
                let blocks_me = if enemy.blockade.is_some() { stakes.own(g, enemy.tile) } else { 0 };
                let holds = i64::from(g.structure_at(enemy.tile).is_some());
                let hunted = weight > 0 && (enemy.relics > 0 || holds > 0 || style == Style::Ruthless);
                blocks_me + if hunted { weight * (2 + (i64::from(enemy.relics) + holds) * 5) } else { 0 }
            }
            Target::Building(v) => g.building(v).map_or(0, |b| {
                let w = stakes.weights[b.owner.index()];
                w * (1 + i64::from(b.kind.points()) * 4)
            }),
            Target::Road(e) => g.road(e).map_or(0, |r| stakes.weights[r.owner.index()]),
            Target::TileBuilding(t) => g.tile_building(t).map_or(0, |tb| stakes.weights[tb.owner.index()] * 3),
        }
    };
    let targets = g.attack_targets(stakes.me, unit.id);
    if let Some((target, _)) = targets
        .into_iter()
        .filter_map(|t| {
            let v = attack_value(t);
            (v > 0).then_some((t, v))
        })
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
    {
        return Some(Action::Attack { unit: unit.id, target });
    }

    let stay = if unit.kind.can_blockade() { stakes.harm(g, unit.tile) } else { 0 };
    let routes = routes(g, unit.owner, unit.tile);
    let walk = goals(g, stakes, unit)
        .into_iter()
        .filter_map(|(t, bonus)| routes[t.index()].map(|(dist, step)| (bonus - STEP_COST * i64::from(dist), step)))
        .max_by_key(|&(score, _)| score)
        .filter(|&(score, _)| score > 0);
    match walk {
        Some((score, _)) if unit.kind.can_blockade() && stay >= BLOCKADE_MIN && stay >= score => {
            Some(Action::LayBlockade { unit: unit.id })
        }
        None if unit.kind.can_blockade() && stay >= BLOCKADE_MIN => Some(Action::LayBlockade { unit: unit.id }),
        Some((_, to)) => Some(Action::MoveUnit { unit: unit.id, to }),
        None => None,
    }
}

fn best_mage_spell(g: &Game, stakes: &Stakes, unit: &Unit) -> Option<Action> {
    let mut best_choice: Option<(Spell, MageSpellTarget, i64)> = None;
    let mut consider = |spell: Spell, target: MageSpellTarget, score: i64| {
        if score > 0 && best_choice.is_none_or(|(_, _, s)| score > s) {
            best_choice = Some((spell, target, score));
        }
    };
    for spell in unit.known_spells() {
        for target in g.mage_spell_targets(stakes.me, unit.id, spell) {
            let score = match (spell, target) {
                (Spell::Frost, MageSpellTarget::Tile(t)) => {
                    if g.enchantment_at(t).is_some() { 0 } else { stakes.harm(g, t) }
                }
                (Spell::Bounty, MageSpellTarget::Tile(t)) => {
                    if g.enchantment_at(t).is_some() { 0 } else { -stakes.harm(g, t) }
                }
                (Spell::Mend, _) => 10,
                (Spell::Ward, MageSpellTarget::Tile(t)) => ward_value(g, stakes, t),
                (Spell::Bolt | Spell::Shatter, MageSpellTarget::Tile(t)) => {
                    let bandit = g.robber_at(t).map_or(0, |_| stakes.own(g, t) + structure_bonus(g.structure_at(t)) + 4);
                    let enemy = g.unit_at(t).filter(|u| u.owner != stakes.me).map_or(0, |u| stakes.weights[u.owner.index()] * 4);
                    let tb = g.tile_building(t).filter(|tb| tb.owner != stakes.me).map_or(0, |tb| stakes.weights[tb.owner.index()] * 3);
                    bandit + enemy + tb
                }
                (Spell::Shatter, MageSpellTarget::Building(v)) => {
                    g.building(v).map_or(0, |b| stakes.weights[b.owner.index()] * (2 + i64::from(b.kind.points()) * 3))
                }
                (Spell::Shatter, MageSpellTarget::Road(e)) => {
                    g.road(e).map_or(0, |r| stakes.weights[r.owner.index()] * 2)
                }
                (Spell::SummonWolf, MageSpellTarget::Tile(_)) => {
                    let already = g.units.iter().any(|u| u.summoner == Some(unit.id));
                    if already { 0 } else { 14 }
                }
                (Spell::SummonGiant, MageSpellTarget::Tile(_)) => {
                    let has_giant = g.units.iter().any(|u| u.summoner == Some(unit.id) && u.kind == UnitKind::Giant);
                    if has_giant { 0 } else { 25 }
                }
                _ => 0,
            };
            consider(spell, target, score);
        }
    }
    best_choice.map(|(spell, target, _)| Action::CastMageSpell { unit: unit.id, spell, target })
}

fn goals(g: &Game, stakes: &Stakes, unit: &Unit) -> Vec<(TileId, i64)> {
    let mut list = Vec::new();
    // If carrying a relic, head straight to a tile adjacent to own building to bank it.
    if unit.relics > 0 {
        for v in &g.board.vertices {
            if g.building(v.id).is_some_and(|b| b.owner == stakes.me) {
                for &t in &v.tiles {
                    if !g.occupied(t) {
                        list.push((t, BANK_RELIC_BONUS * i64::from(unit.relics)));
                    }
                }
            }
        }
    }
    if unit.kind.can_collect_items() {
        for i in &g.items {
            let relic = i.revealed && i.kind == Some(ItemKind::Relic);
            list.push((i.tile, if relic { RELIC_BONUS * i64::from(i.count) } else { ITEM_BONUS }));
        }
    }
    for s in &g.structures {
        if !g.occupied(s.tile) {
            list.push((s.tile, structure_bonus(Some(s.kind))));
        }
    }
    if unit.kind.can_blockade() {
        for t in g.board.tile_ids() {
            if !g.occupied(t) && g.item_at(t).is_none() {
                let harm = stakes.harm(g, t);
                if harm >= BLOCKADE_MIN {
                    list.push((t, harm));
                }
            }
        }
    }
    if unit.kind.unit_damage() > 0 && !unit.attacked_this_turn {
        for r in &g.robbers {
            let worth = 2 * stakes.own(g, r.tile) + structure_bonus(g.structure_at(r.tile));
            if worth > 0 {
                for &t in &g.board.tile(r.tile).neighbors {
                    list.push((t, worth));
                }
            }
        }
    }
    list
}

fn routes(g: &Game, owner: PlayerId, from: TileId) -> Vec<Option<(u32, TileId)>> {
    let open = |t: TileId| !g.occupied(t) && !g.warded_against(t, owner);
    let mut routes = vec![None; g.board.tiles.len()];
    let mut queue = std::collections::VecDeque::new();
    for &n in &g.board.tile(from).neighbors {
        if open(n) {
            routes[n.index()] = Some((1, n));
            queue.push_back(n);
        }
    }
    while let Some(t) = queue.pop_front() {
        let (dist, first) = routes[t.index()].expect("queued tiles are routed");
        for &n in &g.board.tile(t).neighbors {
            if n != from && routes[n.index()].is_none() && open(n) {
                routes[n.index()] = Some((dist + 1, first));
                queue.push_back(n);
            }
        }
    }
    routes
}

fn recruit(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let on_board = g.units.iter().filter(|u| u.owner == player && !u.kind.is_summon()).count() as u32;
    let wanted = style.desired_units();
    if on_board >= wanted {
        return;
    }
    let proj = g.economy_projection(player);
    let mods = g.seasonal_modifiers();
    let sustainable = |kind: UnitKind| -> bool {
        let up = mods.apply_unit_upkeep(balance::unit_upkeep(kind), kind.is_military());
        Resource::ALL.iter().all(|&r| {
            let need = up.get(r) as i32;
            need == 0 || proj.net_income.get(r) >= need || proj.projected_stockpile.get(r) >= up.get(r) * 2
        })
    };
    // Prefer direct military recruitment from active special buildings, then Villagers from settlements.
    for idx in 0..g.tile_buildings.len() {
        let Some(tb) = g.tile_buildings[idx] else { continue };
        if tb.owner != player || tb.inactive.is_some() {
            continue;
        }
        let Some(kind) = tb.kind.recruits() else { continue };
        if !sustainable(kind) {
            continue;
        }
        let source = crate::RecruitSource::TileBuilding(TileId(idx as u16));
        if let Some(tile) = g.recruit_tiles(player, kind, source).into_iter().find(|&t| !g.warded_against(t, player)) {
            if g.apply(player, Action::Recruit { kind, source, tile }, rng).is_ok() {
                return;
            }
        }
    }
    if sustainable(UnitKind::Villager) {
        for idx in 0..g.buildings.len() {
            let Some(b) = g.buildings[idx] else { continue };
            if b.owner != player || !b.kind.is_settlement() {
                continue;
            }
            let source = crate::RecruitSource::Settlement(VertexId(idx as u16));
            if let Some(tile) =
                g.recruit_tiles(player, UnitKind::Villager, source).into_iter().find(|&t| !g.warded_against(t, player))
            {
                if g.apply(player, Action::Recruit { kind: UnitKind::Villager, source, tile }, rng).is_ok() {
                    return;
                }
            }
        }
    }
}

fn cast_global_spell(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let me = &g.players[player.index()];
    if me.resources.mana == 0 && me.scrolls.is_empty() {
        return;
    }
    let stakes = Stakes::new(g, player, style);

    let mut chosen: Option<(Spell, [TileId; 2], usize, i64)> = None;
    let mut consider = |spell: Spell, tiles: &[TileId], value: i64| {
        if value <= 0 || chosen.is_some_and(|(_, _, _, best)| value < best) {
            return;
        }
        let free = me.scrolls.contains(&spell);
        if (free || value >= PAID_SPELL_MIN) && g.can_cast(player, spell, tiles).is_ok() {
            let mut buf = [TileId(0); 2];
            buf[..tiles.len()].copy_from_slice(tiles);
            chosen = Some((spell, buf, tiles.len(), value));
        }
    };

    for t in g.board.tile_ids() {
        if g.is_luck_tile(player, t) {
            consider(Spell::Luck, &[t], stakes.own(g, t) * 2);
        }
    }
    if !g.robbers.is_empty() {
        let free: Vec<TileId> = g.board.tile_ids().filter(|&t| !g.occupied(t)).collect();
        if let Some(to) = best(&free, |&t| stakes.bandit_score(g, t)) {
            for r in &g.robbers {
                consider(Spell::Lure, &[r.tile, to], 2 * (stakes.harm(g, to) - stakes.harm(g, r.tile)));
            }
        }
    }
    let mut resources = touched(g, player);
    resources.sort();
    resources.dedup();
    consider(Spell::Windfall, &[], WINDFALL_PER_RESOURCE * resources.len() as i64);

    if let Some((spell, buf, len, _)) = chosen {
        let _ = g.apply(player, Action::CastSpell { spell, tiles: buf[..len].to_vec() }, rng);
    }
}

fn ward_value(g: &Game, stakes: &Stakes, t: TileId) -> i64 {
    std::iter::once(t)
        .chain(g.board.tile(t).neighbors.iter().copied())
        .map(|z| {
            let bandit = g.robber_at(z).map_or(0, |_| stakes.own(g, z) + structure_bonus(g.structure_at(z)));
            let unit = g.unit_at(z).filter(|u| u.owner != stakes.me).map_or(0, |u| {
                let weight = stakes.weights[u.owner.index()];
                let holds = i64::from(g.structure_at(z).is_some());
                weight * WARD_UNIT * (1 + i64::from(u.relics) + holds)
            });
            bandit + unit
        })
        .sum()
}

fn tile_richness(barren: bool, rich: bool) -> u32 {
    if barren {
        0
    } else if rich {
        4
    } else {
        2
    }
}

fn touched(g: &Game, player: PlayerId) -> Vec<Resource> {
    g.board
        .vertices
        .iter()
        .filter(|v| g.building(v.id).is_some_and(|b| b.owner == player))
        .flat_map(|v| v.tiles.iter().filter(|&&t| g.board.tile(t).is_productive()).map(|&t| g.board.tile(t).resource))
        .collect()
}

fn corner_value(g: &Game, touched: &[Resource], v: VertexId) -> u32 {
    g.board
        .vertex(v)
        .tiles
        .iter()
        .filter(|&&t| g.board.tile(t).is_productive())
        .map(|&t| {
            let tile = g.board.tile(t);
            tile_richness(!tile.is_productive(), tile.rich)
                + if touched.contains(&tile.resource) { 0 } else { NEW_RESOURCE_BONUS }
        })
        .sum()
}

fn spot_value(g: &Game, touched: &[Resource], v: VertexId) -> u32 {
    if g.building(v).is_some() {
        return 0;
    }
    corner_value(g, touched, v) + if g.settlement_nearby(v) { 0 } else { UPGRADE_BONUS }
}

fn road_value(g: &Game, player: PlayerId, touched: &[Resource], e: EdgeId) -> u32 {
    let reached = |v: VertexId| {
        g.building(v).is_some_and(|b| b.owner == player)
            || g.board.vertex(v).edges.iter().any(|&e| g.road_owner(e) == Some(player))
    };
    g.board
        .edge(e)
        .vertices
        .iter()
        .copied()
        .filter(|&v| !reached(v) && g.building(v).is_none())
        .map(|v| {
            let beyond = g.board.vertex_neighbors(v).map(|w| spot_value(g, touched, w) / 2).max().unwrap_or(0);
            spot_value(g, touched, v).max(beyond)
        })
        .max()
        .unwrap_or(0)
}

fn best<T: Copy, S: Ord>(items: &[T], score: impl Fn(&T) -> S) -> Option<T> {
    let (&first, rest) = items.split_first()?;
    let mut best_item = first;
    let mut best_score = score(&first);
    for &item in rest {
        let s = score(&item);
        if s > best_score {
            best_item = item;
            best_score = s;
        }
    }
    Some(best_item)
}
