//! Phase 5 Balance Simulation Harness (`engine/tests/balance_sim.rs`).
//!
//! Simulates representative matches across 6 competing strategic archetypes
//! plus a 7th deficit/territorial-loss recovery scenario to evaluate pacing,
//! Turn-1 actionability, resource balance, upkeep sustainability, Market/Ring
//! ROI, Mana economy, and strategic diversity.

use std::collections::HashMap;

use kings_cove_engine::{
    Action, BuildingKind, Event, Game, MageBranch, Phase, PlayerId, RecruitSource, Resource,
    Resources, Rng, Spell, TileBuildingKind, TileId, UnitKind, VictoryReason,
    balance::{self, Amount, MapSize, Settings},
    bot::{self, Style},
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Archetype {
    EconomicExpansion,
    CommerceMarket,
    MilitaryAggression,
    DefensiveDevelopment,
    ExplorationRelics,
    MagicFocused,
}

impl Archetype {
    const ALL: [Archetype; 6] = [
        Archetype::EconomicExpansion,
        Archetype::CommerceMarket,
        Archetype::MilitaryAggression,
        Archetype::DefensiveDevelopment,
        Archetype::ExplorationRelics,
        Archetype::MagicFocused,
    ];

    fn name(self) -> &'static str {
        match self {
            Archetype::EconomicExpansion => "Economic",
            Archetype::CommerceMarket => "Commerce",
            Archetype::MilitaryAggression => "Military",
            Archetype::DefensiveDevelopment => "Defensive",
            Archetype::ExplorationRelics => "Exploration",
            Archetype::MagicFocused => "Magic",
        }
    }

    fn base_style(self) -> Style {
        match self {
            Archetype::MilitaryAggression => Style::Ruthless,
            Archetype::DefensiveDevelopment | Archetype::CommerceMarket => Style::Friendly,
            _ => Style::Balanced,
        }
    }
}

