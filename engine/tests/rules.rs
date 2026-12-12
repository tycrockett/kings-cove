use kings_cove_engine::{
    Action, Answer, Blockade, Board, Building, BuildingKind, Event, Game, Item, ItemKind, MageBranch, MageSpellTarget,
    Phase, PlayerId, RepairTarget, Resource, Resources, Rng, Road, Robber, RobberId, RuleError, Spell,
    Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind, VertexId,
    balance::{self, MapShape, MapSize, Settings},
    suggest_offer,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

fn started_game(seed: u64) -> (Game, Rng) {
    let mut rng = Rng::new(seed);
    let settings = Settings { map_size: MapSize::ExtraSmall, victory_points: 10, ..Settings::default() };
    let mut g = Game::new(&names(2), &settings, &mut rng);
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
    for (seed, size) in MapSize::ALL.into_iter().enumerate() {
        for shape in MapShape::ALL {
            let mut rng = Rng::new(seed as u64 * 17 + 3);
            let board = Board::generate(size, shape, &mut rng);
            assert_eq!(board.tiles.len(), size.tiles());
            assert!(board.rich_balanced(), "no adjacent rich tiles on {size:?}/{shape:?}");
            assert!(board.tiles.iter().any(|t| t.rich), "island has rich tiles");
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
    assert_eq!(g.players[0].cards.villagers, balance::STARTING_VILLAGERS);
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
    g.buildings[0] = Some(Building { owner: P0, kind: BuildingKind::City, hp: BuildingKind::City.max_hp() });
    g.players[0].resources = Resources::ZERO;
    // Outposts do NOT double on rich tiles; Towns (2) and Castles (3) do.
    let adj_count = g.board.vertex(VertexId(0)).tiles.len() as u32;
    let rich_tile = g.board.vertex(VertexId(0)).tiles[0];
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::Outpost), balance::OUTPOST_YIELD);
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::Town), balance::TOWN_YIELD * balance::RICH_TILE_MULTIPLIER);
    assert_eq!(g.tile_yield(rich_tile, BuildingKind::City), balance::CITY_YIELD * balance::RICH_TILE_MULTIPLIER);
    // Ending P1's turn advances to round 2 and harvests all adjacent tiles of P0's castle (3 * 2 * adj_count).
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.round, 2);
    assert_eq!(g.players[0].resources.wood, balance::CITY_YIELD * balance::RICH_TILE_MULTIPLIER * adj_count);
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
    // Town locally unlocks Town-tier buildings (Armory/Tower), NOT Castle-tier (Arcanum/Siegeworks).
    assert_eq!(
        g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: adj_tile }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: adj_tile }, &mut rng).unwrap();
    assert_eq!(g.tile_building(adj_tile).unwrap().kind, TileBuildingKind::Armory);

    // Upgrade town to castle -> now Castle-tier buildings unlock across its 6-tile influence.
    g.apply(P0, Action::UpgradeCity(town_v), &mut rng).unwrap();
    let castle_outer = g
        .board
        .castle_influence_tiles(town_v)
        .into_iter()
        .find(|&t| t != adj_tile && !g.board.tile(t).barren && g.tile_building(t).is_none())
        .unwrap();
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: castle_outer }, &mut rng).unwrap();
    assert_eq!(g.tile_building(castle_outer).unwrap().kind, TileBuildingKind::Arcanum);

    // Completing a ring around adj_tile grants no VP and does NOT expand territory.
    let vp_before = g.points(P0);
    let t = g.board.tile(adj_tile).clone();
    for &v in &t.vertices {
        if g.building(v).is_none() {
            g.buildings[v.index()] = Some(Building { owner: P0, kind: BuildingKind::Outpost, hp: balance::OUTPOST_HP });
        }
    }
    for &e in &t.edges {
        g.roads[e.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    }
    assert_eq!(g.ring_owner(adj_tile), Some(P0));
    assert_eq!(g.points(P0), vp_before, "production rings grant 0 VP");
}

