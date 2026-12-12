//! End-to-end integration tests verifying cross-subsystem King's Cove rules.

use kings_cove_engine::{
    Action, Answer, Blockade, Board, Building, BuildingKind, Event, Game, Item, ItemKind, MageBranch, MageSpellTarget,
    Phase, PlayerId, RecruitSource, RepairTarget, Resource, Resources, Rng, Road, Robber, RobberId, RuleError, Spell,
    Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind, VertexId,
    VictoryReason, balance,
    balance::{MapShape, MapSize, Settings},
    suggest_offer,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

fn started_game(seed: u64) -> (Game, Rng) {
    let mut rng = Rng::new(seed);
    let mut g = Game::new(&names(2), &Settings { map_size: MapSize::ExtraSmall, ..Settings::default() }, &mut rng);
    while matches!(g.phase, Phase::Setup { .. }) {
        let p = g.current;
        let v = g.setup_vertices(p)[0];
        g.apply(p, Action::SetupBuilding(v), &mut rng).unwrap();
        let e = g.setup_edges(p)[0];
        g.apply(p, Action::SetupRoad(e), &mut rng).unwrap();
    }
    (g, rng)
}

#[test]
fn board_topology_and_rich_tiles_are_balanced() {
    for &size in &MapSize::ALL {
        for &shape in &MapShape::ALL {
            let mut rng = Rng::new(42);
            let board = Board::generate(size, shape, &mut rng);
            assert_eq!(board.tiles.len(), size.tiles(), "{size:?} {shape:?}");
            assert!(board.rich_balanced(), "rich tiles never touch on {size:?} {shape:?}");
        }
    }
}

#[test]
fn setup_runs_in_snake_order_and_round_one_harvests_immediately() {
    let mut rng = Rng::new(7);
    let mut g = Game::new(&names(2), &Settings::default(), &mut rng);
    assert_eq!(g.setup_order(), vec![P0, P1, P1, P0]);
    for expected in [P0, P1, P1, P0] {
        assert_eq!(g.current, expected);
        let v = g.setup_vertices(expected)[0];
        g.apply(expected, Action::SetupBuilding(v), &mut rng).unwrap();
        let e = g.setup_edges(expected)[0];
        g.apply(expected, Action::SetupRoad(e), &mut rng).unwrap();
    }
    assert_eq!(g.phase, Phase::Playing);
    assert_eq!(g.round, 1);
    assert_eq!(g.current, P0);
    // Round 1 harvests immediately on P0's turn start; P1 waits until P1's Turn 1.
    assert!(g.players[0].resources.total() > balance::STARTING_RESOURCES.total());
    assert_eq!(g.players[1].resources, balance::STARTING_RESOURCES);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert!(g.players[1].resources.total() > balance::STARTING_RESOURCES.total(), "P1 harvests on Turn 1");
    let before = g.players[0].resources.total();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.round, 2);
    assert!(g.players[0].resources.total() > before, "round 2 harvests at turn start");
}

#[test]
fn buildings_harvest_all_adjacent_tiles_with_rich_and_bounty_multipliers() {
    let mut rng = Rng::new(11);
    let mut board = Board::hexagon(1);
    for t in &mut board.tiles {
        t.resource = Resource::Wood;
        t.rich = true;
        t.barren = false;
    }
    let mut g = Game::with_board(&names(2), board);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P1;
    g.buildings[0] = Some(Building::new(P0, BuildingKind::City));
    g.players[0].resources = Resources::ZERO;
    let adj_count = g.board.vertex(VertexId(0)).tiles.len() as u32;
    let rich_tile = g.board.vertex(VertexId(0)).tiles[0];
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::Outpost), balance::OUTPOST_YIELD);
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::Town), balance::TOWN_YIELD * balance::RICH_TILE_MULTIPLIER);
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::City), balance::CITY_YIELD * balance::RICH_TILE_MULTIPLIER);
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.round, 2);
    assert_eq!(g.players[0].resources.wood, balance::CITY_YIELD * balance::RICH_TILE_MULTIPLIER * adj_count);
    assert_eq!(g.players[0].resources.mana, balance::BASE_MANA_INCOME);
}