/// Archetype-guided tactical step layered on top of the engine's legal actions.
/// Plays strategic archetype priorities before falling back to `bot::play_turn`
/// for setup, movement, combat tactics, and turn wrap-up.
fn play_archetype_turn(g: &mut Game, p: PlayerId, arch: Archetype, rng: &mut Rng) {
    if !matches!(g.phase, Phase::Playing) {
        let _ = bot::play_turn(g, p, arch.base_style(), rng);
        return;
    }

    // Helper to execute 2:1 / 4:1 bank trade toward a target cost when affordable via bank.
    let bank_toward = |g: &mut Game, cost: Resources, rng: &mut Rng| {
        for _ in 0..8 {
            let have = g.players[p.index()].resources;
            if have.covers(&cost) {
                break;
            }
            let Some((give, get)) = g.bank_step(p, &have, &cost) else { break };
            let action = match g.market_tile_for(p, give) {
                Some(tile) => Action::TradeAtMarket { tile, get },
                None => Action::TradeWithBank { give, get },
            };
            if g.apply(p, action, rng).is_err() {
                break;
            }
        }
    };

    // Archetype-specific strategic priorities before general tactical play.
    for _ in 0..6 {
        if g.winner().is_some() || g.current != p {
            return;
        }
        let mut did = false;

        match arch {
            Archetype::EconomicExpansion => {
                // Prioritize upgrading Town -> Castle, Outpost -> Town, and building Outposts/Roads.
                if let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City) {
                    let cost = g.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST);
                    bank_toward(g, cost, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::Town) {
                    let cost = g.upgrade_cost(BuildingKind::Outpost).map(|(_, c)| c).unwrap_or(balance::TOWN_UPGRADE_COST);
                    bank_toward(g, cost, rng);
                    did = g.apply(p, Action::UpgradeTown(v), rng).is_ok();
                }
                if !did && g.player_corner_buildings(p) < 5 && let Some(v) = best_outpost_vertex(g, p) {
                    bank_toward(g, g.outpost_cost(), rng);
                    did = g.apply(p, Action::BuildOutpost(v), rng).is_ok();
                }
                if !did
                    && g.player_corner_buildings(p) < 5
                    && best_outpost_vertex(g, p).is_none()
                    && let Some(e) = ring_or_expand_road(g, p)
                {
                    bank_toward(g, g.road_cost(), rng);
                    did = g.apply(p, Action::BuildRoad(e), rng).is_ok();
                }
            }
            Archetype::CommerceMarket => {
                // Build Markets on highest-producing resource types (up to 2 distinct resources),
                // use 2:1 exchanges to power rapid Town/Castle/Outpost expansion.
                let my_markets: Vec<Resource> = g
                    .tile_buildings
                    .iter()
                    .enumerate()
                    .filter_map(|(i, tb)| {
                        tb.filter(|b| b.owner == p && b.kind == TileBuildingKind::Market)
                            .map(|_| g.board.tiles[i].resource)
                    })
                    .collect();
                if my_markets.len() < 2 {
                    let spot = g
                        .tile_building_zone_for(p, TileBuildingKind::Market)
                        .into_iter()
                        .filter(|&t| !my_markets.contains(&g.board.tile(t).resource))
                        .find(|&t| {
                            g.board.tile(t).is_productive()
                                && g.structure_at(t).is_none()
                                && g.tile_building(t).is_none()
                                && g.robber_at(t).is_none()
                                && g.unit_at(t).is_none_or(|u| u.owner == p)
                        });
                    if let Some(tile) = spot {
                        bank_toward(g, balance::MARKET_COST, rng);
                        did = g
                            .apply(p, Action::BuildTileBuilding { kind: TileBuildingKind::Market, tile }, rng)
                            .is_ok();
                    }
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City) {
                    bank_toward(g, balance::CITY_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::Town) {
                    bank_toward(g, balance::TOWN_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeTown(v), rng).is_ok();
                }
                if !did && g.player_corner_buildings(p) < 5 && let Some(v) = best_outpost_vertex(g, p) {
                    bank_toward(g, balance::OUTPOST_COST, rng);
                    did = g.apply(p, Action::BuildOutpost(v), rng).is_ok();
                }
            }
            Archetype::MilitaryAggression => {
                // Build Armory early, recruit Knights (keeping Food/Iron net >= 0), rush Castle + Siegeworks + Ram.
                let has_armory = has_tile_building(g, p, TileBuildingKind::Armory);
                let has_siege = has_tile_building(g, p, TileBuildingKind::Siegeworks);
                let eco = g.economy_projection(p);
                let knights = count_units(g, p, UnitKind::Knight);
                let rams = count_units(g, p, UnitKind::BatteringRam);

                if !has_armory
                    && let Some(tile) = first_buildable_tile(g, p, TileBuildingKind::Armory)
                {
                    bank_toward(g, balance::ARMORY_COST, rng);
                    did = g
                        .apply(p, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile }, rng)
                        .is_ok();
                }
                if !did && knights < 2 && eco.net_income.food >= 1 && eco.net_income.iron >= 1 {
                    bank_toward(g, balance::KNIGHT_RECRUIT_COST, rng);
                    did = try_recruit_from_tb(g, p, TileBuildingKind::Armory, UnitKind::Knight, rng);
                }
                if !did
                    && !has_siege
                    && g.has_city(p)
                    && let Some(tile) = first_buildable_tile(g, p, TileBuildingKind::Siegeworks)
                {
                    bank_toward(g, balance::SIEGEWORKS_COST, rng);
                    did = g
                        .apply(p, Action::BuildTileBuilding { kind: TileBuildingKind::Siegeworks, tile }, rng)
                        .is_ok();
                }
                if !did && has_siege && rams < 2 && eco.net_income.wood >= 1 && eco.net_income.iron >= 1 {
                    bank_toward(g, balance::RAM_RECRUIT_COST, rng);
                    did = try_recruit_from_tb(g, p, TileBuildingKind::Siegeworks, UnitKind::BatteringRam, rng);
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City) {
                    bank_toward(g, balance::CITY_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::Town) {
                    bank_toward(g, balance::TOWN_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeTown(v), rng).is_ok();
                }
                if !did && let Some(v) = best_outpost_vertex(g, p) {
                    bank_toward(g, balance::OUTPOST_COST, rng);
                    did = g.apply(p, Action::BuildOutpost(v), rng).is_ok();
                }
            }
            Archetype::DefensiveDevelopment => {
                // Build 1 Archery Range on a frontier tile, keep steady Town/Castle upgrades, recruit 1 Villager.
                let ranges = count_tile_buildings(g, p, TileBuildingKind::ArcheryRange);
                let villagers = count_units(g, p, UnitKind::Villager);
                let eco = g.economy_projection(p);

                if ranges < 1
                    && eco.net_income.wood >= 2
                    && let Some(tile) = first_buildable_tile(g, p, TileBuildingKind::ArcheryRange)
                {
                    bank_toward(g, balance::ARCHERY_RANGE_COST, rng);
                    did = g
                        .apply(p, Action::BuildTileBuilding { kind: TileBuildingKind::ArcheryRange, tile }, rng)
                        .is_ok();
                }
                if !did && villagers < 1 && eco.net_income.food >= 2 {
                    bank_toward(g, balance::VILLAGER_RECRUIT_COST, rng);
                    did = try_recruit_villager(g, p, rng);
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City) {
                    bank_toward(g, balance::CITY_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::Town) {
                    bank_toward(g, balance::TOWN_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeTown(v), rng).is_ok();
                }
                if !did && let Some(v) = best_outpost_vertex(g, p) {
                    bank_toward(g, balance::OUTPOST_COST, rng);
                    did = g.apply(p, Action::BuildOutpost(v), rng).is_ok();
                }
            }
            Archetype::ExplorationRelics => {
                // Recruit up to 2 Villagers early to scoop items, Relics, Shrines, Mines, and Mills,
                // while expanding Towns/Castles from exploration rewards.
                let villagers = count_units(g, p, UnitKind::Villager);
                let eco = g.economy_projection(p);
                if villagers < 2 && eco.net_income.food >= 2 {
                    bank_toward(g, balance::VILLAGER_RECRUIT_COST, rng);
                    did = try_recruit_villager(g, p, rng);
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City) {
                    bank_toward(g, balance::CITY_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                }
                if !did && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::Town) {
                    bank_toward(g, balance::TOWN_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeTown(v), rng).is_ok();
                }
                if !did && let Some(v) = best_outpost_vertex(g, p) {
                    bank_toward(g, balance::OUTPOST_COST, rng);
                    did = g.apply(p, Action::BuildOutpost(v), rng).is_ok();
                }
            }
            Archetype::MagicFocused => {
                // Rush Castle (+2 Mana/turn), build Arcanum, recruit Mage, cast Windfall/Luck/Bounty/Summon.
                let has_arcanum = has_tile_building(g, p, TileBuildingKind::Arcanum);
                let mages = count_units(g, p, UnitKind::Mage);
                let eco = g.economy_projection(p);

                if !g.has_city(p)
                    && let Some(v) = best_upgrade_vertex(g, p, BuildingKind::City)
                {
                    bank_toward(g, balance::CITY_UPGRADE_COST, rng);
                    did = g.apply(p, Action::UpgradeCity(v), rng).is_ok();
                } else if g.has_city(p)
                    && !has_arcanum
                    && eco.net_income.mana >= 1
                    && let Some(tile) = first_buildable_tile(g, p, TileBuildingKind::Arcanum)
                {
                    bank_toward(g, balance::ARCANUM_COST, rng);
                    did = g
                        .apply(p, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile }, rng)
                        .is_ok();
                } else if has_arcanum && mages < 1 && eco.net_income.food >= 1 {
                    bank_toward(g, balance::MAGE_RECRUIT_COST, rng);
                    did = try_recruit_from_tb(g, p, TileBuildingKind::Arcanum, UnitKind::Mage, rng);
                } else if g.has_spell_target(p, Spell::Windfall) && g.players[p.index()].resources.mana >= balance::spell_mana_cost(Spell::Windfall) {
                    did = g.apply(p, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, rng).is_ok();
                } else if let Some(mage_id) = g.units.iter().find(|u| u.owner == p && u.kind == UnitKind::Mage).map(|u| u.id) {
                    // Upgrade Mage if XP allows, or cast Bounty on best adjacent tile.
                    if g.can_upgrade_mage(p, mage_id, Some(MageBranch::Summoner)).is_ok() {
                        did = g.apply(p, Action::UpgradeMage { unit: mage_id, branch: Some(MageBranch::Summoner) }, rng).is_ok();
                    } else if g.can_upgrade_mage(p, mage_id, None).is_ok() {
                        did = g.apply(p, Action::UpgradeMage { unit: mage_id, branch: None }, rng).is_ok();
                    } else if let Some(&t) = g.mage_spell_targets(p, mage_id, Spell::Bounty).first() {
                        did = g.apply(p, Action::CastMageSpell { unit: mage_id, spell: Spell::Bounty, target: t }, rng).is_ok();
                    } else if eco.net_income.mana >= 2
                        && let Some(&t) = g.mage_spell_targets(p, mage_id, Spell::SummonWolf).first()
                    {
                        did = g.apply(p, Action::CastMageSpell { unit: mage_id, spell: Spell::SummonWolf, target: t }, rng).is_ok();
                    }
                }
            }
        }
        if !did {
            break;
        }
    }

    // Complete movement, combat, exploration, and EndTurn with the engine bot.
    while g.winner().is_none() && g.current == p {
        match bot::play_turn(g, p, arch.base_style(), rng) {
            Ok(bot::Turn::Over) => break,
            Ok(bot::Turn::Waiting) => {
                // Cancel open player trade in fast simulation so turns don't stall.
                let _ = g.apply(p, Action::CancelTrade, rng);
                let _ = g.apply(p, Action::EndTurn, rng);
                break;
            }
            Err(_) => {
                let _ = g.apply(p, Action::EndTurn, rng);
                break;
            }
        }
    }
}

