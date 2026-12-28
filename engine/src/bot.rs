//! A computer player, for seats the server plays. In setup it takes the
//! corners touching rich tiles and varied resources. On its turns it commands
//! its villagers, knights, mages, rams and summons to expand, contest
//! structures, and besiege enemy outposts, towns and castles until only one
//! kingdom survives. It never reads what a hidden item is.

use serde::{Deserialize, Serialize};

use crate::{
    Action, Answer, Blockade, BuildingKind, EdgeId, Event, Faction, Game, MageBranch, MageSpellTarget, Phase, PlayerId,
    RepairTarget, Resource, Resources, Rng, RuleError, Season, SetupPlacing, Spell, StarvationWarning, StructureKind,
    Target, TileBuildingKind, TileId, Unit, UnitId, UnitKind, VertexId, balance,
};

const UPGRADE_BONUS: u32 = 14;
const NEW_RESOURCE_BONUS: u32 = 5;
const ITEM_BONUS: i64 = 14;
const WARD_UNIT: i64 = 6;
const STEP_COST: i64 = 2;
const BLOCKADE_MIN: i64 = 36;
const PAID_SPELL_MIN: i64 = 12;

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
        let (gain, loss) = (u64::from(gain), u64::from(loss));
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
        if g.are_allies(me, other) {
            return true;
        }
        let mine = player_strength(g, me);
        let theirs = player_strength(g, other);
        match self {
            Style::Friendly => true,
            Style::Balanced => theirs <= mine + 4,
            Style::Ruthless => theirs <= mine,
        }
    }

    fn preferred_branch(self, faction: Faction) -> MageBranch {
        match (faction, self) {
            (Faction::Human, Style::Friendly) => MageBranch::Warden,
            (Faction::Human, Style::Balanced) => MageBranch::Summoner,
            (Faction::Human, Style::Ruthless) => MageBranch::Battlemage,
            (Faction::Undead, Style::Friendly) => MageBranch::GraveKeeper,
            (Faction::Undead, Style::Balanced) => MageBranch::BoneCaller,
            (Faction::Undead, Style::Ruthless) => MageBranch::HexWeaver,
        }
    }

    fn kill_confirm_bonus(self) -> i64 {
        match self {
            Style::Friendly => 18,
            Style::Balanced => 28,
            Style::Ruthless => 38,
        }
    }

    fn structure_steal_bonus(self) -> i64 {
        match self {
            Style::Friendly => 4,
            Style::Balanced => 12,
            Style::Ruthless => 18,
        }
    }

    fn lure_structure_bonus(self) -> i64 {
        match self {
            Style::Friendly => 14,
            Style::Balanced => 34,
            Style::Ruthless => 44,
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
        let ally = g.are_allies(player, proposal.from);
        let accepts = style.accepts(got, paid) || (ally && u64::from(got) * 5 >= u64::from(paid) * 4);
        let action = if style.trades_with(g, player, proposal.from) && accepts {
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
    let ally = g.are_allies(player, from);
    let gain = |give: &Resources, want: &Resources| {
        let (got, paid) = (worth(&have, give), worth(&have, want));
        let accepts = style.accepts(got, paid) || (ally && u64::from(got) * 5 >= u64::from(paid) * 4);
        (have.covers(want) && theirs.covers(give) && accepts).then(|| i64::from(got) - i64::from(paid))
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
    Resource::TRADEABLE
        .iter()
        .map(|&r| {
            let v = u64::from(bundle.get(r)) * 12 / (1 + u64::from(have.get(r)));
            v.min(u64::from(u32::MAX)) as u32
        })
        .fold(0u32, u32::saturating_add)
}

fn setup(g: &mut Game, player: PlayerId, rng: &mut Rng) -> Result<Turn, RuleError> {
    let touched_before = touched(g, player);
    if let Phase::Setup { step, placing: SetupPlacing::Building } = g.phase {
        let spots = g.setup_vertices(player);
        let placing_town = g.setup_building_kind(step).is_settlement();
        let enemy_buildings: Vec<VertexId> = g
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.filter(|b| !g.are_allies(b.owner, player)).map(|_| VertexId(i as u16)))
            .collect();
        let ally_buildings: Vec<VertexId> = g
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                b.filter(|b| b.owner != player && g.are_allies(b.owner, player)).map(|_| VertexId(i as u16))
            })
            .collect();
        let own_buildings: Vec<VertexId> = g
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.filter(|b| b.owner == player).map(|_| VertexId(i as u16)))
            .collect();

        let enemy_dist = vertex_distances(g, &enemy_buildings);
        let ally_dist = vertex_distances(g, &ally_buildings);
        let own_dist = vertex_distances(g, &own_buildings);
        let max_enemy_dist = spots
            .iter()
            .map(|&v| enemy_dist[v.index()])
            .filter(|&d| d < usize::MAX)
            .max()
            .unwrap_or(0);
        let target_sep = ((max_enemy_dist * 3) / 5).clamp(4, 10);

        let v = best(&spots, |&v| {
            setup_spot_value(
                g,
                player,
                &touched_before,
                placing_town,
                v,
                &enemy_dist,
                &ally_dist,
                &own_dist,
                target_sep,
            )
        })
        .ok_or(RuleError::InvalidTarget)?;
        g.apply(player, Action::SetupBuilding(v), rng)?;
    }
    let touched_after = touched(g, player);
    let edges = g.setup_edges(player);
    let enemy_buildings: Vec<VertexId> = g
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.filter(|b| !g.are_allies(b.owner, player)).map(|_| VertexId(i as u16)))
        .collect();
    let enemy_dist = vertex_distances(g, &enemy_buildings);
    let e = best(&edges, |&e| setup_road_value(g, player, &touched_after, e, &enemy_dist))
        .ok_or(RuleError::InvalidTarget)?;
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
    manage_spawners(g, player, rng);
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
    manage_spawners(g, player, rng);
    maybe_tide_offering(g, player, rng);
    cast_global_spell(g, player, style, rng);
    maybe_propose_recurring_trade(g, player, style, rng);
    if g.winner().is_none() {
        g.apply(player, Action::EndTurn, rng)?;
    }
    Ok(Turn::Over)
}

/// For Undead bots holding an active Tollhouse, transmute surplus Food into Mana
/// when Mana is tight or Food reserves are abundant.
fn maybe_tide_offering(g: &mut Game, player: PlayerId, rng: &mut Rng) {
    if g.can_tide_offering(player).is_err() {
        return;
    }
    let eco = g.economy_projection(player);
    let food = g.players[player.index()].resources.food;
    let mana = g.players[player.index()].resources.mana;
    if food >= 5 || (eco.net_income.mana < 0 && food >= balance::TIDE_OFFERING_FOOD_COST) || mana < g.mana_capacity(player) {
        let _ = g.apply(player, Action::TideOffering, rng);
    }
}