#[test]
fn town_and_castle_unlock_tile_buildings_locally_and_rings_boost_production_only() {
    let (mut g, mut rng) = started_game(5);
    g.players[0].resources = balance::res(30, 30, 30, 30);
    g.robbers.clear();
    let town_v = g
        .buildings
        .iter()
        .position(|b| b.is_some_and(|b| b.owner == P0 && b.kind == BuildingKind::Town))
        .map(|i| VertexId(i as u16))
        .unwrap();
    let adj_tile = g.board.vertex(town_v).tiles[0];
    assert_eq!(
        g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: adj_tile }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: adj_tile }, &mut rng).unwrap();
    assert_eq!(g.tile_building(adj_tile).unwrap().kind, TileBuildingKind::Armory);

    g.apply(P0, Action::UpgradeCity(town_v), &mut rng).unwrap();
    let castle_outer = g
        .board
        .castle_influence_tiles(town_v)
        .into_iter()
        .find(|&t| t != adj_tile && !g.board.tile(t).barren && g.tile_building(t).is_none())
        .unwrap();
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: castle_outer }, &mut rng).unwrap();
    assert_eq!(g.tile_building(castle_outer).unwrap().kind, TileBuildingKind::Arcanum);

    let vp_before = g.points(P0);
    let t = g.board.tile(adj_tile).clone();
    for &v in &t.vertices {
        if g.building(v).is_none() {
            g.buildings[v.index()] = Some(Building::new(P0, BuildingKind::Outpost));
        }
    }
    for &e in &t.edges {
        g.roads[e.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    }
    assert_eq!(g.ring_owner(adj_tile), Some(P0));
    assert_eq!(g.points(P0), vp_before, "production rings grant 0 VP");
}

#[test]
fn direct_recruitment_and_active_defense_tower_work_without_villager_conversion() {
    let mut rng = Rng::new(13);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.players[0].resources = balance::res_mana(30, 30, 30, 30, 10);
    let tiles: Vec<TileId> = (0..4).map(TileId).collect();
    g.tile_buildings[tiles[0].index()] = Some(TileBuilding::new(P0, TileBuildingKind::Armory));
    g.tile_buildings[tiles[1].index()] = Some(TileBuilding::new(P0, TileBuildingKind::Arcanum));
    g.tile_buildings[tiles[2].index()] = Some(TileBuilding::new(P0, TileBuildingKind::Siegeworks));
    g.tile_buildings[tiles[3].index()] = Some(TileBuilding::new(P0, TileBuildingKind::Tower));

    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(tiles[0]), tile: tiles[0] },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit_at(tiles[0]).unwrap().kind, UnitKind::Knight);
    assert_eq!(g.unit_at(tiles[0]).unwrap().ap, 0);

    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Mage, source: RecruitSource::TileBuilding(tiles[1]), tile: tiles[1] },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit_at(tiles[1]).unwrap().kind, UnitKind::Mage);

    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::BatteringRam, source: RecruitSource::TileBuilding(tiles[2]), tile: tiles[2] },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit_at(tiles[2]).unwrap().kind, UnitKind::BatteringRam);

    // Active Defense Tower auto-fires at adjacent bandit on P0's next turn without garrisoning!
    let nb = g.board.tile(tiles[3]).neighbors[0];
    g.robbers.push(Robber { id: RobberId(99), tile: nb, hp: balance::ROBBER_HP, frozen_through_round: 99 });
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.robber(RobberId(99)).unwrap().hp, balance::ROBBER_HP - balance::TOWER_DAMAGE);
}

#[test]
fn combat_has_no_retaliation_and_orphaned_roads_remain() {
    let mut rng = Rng::new(21);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let mut knight = Unit::new(UnitId(1), P0, UnitKind::Knight, t0);
    knight.ap = 1;
    let enemy = Unit::new(UnitId(2), P1, UnitKind::Knight, t1);
    g.units.push(knight);
    g.units.push(enemy);
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Unit(UnitId(2)) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP);
    assert_eq!(g.unit(UnitId(2)).unwrap().hp, balance::KNIGHT_HP - 2);

    let v0 = g.board.tile(t0).vertices[0];
    let e0 = g.board.tile(t0).edges[0];
    let [a, b] = g.board.edge(e0).vertices;
    let v1 = if a == v0 { b } else { a };
    let e1 = g.board.vertex(v1).edges.iter().copied().find(|&e| e != e0).unwrap();
    g.buildings[v0.index()] = Some(Building::new(P1, BuildingKind::Town));
    g.roads[e0.index()] = Some(Road { owner: P1, hp: 1 });
    g.roads[e1.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });
    g.units[0].ap = 1;
    g.units[0].attacked_this_turn = false;
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Road(e0) }, &mut rng).unwrap();
    assert!(g.road(e0).is_none());
    assert!(g.road(e1).is_some(), "orphaned road segment remains on board");
}