fn has_tile_building(g: &Game, p: PlayerId, kind: TileBuildingKind) -> bool {
    g.tile_buildings.iter().flatten().any(|tb| tb.owner == p && tb.kind == kind)
}

fn count_tile_buildings(g: &Game, p: PlayerId, kind: TileBuildingKind) -> usize {
    g.tile_buildings.iter().flatten().filter(|tb| tb.owner == p && tb.kind == kind).count()
}

fn count_units(g: &Game, p: PlayerId, kind: UnitKind) -> usize {
    g.units.iter().filter(|u| u.owner == p && u.kind == kind).count()
}

fn first_buildable_tile(g: &Game, p: PlayerId, kind: TileBuildingKind) -> Option<TileId> {
    g.tile_building_zone_for(p, kind).into_iter().find(|&t| {
        !g.board.tile(t).barren
            && (kind != TileBuildingKind::Market || !g.board.tile(t).plains)
            && g.structure_at(t).is_none()
            && g.tile_building(t).is_none()
            && g.robber_at(t).is_none()
            && g.unit_at(t).is_none_or(|u| u.owner == p)
    })
}

fn best_upgrade_vertex(g: &Game, p: PlayerId, to: BuildingKind) -> Option<kings_cove_engine::VertexId> {
    let from = match to {
        BuildingKind::Town => BuildingKind::Outpost,
        BuildingKind::City => BuildingKind::Town,
        BuildingKind::Outpost => return None,
    };
    g.board
        .vertices
        .iter()
        .filter(|v| {
            g.building(v.id).is_some_and(|b| b.owner == p && b.kind == from) && !g.settlement_nearby(v.id)
        })
        .max_by_key(|v| v.tiles.iter().filter(|&&t| g.board.tile(t).is_productive()).map(|&t| if g.board.tile(t).rich { 2 } else { 1 }).sum::<u32>())
        .map(|v| v.id)
}