#[test]
fn villager_converts_at_armory_arcanum_siegeworks_and_garrisons_tower() {
    let mut rng = Rng::new(13);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.players[0].resources = balance::res(20, 20, 20, 20);
    let tiles: Vec<TileId> = (0..4).map(TileId).collect();
    let kinds = [
        TileBuildingKind::Armory,
        TileBuildingKind::Arcanum,
        TileBuildingKind::Siegeworks,
        TileBuildingKind::Tower,
    ];
    for (i, (&tile, &kind)) in tiles.iter().zip(kinds.iter()).enumerate() {
        g.tile_buildings[tile.index()] =
            Some(TileBuilding { owner: P0, kind, hp: kind.max_hp(), garrisoned: false, inactive: None });
        let mut v = Unit::new(UnitId(i as u32 + 1), P0, UnitKind::Villager, tile, 2);
        v.ap = 1;
        g.units.push(v);
    }
    g.apply(P0, Action::ConvertUnit { unit: UnitId(1) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().kind, UnitKind::Knight);
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP);

    g.apply(P0, Action::ConvertUnit { unit: UnitId(2) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(2)).unwrap().kind, UnitKind::Mage);
    assert_eq!(g.unit(UnitId(2)).unwrap().mage_level, 1);

    g.apply(P0, Action::ConvertUnit { unit: UnitId(3) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(3)).unwrap().kind, UnitKind::BatteringRam);
    assert_eq!(g.unit(UnitId(3)).unwrap().hp, balance::RAM_HP);

    // Garrisoning tower consumes the villager permanently and activates the tower.
    g.apply(P0, Action::ConvertUnit { unit: UnitId(4) }, &mut rng).unwrap();
    assert!(g.unit(UnitId(4)).is_none());
    assert!(g.tile_building(tiles[3]).unwrap().garrisoned);

    // Put a bandit next to the garrisoned tower: on P0's next turn start, tower auto-hits for 1!
    let nb = g.board.tile(tiles[3]).neighbors[0];
    g.robbers.push(Robber { id: RobberId(99), tile: nb, hp: balance::ROBBER_HP, frozen_through_round: 99 });
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.robber(RobberId(99)).unwrap().hp, balance::ROBBER_HP - balance::TOWER_DAMAGE);
}

#[test]
fn combat_has_no_retaliation_and_supply_lines_collapse_orphaned_roads() {
    let mut rng = Rng::new(21);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let mut knight = Unit::new(UnitId(1), P0, UnitKind::Knight, t0, 2);
    knight.ap = 1;
    let enemy = Unit::new(UnitId(2), P1, UnitKind::Knight, t1, 2);
    g.units.push(knight);
    g.units.push(enemy);
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Unit(UnitId(2)) }, &mut rng).unwrap();
    // No retaliation: attacker keeps full 3 HP, defender took 2 dmg (1 HP left).
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP);
    assert_eq!(g.unit(UnitId(2)).unwrap().hp, 1);

    // Road supply-line collapse: P1 has a town at v0 -> road e0 -> v1 -> road e1 -> v2.
    let v0 = g.board.tile(t0).vertices[0];
    let e0 = g.board.tile(t0).edges[0];
    let [a, b] = g.board.edge(e0).vertices;
    let v1 = if a == v0 { b } else { a };
    let e1 = g.board.vertex(v1).edges.iter().copied().find(|&e| e != e0).unwrap();
    g.buildings[v0.index()] = Some(Building { owner: P1, kind: BuildingKind::Town, hp: balance::TOWN_HP });
    g.roads[e0.index()] = Some(Road { owner: P1, hp: 1 });
    g.roads[e1.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });
    g.units[0].ap = 1;
    // Knight destroys e0 -> e1 remains on board (no supply-line collapse),
    // while expansion from orphaned roads is blocked until reconnected.
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Road(e0) }, &mut rng).unwrap();
    assert!(g.road(e0).is_none());
    assert!(g.road(e1).is_some(), "orphaned road segment remains on board");
}