#[test]
fn ram_destroys_castle_for_zero_vp_and_eliminates_final_settlement_for_conquest_win() {
    let mut rng = Rng::new(31);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let v_castle = g.board.tile(t0).vertices[0];
    let v_last_town = g.board.tile(t0).vertices[3];
    let mut castle = Building::new(P1, BuildingKind::City);
    castle.hp = 2;
    let mut town = Building::new(P1, BuildingKind::Town);
    town.hp = 2;
    g.buildings[v_castle.index()] = Some(castle);
    g.buildings[v_last_town.index()] = Some(town);
    let mut ram = Unit::new(UnitId(1), P0, UnitKind::BatteringRam, t0);
    ram.ap = 1;
    g.units.push(ram);

    // Destroying P1's castle gives 0 VP (+1 XP) and triggers Final Stand (+2 HP -> 4 HP) on v_last_town!
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_castle) }, &mut rng).unwrap();
    assert!(g.building(v_castle).is_none());
    assert_eq!(g.points(P0), 0, "no permanent VP for destroying enemy buildings");
    assert_eq!(g.players[0].xp, 1);
    assert_eq!(g.building(v_last_town).unwrap().hp, 2 + balance::FINAL_SETTLEMENT_BONUS_HP);

    // Final Stand reduces Ram's 3 dmg by 1 -> 2 dmg/hit: two hits destroy it and win LastSurvivor!
    g.units[0].ap = 1;
    g.units[0].attacked_this_turn = false;
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_last_town) }, &mut rng).unwrap();
    assert_eq!(g.building(v_last_town).unwrap().hp, 2);
    g.units[0].ap = 1;
    g.units[0].attacked_this_turn = false;
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_last_town) }, &mut rng).unwrap();
    assert!(g.building(v_last_town).is_none());
    assert!(g.is_eliminated(P1));
    assert_eq!(g.phase, Phase::Finished { winner: P0, reason: VictoryReason::LastSurvivor });
}

#[test]
fn villager_repairs_damaged_friendly_building() {
    let mut rng = Rng::new(37);
    let mut g = Game::with_board(&names(2), Board::hexagon(1));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let v0 = g.board.tile(t0).vertices[0];
    let mut b = Building::new(P0, BuildingKind::City);
    b.hp = 2;
    g.buildings[v0.index()] = Some(b);
    let mut vil = Unit::new(UnitId(1), P0, UnitKind::Villager, t0);
    vil.ap = 1;
    g.units.push(vil);
    g.apply(P0, Action::Repair { unit: UnitId(1), target: RepairTarget::Building(v0) }, &mut rng).unwrap();
    assert_eq!(g.building(v0).unwrap().hp, 3);
    assert_eq!(g.unit(UnitId(1)).unwrap().ap, 0);
}

#[test]
fn relics_bank_when_unit_reaches_own_building_and_award_vp() {
    let mut rng = Rng::new(41);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let home_tile = TileId(0);
    let v_home = g.board.tile(home_tile).vertices[0];
    g.buildings[v_home.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    let mid = g
        .board
        .tile(home_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !g.board.tile(t).vertices.contains(&v_home))
        .unwrap();
    let start = g.board.tile(mid).neighbors.iter().copied().find(|&t| t != home_tile).unwrap();
    let mut unit = Unit::new(UnitId(1), P0, UnitKind::Mage, start);
    unit.ap = 2;
    g.units.push(unit);
    g.items.push(Item { tile: mid, kind: Some(ItemKind::Relic), revealed: true, count: 1, last_round: 10 });

    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: mid }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().relics, 1);
    assert_eq!(g.points(P0), 0, "unbanked relic gives 0 VP");
    assert_eq!(g.players[0].xp, 1);

    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: home_tile }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().relics, 0);
    assert_eq!(g.players[0].banked_relics, 1);
    assert_eq!(g.points(P0), balance::RELIC_POINTS);
    assert!(g.events.iter().any(|e| matches!(e.event, Event::RelicBanked { player: P0, count: 1, .. })));
}