fn best_outpost_vertex(g: &Game, p: PlayerId) -> Option<kings_cove_engine::VertexId> {
    g.board
        .vertices
        .iter()
        .filter(|v| {
            g.building(v.id).is_none()
                && g.board.vertex(v.id).edges.iter().any(|&e| g.road_owner(e) == Some(p))
                && g.is_connected_to_settlement(p, v.id)
        })
        .max_by_key(|v| v.tiles.iter().filter(|&&t| g.board.tile(t).is_productive()).count())
        .map(|v| v.id)
}

fn ring_or_expand_road(g: &Game, p: PlayerId) -> Option<kings_cove_engine::EdgeId> {
    g.board
        .edges
        .iter()
        .find(|e| g.road(e.id).is_none() && g.road_connects(p, e.id))
        .map(|e| e.id)
}

fn try_recruit_villager(g: &mut Game, p: PlayerId, rng: &mut Rng) -> bool {
    for i in 0..g.buildings.len() {
        if let Some(b) = g.buildings[i]
            && b.owner == p
            && b.kind.is_settlement()
            && !b.recruited_this_turn
        {
            let source = RecruitSource::Settlement(kings_cove_engine::VertexId(i as u16));
            if let Some(&tile) = g.recruit_tiles(p, UnitKind::Villager, source).first() {
                return g.apply(p, Action::Recruit { kind: UnitKind::Villager, source, tile }, rng).is_ok();
            }
        }
    }
    false
}

