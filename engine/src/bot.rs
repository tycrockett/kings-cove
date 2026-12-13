//! A computer player, for seats the server plays. In setup it takes the
//! corners touching rich tiles and varied resources. On its turns it commands
//! its villagers, knights, mages, rams and summons to expand, contest
//! structures, and besiege enemy outposts, towns and castles until only one
//! kingdom survives. It never reads what a hidden item is.

use serde::{Deserialize, Serialize};

use crate::{
    Action, Answer, Blockade, BuildingKind, EdgeId, Event, Game, MageBranch, MageSpellTarget, Phase, PlayerId,
    Resource, Resources, Rng, RuleError, SetupPlacing, Spell, StructureKind, Target, TileBuildingKind, TileId, Unit,
    UnitId, UnitKind, VertexId, balance,
};

const UPGRADE_BONUS: u32 = 3;
const NEW_RESOURCE_BONUS: u32 = 2;
const ITEM_BONUS: i64 = 14;
const WARD_UNIT: i64 = 6;
const STEP_COST: i64 = 2;
const BLOCKADE_MIN: i64 = 36;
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

    fn opposes(self, g: &Game, other: PlayerId) -> bool {
        match self {
            Style::Friendly => g.player_corner_buildings(other) > 0,
            Style::Balanced => g.player_corner_buildings(other) > 0 || g.round >= 2,
            Style::Ruthless => true,
        }
    }

    fn rival_weight(self, g: &Game, other: PlayerId) -> i64 {
        if !self.opposes(g, other) {
            return 0;
        }
        let strength = i64::from(player_strength(g, other));
        let finisher_bonus = if g.player_corner_buildings(other) == 1 { 4 } else { 0 };
        let weight = 2 + strength + finisher_bonus;
        match self {
            Style::Friendly => weight,
            Style::Balanced => weight + 2,
            Style::Ruthless => 2 * weight,
        }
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
        let mine = player_strength(g, me);
        let theirs = player_strength(g, other);
        match self {
            Style::Friendly => true,
            Style::Balanced => theirs <= mine + 4,
            Style::Ruthless => theirs <= mine,
        }
    }

    fn desired_civilians(self) -> u32 {
        match self {
            Style::Friendly => 2,
            Style::Balanced => 1,
            Style::Ruthless => 1,
        }
    }

    fn desired_military(self) -> u32 {
        match self {
            Style::Friendly => 4,
            Style::Balanced => 6,
            Style::Ruthless => 8,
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

fn building_tier_weight(kind: BuildingKind) -> u32 {
    match kind {
        BuildingKind::Outpost => 1,
        BuildingKind::Town => 2,
        BuildingKind::City => 4,
    }
}

fn player_strength(g: &Game, player: PlayerId) -> u32 {
    let buildings: u32 = g
        .buildings
        .iter()
        .flatten()
        .filter(|b| b.owner == player)
        .map(|b| building_tier_weight(b.kind))
        .sum();
    let military = g.units.iter().filter(|u| u.owner == player && u.kind.is_military()).count() as u32;
    buildings + military * 2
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
    if g.winner().is_some() {
        return Ok(Turn::Over);
    }
    // Train military units before spending surplus on roads/expansion so armies stay active.
    recruit_military(g, player, style, rng);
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
    recruit_military(g, player, style, rng);
    recruit_civilians(g, player, style, rng);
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
        let focus = g
            .players
            .iter()
            .filter(|p| p.id != me && !p.forfeited && !p.eliminated && g.player_corner_buildings(p.id) > 0)
            .min_by_key(|p| {
                let count = g.player_corner_buildings(p.id);
                let hp: u32 = g.buildings.iter().flatten().filter(|b| b.owner == p.id).map(|b| b.hp).sum();
                (count, hp, p.id)
            })
            .map(|p| p.id);
        let weights = g
            .players
            .iter()
            .map(|p| {
                if p.id == me {
                    -style.own_weight()
                } else if p.forfeited || p.eliminated {
                    0
                } else {
                    let base = style.rival_weight(g, p.id);
                    if base > 0 && focus == Some(p.id) { base + 8 } else { base }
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
    let has_armory =
        g.tile_buildings.iter().flatten().any(|tb| tb.owner == player && tb.kind == TileBuildingKind::Armory);
    let has_siegeworks =
        g.tile_buildings.iter().flatten().any(|tb| tb.owner == player && tb.kind == TileBuildingKind::Siegeworks);

    // Prioritize first Armory or Siegeworks early so every bot develops real siege capability.
    if !has_armory {
        let spots: Vec<TileId> = g
            .tile_building_zone_for(player, TileBuildingKind::Armory)
            .into_iter()
            .filter(|&t| open(g.can_build_tile_building(player, TileBuildingKind::Armory, t)))
            .collect();
        if let Some(&tile) = spots.first() {
            plans.push((
                Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile },
                g.tile_building_cost(TileBuildingKind::Armory),
            ));
        }
    }
    if !has_siegeworks {
        let spots: Vec<TileId> = g
            .tile_building_zone_for(player, TileBuildingKind::Siegeworks)
            .into_iter()
            .filter(|&t| open(g.can_build_tile_building(player, TileBuildingKind::Siegeworks, t)))
            .collect();
        if let Some(&tile) = spots.first() {
            plans.push((
                Action::BuildTileBuilding { kind: TileBuildingKind::Siegeworks, tile },
                g.tile_building_cost(TileBuildingKind::Siegeworks),
            ));
        }
    }

    if let Some(v) = upgrade(BuildingKind::City) {
        let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
        plans.push((Action::UpgradeCity(v), cost));
    }
    if let Some(v) = upgrade(BuildingKind::Town) {
        let cost = g.upgrade_cost(BuildingKind::Outpost).map(|(_, c)| c).unwrap_or(balance::TOWN_UPGRADE_COST);
        plans.push((Action::UpgradeTown(v), cost));
    }

    // Build remaining specialist tile buildings where locally unlocked.
    let want_kinds: &[TileBuildingKind] = match style {
        Style::Friendly => &[
            TileBuildingKind::Market,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Armory,
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Arcanum,
        ],
        Style::Balanced => &[
            TileBuildingKind::Armory,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Market,
            TileBuildingKind::Arcanum,
        ],
        Style::Ruthless => &[
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Armory,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Arcanum,
            TileBuildingKind::Market,
        ],
    };
    for &kind in want_kinds {
        let count = g.tile_buildings.iter().flatten().filter(|tb| tb.owner == player && tb.kind == kind).count();
        let target = match kind {
            TileBuildingKind::Armory | TileBuildingKind::Siegeworks => 2,
            _ => 1,
        };
        if count < target {
            let spots: Vec<TileId> = g
                .tile_building_zone_for(player, kind)
                .into_iter()
                .filter(|&t| open(g.can_build_tile_building(player, kind, t)))
                .collect();
            if let Some(&tile) = spots.first() {
                let action = Action::BuildTileBuilding { kind, tile };
                if !plans.iter().any(|(a, _)| a == &action) {
                    plans.push((action, g.tile_building_cost(kind)));
                    break;
                }
            }
        }
    }
    // Cap endless expansion so surplus economy funds armies & siege engines instead of infinite outposts.
    let max_buildings = if g.has_city(player) { 5 } else { 4 };
    if g.player_corner_buildings(player) < max_buildings {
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
    let ids: Vec<crate::UnitId> = g.units.iter().filter(|u| u.owner == player && u.ready()).map(|u| u.id).collect();
    for id in ids {
        // Loop up to 6 iterations so Summer-boosted units (e.g. 4-MP Wolf + 1 Action) can finish all orders.
        for _ in 0..6 {
            if g.winner().is_some() {
                return;
            }
            let Some(unit) = g.unit(id).cloned() else { break };
            if !unit.ready() {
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
        Some(StructureKind::Shrine) => 28,
        Some(StructureKind::Mine) => 30,
        Some(StructureKind::LumberMill) => 25,
        None => 0,
    }
}

fn unit_order(g: &Game, stakes: &Stakes, style: Style, unit: &Unit) -> Option<Action> {
    match unit.blockade {
        Some(Blockade::Holding) => {
            return (unit.action_ready && stakes.harm(g, unit.tile) < BLOCKADE_MIN)
                .then_some(Action::LiftBlockade { unit: unit.id });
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
        && unit.action_ready
        && !unit.cast_this_turn
        && let Some(action) = best_mage_spell(g, stakes, unit)
    {
        return Some(action);
    }

    // Civilians (and Mages holding a Shrine) camp on captured neutral structures for passive income.
    if g.structure_at(unit.tile).is_some()
        && (unit.kind == UnitKind::Villager
            || (unit.kind == UnitKind::Mage && g.structure_at(unit.tile) == Some(StructureKind::Shrine)))
    {
        return None;
    }

    // Evaluate combat attacks using authoritative combat previews.
    let attack_value = |target: Target| -> i64 {
        let preview = g.combat_preview(unit.id, target).ok();
        match target {
            Target::Robber(r) => {
                g.robber(r).map_or(0, |r| stakes.own(g, r.tile) + structure_bonus(g.structure_at(r.tile)) + 4)
            }
            Target::Unit(u) => {
                let Some(enemy) = g.unit(u) else { return 0 };
                let weight = stakes.weights[enemy.owner.index()];
                let blocks_me = if enemy.blockade.is_some() { stakes.own(g, enemy.tile) } else { 0 };
                let holds = i64::from(g.structure_at(enemy.tile).is_some());
                let threat = if enemy.kind.is_military() { 3 } else { 1 };
                let kill_bonus = if preview.as_ref().is_some_and(|p| p.destroys_target) { 18 } else { 0 };
                let hunted = weight > 0 && (enemy.kind.is_military() || holds > 0 || style == Style::Ruthless);
                blocks_me + if hunted { weight * (threat + holds * 4) + kill_bonus } else { 0 }
            }
            Target::Building(v) => g.building(v).map_or(0, |b| {
                let w = stakes.weights[b.owner.index()];
                if w <= 0 {
                    return 0;
                }
                let dmg = preview.as_ref().map_or(1, |p| i64::from(p.damage));
                let destroy_bonus = if preview.as_ref().is_some_and(|p| p.destroys_target) { 90 } else { 0 };
                let elim_bonus = if preview.as_ref().is_some_and(|p| p.eliminates_player.is_some()) { 400 } else { 0 };
                let tier = i64::from(building_tier_weight(b.kind));
                let low_hp = i64::from(b.kind.max_hp().saturating_sub(b.hp)) * 4;
                w * (4 + tier * 2) * dmg + destroy_bonus + elim_bonus + low_hp
            }),
            Target::TileBuilding(t) => g.tile_building(t).map_or(0, |tb| {
                let w = stakes.weights[tb.owner.index()];
                let destroy_bonus = if preview.as_ref().is_some_and(|p| p.destroys_target) { 25 } else { 0 };
                w * 5 + destroy_bonus
            }),
            Target::Road(e) => g.road(e).map_or(0, |r| stakes.weights[r.owner.index()]),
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

    // Hold siege position after striking an enemy corner building in range so the unit hits it again next turn.
    let range = unit.kind.attack_range();
    if unit.attacked_this_turn
        && range > 0
        && g.buildings.iter().enumerate().any(|(v_idx, slot)| {
            slot.is_some_and(|b| {
                b.owner != stakes.me
                    && stakes.weights[b.owner.index()] > 0
                    && unit.kind.building_damage(b.kind) > 0
                    && g.board
                        .vertex(VertexId(v_idx as u16))
                        .tiles
                        .iter()
                        .any(|&t| g.board.tile_hex_distance(unit.tile, t) < range)
            })
        })
    {
        return None;
    }

    let stay = if unit.kind.can_blockade() && unit.action_ready { stakes.harm(g, unit.tile) } else { 0 };
    let walk = if unit.ap > 0 {
        let routes = routes(g, unit.owner, unit.id, unit.tile);
        let spent_so_far = unit.move_anchor.map_or(0, |a| a.ap_at_origin.saturating_sub(unit.ap));
        goals(g, stakes, unit)
            .into_iter()
            .filter_map(|(t, bonus)| {
                let (dist, step) = routes[t.index()]?;
                // Ensure each bot move strictly spends MP (never oscillates within an anchor bubble).
                let step_cost = g.move_distance(unit.owner, unit.id, step).ok()?;
                (step_cost > spent_so_far).then_some((bonus - STEP_COST * i64::from(dist), step))
            })
            .max_by_key(|&(score, _)| score)
            .filter(|&(score, _)| score > 0)
    } else {
        None
    };
    match walk {
        Some((score, _)) if unit.kind.can_blockade() && unit.action_ready && stay >= BLOCKADE_MIN && stay >= score => {
            Some(Action::LayBlockade { unit: unit.id })
        }
        None if unit.kind.can_blockade() && unit.action_ready && stay >= BLOCKADE_MIN => {
            Some(Action::LayBlockade { unit: unit.id })
        }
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
                    let enemy = g.unit_at(t).filter(|u| u.owner != stakes.me).map_or(0, |u| stakes.weights[u.owner.index()] * 5);
                    let tb = g.tile_building(t).filter(|tb| tb.owner != stakes.me).map_or(0, |tb| stakes.weights[tb.owner.index()] * 4);
                    bandit + enemy + tb
                }
                (Spell::Shatter, MageSpellTarget::Building(v)) => g.building(v).map_or(0, |b| {
                    let w = stakes.weights[b.owner.index()];
                    let elim = if g.player_corner_buildings(b.owner) == 1 && b.hp <= balance::SHATTER_DAMAGE { 200 } else { 0 };
                    w * (4 + i64::from(building_tier_weight(b.kind)) * 3) + elim
                }),
                (Spell::Shatter, MageSpellTarget::Road(e)) => {
                    g.road(e).map_or(0, |r| stakes.weights[r.owner.index()] * 2)
                }
                (Spell::SummonWolf, MageSpellTarget::Tile(_)) => {
                    let already = g.units.iter().any(|u| u.summoner == Some(unit.id));
                    if already { 0 } else { 18 }
                }
                (Spell::SummonGiant, MageSpellTarget::Tile(_)) => {
                    let has_giant = g.units.iter().any(|u| u.summoner == Some(unit.id) && u.kind == UnitKind::Giant);
                    if has_giant { 0 } else { 32 }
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
    if unit.kind.can_collect_items() {
        for i in &g.items {
            list.push((i.tile, ITEM_BONUS));
        }
    }
    // Villagers and Mages seek unoccupied neutral structures.
    if unit.kind == UnitKind::Villager || unit.kind == UnitKind::Mage {
        for s in &g.structures {
            if !g.occupied(s.tile) {
                list.push((s.tile, structure_bonus(Some(s.kind))));
            }
        }
    }
    // Military units and Battlemages march toward enemy corner buildings (Outposts, Towns, Castles) to conquer them!
    let is_shatter_mage = unit.kind == UnitKind::Mage && unit.knows_spell(Spell::Shatter);
    for (v_idx, slot) in g.buildings.iter().enumerate() {
        let Some(b) = slot else { continue };
        if b.owner == stakes.me {
            continue;
        }
        let w = stakes.weights[b.owner.index()];
        if w <= 0 {
            continue;
        }
        let dmg = if is_shatter_mage { balance::SHATTER_DAMAGE } else { unit.kind.building_damage(b.kind) };
        if dmg == 0 {
            continue;
        }
        let v = VertexId(v_idx as u16);
        let final_bonus = if g.player_corner_buildings(b.owner) == 1 { 50 } else { 0 };
        let siege_bonus = i64::from(dmg) * 18;
        let wounded_bonus = i64::from(b.kind.max_hp().saturating_sub(b.hp)) * 8;
        let bonus = 80 + siege_bonus + final_bonus + wounded_bonus + w * 3;
        let mut any_open = false;
        let unit_range = unit.kind.attack_range();
        for &t in &g.board.vertex(v).tiles {
            if g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                list.push((t, bonus));
                any_open = true;
            }
            // Ranged units (Archers) can also fire from tiles 1 step outside the building's adjacent tiles.
            if unit_range > 1 {
                for &n in &g.board.tile(t).neighbors {
                    if g.can_stack_unit_on(stakes.me, Some(unit.id), n) {
                        list.push((n, bonus + 4));
                        any_open = true;
                    }
                }
            }
        }
        // If all adjacent siege tiles are currently occupied, march to staging tiles one ring out.
        if !any_open {
            for &t in &g.board.vertex(v).tiles {
                for &n in &g.board.tile(t).neighbors {
                    if g.can_stack_unit_on(stakes.me, Some(unit.id), n) {
                        list.push((n, bonus - 16));
                    }
                }
            }
        }
    }
    // Combat units also pursue enemy units and enemy special buildings.
    if unit.kind.unit_damage() > 0 {
        let range = unit.kind.attack_range();
        for enemy in &g.units {
            if enemy.owner == stakes.me {
                continue;
            }
            let w = stakes.weights[enemy.owner.index()];
            if w <= 0 {
                continue;
            }
            let worth = 28 + w * 2 + if enemy.kind.is_military() { 14 } else { 0 };
            for t in g.board.tiles_in_range(enemy.tile, range) {
                if g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                    let ranged_pref = if range > 1 && g.board.tile_hex_distance(enemy.tile, t) == range { 6 } else { 0 };
                    list.push((t, worth + ranged_pref));
                }
            }
        }
    }
    if unit.kind.tile_building_damage() > 0 {
        for (t_idx, slot) in g.tile_buildings.iter().enumerate() {
            let Some(tb) = slot else { continue };
            if tb.owner == stakes.me {
                continue;
            }
            let w = stakes.weights[tb.owner.index()];
            if w <= 0 {
                continue;
            }
            let tile = TileId(t_idx as u16);
            let worth = 35 + w * 2;
            for &n in &g.board.tile(tile).neighbors {
                if g.can_stack_unit_on(stakes.me, Some(unit.id), n) {
                    list.push((n, worth));
                }
            }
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

fn routes(g: &Game, owner: PlayerId, unit_id: UnitId, from: TileId) -> Vec<Option<(u32, TileId)>> {
    let open = |t: TileId| g.can_stack_unit_on(owner, Some(unit_id), t) && !g.warded_against(t, owner);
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

fn sustainable_unit(g: &Game, player: PlayerId, kind: UnitKind) -> bool {
    let proj = g.economy_projection(player);
    let mods = g.seasonal_modifiers();
    let up = mods.apply_unit_upkeep(balance::unit_upkeep(kind), kind.is_military());
    Resource::ALL.iter().all(|&r| {
        let need = up.get(r) as i32;
        need == 0 || proj.net_income.get(r) >= need || proj.projected_stockpile.get(r) >= up.get(r) * 2
    })
}

fn recruit_military(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let wanted = style.desired_military();
    // Prefer Siegeworks (Battering Rams) first, then Armory (Knights), Archery Range (Archers), then Arcanum (Mages).
    let order = [
        TileBuildingKind::Siegeworks,
        TileBuildingKind::Armory,
        TileBuildingKind::ArcheryRange,
        TileBuildingKind::Arcanum,
    ];
    for target_tb in order {
        for idx in 0..g.tile_buildings.len() {
            let military_count =
                g.units.iter().filter(|u| u.owner == player && u.kind.is_military() && !u.kind.is_summon()).count() as u32;
            if military_count >= wanted {
                return;
            }
            let Some(tb) = g.tile_buildings[idx] else { continue };
            if tb.owner != player || tb.kind != target_tb || tb.inactive.is_some() || tb.recruited_this_turn {
                continue;
            }
            let Some(kind) = tb.kind.recruits() else { continue };
            if !sustainable_unit(g, player, kind) {
                continue;
            }
            let source = crate::RecruitSource::TileBuilding(TileId(idx as u16));
            if g.building_capacity(source).is_some_and(|c| c.is_full()) {
                continue;
            }
            // Bank/Market trade toward recruitment cost if needed.
            let Some(cost) = balance::unit_recruit_cost(kind) else { continue };
            for _ in 0..2 {
                let have = g.players[player.index()].resources;
                if have.covers(&cost) {
                    break;
                }
                let Some((give, get)) = g.bank_step(player, &have, &cost) else { break };
                let trade = match g.market_tile_for(player, give) {
                    Some(tile) => Action::TradeAtMarket { tile, get },
                    None => Action::TradeWithBank { give, get },
                };
                if g.apply(player, trade, rng).is_err() {
                    break;
                }
            }
            if let Some(tile) =
                g.recruit_tiles(player, kind, source).into_iter().find(|&t| !g.warded_against(t, player))
            {
                let _ = g.apply(player, Action::Recruit { kind, source, tile }, rng);
            }
        }
    }
}

fn recruit_civilians(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let civilians = g.units.iter().filter(|u| u.owner == player && u.kind == UnitKind::Villager).count() as u32;
    if civilians >= style.desired_civilians() || !sustainable_unit(g, player, UnitKind::Villager) {
        return;
    }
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
                weight * WARD_UNIT * (1 + holds)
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