#[test]
fn player_xp_upgrades_mage_tree_and_summons_use_mana_and_skip_items() {
    let mut rng = Rng::new(53);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.next_piece_id = 10;
    g.players[0].xp = balance::MAGE_LV2_XP + balance::MAGE_LV3_XP;
    g.players[0].resources.mana = balance::spell_mana_cost(Spell::SummonWolf) + balance::spell_mana_cost(Spell::SummonGiant);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let mut mage = Unit::new(UnitId(1), P0, UnitKind::Mage, t0);
    mage.ap = 2;
    g.units.push(mage);

    g.apply(P0, Action::UpgradeMage { unit: UnitId(1), branch: Some(MageBranch::Summoner) }, &mut rng).unwrap();
    g.apply(P0, Action::UpgradeMage { unit: UnitId(1), branch: None }, &mut rng).unwrap();

    g.apply(P0, Action::CastMageSpell { unit: UnitId(1), spell: Spell::SummonWolf, target: MageSpellTarget::Tile(t1) }, &mut rng)
        .unwrap();
    let wolf_id = g.unit_at(t1).unwrap().id;
    assert_eq!(g.unit(wolf_id).unwrap().kind, UnitKind::Wolf);
    assert_eq!(g.unit(UnitId(1)).unwrap().ap, 1);

    // Wolf skips items!
    g.items.push(Item { tile: t2, kind: Some(ItemKind::IronOre), revealed: false, count: 1, last_round: 10 });
    g.units.iter_mut().find(|u| u.id == wolf_id).unwrap().ap = 2;
    let wolf_step = g.board.tile(t1).neighbors.iter().copied().find(|&t| t == t2).unwrap();
    g.apply(P0, Action::MoveUnit { unit: wolf_id, to: wolf_step }, &mut rng).unwrap();
    assert!(g.item_at(t2).is_some(), "summoned wolf does not collect items");

    // Next turn (no round cooldown!): casting SummonGiant replaces the old Wolf!
    g.units[0].ap = 2;
    g.units[0].cast_this_turn = false;
    g.apply(P0, Action::CastMageSpell { unit: UnitId(1), spell: Spell::SummonGiant, target: MageSpellTarget::Tile(t1) }, &mut rng)
        .unwrap();
    assert!(g.unit(wolf_id).is_none(), "previous summon dismissed");
    assert_eq!(g.unit_at(t1).unwrap().kind, UnitKind::Giant);
}

#[test]
fn global_spells_spend_mana_and_scrolls_cast_free() {
    let (mut g, mut rng) = started_game(61);
    g.players[0].resources = balance::res_mana(2, 2, 2, 2, balance::spell_mana_cost(Spell::Windfall));
    let before_res = g.players[0].resources.total() - g.players[0].resources.mana;
    g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.mana, 0);
    assert!(g.players[0].resources.total() > before_res);
    assert_eq!(g.players[0].xp, 1);

    // Scroll casts Luck for 0 Mana even at 0 Mana!
    let town_v = g
        .buildings
        .iter()
        .position(|b| b.is_some_and(|b| b.owner == P0 && b.kind == BuildingKind::Town))
        .map(|i| VertexId(i as u16))
        .unwrap();
    let tile = g.board.vertex(town_v).tiles[0];
    g.robbers.clear();
    g.players[0].scrolls.push(Spell::Luck);
    let before_luck = g.players[0].resources.total();
    g.apply(P0, Action::CastSpell { spell: Spell::Luck, tiles: vec![tile] }, &mut rng).unwrap();
    assert!(g.players[0].resources.total() > before_luck);
}