fn try_recruit_from_tb(g: &mut Game, p: PlayerId, tb_kind: TileBuildingKind, unit_kind: UnitKind, rng: &mut Rng) -> bool {
    for i in 0..g.tile_buildings.len() {
        if let Some(tb) = g.tile_buildings[i]
            && tb.owner == p
            && tb.kind == tb_kind
            && tb.inactive.is_none()
            && !tb.recruited_this_turn
        {
            let source = RecruitSource::TileBuilding(TileId(i as u16));
            if let Some(&tile) = g.recruit_tiles(p, unit_kind, source).first() {
                return g.apply(p, Action::Recruit { kind: unit_kind, source, tile }, rng).is_ok();
            }
        }
    }
    false
}

#[derive(Default)]
struct MatchMetrics {
    rounds: u32,
    winner_arch: Option<Archetype>,
    victory_reason: Option<VictoryReason>,
    turn1_players_total: u32,
    turn1_players_with_action: u32,
    total_turns: u32,
    total_non_end_actions: u32,
    first_town_upgrade_round: Vec<u32>,
    first_castle_round: Vec<u32>,
    first_market_round: Vec<u32>,
    first_armory_round: Vec<u32>,
    first_arcanum_round: Vec<u32>,
    first_ring_round: Vec<u32>,
    bank_trades_2_to_1: u32,
    bank_trades_4_to_1: u32,
    units_recruited: u32,
    unit_deficits: u32,
    buildings_unfunded: u32,
    mana_generated: u32,
    spells_cast: u32,
    eliminations: u32,
}