/// If `player` owns an active Market, has a steady resource surplus and a clear shortage,
/// propose a 1-for-1 recurring trade to a teammate (or willing friendly partner) who has
/// the complementary surplus.
fn maybe_propose_recurring_trade(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    if !g.has_active_market(player) || g.pending_recurring_trade.is_some() {
        return;
    }
    let active_count = g
        .recurring_trades
        .iter()
        .filter(|rt| rt.party_a == player || rt.party_b == player)
        .count();
    if active_count >= 2 {
        return;
    }
    let my_eco = g.economy_projection(player);
    let Some(give) = Resource::TRADEABLE
        .into_iter()
        .filter(|&r| my_eco.net_income.get(r) >= 3)
        .max_by_key(|&r| my_eco.net_income.get(r))
    else {
        return;
    };
    let Some(want) = Resource::TRADEABLE
        .into_iter()
        .filter(|&r| r != give && my_eco.net_income.get(r) <= 0)
        .min_by_key(|&r| my_eco.net_income.get(r))
    else {
        return;
    };
    let partner = g
        .players
        .iter()
        .filter(|p| p.id != player && !p.eliminated && !p.forfeited && style.trades_with(g, player, p.id))
        .filter(|p| {
            let already = g.recurring_trades.iter().any(|rt| {
                (rt.party_a == player && rt.party_b == p.id) || (rt.party_b == player && rt.party_a == p.id)
            });
            !already
        })
        .filter_map(|p| {
            let pe = g.economy_projection(p.id);
            let they_have_want = pe.net_income.get(want) >= 2;
            let they_need_give = pe.net_income.get(give) <= 1;
            let is_ally = g.are_allies(player, p.id);
            (they_have_want && (they_need_give || is_ally))
                .then_some((u8::from(is_ally), pe.net_income.get(want), p.id))
        })
        .max()
        .map(|(_, _, id)| id);
    if let Some(to) = partner {
        let _ = g.apply(
            player,
            Action::ProposeRecurringTrade { to, give: Resources::one(give), want: Resources::one(want) },
            rng,
        );
    }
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
            .filter(|p| !g.are_allies(p.id, me) && !p.forfeited && !p.eliminated && g.player_corner_buildings(p.id) > 0)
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
                if g.are_allies(p.id, me) {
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
        Self::yields(g, t).filter(|&(owner, _)| !g.are_allies(owner, self.me)).map(|(_, lost)| lost).sum()
    }

    fn own(&self, g: &Game, t: TileId) -> i64 {
        Self::yields(g, t).filter(|&(owner, _)| owner == self.me).map(|(_, got)| got).sum()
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
    let eco = g.economy_projection(player);
    let reserve = winter_reserve(g, player);
    let respects_reserve = |cost: &Resources| {
        if reserve.is_empty() {
            return true;
        }
        Resource::TRADEABLE.iter().all(|&r| {
            let need = reserve.get(r);
            need == 0
                || have.get(r).saturating_sub(cost.get(r)) >= need
                || eco.net_income.get(r) >= need as i32
        })
    };

    // Save-up discipline: if our #1 priority (Outpost, Town/Castle upgrade, or
    // key tile building) is within 1 turn of affordability and we aren't about to
    // overflow storage, avoid spending overlapping resources on a lower-priority road.
    let cap = g.storage_capacity(player);
    let near_cap = Resource::TRADEABLE.iter().any(|&r| have.get(r) + 1 >= cap);
    let saving_for_top = !near_cap
        && plans.first().is_some_and(|(act, cost)| {
            !have.covers(cost)
                && matches!(
                    act,
                    Action::BuildOutpost(_)
                        | Action::UpgradeCity(_)
                        | Action::UpgradeTown(_)
                        | Action::BuildTileBuilding { .. }
                )
                && Resource::TRADEABLE.iter().all(|&r| {
                    let short = cost.get(r).saturating_sub(have.get(r));
                    short == 0 || (eco.net_income.get(r).max(0) as u32) >= short
                })
        });

    if let Some((action, _)) = plans.iter().enumerate().find_map(|(i, (act, cost))| {
        if !have.covers(cost) {
            return None;
        }
        if i > 0 && saving_for_top && matches!(act, Action::BuildRoad(_)) {
            return None;
        }
        let is_urgent_build = matches!(act, Action::UpgradeTown(_) | Action::UpgradeCity(_)) && i == 0;
        if !is_urgent_build && !respects_reserve(cost) {
            return None;
        }
        Some((act, cost))
    }) {
        return if g.apply(player, action.clone(), rng).is_ok() { Step::Done } else { Step::Stuck };
    }

    // Autumn Winter-prep: when Winter is approaching and Food is cheap at Market/Bank,
    // stock up on Food if reserves are below Winter settlement upkeep needs.
    if g.season.current == Season::Autumn
        && g.season.approaching
        && have.food < reserve.food
        && let Some((give, get)) = g.bank_step(player, &have, &reserve)
    {
        let action = match g.market_tile_for(player, give) {
            Some(tile) => Action::TradeAtMarket { tile, get },
            None => Action::TradeWithBank { give, get },
        };
        if g.apply(player, action, rng).is_ok() {
            return Step::Done;
        }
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

/// Resources to keep in reserve for upcoming seasonal settlement upkeep:
/// - Humans: Winter Town/Castle heating (late Autumn / Winter).
/// - Undead: Summer Barrow/Bonekeep shade upkeep (late Spring / Summer).
fn winter_reserve(g: &Game, player: PlayerId) -> Resources {
    let undead = g.is_undead(player);
    let active_soon = if undead {
        g.season.current == Season::Summer || (g.season.current == Season::Spring && g.season.approaching)
    } else {
        g.season.current == Season::Winter || (g.season.current == Season::Autumn && g.season.approaching)
    };
    if !active_soon {
        return Resources::ZERO;
    }
    let mut need = Resources::ZERO;
    for b in g.buildings.iter().flatten().filter(|b| b.owner == player) {
        match (undead, b.kind) {
            (false, BuildingKind::Town) => need.add(&balance::WINTER_TOWN_UPKEEP),
            (false, BuildingKind::City) => need.add(&balance::WINTER_CASTLE_UPKEEP),
            (true, BuildingKind::Town) => need.add(&balance::SUMMER_BARROW_UPKEEP),
            (true, BuildingKind::City) => need.add(&balance::SUMMER_BONEKEEP_UPKEEP),
            (_, BuildingKind::Outpost) => {}
        }
    }
    need
}

/// Picks the best tile for constructing a special building (`Market` or military spawner):
/// - Markets prefer tiles matching the player's highest-surplus tradeable resource (without duplicating an existing Market).
/// - Military spawners prefer open Plains, redundant settlement influence, and frontlines closer to opponents.
fn best_tile_building_spot(
    g: &Game,
    player: PlayerId,
    kind: TileBuildingKind,
    spots: &[TileId],
) -> Option<TileId> {
    let eco = g.economy_projection(player);
    let enemy_tiles: Vec<TileId> = g
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(vi, b)| b.filter(|b| !g.are_allies(b.owner, player)).map(|_| VertexId(vi as u16)))
        .flat_map(|v| g.board.vertex(v).tiles.iter().copied())
        .collect();
    let enemy_dist = tile_distances_from(g, &enemy_tiles);
    let supporting_settlements = |tile: TileId| -> (u32, bool) {
        let mut count = 0u32;
        let mut has_castle = false;
        for (vi, slot) in g.buildings.iter().enumerate() {
            let Some(b) = slot else { continue };
            if b.owner != player || !b.kind.is_settlement() {
                continue;
            }
            let inf = g.settlement_influence(VertexId(vi as u16));
            if inf.contains(&tile) {
                count += 1;
                if b.kind == BuildingKind::City {
                    has_castle = true;
                }
            }
        }
        (count, has_castle)
    };

    best(spots, |&tile| -> i64 {
        let info = g.board.tile(tile);
        let (support_count, has_castle) = supporting_settlements(tile);
        let support_score = i64::from(support_count.saturating_sub(1)) * 12 + if has_castle { 8 } else { 0 };
        if kind.is_market_like() {
            let r = info.resource;
            let prod = i64::from(eco.production.total.get(r));
            let net = i64::from(eco.net_income.get(r).max(0));
            let stock = i64::from(g.players[player.index()].resources.get(r));
            let already_market = g.market_tile_for(player, r).is_some();
            let dup_penalty = if already_market { -30 } else { 0 };
            prod * 8 + net * 6 + stock * 2 + support_score + dup_penalty
        } else {
            let plains_bonus = if info.plains { 18 } else { 0 };
            let rich_penalty = if info.rich { -8 } else { 0 };
            let ed = enemy_dist[tile.index()];
            let frontline = if ed < usize::MAX { -(ed.min(10) as i64) * 2 } else { 0 };
            plains_bonus + rich_penalty + support_score + frontline
        }
    })
}

fn tile_distances_from(g: &Game, sources: &[TileId]) -> Vec<usize> {
    let mut dist = vec![usize::MAX; g.board.tiles.len()];
    let mut queue = std::collections::VecDeque::new();
    for &t in sources {
        if dist[t.index()] == usize::MAX {
            dist[t.index()] = 0;
            queue.push_back(t);
        }
    }
    while let Some(t) = queue.pop_front() {
        let next_d = dist[t.index()] + 1;
        for &nb in &g.board.tile(t).neighbors {
            if dist[nb.index()] == usize::MAX {
                dist[nb.index()] = next_d;
                queue.push_back(nb);
            }
        }
    }
    dist
}

/// Checks if `player` is within 1–2 pieces of completing a Production Ring around a productive
/// (especially Rich) tile, returning the next buildable Outpost or Road to complete it.
fn near_ring_plan(g: &Game, player: PlayerId, open: impl Fn(Result<(), RuleError>) -> bool) -> Option<(Action, Resources)> {
    let mut best_ring: Option<(i64, Action, Resources)> = None;
    for t in g.board.tile_ids() {
        let info = g.board.tile(t);
        if !info.is_productive() || g.ring_owner(t).is_some() {
            continue;
        }
        // Only pursue rings where no rival already occupies any corner or edge of the tile.
        if info.vertices.iter().any(|&v| g.building(v).is_some_and(|b| b.owner != player))
            || info.edges.iter().any(|&e| g.road_owner(e).is_some_and(|o| o != player))
        {
            continue;
        }
        let owned_v = info.vertices.iter().filter(|&&v| g.building(v).is_some_and(|b| b.owner == player)).count();
        let owned_e = info.edges.iter().filter(|&&e| g.road_owner(e) == Some(player)).count();
        let total = owned_v + owned_e;
        let min_pieces = if info.rich { 6 } else { 7 };
        if total < min_pieces {
            continue;
        }
        let score = (total as i64) * 10 + if info.rich { 15 } else { 0 };
        let next = info
            .vertices
            .iter()
            .copied()
            .find(|&v| g.building(v).is_none() && open(g.can_build_outpost(player, v)))
            .map(|v| (Action::BuildOutpost(v), g.outpost_cost()))
            .or_else(|| {
                info.edges
                    .iter()
                    .copied()
                    .find(|&e| g.road(e).is_none() && open(g.can_build_road(player, e)))
                    .map(|e| (Action::BuildRoad(e), g.road_cost()))
            });
        if let Some((action, cost)) = next
            && best_ring.as_ref().is_none_or(|(s, _, _)| score > *s)
        {
            best_ring = Some((score, action, cost));
        }
    }
    best_ring.map(|(_, action, cost)| (action, cost))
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
        .filter(|p| {
            p.id != player
                && !p.eliminated
                && !p.forfeited
                && p.resources.get(get) > 0
                && style.trades_with(g, player, p.id)
        })
        .max_by_key(|p| (u8::from(g.are_allies(player, p.id)), p.resources.get(get)))?
        .id;
    Some(Action::ProposeTrade { to: Some(to), give: Resources::one(give), want: Resources::one(get) })
}

fn plans(g: &Game, player: PlayerId, style: Style) -> Vec<(Action, Resources)> {
    let touched = touched(g, player);
    let eco = g.economy_projection(player);
    let open = |r: Result<(), RuleError>| matches!(r, Ok(()) | Err(RuleError::CannotAfford));
    let corners: Vec<VertexId> = g.board.vertices.iter().map(|v| v.id).collect();
    let upgrade = |to: BuildingKind| {
        let spots: Vec<VertexId> = corners.iter().copied().filter(|&v| open(g.can_upgrade(player, v, to))).collect();
        best(&spots, |&v| corner_value_for(g, &touched, &eco, v))
    };
    let mut plans = Vec::new();
    let mut push_unique = |action: Action, cost: Resources| {
        if !plans.iter().any(|(a, _)| a == &action) {
            plans.push((action, cost));
        }
    };

    let settlements = g
        .buildings
        .iter()
        .flatten()
        .filter(|b| b.owner == player && b.kind.is_settlement())
        .count();
    let cities = g
        .buildings
        .iter()
        .flatten()
        .filter(|b| b.owner == player && b.kind == BuildingKind::City)
        .count();
    let upgradeable_outposts = g
        .buildings
        .iter()
        .enumerate()
        .filter(|(vi, slot)| {
            slot.is_some_and(|b| b.owner == player && b.kind == BuildingKind::Outpost)
                && !g.settlement_nearby(VertexId(*vi as u16))
        })
        .count();
    let corner_count = g.player_corner_buildings(player) as usize;
    let expansion_potential = settlements + upgradeable_outposts;

    let tiles_per_player = g.board.tiles.len() / g.players.len().max(1);
    let target_settlements = (tiles_per_player / 5).clamp(3, 6) + usize::from(style == Style::Friendly);
    let max_corner_buildings = (tiles_per_player / 2 + 2).clamp(6, 14);
    let early_expansion_target = match style {
        Style::Friendly => target_settlements.min(4),
        Style::Balanced | Style::Ruthless => 3,
    };

    let military_spawners = g
        .tile_buildings
        .iter()
        .flatten()
        .filter(|tb| tb.owner == player && tb.kind.recruits().is_some())
        .count();
    let faction = g.faction_of(player);
    let market_kind = if faction == Faction::Undead { TileBuildingKind::Tollhouse } else { TileBuildingKind::Market };
    let has_market =
        g.tile_buildings.iter().flatten().any(|tb| tb.owner == player && tb.kind.is_market_like());
    let under_home_threat = g
        .units
        .iter()
        .any(|u| !g.are_allies(u.owner, player) && threat_to_allies(g, player, u) > 0);

    // Only build a military spawner when real per-turn net income can sustain its upkeep
    // (avoiding early upkeep traps that choke economic growth). For our very first spawner
    // only, allow a deep stockpile buffer (>= 3× upkeep) under home threat or Ruthless style.
    let can_sustain_spawner = |kind: TileBuildingKind| {
        let up = g.tile_building_upkeep_effective(kind);
        let tradeable_ok = Resource::TRADEABLE.iter().all(|&r| {
            let need = up.get(r) as i32;
            if need == 0 || eco.net_income.get(r) >= need {
                return true;
            }
            military_spawners == 0
                && (under_home_threat || style == Style::Ruthless)
                && eco.projected_stockpile.get(r) >= up.get(r) * 3
        });
        let mana_ok = if up.mana == 0 {
            true
        } else {
            let mana_headroom = g.mana_income_rate(player) as i32 - eco.upkeep.total.mana as i32;
            mana_headroom >= up.mana as i32
                || (military_spawners == 0 && g.players[player.index()].resources.mana >= up.mana * 2)
        };
        tradeable_ok && mana_ok
    };

    let tile_building_plan = |kind: TileBuildingKind| -> Option<(Action, Resources)> {
        let spots: Vec<TileId> = g
            .tile_building_zone_for(player, kind)
            .into_iter()
            .filter(|&t| open(g.can_build_tile_building(player, kind, t)))
            .collect();
        best_tile_building_spot(g, player, kind, &spots)
            .map(|tile| (Action::BuildTileBuilding { kind, tile }, g.tile_building_cost(kind)))
    };

    // Smart expansion step: strongly prefer claiming upgradeable Town sites
    // (`!settlement_nearby`) and extending roads past distance-1 corners to reach them
    // instead of trapping outposts adjacent to existing Towns/Castles.
    let expansion_plan = |allow_filler: bool| -> Option<(Action, Resources)> {
        if corner_count >= max_corner_buildings {
            return None;
        }
        let outposts: Vec<VertexId> = corners.iter().copied().filter(|&v| open(g.can_build_outpost(player, v))).collect();
        let upgradeable_spots: Vec<VertexId> =
            outposts.iter().copied().filter(|&v| can_become_settlement(g, player, v)).collect();
        if let Some(v) = best(&upgradeable_spots, |&v| spot_value_for(g, player, &touched, &eco, v)) {
            return Some((Action::BuildOutpost(v), g.outpost_cost()));
        }

        let best_road_matching = |must_lead_to_settlement: bool| -> Option<EdgeId> {
            g.board
                .edges
                .iter()
                .map(|e| e.id)
                .filter(|&e| open(g.can_build_road(player, e)))
                .filter(|&e| !must_lead_to_settlement || road_leads_to_settlement(g, player, e))
                .filter_map(|e| {
                    let score = road_value_for(g, player, &touched, &eco, e);
                    (score > 0).then_some((e, score))
                })
                .reduce(|a, b| if b.1 > a.1 { b } else { a })
                .map(|(e, _)| e)
        };

        // When still growing our settlement count, extend a road toward an upgradeable
        // distance-2 Town spot rather than dumping a non-upgradeable Outpost next to home.
        if expansion_potential < target_settlements
            && let Some(e) = best_road_matching(true)
        {
            return Some((Action::BuildRoad(e), g.road_cost()));
        }

        if allow_filler {
            let filler_spots: Vec<VertexId> = outposts
                .iter()
                .copied()
                .filter(|&v| {
                    !can_become_settlement(g, player, v) && corner_value_for(g, &touched, &eco, v) >= 6
                })
                .collect();
            if let Some(v) = best(&filler_spots, |&v| spot_value_for(g, player, &touched, &eco, v)) {
                return Some((Action::BuildOutpost(v), g.outpost_cost()));
            }
            if let Some(e) = best_road_matching(false) {
                return Some((Action::BuildRoad(e), g.road_cost()));
            }
        }
        None
    };

    let first_defender = || -> Option<(Action, Resources)> {
        let order: &[TileBuildingKind] = match (faction, style) {
            (Faction::Human, Style::Friendly) => &[TileBuildingKind::ArcheryRange, TileBuildingKind::Armory],
            (Faction::Human, Style::Balanced | Style::Ruthless) => {
                &[TileBuildingKind::Armory, TileBuildingKind::ArcheryRange]
            }
            (Faction::Undead, Style::Friendly) => &[TileBuildingKind::SaltCrypt, TileBuildingKind::RuneVault],
            (Faction::Undead, _) => &[TileBuildingKind::RuneVault, TileBuildingKind::SaltCrypt],
        };
        order.iter().copied().find_map(|k| can_sustain_spawner(k).then(|| tile_building_plan(k)).flatten())
    };

    // 1. Immediate home defense: if an enemy is threatening our settlements and we have no spawner yet.
    if under_home_threat && military_spawners == 0 && let Some((act, cost)) = first_defender() {
        push_unique(act, cost);
    }

    // 2. High-ROI early economy: upgrade our existing Outposts into Towns first (10 res ->
    //    double tile yield + Villager + storage + territory). In Spring, Castles also get discounted.
    if g.season.current == Season::Spring
        && settlements >= 2
        && let Some(v) = upgrade(BuildingKind::City)
    {
        let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
        push_unique(Action::UpgradeCity(v), cost);
    }
    if let Some(v) = upgrade(BuildingKind::Town) {
        let cost = g.upgrade_cost(BuildingKind::Outpost).map(|(_, c)| c).unwrap_or(balance::TOWN_UPGRADE_COST);
        push_unique(Action::UpgradeTown(v), cost);
    }

    // 3. Ruthless gets its first sustainable military spawner alongside early expansion;
    //    Friendly/Balanced prioritize expanding to 3+ upgradeable settlements first.
    if style == Style::Ruthless && military_spawners == 0 && let Some((act, cost)) = first_defender() {
        push_unique(act, cost);
    }
    if expansion_potential < early_expansion_target
        && let Some((act, cost)) = expansion_plan(false)
    {
        push_unique(act, cost);
    }

    // 4. First sustainable military spawner once our opening economy is rolling (2+ settlements).
    if military_spawners == 0 && settlements >= 2 && let Some((act, cost)) = first_defender() {
        push_unique(act, cost);
    }

    // 5. Build a Market once we have 2+ settlements and a clear surplus (0 upkeep, 2:1 trades!).
    let has_surplus = Resource::TRADEABLE
        .iter()
        .any(|&r| eco.production.total.get(r) >= 4 || eco.net_income.get(r) >= 3);
    if !has_market && settlements >= 2 && has_surplus && let Some((act, cost)) = tile_building_plan(market_kind) {
        push_unique(act, cost);
    }

    // 6. First Castle upgrade (unlocks Siegeworks, Arcanum, 6-tile influence, and +3 storage).
    if cities == 0
        && settlements >= 2
        && let Some(v) = upgrade(BuildingKind::City)
    {
        let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
        push_unique(Action::UpgradeCity(v), cost);
    }

    // 7. Mid-game economic boom: keep expanding toward `target_settlements` and completing
    //    near-finished Production Rings before piling on 2nd/3rd/4th military spawners.
    if expansion_potential < target_settlements
        && let Some((act, cost)) = expansion_plan(false)
    {
        push_unique(act, cost);
    }
    if let Some((act, cost)) = near_ring_plan(g, player, &open) {
        push_unique(act, cost);
    }

    // 8. Additional Castle upgrades as settlements mature.
    if let Some(v) = upgrade(BuildingKind::City) {
        let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
        push_unique(Action::UpgradeCity(v), cost);
    }

    // 9. Scale up sustainable military & specialist buildings as the economy grows.
    let want_kinds: &[TileBuildingKind] = match (faction, style) {
        (Faction::Human, Style::Friendly) => &[
            TileBuildingKind::Market,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Armory,
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Arcanum,
        ],
        (Faction::Human, Style::Balanced) => &[
            TileBuildingKind::Armory,
            TileBuildingKind::Siegeworks,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Market,
            TileBuildingKind::Arcanum,
        ],
        (Faction::Human, Style::Ruthless) => &[
            TileBuildingKind::Siegeworks,
            TileBuildingKind::Armory,
            TileBuildingKind::ArcheryRange,
            TileBuildingKind::Arcanum,
            TileBuildingKind::Market,
        ],
        (Faction::Undead, Style::Friendly) => &[
            TileBuildingKind::Tollhouse,
            TileBuildingKind::RuneVault,
            TileBuildingKind::SaltCrypt,
            TileBuildingKind::WreckYard,
        ],
        (Faction::Undead, Style::Balanced) => &[
            TileBuildingKind::RuneVault,
            TileBuildingKind::SaltCrypt,
            TileBuildingKind::WreckYard,
            TileBuildingKind::Tollhouse,
        ],
        (Faction::Undead, Style::Ruthless) => &[
            TileBuildingKind::RuneVault,
            TileBuildingKind::WreckYard,
            TileBuildingKind::SaltCrypt,
            TileBuildingKind::Tollhouse,
        ],
    };
    let spawner_cap = (settlements / 2).clamp(1, 2);
    for &kind in want_kinds {
        let count = g.tile_buildings.iter().flatten().filter(|tb| tb.owner == player && tb.kind == kind).count();
        let target = match kind {
            TileBuildingKind::Armory | TileBuildingKind::Siegeworks | TileBuildingKind::WreckYard => spawner_cap,
            TileBuildingKind::ArcheryRange | TileBuildingKind::SaltCrypt if settlements >= 4 => 2,
            TileBuildingKind::RuneVault if settlements >= 3 => 2,
            _ => 1,
        };
        if count < target && (kind.is_market_like() || can_sustain_spawner(kind))
            && let Some((act, cost)) = tile_building_plan(kind)
        {
            push_unique(act, cost);
            break;
        }
    }

    // 10. Ongoing late-game expansion (strong filler outposts & roads up to `max_corner_buildings`).
    if let Some((act, cost)) = expansion_plan(true) {
        push_unique(act, cost);
    }

    plans
}

fn upgrade_mages(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let mut mages: Vec<crate::UnitId> =
        g.units.iter().filter(|u| u.owner == player && u.kind.is_caster()).map(|u| u.id).collect();
    mages.sort();
    for id in mages {
        let Some(u) = g.unit(id) else { continue };
        let branch = if u.level == 1 {
            let pref = style.preferred_branch(u.kind.faction());
            let already_has_pref = g
                .units
                .iter()
                .any(|o| o.owner == player && o.kind == u.kind && o.mage_branch == Some(pref));
            let siege_branch = match u.kind.faction() {
                Faction::Human => MageBranch::Battlemage,
                Faction::Undead => MageBranch::HexWeaver,
            };
            Some(if already_has_pref { siege_branch } else { pref })
        } else {
            None
        };
        let _ = g.apply(player, Action::UpgradeMage { unit: id, branch }, rng);
    }
}

fn unit_command_priority(kind: UnitKind) -> u8 {
    match kind {
        UnitKind::Mage | UnitKind::Necromancer => 0,
        UnitKind::Archer | UnitKind::BoneSlinger => 1,
        UnitKind::Knight | UnitKind::Wolf | UnitKind::Skeleton | UnitKind::RisenCrewman => 2,
        UnitKind::BatteringRam | UnitKind::Giant | UnitKind::BoneCatapult | UnitKind::SeaColossus => 3,
        UnitKind::Villager | UnitKind::Scout | UnitKind::Thrall | UnitKind::LanternShade => 4,
    }
}

fn command_units(g: &mut Game, player: PlayerId, style: Style, rng: &mut Rng) {
    let mut ready_units: Vec<(u8, UnitId)> = g
        .units
        .iter()
        .filter(|u| u.owner == player && u.ready())
        .map(|u| (unit_command_priority(u.kind), u.id))
        .collect();
    ready_units.sort();
    for (_, id) in ready_units {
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

/// Home-defense threat score for an enemy unit threatening `me` or an ally's settlements/spawners.
fn threat_to_allies(g: &Game, me: PlayerId, enemy: &Unit) -> i64 {
    if !enemy.kind.is_military() {
        return 0;
    }
    let reach = enemy.kind.attack_range().max(1);
    let siege_bonus = if matches!(
        enemy.kind,
        UnitKind::BatteringRam | UnitKind::Giant | UnitKind::BoneCatapult | UnitKind::SeaColossus
    ) || (enemy.kind.is_caster() && (enemy.knows_spell(Spell::Shatter) || enemy.knows_spell(Spell::RuinTide)))
    {
        24
    } else {
        0
    };
    let mut best_threat: i64 = 0;
    for (vi, slot) in g.buildings.iter().enumerate() {
        let Some(b) = slot else { continue };
        if !g.are_allies(b.owner, me) {
            continue;
        }
        let v = VertexId(vi as u16);
        let close = g.board.vertex(v).tiles.iter().any(|&t| g.board.tile_hex_distance(enemy.tile, t) <= reach);
        if !close {
            continue;
        }
        let own_mult = if b.owner == me { 10 } else { 7 };
        let base = if g.is_final_settlement(v) {
            110
        } else if b.kind.is_settlement() {
            65
        } else {
            32
        };
        let dmg_urg = i64::from(g.building_max_hp(v).saturating_sub(b.hp)) * 8;
        best_threat = best_threat.max((base + siege_bonus + dmg_urg) * own_mult / 10);
    }
    for (ti, slot) in g.tile_buildings.iter().enumerate() {
        let Some(tb) = slot else { continue };
        if !g.are_allies(tb.owner, me) {
            continue;
        }
        if g.board.tile_hex_distance(enemy.tile, TileId(ti as u16)) <= reach {
            let base = if tb.owner == me { 34 } else { 22 };
            best_threat = best_threat.max(base + siege_bonus / 2);
        }
    }
    best_threat
}

/// True when `enemy` is currently standing on a neutral structure owned by `me` or an ally to steal it.
fn capturing_allied_structure(g: &Game, me: PlayerId, enemy: &Unit) -> bool {
    g.structure_owned_by_ally(enemy.tile, me) && g.structure_capturer(enemy.tile) == Some(enemy.owner)
}

fn repair_target_value(g: &Game, me: PlayerId, target: RepairTarget) -> i64 {
    match target {
        RepairTarget::Building(v) => g.building(v).map_or(0, |b| {
            let max_hp = g.building_max_hp(v);
            let missing = i64::from(max_hp.saturating_sub(b.hp));
            let base = if g.is_final_settlement(v) {
                120
            } else {
                match b.kind {
                    BuildingKind::City => 70,
                    BuildingKind::Town => 48,
                    BuildingKind::Outpost => 22,
                }
            };
            let ally_scale = if b.owner == me { 10 } else { 8 };
            (base + missing * 8) * ally_scale / 10
        }),
        RepairTarget::TileBuilding(t) => g.tile_building(t).map_or(0, |tb| {
            let missing = i64::from(tb.kind.max_hp().saturating_sub(tb.hp));
            let ally_scale = if tb.owner == me { 10 } else { 8 };
            (36 + missing * 6) * ally_scale / 10
        }),
        RepairTarget::Road(e) => g.road(e).map_or(0, |r| {
            let missing = i64::from(balance::ROAD_HP.saturating_sub(r.hp));
            let ally_scale = if r.owner == me { 10 } else { 7 };
            (10 + missing * 4) * ally_scale / 10
        }),
    }
}

/// Best safe tile for a ranged Archer to kite back to (or a critically wounded veteran/Mage to retreat to).
fn safe_retreat_tile(g: &Game, me: PlayerId, unit: &Unit, prefer_range_for: Option<TileId>) -> Option<TileId> {
    if unit.ap == 0 {
        return None;
    }
    let enemy_melee: Vec<TileId> = g
        .units
        .iter()
        .filter(|u| !g.are_allies(u.owner, me) && u.kind.unit_damage() > 0 && u.kind.attack_range() >= 1)
        .map(|u| u.tile)
        .collect();
    if enemy_melee.is_empty() {
        return None;
    }
    let currently_in_melee = enemy_melee.iter().any(|&et| g.board.tile_hex_distance(unit.tile, et) == 1);
    if !currently_in_melee {
        return None;
    }
    let friendly_anchors: Vec<TileId> = g
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(vi, b)| b.filter(|b| g.are_allies(b.owner, me) && b.kind.is_settlement()).map(|_| VertexId(vi as u16)))
        .flat_map(|v| g.board.vertex(v).tiles.iter().copied())
        .collect();
    let home_dist = tile_distances_from(g, &friendly_anchors);

    let spent = unit.move_anchor.map_or(0, |a| a.ap_at_origin.saturating_sub(unit.ap));
    let mut best_tile: Option<(i64, TileId)> = None;
    for (tile, dist) in g.move_distances(me, unit.id) {
        if dist <= spent || g.warded_against(tile, me) || g.spider_web_at(tile).is_some() {
            continue;
        }
        let min_enemy = enemy_melee
            .iter()
            .map(|&et| g.board.tile_hex_distance(tile, et))
            .min()
            .unwrap_or(9);
        if min_enemy < 2 {
            continue;
        }
        let mut score = i64::from(min_enemy.min(4)) * 12;
        if let Some(target_tile) = prefer_range_for
            && g.board.tile_hex_distance(tile, target_tile) <= unit.kind.attack_range()
        {
            score += 24;
        }
        let hd = home_dist[tile.index()];
        if hd < usize::MAX {
            score -= (hd.min(8) as i64) * 2;
        }
        if best_tile.is_none_or(|(s, _)| score > s) {
            best_tile = Some((score, tile));
        }
    }
    best_tile.map(|(_, t)| t)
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

    // Civilian: repair highest-priority adjacent damaged own or allied structure.
    if unit.kind.can_repair() {
        let targets = g.repair_targets(stakes.me, unit.id);
        if let Some(target) = best(&targets, |&t| repair_target_value(g, stakes.me, t)) {
            return Some(Action::Repair { unit: unit.id, target });
        }
    }

    // Necromancer self-heal: if critically wounded (<= half HP) and hasn't moved/acted yet,
    // spend the full turn to recover to full HP for 0 Mana.
    if unit.kind == UnitKind::Necromancer
        && unit.hp * 2 <= unit.max_hp()
        && g.can_necromancer_heal(stakes.me, unit.id).is_ok()
    {
        return Some(Action::NecromancerHeal { unit: unit.id });
    }

    // Caster (Mage / Necromancer): try casting a spell first if ready.
    if unit.kind.is_caster()
        && unit.action_ready
        && !unit.cast_this_turn
        && let Some(action) = best_mage_spell(g, stakes, style, unit)
    {
        return Some(action);
    }

    let carried_skels: Vec<UnitId> = if unit.kind == UnitKind::Necromancer {
        g.necro_carried_skeletons(stakes.me, unit.id)
    } else {
        Vec::new()
    };

    // Hold on an uncaptured/enemy neutral structure for 1 turn to finish capturing it;
    // once owned by this player or an ally, units are free to leave and keep moving.
    // Under King of the Hill, military units also hold on unowned/enemy Shrines to secure victory!
    let koth_shrine = matches!(g.win_condition, crate::WinCondition::KingOfTheHill)
        && g.structure_at(unit.tile) == Some(StructureKind::Shrine);
    if g.structure_at(unit.tile).is_some()
        && !g.structure_owned_by_ally(unit.tile, stakes.me)
        && (!unit.kind.is_military()
            || koth_shrine
            || (unit.kind.is_caster()
                && carried_skels.len() < 2
                && g.structure_at(unit.tile) == Some(StructureKind::Shrine)))
    {
        return None;
    }

    // Evaluate combat attacks using authoritative combat previews, Kill Momentum,
    // home defense threats, and structure-capture interception.
    let winter_raids = g.seasonal_modifiers().bandits_winter_active;
    let attack_value = |target: Target| -> i64 {
        let preview = g.combat_preview(unit.id, target).ok();
        match target {
            Target::Robber(r) => g.robber(r).map_or(0, |r| {
                let own_yield = if r.kind.blocks_production() { stakes.own(g, r.tile) } else { 0 };
                let winter_bonus = if winter_raids && own_yield > 0 {
                    if g.board.tile(r.tile).resource == Resource::Food { 30 } else { 18 }
                } else {
                    0
                };
                let creature_bonus = match r.kind {
                    crate::RobberKind::Bandit => structure_bonus(g.structure_at(r.tile)) + 4,
                    crate::RobberKind::Spider => 8,
                    crate::RobberKind::StoneGiant => 10,
                };
                let kill_bonus = if preview.as_ref().is_some_and(|p| p.destroys_target) { 12 } else { 0 };
                own_yield + creature_bonus + winter_bonus + kill_bonus
            }),
            Target::Unit(u) => {
                let Some(enemy) = g.unit(u) else { return 0 };
                let weight = stakes.weights[enemy.owner.index()];
                let home_threat = threat_to_allies(g, stakes.me, enemy);
                let stealing_mine = capturing_allied_structure(g, stakes.me, enemy);
                if weight <= 0 && home_threat == 0 && !stealing_mine {
                    return 0;
                }
                let blocks_me = if enemy.blockade.is_some() { stakes.own(g, enemy.tile) } else { 0 };
                let holds = i64::from(g.structure_at(enemy.tile).is_some());
                let threat = if enemy.kind.is_military() { 3 } else { 1 };
                let kill_bonus = if preview.as_ref().is_some_and(|p| p.destroys_target) {
                    style.kill_confirm_bonus()
                        + i64::from(preview.as_ref().map_or(0, |p| p.heal_on_kill + p.soul_toll_on_kill)) * 6
                        + if preview.as_ref().is_some_and(|p| p.promotes_attacker) { 14 } else { 0 }
                } else {
                    0
                };
                // Focus fire on already-wounded enemies to secure kills cleanly.
                let wounded_bonus = i64::from(enemy.max_hp().saturating_sub(enemy.hp)) * 6;
                let necro_snipe_bonus = if enemy.kind == UnitKind::Necromancer {
                    let herd = g.necro_carried_skeletons(enemy.owner, enemy.id).len() as i64;
                    20 + herd * 14
                } else {
                    0
                };
                let steal_bonus = if stealing_mine { 48 } else { 0 };
                let hunted = enemy.kind.is_military()
                    || holds > 0
                    || style == Style::Ruthless
                    || home_threat > 0
                    || stealing_mine;
                blocks_me
                    + home_threat
                    + steal_bonus
                    + necro_snipe_bonus
                    + if hunted {
                        weight.max(0) * (threat + holds * 4) + kill_bonus + wounded_bonus
                    } else {
                        0
                    }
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
            Target::SpiderWeb(_) => 2,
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

    // Pied Piper Necromancer: if already positioned so its carried ready Skeletons can strike a
    // valuable enemy target right now, hold position so the Skeletons attack on priority 2!
    if unit.kind == UnitKind::Necromancer && !carried_skels.is_empty() {
        let has_ready_strike = carried_skels.iter().any(|&sid| {
            g.unit(sid).is_some_and(|s| s.action_ready && !s.attacked_this_turn)
                && g.attack_targets(stakes.me, sid).into_iter().any(|t| match t {
                    Target::Unit(u) => g.unit(u).is_some_and(|e| !g.are_allies(e.owner, stakes.me)),
                    Target::Building(v) => g.building(v).is_some_and(|b| {
                        !g.are_allies(b.owner, stakes.me) && stakes.weights[b.owner.index()] > 0
                    }),
                    Target::TileBuilding(tb_t) => g.tile_building(tb_t).is_some_and(|tb| {
                        !g.are_allies(tb.owner, stakes.me) && stakes.weights[tb.owner.index()] > 0
                    }),
                    Target::Robber(r) => g.robber(r).is_some_and(|rb| stakes.own(g, rb.tile) > 0),
                    Target::Road(_) | Target::SpiderWeb(_) => false,
                })
        });
        if has_ready_strike {
            return None;
        }
    }

    // Tactical kiting & wounded retreat after acting:
    // - Ranged units (Archers, Bone Slingers) step back to range 2 if an enemy melee unit is adjacent.
    // - Critically wounded veterans (Lv 2+) or solo Mages pull back from enemy melee after acting.
    if !unit.action_ready && unit.ap > 0 {
        let wants_kite = unit.kind.attack_range() > 1;
        let carries_horde = unit.kind == UnitKind::Necromancer && !carried_skels.is_empty();
        let critically_wounded = !carries_horde
            && (unit.kind.is_caster() || unit.level >= 2)
            && (unit.hp <= 1 || unit.hp * 3 <= unit.max_hp());
        if (wants_kite || critically_wounded)
            && let Some(retreat) = safe_retreat_tile(g, stakes.me, unit, None)
        {
            return Some(Action::MoveUnit { unit: unit.id, to: retreat });
        }
    }

    // Hold siege position after striking an enemy corner building in range so the unit hits it again next turn.
    let range = unit.kind.attack_range();
    if unit.attacked_this_turn
        && range > 0
        && g.buildings.iter().enumerate().any(|(v_idx, slot)| {
            slot.is_some_and(|b| {
                !g.are_allies(b.owner, stakes.me)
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
    let warband: Vec<UnitId> = if unit.kind == UnitKind::Necromancer && !carried_skels.is_empty() {
        let mut group = Vec::with_capacity(1 + carried_skels.len());
        group.push(unit.id);
        group.extend_from_slice(&carried_skels);
        group
    } else {
        vec![unit.id]
    };
    let walk = if unit.ap > 0 {
        let routes = routes_for_group(g, unit.owner, &warband, unit.tile);
        let reachable = g.move_distances_for_group(unit.owner, unit.id, &warband);
        let spent_so_far = unit.move_anchor.map_or(0, |a| a.ap_at_origin.saturating_sub(unit.ap));
        // Look up step cost in O(log k) from the precomputed `move_distances` map rather
        // than re-running a full BFS per goal, while preserving exact tie-breaking order.
        goals(g, stakes, style, unit)
            .into_iter()
            .filter_map(|(t, bonus)| {
                let (dist, step) = routes[t.index()]?;
                // Ensure each bot move strictly spends MP (never oscillates within an anchor bubble).
                let step_cost = reachable.get(&step).copied()?;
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
        Some((_, to)) => {
            if warband.len() > 1 {
                Some(Action::MoveUnits { units: warband, to })
            } else {
                Some(Action::MoveUnit { unit: unit.id, to })
            }
        }
        None => {
            // Avoid traffic-jamming narrow causeways or full 3-unit stacks when idle:
            // if this unit has no action/goal this turn and is crowding a full tile or
            // sitting on a 1-wide bridge (<= 2 neighbors), step aside to a roomier neighbor.
            if unit.ap > 0
                && !unit.attacked_this_turn
                && !g.structure_at(unit.tile).is_some_and(|_| !g.structure_owned_by_ally(unit.tile, stakes.me))
            {
                let max_stack = balance::max_units_per_tile(g.faction_of(stakes.me));
                let here_count = g.units_at(unit.tile).filter(|u| g.are_allies(u.owner, stakes.me)).count();
                let on_choke = g.board.tile(unit.tile).neighbors.len() <= 2;
                let non_combat_crowd = !unit.kind.is_military() && here_count >= 2;
                if here_count >= max_stack || on_choke || non_combat_crowd {
                    let reachable = g.move_distances(stakes.me, unit.id);
                    let spent = unit.move_anchor.map_or(0, |a| a.ap_at_origin.saturating_sub(unit.ap));
                    if let Some(aside) = g
                        .board
                        .tile(unit.tile)
                        .neighbors
                        .iter()
                        .copied()
                        .filter(|&n| {
                            let n_occ = g.units_at(n).filter(|u| g.are_allies(u.owner, stakes.me)).count();
                            let n_deg = g.board.tile(n).neighbors.len();
                            reachable.get(&n).is_some_and(|&d| d > spent)
                                && !g.warded_against(n, stakes.me)
                                && g.spider_web_at(n).is_none()
                                && ((on_choke && n_deg > 2 && n_occ + 1 < max_stack)
                                    || (here_count >= 2 && n_occ + 1 < here_count))
                        })
                        .max_by_key(|&n| {
                            let occ = g.units_at(n).filter(|u| g.are_allies(u.owner, stakes.me)).count();
                            let deg = g.board.tile(n).neighbors.len();
                            (deg > 2, usize::MAX - occ, deg)
                        })
                    {
                        return Some(Action::MoveUnit { unit: unit.id, to: aside });
                    }
                }
            }
            None
        }
    }
}

fn best_mage_spell(g: &Game, stakes: &Stakes, style: Style, unit: &Unit) -> Option<Action> {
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
                    if g.enchantment_at(t).is_some() || g.is_tile_harvest_blocked(t) {
                        0
                    } else {
                        stakes.harm(g, t)
                    }
                }
                (Spell::Bounty, MageSpellTarget::Tile(t)) => {
                    if g.enchantment_at(t).is_some() || g.is_tile_harvest_blocked(t) {
                        0
                    } else {
                        // Score by actual extra yield Bounty grants to own/allied buildings on `t`.
                        let ally_yield: i64 = g
                            .board
                            .tile(t)
                            .vertices
                            .iter()
                            .filter_map(|&v| g.building(v))
                            .filter(|b| g.are_allies(b.owner, stakes.me))
                            .map(|b| i64::from(g.tile_yield_for(b.owner, t, b.kind)))
                            .sum();
                        let enemy_yield: i64 = g
                            .board
                            .tile(t)
                            .vertices
                            .iter()
                            .filter_map(|&v| g.building(v))
                            .filter(|b| !g.are_allies(b.owner, stakes.me))
                            .map(|b| i64::from(g.tile_yield_for(b.owner, t, b.kind)))
                            .sum();
                        let net = ally_yield - enemy_yield;
                        if net >= 2 { net * 7 } else { 0 }
                    }
                }
                (Spell::Mend | Spell::KnitBone, MageSpellTarget::Tile(t)) => {
                    let wounded: Vec<&Unit> =
                        g.units_at(t).filter(|u| g.are_allies(u.owner, stakes.me) && u.hp < u.max_hp()).collect();
                    if !wounded.is_empty() {
                        if spell == Spell::KnitBone {
                            wounded
                                .iter()
                                .map(|u| {
                                    let value = if u.kind.is_caster() || u.level >= 2 { 22 } else { 14 };
                                    let ally_scale = if u.owner == stakes.me { 10 } else { 8 };
                                    (value + 6) * ally_scale / 10
                                })
                                .sum()
                        } else {
                            let u = wounded[0];
                            let missing = i64::from(u.max_hp().saturating_sub(u.hp));
                            let value = if u.kind.is_caster() || u.level >= 2 { 26 } else { 16 };
                            let ally_scale = if u.owner == stakes.me { 10 } else { 8 };
                            (value + missing * 6) * ally_scale / 10
                        }
                    } else if let Some(tb) = g.tile_building(t).filter(|tb| g.are_allies(tb.owner, stakes.me)) {
                        repair_target_value(g, stakes.me, RepairTarget::TileBuilding(t)) / 2
                            + i64::from(tb.kind.max_hp().saturating_sub(tb.hp)) * 3
                    } else {
                        0
                    }
                }
                (Spell::Mend | Spell::KnitBone, MageSpellTarget::Building(v)) => {
                    repair_target_value(g, stakes.me, RepairTarget::Building(v)) / 2
                }
                (Spell::Mend | Spell::KnitBone, MageSpellTarget::Road(e)) => {
                    repair_target_value(g, stakes.me, RepairTarget::Road(e)) / 2
                }
                (Spell::HexWard | Spell::GraveHex, MageSpellTarget::Tile(t)) => {
                    if g.wards_over(t).any(|e| g.are_allies(e.caster, stakes.me)) {
                        0
                    } else {
                        single_tile_ward_value(g, stakes, t)
                    }
                }
                (Spell::Ward | Spell::FogShroud, MageSpellTarget::Tile(t)) => ward_value(g, stakes, t),
                (Spell::Bolt | Spell::Shatter | Spell::Siphon | Spell::RuinTide, MageSpellTarget::Tile(t)) => {
                    let dmg = match spell {
                        Spell::Bolt => balance::BOLT_DAMAGE,
                        Spell::Siphon => balance::SIPHON_DAMAGE,
                        Spell::RuinTide => balance::RUIN_TIDE_UNIT_DAMAGE,
                        _ => balance::SHATTER_DAMAGE,
                    };
                    let bandit = g.robber_at(t).map_or(0, |r| {
                        let kill = if r.hp <= dmg { 12 } else { 0 };
                        stakes.own(g, t) + structure_bonus(g.structure_at(t)) + kill + 4
                    });
                    let enemy: i64 = if spell == Spell::RuinTide {
                        g.units_at(t)
                            .filter(|u| !g.are_allies(u.owner, stakes.me))
                            .map(|u| {
                                let w = stakes.weights[u.owner.index()].max(0);
                                let kill = if u.hp <= dmg { style.kill_confirm_bonus() } else { 0 };
                                let threat = threat_to_allies(g, stakes.me, u);
                                let steal = if capturing_allied_structure(g, stakes.me, u) { 40 } else { 0 };
                                w * 5 + kill + threat + steal
                            })
                            .sum()
                    } else {
                        g.units_at(t)
                            .find(|u| !g.are_allies(u.owner, stakes.me))
                            .map_or(0, |u| {
                                let w = stakes.weights[u.owner.index()].max(0);
                                let kill = if u.hp <= dmg {
                                    style.kill_confirm_bonus() + if spell == Spell::Siphon { 8 } else { 0 }
                                } else {
                                    0
                                };
                                let threat = threat_to_allies(g, stakes.me, u);
                                let steal = if capturing_allied_structure(g, stakes.me, u) { 40 } else { 0 };
                                w * 5 + kill + threat + steal
                            })
                    };
                    let tb = if matches!(spell, Spell::Shatter | Spell::RuinTide) {
                        g.tile_building(t)
                            .filter(|tb| !g.are_allies(tb.owner, stakes.me))
                            .map_or(0, |tb| stakes.weights[tb.owner.index()].max(0) * 4)
                    } else {
                        0
                    };
                    bandit + enemy + tb
                }
                (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Building(v)) => g.building(v).map_or(0, |b| {
                    let w = stakes.weights[b.owner.index()];
                    let elim = if g.player_corner_buildings(b.owner) == 1 && b.hp <= balance::SHATTER_DAMAGE { 200 } else { 0 };
                    w * (4 + i64::from(building_tier_weight(b.kind)) * 3) + elim
                }),
                (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Road(e)) => {
                    g.road(e).map_or(0, |r| stakes.weights[r.owner.index()] * 2)
                }
                (Spell::SummonWolf, MageSpellTarget::Tile(_)) => {
                    let already = g.units.iter().any(|u| u.summoner == Some(unit.id));
                    if already { 0 } else { 18 }
                }
                (Spell::RaiseDead, MageSpellTarget::Tile(_)) => {
                    let carried = g.necro_carried_skeletons(stakes.me, unit.id).len() as u32;
                    let room = g.necro_retinue_max().saturating_sub(carried);
                    if room >= 2 { 26 } else if room == 1 { 12 } else { 0 }
                }
                (Spell::SummonGiant | Spell::RaiseSeaColossus, MageSpellTarget::Tile(_)) => {
                    let has_apex = g
                        .units
                        .iter()
                        .any(|u| u.summoner == Some(unit.id) && matches!(u.kind, UnitKind::Giant | UnitKind::SeaColossus));
                    if has_apex { 0 } else { 34 }
                }
                _ => 0,
            };
            consider(spell, target, score);
        }
    }
    best_choice.map(|(spell, target, _)| Action::CastMageSpell { unit: unit.id, spell, target })
}

fn goals(g: &Game, stakes: &Stakes, style: Style, unit: &Unit) -> Vec<(TileId, i64)> {
    let mut list = Vec::new();
    if unit.kind.can_collect_items() {
        for i in &g.items {
            list.push((i.tile, ITEM_BONUS));
        }
    }
    // Civilians actively walk to damaged own/allied settlements & spawners to repair them.
    if unit.kind.can_repair() {
        for (vi, slot) in g.buildings.iter().enumerate() {
            let Some(b) = slot else { continue };
            let v = VertexId(vi as u16);
            if g.are_allies(b.owner, stakes.me) && b.hp < g.building_max_hp(v) {
                let worth = repair_target_value(g, stakes.me, RepairTarget::Building(v));
                for &t in &g.board.vertex(v).tiles {
                    if g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                        list.push((t, worth));
                    }
                }
            }
        }
        for (ti, slot) in g.tile_buildings.iter().enumerate() {
            let Some(tb) = slot else { continue };
            let t = TileId(ti as u16);
            if g.are_allies(tb.owner, stakes.me) && tb.hp < tb.kind.max_hp() {
                let worth = repair_target_value(g, stakes.me, RepairTarget::TileBuilding(t));
                for adj in std::iter::once(t).chain(g.board.tile(t).neighbors.iter().copied()) {
                    if g.can_stack_unit_on(stakes.me, Some(unit.id), adj) {
                        list.push((adj, worth));
                    }
                }
            }
        }
    }
    // Civilians, Scouts, and Casters seek unowned or unguarded enemy neutral structures (extra bonus to steal!).
    // Under King of the Hill, ALL units aggressively pursue unowned or enemy Shrines!
    let is_koth = matches!(g.win_condition, crate::WinCondition::KingOfTheHill);
    let enemy_koth_threat = g.koth_holder.is_some_and(|h| !g.are_allies(h, stakes.me));
    for s in &g.structures {
        let is_shrine = s.kind == StructureKind::Shrine;
        let eligible = if is_koth && is_shrine {
            true
        } else {
            !unit.kind.is_military() || unit.kind.is_caster()
        };
        if eligible && !g.occupied(s.tile) && !g.structure_owned_by_ally(s.tile, stakes.me) {
            let enemy_owned = s.owner.is_some_and(|o| !g.are_allies(o, stakes.me));
            let steal = if enemy_owned { style.structure_steal_bonus() } else { 0 };
            let koth_bonus = if is_koth && is_shrine {
                if enemy_koth_threat { 260 } else { 160 }
            } else {
                0
            };
            list.push((s.tile, structure_bonus(Some(s.kind)) + steal + koth_bonus));
        }
    }
    // Pied Piper Necromancer: scoop up nearby loose (feral) Skeletons when carrying < 6.
    let necro_carried = if unit.kind == UnitKind::Necromancer {
        g.necro_carried_skeletons(stakes.me, unit.id).len() as u32
    } else {
        0
    };
    if unit.kind == UnitKind::Necromancer && necro_carried < g.necro_retinue_max() {
        for t in g.board.tile_ids() {
            if t == unit.tile {
                continue;
            }
            let has_necro = g.units_at(t).any(|u| u.owner == stakes.me && u.kind == UnitKind::Necromancer);
            if has_necro {
                continue;
            }
            let solo_skels = g.units_at(t).filter(|u| u.owner == stakes.me && u.kind == UnitKind::Skeleton).count() as i64;
            if solo_skels > 0 && g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                let near_own_bldg = g.board.tile(t).vertices.iter().any(|&v| {
                    g.building(v).is_some_and(|b| g.are_allies(b.owner, stakes.me))
                }) || g.tile_building(t).is_some_and(|tb| g.are_allies(tb.owner, stakes.me));
                let urgency = if near_own_bldg { 34 } else { 0 };
                list.push((t, 44 + solo_skels * 16 + urgency));
            }
        }
    }

    // Military units, Pied Piper Necromancers carrying Skeletons, and offensive casters march toward enemy corner buildings!
    let is_shatter_mage =
        unit.kind.is_caster() && (unit.knows_spell(Spell::Shatter) || unit.knows_spell(Spell::RuinTide));
    let horde_siege = unit.kind == UnitKind::Necromancer && necro_carried >= 2;
    for (v_idx, slot) in g.buildings.iter().enumerate() {
        let Some(b) = slot else { continue };
        if g.are_allies(b.owner, stakes.me) {
            continue;
        }
        let w = stakes.weights[b.owner.index()];
        if w <= 0 {
            continue;
        }
        let dmg = if is_shatter_mage {
            balance::SHATTER_DAMAGE.max(if horde_siege { necro_carried } else { 0 })
        } else if horde_siege {
            necro_carried
        } else {
            unit.kind.building_damage(b.kind)
        };
        if dmg == 0 {
            continue;
        }
        let v = VertexId(v_idx as u16);
        let final_bonus = if g.player_corner_buildings(b.owner) == 1 { 50 } else { 0 };
        let siege_bonus = i64::from(dmg) * 18;
        let wounded_bonus = i64::from(b.kind.max_hp().saturating_sub(b.hp)) * 8;
        let bonus = 80 + siege_bonus + final_bonus + wounded_bonus + w * 3;
        let mut any_open = false;
        let unit_range = if horde_siege { 1 } else { unit.kind.attack_range() };
        for &t in &g.board.vertex(v).tiles {
            if g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                list.push((t, bonus));
                any_open = true;
            }
            if unit_range > 1 {
                for &n in &g.board.tile(t).neighbors {
                    if g.can_stack_unit_on(stakes.me, Some(unit.id), n) {
                        list.push((n, bonus + 10));
                        any_open = true;
                    }
                }
            }
        }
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
    let offensive_caster = unit.kind.is_caster()
        && (unit.knows_spell(Spell::Bolt)
            || unit.knows_spell(Spell::Shatter)
            || unit.knows_spell(Spell::Siphon)
            || unit.knows_spell(Spell::RuinTide));
    let effective_unit_dmg = if unit.kind == UnitKind::Necromancer && necro_carried > 0 {
        necro_carried
    } else if offensive_caster {
        2
    } else {
        unit.kind.unit_damage()
    };
    let effective_range = if unit.kind == UnitKind::Necromancer && necro_carried > 0 {
        1
    } else if offensive_caster {
        1
    } else {
        unit.kind.attack_range()
    };
    if effective_unit_dmg > 0 {
        let range = effective_range;
        for enemy in &g.units {
            if g.are_allies(enemy.owner, stakes.me) {
                continue;
            }
            let w = stakes.weights[enemy.owner.index()];
            let home_threat = threat_to_allies(g, stakes.me, enemy);
            let stealing = if capturing_allied_structure(g, stakes.me, enemy) { 55 } else { 0 };
            if w <= 0 && home_threat == 0 && stealing == 0 {
                continue;
            }
            if unit.kind == UnitKind::Necromancer && necro_carried < 2 && home_threat == 0 {
                continue;
            }
            let wounded = i64::from(enemy.max_hp().saturating_sub(enemy.hp)) * 6;
            let worth = 28 + w.max(0) * 2 + if enemy.kind.is_military() { 14 } else { 0 } + home_threat + stealing + wounded;
            for t in g.board.tiles_in_range(enemy.tile, range) {
                if g.can_stack_unit_on(stakes.me, Some(unit.id), t) {
                    let ranged_pref = if range > 1 && g.board.tile_hex_distance(enemy.tile, t) == range { 12 } else { 0 };
                    list.push((t, worth + ranged_pref));
                }
            }
        }
    }
    if unit.kind.tile_building_damage() > 0 || horde_siege {
        for (t_idx, slot) in g.tile_buildings.iter().enumerate() {
            let Some(tb) = slot else { continue };
            if g.are_allies(tb.owner, stakes.me) {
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
    if effective_unit_dmg > 0 && !unit.attacked_this_turn {
        let winter_raids = g.seasonal_modifiers().bandits_winter_active;
        for r in &g.robbers {
            let own_yield = if r.kind.blocks_production() { stakes.own(g, r.tile) } else { 0 };
            let winter_bonus = if winter_raids && own_yield > 0 {
                if g.board.tile(r.tile).resource == Resource::Food { 28 } else { 16 }
            } else {
                0
            };
            let struct_bonus = if r.kind.raids_tiles() { structure_bonus(g.structure_at(r.tile)) } else { 0 };
            let bounty_bonus = match r.kind {
                crate::RobberKind::Bandit => 6,
                crate::RobberKind::Spider => 6,
                crate::RobberKind::StoneGiant => 8,
            };
            let worth = 2 * own_yield + struct_bonus + winter_bonus + bounty_bonus;
            if worth > 0 {
                for t in g.board.tiles_in_range(r.tile, effective_range) {
                    if effective_range == 1 && g.are_tiles_separated_by_crack(t, r.tile) {
                        continue;
                    }
                    list.push((t, worth));
                }
            }
        }
    }
    list
}

fn routes_for_group(g: &Game, owner: PlayerId, group: &[UnitId], from: TileId) -> Vec<Option<(u32, TileId)>> {
    // Weighted shortest-path search (Dijkstra): clean tiles cost 1, while legal
    // hazards (enemy wards, spider webs) incur a high detour penalty rather than
    // acting as impassable walls so bots still cross warded 1–2 wide causeways
    // when no clean detour exists.
    let step_cost = |t: TileId| -> Option<u32> {
        if !g.can_stack_count_on(owner, group, group.len(), t, true) {
            return None;
        }
        let mut cost = 1u32;
        if g.warded_against(t, owner) {
            cost += 5;
        }
        if g.spider_web_at(t).is_some() {
            cost += 6;
        }
        Some(cost)
    };
    let mut routes: Vec<Option<(u32, TileId)>> = vec![None; g.board.tiles.len()];
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, usize, TileId)>> =
        std::collections::BinaryHeap::new();
    for &n in &g.board.tile(from).neighbors {
        if !g.are_tiles_separated_by_crack(from, n)
            && let Some(c) = step_cost(n)
        {
            routes[n.index()] = Some((c, n));
            heap.push(std::cmp::Reverse((c, n.index(), n)));
        }
    }
    while let Some(std::cmp::Reverse((dist, t_idx, first))) = heap.pop() {
        let t = TileId(t_idx as u16);
        if routes[t_idx].is_some_and(|(best, _)| dist > best) {
            continue;
        }
        for &n in &g.board.tile(t).neighbors {
            if n == from || g.are_tiles_separated_by_crack(t, n) {
                continue;
            }
            let Some(sc) = step_cost(n) else { continue };
            let next_d = dist.saturating_add(sc);
            if routes[n.index()].is_none_or(|(best, _)| next_d < best) {
                routes[n.index()] = Some((next_d, first));
                heap.push(std::cmp::Reverse((next_d, n.index(), first)));
            }
        }
    }
    routes
}

/// Pause unfunded spawners to stop decay and resume paused spawners once upkeep is sustainable again.
fn manage_spawners(g: &mut Game, player: PlayerId, rng: &mut Rng) {
    // Resume paused spawners when economy can cover their upkeep.
    for idx in 0..g.tile_buildings.len() {
        let Some(tb) = g.tile_buildings[idx] else { continue };
        if tb.owner != player
            || tb.inactive != Some(crate::InactiveReason::Paused)
            || tb.resume_pending
            || tb.kind.recruits().is_none()
        {
            continue;
        }
        let tile = TileId(idx as u16);
        let impact = g.action_economy_impact(player, &Action::SetTileBuildingPaused { tile, paused: false });
        if !impact.introduces_deficit() {
            let _ = g.apply(player, Action::SetTileBuildingPaused { tile, paused: false }, rng);
        }
    }
    // Pause spawners that are projected to go unfunded next turn.
    let eco = g.economy_projection(player);
    for tile in eco.projected_inactive_buildings {
        if let Some(tb) = g.tile_building(tile)
            && tb.owner == player
            && tb.kind.recruits().is_some()
            && tb.inactive != Some(crate::InactiveReason::Paused)
        {
            let _ = g.apply(player, Action::SetTileBuildingPaused { tile, paused: true }, rng);
        }
    }
    // Winter food protection: if settlements face imminent Winter cold/food shortage,
    // pause one Food-consuming spawner so Towns/Castles stay warm.
    let eco_after = g.economy_projection(player);
    let winter_crisis = !eco_after.projected_cold_settlements.is_empty()
        || matches!(
            g.starvation_warning_from(player, &eco_after),
            Some(StarvationWarning::Immediate { .. })
                | Some(StarvationWarning::Approaching { turns_until_shortage: 1, .. })
        );
    if winter_crisis {
        let candidate = g
            .tile_buildings
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|tb| (TileId(i as u16), tb)))
            .find(|(_, tb)| {
                tb.owner == player
                    && tb.kind.recruits().is_some()
                    && tb.inactive.is_none()
                    && g.tile_building_upkeep_effective(tb.kind).food > 0
            })
            .map(|(tile, _)| tile);
        if let Some(tile) = candidate {
            let _ = g.apply(player, Action::SetTileBuildingPaused { tile, paused: true }, rng);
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

    let faction = g.faction_of(player);
    let mods = g.seasonal_modifiers();
    for t in g.board.tile_ids() {
        if g.is_luck_tile(player, t) {
            let raw_here: u32 = g
                .board
                .tile(t)
                .vertices
                .iter()
                .filter_map(|&v| g.building(v))
                .filter(|b| b.owner == player)
                .map(|b| g.tile_yield_for(player, t, b.kind) * balance::LUCK_MULTIPLIER)
                .sum();
            let yield_here = i64::from(mods.apply_production(g.board.tile(t).resource, raw_here));
            if faction == Faction::Undead {
                consider(Spell::SeaMist, &[t], yield_here * 3);
            } else {
                consider(Spell::Luck, &[t], yield_here * 3);
            }
        } else if faction == Faction::Undead && g.is_sea_mist_tile(player, t) && g.enchantment_at(t).is_none() {
            consider(Spell::SeaMist, &[t], stakes.harm(g, t));
        }
    }
    if g.robbers.iter().any(|r| r.kind.affected_by_lure_and_press_gang()) {
        if faction == Faction::Undead {
            for r in g.robbers.iter().filter(|r| r.kind.affected_by_lure_and_press_gang()) {
                let score = stakes.own(g, r.tile) + structure_bonus(g.structure_at(r.tile)) + 26;
                consider(Spell::PressGang, &[r.tile], score);
            }
        } else {
            let lure_dest_score = |t: TileId| -> (i64, i64) {
                let mut harm = stakes.harm(g, t);
                if let Some(owner) = g.structure_holder(t) {
                    if !g.are_allies(owner, player) {
                        harm += stakes.weights[owner.index()].max(0) * 4 + style.lure_structure_bonus();
                    } else {
                        harm -= 40;
                    }
                }
                (harm, -stakes.collateral(g, t))
            };
            let free: Vec<TileId> = g.board.tile_ids().filter(|&t| !g.occupied(t)).collect();
            if let Some(to) = best(&free, |&t| lure_dest_score(t)) {
                let to_score = lure_dest_score(to).0;
                for r in g.robbers.iter().filter(|r| r.kind.affected_by_lure_and_press_gang()) {
                    let from_score = lure_dest_score(r.tile).0;
                    consider(Spell::Lure, &[r.tile, to], 2 * (to_score - from_score));
                }
            }
        }
    }
    // Score Windfall / Tide-Reap by actual resource yield produced across up to WINDFALL_MAX_TILES tiles.
    let eco = g.economy_projection(player);
    let mut tile_yields: Vec<(Resource, u32)> = eco
        .production
        .tiles
        .iter()
        .filter(|t| !t.blocked && t.amount > 0)
        .map(|t| (t.resource, t.amount))
        .collect();
    tile_yields.sort_by(|a, b| b.1.cmp(&a.1));
    tile_yields.truncate(balance::WINDFALL_MAX_TILES);
    let mut windfall_raw = Resources::ZERO;
    for (r, amt) in tile_yields {
        *windfall_raw.get_mut(r) += amt;
    }
    let windfall_total: u32 =
        Resource::TRADEABLE.into_iter().map(|r| mods.apply_production(r, windfall_raw.get(r))).sum();
    if faction == Faction::Undead {
        consider(Spell::TideReap, &[], i64::from(windfall_total) * 3);
    } else {
        consider(Spell::Windfall, &[], i64::from(windfall_total) * 3);
    }

    if let Some((spell, buf, len, _)) = chosen {
        let _ = g.apply(player, Action::CastSpell { spell, tiles: buf[..len].to_vec() }, rng);
    }
}

fn single_tile_ward_value(g: &Game, stakes: &Stakes, z: TileId) -> i64 {
    let bandit = g.robber_at(z).map_or(0, |_| stakes.own(g, z) + structure_bonus(g.structure_at(z)));
    let unit = g
        .units_at(z)
        .find(|u| !g.are_allies(u.owner, stakes.me))
        .map_or(0, |u| {
            let weight = stakes.weights[u.owner.index()].max(0);
            let holds = i64::from(g.structure_at(z).is_some());
            weight * WARD_UNIT * (1 + holds)
        });
    bandit + unit
}

fn ward_value(g: &Game, stakes: &Stakes, t: TileId) -> i64 {
    std::iter::once(t)
        .chain(g.board.tile(t).neighbors.iter().copied())
        .map(|z| single_tile_ward_value(g, stakes, z))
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

/// Economy-aware corner valuation that weights missing or low-income resources
/// heavily so bots fix Wood/Stone/Food/Iron bottlenecks as they expand.
fn corner_value_for(g: &Game, touched: &[Resource], eco: &crate::EconomyProjection, v: VertexId) -> u32 {
    g.board
        .vertex(v)
        .tiles
        .iter()
        .filter(|&&t| g.board.tile(t).is_productive())
        .map(|&t| {
            let tile = g.board.tile(t);
            let base = tile_richness(!tile.is_productive(), tile.rich);
            let need_bonus = if !touched.contains(&tile.resource) {
                NEW_RESOURCE_BONUS
            } else if eco.net_income.get(tile.resource) <= 0 {
                4
            } else if eco.net_income.get(tile.resource) <= 2 {
                2
            } else {
                0
            };
            base + need_bonus
        })
        .sum()
}

/// True if vertex `v` is adjacent to an owned Outpost that can already upgrade to a Town
/// (placing another Outpost right beside it would block one of them from upgrading).
fn own_upgradeable_outpost_nearby(g: &Game, player: PlayerId, v: VertexId) -> bool {
    g.board.vertex_neighbors(v).any(|n| {
        g.building(n).is_some_and(|b| b.owner == player && b.kind == BuildingKind::Outpost)
            && !g.settlement_nearby(n)
    })
}

/// True if an Outpost built at `v` can legally upgrade into a Town/Castle without
/// colliding with an existing settlement or another upgradeable Outpost of ours.
fn can_become_settlement(g: &Game, player: PlayerId, v: VertexId) -> bool {
    g.building(v).is_none() && !g.settlement_nearby(v) && !own_upgradeable_outpost_nearby(g, player, v)
}

fn spot_value_for(g: &Game, player: PlayerId, touched: &[Resource], eco: &crate::EconomyProjection, v: VertexId) -> u32 {
    if g.building(v).is_some() {
        return 0;
    }
    let val = corner_value_for(g, touched, eco, v);
    if val == 0 {
        return 0;
    }
    val + if can_become_settlement(g, player, v) { UPGRADE_BONUS } else { 0 }
}

/// True if building road `e` reaches (or is 1 road away from reaching) an unoccupied
/// upgradeable settlement site (`can_become_settlement`).
fn road_leads_to_settlement(g: &Game, player: PlayerId, e: EdgeId) -> bool {
    let reached = |v: VertexId| {
        g.building(v).is_some_and(|b| b.owner == player)
            || g.board.vertex(v).edges.iter().any(|&ed| g.road_owner(ed) == Some(player))
    };
    g.board.edge(e).vertices.iter().copied().any(|v| {
        if reached(v) || g.building(v).is_some() {
            return false;
        }
        if can_become_settlement(g, player, v) {
            return true;
        }
        g.board
            .vertex_neighbors(v)
            .any(|w| !reached(w) && can_become_settlement(g, player, w))
    })
}

fn road_value_for(g: &Game, player: PlayerId, touched: &[Resource], eco: &crate::EconomyProjection, e: EdgeId) -> u32 {
    let reached = |v: VertexId| {
        g.building(v).is_some_and(|b| b.owner == player)
            || g.board.vertex(v).edges.iter().any(|&ed| g.road_owner(ed) == Some(player))
    };
    let ring_bonus: u32 = g
        .board
        .edge(e)
        .tiles
        .iter()
        .filter_map(|&t| {
            let info = g.board.tile(t);
            if !info.is_productive() || g.ring_owner(t).is_some() {
                return None;
            }
            if info.vertices.iter().any(|&v| g.building(v).is_some_and(|b| b.owner != player))
                || info.edges.iter().any(|&ed| g.road_owner(ed).is_some_and(|o| o != player))
            {
                return None;
            }
            let owned = info.vertices.iter().filter(|&&v| g.building(v).is_some_and(|b| b.owner == player)).count()
                + info.edges.iter().filter(|&&ed| g.road_owner(ed) == Some(player)).count();
            (owned >= 4).then_some(if info.rich { 6 } else { 3 })
        })
        .sum();

    let expand = g
        .board
        .edge(e)
        .vertices
        .iter()
        .copied()
        .filter(|&v| !reached(v) && g.building(v).is_none())
        .map(|v| {
            let here = spot_value_for(g, player, touched, eco, v);
            let beyond = g
                .board
                .vertex_neighbors(v)
                .filter(|&w| !reached(w))
                .map(|w| (spot_value_for(g, player, touched, eco, w) * 3) / 4)
                .max()
                .unwrap_or(0);
            here.max(beyond)
        })
        .max()
        .unwrap_or(0);
    expand + ring_bonus
}

fn vertex_distances(g: &Game, sources: &[VertexId]) -> Vec<usize> {
    let mut dist = vec![usize::MAX; g.board.vertices.len()];
    let mut queue = std::collections::VecDeque::new();
    for &v in sources {
        if dist[v.index()] == usize::MAX {
            dist[v.index()] = 0;
            queue.push_back(v);
        }
    }
    while let Some(v) = queue.pop_front() {
        let next_d = dist[v.index()] + 1;
        for nb in g.board.vertex_neighbors(v) {
            if dist[nb.index()] == usize::MAX {
                dist[nb.index()] = next_d;
                queue.push_back(nb);
            }
        }
    }
    dist
}

#[allow(clippy::too_many_arguments)]
fn setup_spot_value(
    g: &Game,
    player: PlayerId,
    touched: &[Resource],
    placing_town: bool,
    v: VertexId,
    enemy_dist: &[usize],
    ally_dist: &[usize],
    own_dist: &[usize],
    target_sep: usize,
) -> i64 {
    if g.building(v).is_some() {
        return i64::MIN / 2;
    }

    // 1. Tile & resource quality (yield, distinct resources, early Food/Wood balance, Plains slot).
    let mut quality: i64 = 0;
    let mut seen_here: Vec<Resource> = Vec::new();
    let mut shares_enemy_tile = false;
    for &t in &g.board.vertex(v).tiles {
        let tile = g.board.tile(t);
        if tile.vertices.iter().any(|&tv| g.building(tv).is_some_and(|b| !g.are_allies(b.owner, player))) {
            shares_enemy_tile = true;
        }
        if tile.is_productive() {
            quality += if tile.rich { 8 } else { 4 };
            let fresh_here = !seen_here.contains(&tile.resource);
            if fresh_here {
                quality += 2;
                if !touched.contains(&tile.resource) {
                    quality += 5;
                    if matches!(tile.resource, Resource::Food | Resource::Wood) {
                        quality += 2;
                    }
                }
                seen_here.push(tile.resource);
            }
        } else if tile.plains {
            quality += 1;
        }
    }
    if !placing_town && !g.settlement_nearby(v) {
        quality += 8;
    }

    // 2. Enemy separation: strongly avoid placing right next to or sharing tiles with opponents,
    // while preferring high-quality interior clusters comfortably across the island.
    let mut spacing: i64 = 0;
    let ed = enemy_dist[v.index()];
    if ed < usize::MAX {
        if shares_enemy_tile {
            spacing -= 22;
        }
        if ed < target_sep {
            spacing -= (target_sep - ed) as i64 * 8;
        }
        if ed <= 2 {
            spacing -= 18;
        } else if ed == 3 {
            spacing -= 8;
        }
        spacing += ed.min(target_sep) as i64 * 3;
        spacing += (ed.saturating_sub(target_sep) as i64).min(4);
    }

    // 3. Avoid crowding a teammate's immediate corners.
    let ad = ally_dist[v.index()];
    if ad <= 2 {
        spacing -= 10;
    }

    // 4. For the second setup building (Outpost), favor upgradeable cohesion with our own Town.
    let od = own_dist[v.index()];
    if !placing_town && od < usize::MAX {
        if od <= 1 {
            spacing -= 14;
        } else if (2..=4).contains(&od) {
            spacing += 8;
        } else if (5..=6).contains(&od) {
            spacing += 4;
        }
    }

    quality + spacing
}

fn setup_road_value(g: &Game, player: PlayerId, touched: &[Resource], e: EdgeId, enemy_dist: &[usize]) -> i64 {
    let base = i64::from(road_value(g, player, touched, e)) * 4;
    let [a, b] = g.board.edge(e).vertices;
    let (from, to) = if g.building(a).is_some_and(|bld| bld.owner == player) { (a, b) } else { (b, a) };
    let df = enemy_dist[from.index()];
    let dt = enemy_dist[to.index()];
    let dir_bonus = if df < usize::MAX && dt < usize::MAX {
        if dt > df {
            3
        } else if dt < df && dt <= 3 {
            -6
        } else {
            0
        }
    } else {
        0
    };
    base + dir_bonus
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
