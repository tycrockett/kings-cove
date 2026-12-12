//! Tests for authoritative board-first contextual queries (`engine/src/queries.rs`).

use kings_cove_engine::{
    Action, BlockerReason, Board, Building, BuildingKind, Game, MageBranch, Phase, PlayerId, RecruitSource, Resource,
    Resources, Rng, Road, Spell, Target, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind, balance,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

#[test]
fn hud_summary_tracks_mana_visibility_bank_rates_and_meaningful_actions() {
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.players[0].resources = Resources::ZERO;
    g.players[1].resources = Resources::ZERO;

    // Without Castle, Mana, Arcanum, or Mage: show_mana is false; no actions available -> has_meaningful_actions = false.
    let hud = g.hud_summary(P0);
    assert!(!hud.show_mana);
    assert!(!hud.has_active_market);
    assert!(!hud.can_propose_recurring_trade);
    assert!(!hud.has_meaningful_actions);
    assert_eq!(hud.bank_rates, [(Resource::Wood, 4), (Resource::Stone, 4), (Resource::Food, 4), (Resource::Iron, 4)]);

    // Place a Town + Market on a Wood tile: Market unlocks 2:1 Wood and recurring trade proposal.
    let center = TileId(9);
    g.board.tiles[center.index()].resource = Resource::Wood;
    let v_town = g.board.tile(center).vertices[0];
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.tile_buildings[center.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Market));
    let hud2 = g.hud_summary(P0);
    assert!(!hud2.show_mana);
    assert!(hud2.has_active_market);
    assert!(hud2.can_propose_recurring_trade);
    assert_eq!(hud2.bank_rates[0], (Resource::Wood, 2));
    assert_eq!(hud2.bank_rates[1], (Resource::Stone, 4));

    // Upgrade to Castle -> show_mana becomes true and economy projects +2 Mana/turn.
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::City));
    let hud3 = g.hud_summary(P0);
    assert!(hud3.show_mana);
    assert_eq!(hud3.economy.production.castle_mana, balance::CASTLE_MANA_INCOME);
    assert_eq!(hud3.economy.net_income.mana, balance::CASTLE_MANA_INCOME as i32);

    // Give enough resources to recruit a Villager -> has_meaningful_actions flips true!
    g.players[0].resources = balance::VILLAGER_RECRUIT_COST;
    assert!(g.hud_summary(P0).has_meaningful_actions);
}

#[test]
fn tile_vertex_edge_and_unit_contexts_report_exact_options_and_blockers() {
    let mut rng = Rng::new(42);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;

    let center = TileId(9);
    g.board.tiles[center.index()].resource = Resource::Stone;
    let v_town = g.board.tile(center).vertices[0];
    let v_empty = g.board.tile(center).vertices[1];
    let e_conn = g.board.tile(center).edges[0];
    let e_far = g.board.tile(center).edges[3];
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.roads[e_conn.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    g.players[0].resources = balance::res_mana(10, 10, 10, 10, 5);

    // Tile context under Town influence: unlocks Market, Armory, Tower locally (all available).
    let tc = g.tile_context(P0, center);
    assert_eq!(tc.build_options.len(), 3);
    assert!(tc.build_options.iter().all(|o| o.available && o.blocker.is_none()));

    // Vertex context on Town: shows Castle upgrade + Villager recruit option.
    let vc = g.vertex_context(P0, v_town);
    let up = vc.upgrade.expect("town can upgrade to castle");
    assert_eq!(up.to, BuildingKind::City);
    assert_eq!(up.yield_before, 2);
    assert_eq!(up.yield_after, 3);
    assert_eq!(up.mana_per_turn_after, balance::CASTLE_MANA_INCOME);
    assert!(up.available);
    let rv = vc.recruit_villager.expect("town can recruit villager");
    assert!(rv.available);
    assert!(!rv.spawn_tiles.is_empty());

    // Vertex context on empty connected vertex: BuildOutpost available.
    let vc_empty = g.vertex_context(P0, v_empty);
    assert!(vc_empty.build_outpost.as_ref().unwrap().available);

    // Edge context on disconnected edge: NotConnected blocker.
    let ec_far = g.edge_context(P0, e_far);
    assert!(!ec_far.build_road.as_ref().unwrap().available);
    assert_eq!(ec_far.build_road.as_ref().unwrap().blocker, Some(BlockerReason::NotConnected));

    // Unit context for Mage with XP and Mana: shows spells + upgrade + remaining actions.
    let mage_tile = g.board.tile(center).neighbors[0];
    let mut mage = Unit::new(UnitId(1), P0, UnitKind::Mage, mage_tile);
    mage.ap = mage.kind.max_ap();
    g.units.push(mage);
    g.players[0].xp = balance::MAGE_LV2_XP;

    let uc = g.unit_context(P0, UnitId(1)).unwrap();
    assert!(uc.has_remaining_actions);
    assert_eq!(uc.mage_spells.len(), 2); // Frost, Bounty
    assert!(uc.mage_spells.iter().all(|s| s.available));
    let mu = uc.mage_upgrade.unwrap();
    assert!(mu.available);
    assert_eq!(mu.branches, MageBranch::ALL.to_vec());

    // Combat preview in unit_context for Knight adjacent to enemy unit.
    let knight_tile = center;
    let enemy_tile = g.board.tile(center).neighbors[1];
    let mut knight = Unit::new(UnitId(2), P0, UnitKind::Knight, knight_tile);
    knight.ap = 1;
    let enemy = Unit::new(UnitId(3), P1, UnitKind::Villager, enemy_tile);
    g.units.push(knight);
    g.units.push(enemy);
    let ku = g.unit_context(P0, UnitId(2)).unwrap();
    let preview = ku.attack_previews.iter().find(|p| p.target == Target::Unit(UnitId(3))).unwrap();
    assert_eq!(preview.damage, 2);
    assert!(preview.destroys_target);

    // Optimistic prediction contract: EndTurn non-predictable; Recruit predictable.
    assert!(!g.can_predict_action(P0, &Action::EndTurn));
    assert!(g.can_predict_action(
        P0,
        &Action::Recruit {
            kind: UnitKind::Villager,
            source: RecruitSource::Settlement(v_town),
            tile: g.board.tile(center).neighbors[2],
        }
    ));

    // Global spell options report mana cost and scroll override cleanly.
    g.players[0].scrolls.push(Spell::Windfall);
    let globals = g.global_spell_options(P0);
    let wf = globals.iter().find(|s| s.spell == Spell::Windfall).unwrap();
    assert!(wf.has_scroll);
    assert_eq!(wf.mana_cost, 0);
    assert!(wf.available);
    let _ = g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
}