fn simulate_match(archetypes: &[Archetype], settings: Settings, seed: u64, max_rounds: u32) -> MatchMetrics {
    let mut rng = Rng::new(seed);
    let names: Vec<String> = archetypes.iter().enumerate().map(|(i, a)| format!("P{}-{}", i, a.name())).collect();
    let mut g = Game::new(&names, &settings, &mut rng);
    let mut m = MatchMetrics::default();

    let n = archetypes.len();
    let mut saw_town_up = vec![false; n];
    let mut saw_castle = vec![false; n];
    let mut saw_market = vec![false; n];
    let mut saw_armory = vec![false; n];
    let mut saw_arcanum = vec![false; n];
    let mut saw_ring = vec![false; n];
    let mut turn1_checked = vec![false; n];

    let mut last_seq = g.event_seq;
    let mut guard = 0usize;

    while g.winner().is_none() && g.round <= max_rounds && guard < 2000 {
        guard += 1;
        let seat = g.current;
        let idx = seat.index();

        if matches!(g.phase, Phase::Playing) && g.round == 1 && !turn1_checked[idx] {
            turn1_checked[idx] = true;
            m.turn1_players_total += 1;
            if g.has_meaningful_actions(seat) {
                m.turn1_players_with_action += 1;
            }
        }

        let seq_before = g.event_seq;
        if matches!(g.phase, Phase::Playing) {
            m.total_turns += 1;
        }
        play_archetype_turn(&mut g, seat, archetypes[idx], &mut rng);

        // Inspect all events emitted since last step.
        let mut actions_this_turn = 0u32;
        for ev in g.events.iter().filter(|e| e.seq > last_seq) {
            match &ev.event {
                Event::Built { .. }
                | Event::BuiltRoad { .. }
                | Event::Upgraded { .. }
                | Event::TileBuildingBuilt { .. }
                | Event::UnitRecruited { .. }
                | Event::UnitMoved { .. }
                | Event::UnitAttacked { .. }
                | Event::Repaired { .. }
                | Event::SpellCast { .. }
                | Event::MageSpellCast { .. }
                | Event::BankTraded { .. } => {
                    if ev.seq > seq_before {
                        actions_this_turn += 1;
                    }
                }
                _ => {}
            }
            match &ev.event {
                Event::Upgraded { player, to: BuildingKind::Town, .. } if !saw_town_up[player.index()] => {
                    saw_town_up[player.index()] = true;
                    m.first_town_upgrade_round.push(g.round);
                }
                Event::Upgraded { player, to: BuildingKind::City, .. } if !saw_castle[player.index()] => {
                    saw_castle[player.index()] = true;
                    m.first_castle_round.push(g.round);
                }
                Event::TileBuildingBuilt { player, kind: TileBuildingKind::Market, .. } if !saw_market[player.index()] => {
                    saw_market[player.index()] = true;
                    m.first_market_round.push(g.round);
                }
                Event::TileBuildingBuilt { player, kind: TileBuildingKind::Armory, .. } if !saw_armory[player.index()] => {
                    saw_armory[player.index()] = true;
                    m.first_armory_round.push(g.round);
                }
                Event::TileBuildingBuilt { player, kind: TileBuildingKind::Arcanum, .. } if !saw_arcanum[player.index()] => {
                    saw_arcanum[player.index()] = true;
                    m.first_arcanum_round.push(g.round);
                }
                Event::BankTraded { rate, .. } => {
                    if *rate == balance::MARKET_TRADE_RATE {
                        m.bank_trades_2_to_1 += 1;
                    } else {
                        m.bank_trades_4_to_1 += 1;
                    }
                }
                Event::UnitRecruited { .. } => m.units_recruited += 1,
                Event::UnitUpkeepDeficit { .. } => m.unit_deficits += 1,
                Event::TileBuildingStatusChanged { inactive: Some(kings_cove_engine::InactiveReason::Unfunded), .. } => {
                    m.buildings_unfunded += 1;
                }
                Event::ManaGenerated { amount, .. } => m.mana_generated += *amount,
                Event::SpellCast { .. } | Event::MageSpellCast { .. } => m.spells_cast += 1,
                Event::PlayerEliminated { .. } => m.eliminations += 1,
                _ => {}
            }
        }
        m.total_non_end_actions += actions_this_turn;
        for pid in 0..n {
            if !saw_ring[pid] && !g.ringed_tiles(PlayerId(pid as u8)).is_empty() {
                saw_ring[pid] = true;
                m.first_ring_round.push(g.round);
            }
        }
        last_seq = g.event_seq;
    }

    m.rounds = g.round;
    if let Phase::Finished { winner, reason } = g.phase {
        m.winner_arch = Some(archetypes[winner.index()]);
        m.victory_reason = Some(reason);
    }
    m
}

fn avg(vals: &[u32]) -> f64 {
    if vals.is_empty() { 0.0 } else { vals.iter().sum::<u32>() as f64 / vals.len() as f64 }
}