#[test]
fn trap_deals_damage_killing_villager_but_sparing_knight() {
    let mut rng = Rng::new(71);
    let mut g = Game::with_board(&names(2), Board::hexagon(1));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let mut knight = Unit::new(UnitId(1), P0, UnitKind::Knight, t0);
    knight.ap = 1;
    let mut vil = Unit::new(UnitId(2), P0, UnitKind::Villager, t2);
    vil.ap = 1;
    g.units.push(knight);
    g.units.push(vil);
    g.items.push(Item { tile: t1, kind: Some(ItemKind::Trap), revealed: false, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP - balance::TRAP_DAMAGE);
    g.items.push(Item { tile: t0, kind: Some(ItemKind::Trap), revealed: false, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: UnitId(2), to: t0 }, &mut rng).unwrap();
    assert!(g.unit(UnitId(2)).is_none(), "2-dmg trap kills 2-HP Villager");
}

#[test]
fn trading_bank_market_blockade_and_forfeit_work() {
    let (mut g, mut rng) = started_game(83);
    g.players[0].resources = balance::res(4, 0, 0, 0);
    let rate = g.bank_rate(P0, Resource::Wood).unwrap();
    assert_eq!(rate, balance::BANK_TRADE_RATE);
    g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.wood, 4 - rate);
    assert_eq!(g.players[0].resources.iron, 1);

    let (give, want) = suggest_offer(&balance::res(4, 0, 0, 0), &balance::res(1, 1, 0, 0));
    assert_eq!((give.wood, want.stone), (1, 1));

    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[1].resources = balance::res(0, 2, 0, 0);
    g.apply(P0, Action::ProposeTrade { to: Some(P1), give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) }, &mut rng)
        .unwrap();
    g.apply(P1, Action::CounterTrade { give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) }, &mut rng).unwrap();
    assert!(matches!(g.trade.as_ref().unwrap().answer(P1), Some(Answer::Counter { .. })));
    g.apply(P0, Action::ConfirmTrade { with: P1 }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.stone, 1);

    let mut k = Unit::new(UnitId(50), P0, UnitKind::Knight, TileId(0));
    k.ap = 1;
    g.units.push(k);
    g.apply(P0, Action::LayBlockade { unit: UnitId(50) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(50)).unwrap().blockade, Some(Blockade::Holding));

    g.apply(P0, Action::Forfeit, &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Finished { winner: P1, reason: VictoryReason::LastSurvivor });
}

#[test]
fn structures_work_for_any_unit() {
    let mut rng = Rng::new(97);
    let mut g = Game::with_board(&names(2), Board::hexagon(1));
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: t1 });
    g.board.tiles[t1.index()].barren = true;
    let mut vil = Unit::new(UnitId(1), P0, UnitKind::Villager, t0);
    vil.ap = 1;
    g.units.push(vil);
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.points(P0), balance::SHRINE_POINTS);
}

#[test]
fn items_and_dropped_relics_expire_after_two_rounds() {
    assert_eq!(balance::ITEM_ROUNDS, 2);

    let (mut g, mut rng) = started_game(101);
    assert_eq!(g.round, 1);
    // Initial items spawned during setup have last_round == 2 (2 full rounds).
    assert!(!g.items.is_empty());
    assert!(g.items.iter().all(|it| it.last_round == 2));

    // Clear robbers so they cannot steal our dropped relic, and pick an adjacent unoccupied item-free pair.
    g.robbers.clear();
    let (t0, t1) = g
        .board
        .tile_ids()
        .find_map(|a| {
            if g.occupied(a) || g.item_at(a).is_some() {
                return None;
            }
            g.board.tile(a).neighbors.iter().copied().find(|&b| !g.occupied(b) && g.item_at(b).is_none()).map(|b| (a, b))
        })
        .expect("pair of free adjacent tiles");

    // Drop a relic by killing a relic-carrying villager on round 1 -> last_round == 1 + 2 = 3.
    let mut carrier = Unit::new(UnitId(100), P1, UnitKind::Villager, t1);
    carrier.hp = 1;
    carrier.relics = 1;
    let mut knight = Unit::new(UnitId(101), P0, UnitKind::Knight, t0);
    knight.ap = balance::KNIGHT_AP;
    g.units.push(carrier);
    g.units.push(knight);
    g.apply(P0, Action::Attack { unit: UnitId(101), target: Target::Unit(UnitId(100)) }, &mut rng).unwrap();
    let dropped = g.item_at(t1).expect("dropped relic appears on tile");
    assert_eq!(dropped.kind, Some(ItemKind::Relic));
    assert!(dropped.revealed);
    assert_eq!(dropped.last_round, 1 + balance::ITEM_ROUNDS);

    // End round 1 and round 2: dropped relic survives through round 2 end, vanishes at round 3 end.
    g.end_round(&mut rng);
    g.round += 1; // round 2
    assert!(g.item_at(t1).is_some_and(|it| it.revealed && it.kind == Some(ItemKind::Relic)));
    g.end_round(&mut rng);
    g.round += 1; // round 3
    assert!(g.item_at(t1).is_some_and(|it| it.revealed && it.kind == Some(ItemKind::Relic)));
    g.end_round(&mut rng);
    assert!(
        g.items.iter().all(|it| !(it.tile == t1 && it.revealed && it.kind == Some(ItemKind::Relic))),
        "dropped relic must expire after ITEM_ROUNDS (2) rounds"
    );
}