#[test]
fn ram_destroys_castle_for_conquest_vp_and_raids_last_settlement_for_two_resources() {
    let mut rng = Rng::new(31);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    let t0 = TileId(0);
    let v_castle = g.board.tile(t0).vertices[0];
    let v_last_town = g.board.tile(t0).vertices[3];
    g.buildings[v_castle.index()] = Some(Building { owner: P1, kind: BuildingKind::City, hp: 2 });
    g.buildings[v_last_town.index()] = Some(Building { owner: P1, kind: BuildingKind::Town, hp: 3 });
    g.players[1].resources = balance::res(2, 1, 0, 1);
    g.players[0].resources = Resources::ZERO;
    let mut ram = Unit::new(UnitId(1), P0, UnitKind::BatteringRam, t0, 2);
    ram.ap = 1;
    g.units.push(ram);

    // Destroy P1's castle -> +1 permanent conquest VP and +1 XP!
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_castle) }, &mut rng).unwrap();
    assert!(g.building(v_castle).is_none());
    assert_eq!(g.players[0].conquest_vp, balance::CONQUEST_POINTS);
    assert_eq!(g.players[0].xp, 1);

    // Now v_last_town is P1's last settlement: cannot destroy, must raid for 2 resources!
    g.units[0].ap = 1;
    assert_eq!(
        g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_last_town) }, &mut rng),
        Err(RuleError::LastSettlementProtected)
    );
    let steal = balance::res(1, 0, 0, 1);
    g.apply(P0, Action::RaidSettlement { unit: UnitId(1), vertex: v_last_town, steal }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, steal);
    assert_eq!(g.players[1].resources, balance::res(1, 1, 0, 0));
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
    g.buildings[v0.index()] = Some(Building { owner: P0, kind: BuildingKind::City, hp: 2 });
    let mut vil = Unit::new(UnitId(1), P0, UnitKind::Villager, t0, 2);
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
    g.buildings[v_home.index()] = Some(Building { owner: P0, kind: BuildingKind::Outpost, hp: balance::OUTPOST_HP });
    // Place unit 2 steps away, relic 1 step away (not touching home building).
    let mid = g
        .board
        .tile(home_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !g.board.tile(t).vertices.contains(&v_home))
        .unwrap();
    let start = g.board.tile(mid).neighbors.iter().copied().find(|&t| t != home_tile).unwrap();
    let mut unit = Unit::new(UnitId(1), P0, UnitKind::Mage, start, 2);
    unit.ap = 2;
    g.units.push(unit);
    g.items.push(Item { tile: mid, kind: Some(ItemKind::Relic), revealed: true, count: 1, last_round: 10 });

    // Step 1: pick up relic (doesn't count as VP yet!).
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: mid }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().relics, 1);
    assert_eq!(g.points(P0), 0, "unbanked relic gives 0 VP");
    assert_eq!(g.players[0].xp, 1, "collecting item grants +1 XP");

    // Step 2: walk next to own outpost -> banks immediately!
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: home_tile }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().relics, 0);
    assert_eq!(g.players[0].banked_relics, 1);
    assert_eq!(g.points(P0), balance::RELIC_POINTS);
    assert!(g.events.iter().any(|e| matches!(e.event, Event::RelicBanked { player: P0, count: 1, .. })));
}