#[test]
fn balance_simulation_across_six_archetypes_and_deficit_recovery() {
    let settings_4p = Settings {
        map_size: MapSize::Small,
        shrines: Amount::Few,
        mines: Amount::Few,
        mills: Amount::Few,
        ..Settings::default()
    };

    // Run 18 four-player matches rotating all 6 archetypes equally across seats & seeds.
    let pods: [[Archetype; 4]; 6] = [
        [Archetype::EconomicExpansion, Archetype::CommerceMarket, Archetype::MilitaryAggression, Archetype::DefensiveDevelopment],
        [Archetype::CommerceMarket, Archetype::ExplorationRelics, Archetype::MagicFocused, Archetype::EconomicExpansion],
        [Archetype::MilitaryAggression, Archetype::MagicFocused, Archetype::DefensiveDevelopment, Archetype::ExplorationRelics],
        [Archetype::DefensiveDevelopment, Archetype::EconomicExpansion, Archetype::ExplorationRelics, Archetype::CommerceMarket],
        [Archetype::ExplorationRelics, Archetype::MilitaryAggression, Archetype::CommerceMarket, Archetype::MagicFocused],
        [Archetype::MagicFocused, Archetype::DefensiveDevelopment, Archetype::EconomicExpansion, Archetype::MilitaryAggression],
    ];

    let mut wins: HashMap<Archetype, u32> = HashMap::new();
    let mut appearances: HashMap<Archetype, u32> = HashMap::new();
    let mut finished = 0u32;
    let mut elim_wins = 0u32;
    let mut total_rounds = Vec::new();
    let mut t1_total = 0u32;
    let mut t1_active = 0u32;
    let mut turns_sum = 0u32;
    let mut actions_sum = 0u32;
    let mut town_rounds = Vec::new();
    let mut castle_rounds = Vec::new();
    let mut market_rounds = Vec::new();
    let mut armory_rounds = Vec::new();
    let mut arcanum_rounds = Vec::new();
    let mut ring_rounds = Vec::new();
    let mut trades_2_1 = 0u32;
    let mut trades_4_1 = 0u32;
    let mut recruited = 0u32;
    let mut deficits = 0u32;
    let mut unfunded_b = 0u32;
    let mut mana_gen = 0u32;
    let mut spells = 0u32;
    let mut elims = 0u32;

    for (pod_i, pod) in pods.iter().enumerate() {
        for rep in 0..3u64 {
            let seed = 5000 + (pod_i as u64) * 100 + rep * 17;
            for &a in pod {
                *appearances.entry(a).or_default() += 1;
            }
            let m = simulate_match(pod, settings_4p, seed, 90);
            if let Some(w) = m.winner_arch {
                finished += 1;
                *wins.entry(w).or_default() += 1;
                total_rounds.push(m.rounds);
                match m.victory_reason {
                    Some(VictoryReason::LastSurvivor) => elim_wins += 1,
                    None => {}
                }
            }
            t1_total += m.turn1_players_total;
            t1_active += m.turn1_players_with_action;
            turns_sum += m.total_turns;
            actions_sum += m.total_non_end_actions;
            town_rounds.extend(m.first_town_upgrade_round);
            castle_rounds.extend(m.first_castle_round);
            market_rounds.extend(m.first_market_round);
            armory_rounds.extend(m.first_armory_round);
            arcanum_rounds.extend(m.first_arcanum_round);
            ring_rounds.extend(m.first_ring_round);
            trades_2_1 += m.bank_trades_2_to_1;
            trades_4_1 += m.bank_trades_4_to_1;
            recruited += m.units_recruited;
            deficits += m.unit_deficits;
            unfunded_b += m.buildings_unfunded;
            mana_gen += m.mana_generated;
            spells += m.spells_cast;
            elims += m.eliminations;
        }
    }

    let t1_rate = t1_active as f64 / t1_total.max(1) as f64 * 100.0;
    let actions_per_turn = actions_sum as f64 / turns_sum.max(1) as f64;

    println!("\n=== KING'S COVE CONQUEST BALANCE SIMULATION (18 x 4P Small Conquest Matches) ===");
    println!("Completed: {finished}/18 (LastSurvivor: {elim_wins}) | Avg rounds to win: {:.1}", avg(&total_rounds));
    println!("Turn-1 meaningful action rate: {t1_active}/{t1_total} ({t1_rate:.1}%) | Avg actions/turn: {actions_per_turn:.2}");
    println!(
        "Milestones (avg round): TownUpgrade={:.1} (n={}), Castle={:.1} (n={}), Market={:.1} (n={}), Armory={:.1} (n={}), Arcanum={:.1} (n={}), Ring={:.1} (n={})",
        avg(&town_rounds), town_rounds.len(),
        avg(&castle_rounds), castle_rounds.len(),
        avg(&market_rounds), market_rounds.len(),
        avg(&armory_rounds), armory_rounds.len(),
        avg(&arcanum_rounds), arcanum_rounds.len(),
        avg(&ring_rounds), ring_rounds.len(),
    );
    println!("Economy & Combat: Bank 2:1={trades_2_1}, 4:1={trades_4_1} | Recruited={recruited}, Deficits={deficits}, UnfundedBldgs={unfunded_b}");
    println!("Magic & Conquest: ManaGen={mana_gen}, SpellsCast={spells}, Eliminations={elims}");
    println!("Archetype Win Rates:");
    for a in Archetype::ALL {
        let w = wins.get(&a).copied().unwrap_or(0);
        let n = appearances.get(&a).copied().unwrap_or(1);
        println!("  {:14} : {w:2}/{n:2} ({:.1}%)", a.name(), w as f64 / n as f64 * 100.0);
    }

    // 7th Scenario: Recovery from economic deficit & territorial loss (no unrecoverable death spiral).
    let mut recovered = 0u32;
    let trials = 10u64;
    for seed in 9000..9000 + trials {
        let mut rng = Rng::new(seed);
        let mut g = Game::new(&["Victim".into(), "Rival".into()], &Settings { map_size: MapSize::Small, ..Settings::default() }, &mut rng);
        // Complete setup via balanced bot.
        while matches!(g.phase, Phase::Setup { .. }) {
            let cur = g.current;
            let _ = bot::play_turn(&mut g, cur, Style::Balanced, &mut rng);
        }
        // Inflict a severe shock on P0: strip resources to 0, destroy P0's Town leaving only their Outpost!
        g.players[0].resources = Resources::ZERO;
        if let Some(town_idx) = g.buildings.iter().position(|b| b.is_some_and(|b| b.owner == PlayerId(0) && b.kind == BuildingKind::Town)) {
            g.buildings[town_idx] = None;
        }
        // Play 10 rounds and verify P0 stabilizes with positive net income & rebuilds rather than death-spiraling.
        let start_round = g.round;
        while g.winner().is_none() && g.round < start_round + 10 {
            let cur = g.current;
            if cur == PlayerId(0) {
                play_archetype_turn(&mut g, cur, Archetype::EconomicExpansion, &mut rng);
            } else {
                let _ = g.apply(cur, Action::EndTurn, &mut rng);
            }
        }
        let eco = g.economy_projection(PlayerId(0));
        let net_sum = eco.net_income.wood + eco.net_income.stone + eco.net_income.food + eco.net_income.iron;
        let bldgs = g.player_corner_buildings(PlayerId(0));
        let towns_or_castles = g.player_settlements(PlayerId(0));
        if !g.is_eliminated(PlayerId(0)) && net_sum > 0 && (towns_or_castles >= 1 || bldgs >= 2) {
            recovered += 1;
        } else {
            println!("  Recovery miss seed={seed}: elim={} bldgs={bldgs} towns={towns_or_castles} net={net_sum} res={:?} round={}", g.is_eliminated(PlayerId(0)), g.players[0].resources, g.round);
        }
    }
    println!("Deficit & Territorial-Loss Recovery: {recovered}/{trials} stabilized and rebuilt within 10 rounds");

    // 2P Duel test (XS 19-tile 10-VP): Military Aggression vs Economic Expansion.
    let mut mil_wins = 0u32;
    let mut mil_elims = 0u32;
    let mut duel_rounds = Vec::new();
    for seed in 7000..7010u64 {
        let m = simulate_match(
            &[Archetype::MilitaryAggression, Archetype::EconomicExpansion],
            Settings { map_size: MapSize::ExtraSmall, shrines: Amount::Few, ..Settings::default() },
            seed,
            50,
        );
        if m.winner_arch == Some(Archetype::MilitaryAggression) {
            mil_wins += 1;
        }
        if m.victory_reason == Some(VictoryReason::LastSurvivor) {
            mil_elims += 1;
        }
        duel_rounds.push(m.rounds);
    }
    println!("2P XS Conquest Military vs Economic: Military wins={mil_wins}/10 (LastSurvivor={mil_elims}/10), avg rounds={:.1}\n", avg(&duel_rounds));

    // Core structural health assertions:
    assert!(finished >= 16, "at least 16/18 simulated matches should finish within 90 rounds, got {finished}");
    assert!(t1_rate >= 95.0, "Turn-1 meaningful action rate should be >=95%, got {t1_rate:.1}%");
    assert!(recovered >= 8, "at least 8/10 shocked players should recover from deficit/loss, got {recovered}");
}