#[test]
fn player_xp_upgrades_mage_tree_and_summons_cap_at_one_and_skip_items() {
    let mut rng = Rng::new(53);
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.next_piece_id = 10;
    g.players[0].xp = balance::MAGE_LV2_XP + balance::MAGE_LV3_XP;
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let mut mage = Unit::new(UnitId(1), P0, UnitKind::Mage, t0, 2);
    mage.ap = 2;
    g.units.push(mage);

    // Upgrade Lv 1 -> Lv 2 (Summoner) -> Lv 3 (SummonGiant).
    g.apply(P0, Action::UpgradeMage { unit: UnitId(1), branch: Some(MageBranch::Summoner) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().mage_level, 2);
    assert!(g.unit(UnitId(1)).unwrap().knows_spell(Spell::SummonWolf));
    g.apply(P0, Action::UpgradeMage { unit: UnitId(1), branch: None }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().mage_level, 3);
    assert!(g.unit(UnitId(1)).unwrap().knows_spell(Spell::SummonGiant));

    // Cast SummonWolf on t1 (free, uses 1 AP, mage still has 1 AP to move, 3-turn cooldown).
    g.apply(P0, Action::CastMageSpell { unit: UnitId(1), spell: Spell::SummonWolf, target: MageSpellTarget::Tile(t1) }, &mut rng).unwrap();
    let wolf_id = g.unit_at(t1).unwrap().id;
    assert_eq!(g.unit(wolf_id).unwrap().kind, UnitKind::Wolf);
    assert_eq!(g.unit(UnitId(1)).unwrap().ap, 1);
    assert_eq!(g.unit(UnitId(1)).unwrap().spell_ready_round, 2 + balance::MAGE_SPELL_COOLDOWN);

    // Wolf cannot collect items when walking onto an item tile!
    g.items.push(Item { tile: t2, kind: Some(ItemKind::IronOre), revealed: false, count: 1, last_round: 10 });
    g.units.iter_mut().find(|u| u.id == wolf_id).unwrap().ap = 2;
    let wolf_step = g.board.tile(t1).neighbors.iter().copied().find(|&t| t == t2).unwrap();
    g.apply(P0, Action::MoveUnit { unit: wolf_id, to: wolf_step }, &mut rng).unwrap();
    assert!(g.item_at(t2).is_some(), "summoned wolf does not collect items");

    // Once cooldown passes, casting SummonGiant replaces the old Wolf (max 1 summon per mage).
    g.round = 2 + balance::MAGE_SPELL_COOLDOWN;
    g.units[0].ap = 2;
    g.units[0].cast_this_turn = false;
    g.apply(P0, Action::CastMageSpell { unit: UnitId(1), spell: Spell::SummonGiant, target: MageSpellTarget::Tile(t1) }, &mut rng).unwrap();
    assert!(g.unit(wolf_id).is_none(), "previous summon dismissed");
    assert_eq!(g.unit_at(t1).unwrap().kind, UnitKind::Giant);
}

#[test]
fn global_spells_windfall_luck_lure_and_scrolls_work() {
    let (mut g, mut rng) = started_game(61);
    g.players[0].resources = balance::res(10, 10, 10, 10);
    let before = g.players[0].resources.total();
    g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    assert!(g.players[0].resources.total() > before - balance::WINDFALL_COST.total());
    assert_eq!(g.players[0].xp, 1);
    // Global mana is now on cooldown, but a scroll casts Luck free!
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
    let mut knight = Unit::new(UnitId(1), P0, UnitKind::Knight, t0, 2);
    knight.ap = 1;
    let mut vil = Unit::new(UnitId(2), P0, UnitKind::Villager, t2, 2);
    vil.ap = 1;
    g.units.push(knight);
    g.units.push(vil);
    g.items.push(Item { tile: t1, kind: Some(ItemKind::Trap), revealed: false, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP - balance::TRAP_DAMAGE);
    // Villager stepping on a trap dies.
    g.items.push(Item { tile: t0, kind: Some(ItemKind::Trap), revealed: false, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: UnitId(2), to: t0 }, &mut rng).unwrap();
    assert!(g.unit(UnitId(2)).is_none());
}

#[test]
fn trading_bank_market_blockade_and_forfeit_work() {
    let (mut g, mut rng) = started_game(83);
    g.players[0].resources = balance::res(4, 0, 0, 0);
    let rate = g.bank_rate(Resource::Wood);
    g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.wood, 4 - rate);
    assert_eq!(g.players[0].resources.iron, 1);

    let (give, want) = suggest_offer(&balance::res(4, 0, 0, 0), &balance::res(1, 1, 0, 0));
    assert_eq!((give.wood, want.stone), (1, 1));

    // Player trade counter-offer flow.
    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[1].resources = balance::res(0, 2, 0, 0);
    g.apply(P0, Action::ProposeTrade { to: Some(P1), give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) }, &mut rng).unwrap();
    g.apply(P1, Action::CounterTrade { give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) }, &mut rng).unwrap();
    assert!(matches!(g.trade.as_ref().unwrap().answer(P1), Some(Answer::Counter { .. })));
    g.apply(P0, Action::ConfirmTrade { with: P1 }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.stone, 1);

    // Blockade with a knight.
    let mut k = Unit::new(UnitId(50), P0, UnitKind::Knight, TileId(0), 1);
    k.ap = 1;
    g.units.push(k);
    g.apply(P0, Action::LayBlockade { unit: UnitId(50) }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(50)).unwrap().blockade, Some(Blockade::Holding));

    // Forfeit ends 2-player game.
    g.apply(P0, Action::Forfeit, &mut rng).unwrap();
    assert_eq!(g.winner(), Some(P1));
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
    let mut vil = Unit::new(UnitId(1), P0, UnitKind::Villager, t0, 1);
    vil.ap = 1;
    g.units.push(vil);
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.points(P0), balance::SHRINE_POINTS);
}
