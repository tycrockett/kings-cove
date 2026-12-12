use kings_cove_engine::{
    Action, Board, Building, BuildingKind, EdgeId, Event, Game, InactiveReason, Phase, PlayerId, Resource, Resources,
    Rng, Road, Robber, RobberId, RuleError, Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TileId,
    Unit, UnitId, UnitKind, VertexId,
    balance::{self, MapShape, MapSize},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

fn blank_playing_game(board: Board) -> Game {
    let mut g = Game::with_board(&names(2), board);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.victory_points = 50;
    for p in &mut g.players {
        p.resources = balance::res(50, 50, 50, 50);
    }
    g
}

fn lattice_dist_sq_4(board: &Board, v: VertexId, t: TileId) -> i32 {
    let vert = board.vertex(v);
    let (cx, cy) = board.tile_center(t);
    let dx = vert.x - cx;
    let dy = vert.y - cy;
    3 * dx * dx + dy * dy
}

fn place_building(g: &mut Game, owner: PlayerId, v: VertexId, kind: BuildingKind) {
    g.buildings[v.index()] = Some(Building { owner, kind, hp: kind.max_hp() });
}

fn place_road(g: &mut Game, owner: PlayerId, e: EdgeId) {
    g.roads[e.index()] = Some(Road { owner, hp: balance::ROAD_HP });
}

fn place_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut unit = Unit::new(id, owner, kind, tile, g.round);
    unit.ap = kind.max_ap();
    g.units.push(unit);
    id
}

fn find_deep_interior_vertex(board: &Board) -> VertexId {
    board
        .vertices
        .iter()
        .find(|v| {
            v.tiles.len() == 3
                && board.vertex_neighbors(v.id).count() == 3
                && board.vertex_neighbors(v.id).all(|n| board.vertex(n).tiles.len() == 3)
        })
        .expect("deep interior vertex exists")
        .id
}

fn find_edge_between(board: &Board, a: VertexId, b: VertexId) -> Option<EdgeId> {
    board.vertex(a).edges.iter().copied().find(|&e| {
        let [u, v] = board.edge(e).vertices;
        (u == a && v == b) || (u == b && v == a)
    })
}

fn destroy_building_with_ram(g: &mut Game, attacker: PlayerId, target_v: VertexId, rng: &mut Rng) {
    let adj_tile = g.board.vertex(target_v).tiles[0];
    let ram = place_unit(g, attacker, UnitKind::BatteringRam, adj_tile);
    g.current = attacker;
    while g.building(target_v).is_some() {
        g.units.iter_mut().find(|u| u.id == ram).unwrap().ap = UnitKind::BatteringRam.max_ap();
        g.apply(attacker, Action::Attack { unit: ram, target: Target::Building(target_v) }, rng)
            .expect("ram attack destroys building");
    }
    g.units.retain(|u| u.id != ram);
}

#[test]
fn territory_balance_constants_match_spec() {
    assert_eq!(balance::ROAD_HP, 2);
    assert_eq!(balance::OUTPOST_HP, 3);
    assert_eq!(balance::TOWN_HP, 5);
    assert_eq!(balance::CITY_HP, 7);
    assert_eq!(balance::TILE_BUILDING_HP, 4);

    assert_eq!(balance::ROAD_COST, balance::res(2, 2, 0, 0));
    assert_eq!(balance::OUTPOST_COST, balance::res(3, 3, 2, 0));
    assert_eq!(balance::TOWN_UPGRADE_COST, balance::res(2, 4, 4, 2));
    assert_eq!(balance::CITY_UPGRADE_COST, balance::res(2, 6, 5, 5));
    assert_eq!(balance::CASTLE_UPGRADE_COST, balance::res(2, 6, 5, 5));

    assert_eq!(balance::TOWER_COST, balance::res(3, 4, 0, 1));
    assert_eq!(balance::ARMORY_COST, balance::res(2, 3, 0, 3));
    assert_eq!(balance::ARCANUM_COST, balance::res(3, 3, 2, 3));
    assert_eq!(balance::SIEGEWORKS_COST, balance::res(5, 3, 0, 3));
}

#[test]
fn outpost_town_castle_influence_geometry_interior_and_coastal() {
    let board = Board::hexagon(3);
    let interior_v = find_deep_interior_vertex(&board);
    let coastal_v = board.vertices.iter().find(|v| v.tiles.len() == 1).expect("coastal vertex").id;

    let mut g = blank_playing_game(board);

    // Outpost has 0 tiles of influence.
    place_building(&mut g, P0, interior_v, BuildingKind::Outpost);
    assert!(g.settlement_influence(interior_v).is_empty());
    assert!(g.tile_building_zone(P0).is_empty());

    // Town has exact 3 adjacent tiles at distance 1R (3*dx^2 + dy^2 == 4).
    place_building(&mut g, P0, interior_v, BuildingKind::Town);
    let town_tiles = g.board.town_influence_tiles(interior_v);
    assert_eq!(town_tiles.len(), 3);
    assert_eq!(g.settlement_influence(interior_v), town_tiles);
    for &t in &town_tiles {
        assert_eq!(lattice_dist_sq_4(&g.board, interior_v, t), 4, "town tile must be at 1R");
    }

    // Castle has exact 6 nearby tiles: 3 inner at 1R + 3 outer at 2R (3*dx^2 + dy^2 == 16).
    place_building(&mut g, P0, interior_v, BuildingKind::City);
    let castle_tiles = g.board.castle_influence_tiles(interior_v);
    assert_eq!(castle_tiles.len(), 6);
    assert_eq!(g.settlement_influence(interior_v), castle_tiles);
    let inner_count = castle_tiles.iter().filter(|&&t| lattice_dist_sq_4(&g.board, interior_v, t) == 4).count();
    let outer_count = castle_tiles.iter().filter(|&&t| lattice_dist_sq_4(&g.board, interior_v, t) == 16).count();
    assert_eq!(inner_count, 3);
    assert_eq!(outer_count, 3);
    for &t in &town_tiles {
        assert!(castle_tiles.contains(&t), "castle influence is a superset of town influence");
    }

    // Coastal vertex has fewer tiles, all sorted/deduped and within 1R / 2R.
    let coastal_town = g.board.town_influence_tiles(coastal_v);
    let coastal_castle = g.board.castle_influence_tiles(coastal_v);
    assert_eq!(coastal_town.len(), 1);
    assert!(coastal_castle.len() >= coastal_town.len() && coastal_castle.len() <= 6);
    for &t in &coastal_castle {
        let d2_4 = lattice_dist_sq_4(&g.board, coastal_v, t);
        assert!(d2_4 == 4 || d2_4 == 16, "coastal castle tile must be at 1R or 2R");
    }

    // Out-of-bounds vertex and empty vertex return empty Vec safely.
    assert!(g.board.town_influence_tiles(VertexId(9999)).is_empty());
    assert!(g.board.castle_influence_tiles(VertexId(9999)).is_empty());
    assert!(g.settlement_influence(coastal_v).is_empty());
}

#[test]
fn influence_geometry_wild_maps_and_local_unlock_tier_equivalence() {
    for (seed, shape) in [(11, MapShape::Classic), (23, MapShape::Wild), (41, MapShape::Wild)] {
        let mut rng = Rng::new(seed);
        let board = Board::generate(MapSize::ExtraSmall, shape, &mut rng);

        for vertex in &board.vertices {
            let v = vertex.id;
            let town = board.town_influence_tiles(v);
            let castle = board.castle_influence_tiles(v);

            // Sorted and deduplicated.
            assert!(town.windows(2).all(|w| w[0] < w[1]));
            assert!(castle.windows(2).all(|w| w[0] < w[1]));

            // Exact lattice distance invariants + land contiguity.
            for &t in &town {
                assert_eq!(lattice_dist_sq_4(&board, v, t), 4);
            }
            for &t in &castle {
                let d2_4 = lattice_dist_sq_4(&board, v, t);
                assert!(d2_4 == 4 || d2_4 == 16);
                if d2_4 == 16 {
                    assert!(
                        town.iter().any(|&inner| board.are_adjacent(inner, t)),
                        "outer castle tile must be land-contiguous with an inner tile on {shape:?}"
                    );
                }
            }

            // Verify local_unlock_tier matches town_influence_tiles / castle_influence_tiles on every tile.
            let mut g_town = blank_playing_game(board.clone());
            place_building(&mut g_town, P0, v, BuildingKind::Town);
            for t in board.tile_ids() {
                let expected = town.contains(&t).then_some(BuildingKind::Town);
                assert_eq!(g_town.local_unlock_tier(P0, t), expected);
            }

            let mut g_castle = blank_playing_game(board.clone());
            place_building(&mut g_castle, P0, v, BuildingKind::City);
            for t in board.tile_ids() {
                let expected = castle.contains(&t).then_some(BuildingKind::City);
                assert_eq!(g_castle.local_unlock_tier(P0, t), expected);
            }
        }
    }
}

#[test]
fn town_locally_unlocks_town_tier_only_without_castle() {
    let mut rng = Rng::new(1);
    let board = Board::hexagon(3);
    let v = find_deep_interior_vertex(&board);
    let mut g = blank_playing_game(board);

    // Outpost cannot unlock any special buildings.
    place_building(&mut g, P0, v, BuildingKind::Outpost);
    let adj_tile = g.board.town_influence_tiles(v)[0];
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, adj_tile),
        Err(RuleError::LocalUnlockRequired)
    );
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Tower, adj_tile),
        Err(RuleError::LocalUnlockRequired)
    );

    // Town unlocks Armory & Tower on its 3 adjacent tiles without needing a Castle anywhere.
    place_building(&mut g, P0, v, BuildingKind::Town);
    let town_tiles = g.board.town_influence_tiles(v);
    let outer_tile = g
        .board
        .castle_influence_tiles(v)
        .into_iter()
        .find(|t| !town_tiles.contains(t))
        .expect("outer tile at 2R");

    assert!(!g.has_city(P0));
    assert_eq!(g.tile_building_zone_for(P0, TileBuildingKind::Armory), town_tiles);
    assert_eq!(g.tile_building_zone_for(P0, TileBuildingKind::Tower), town_tiles);
    assert!(g.tile_building_zone_for(P0, TileBuildingKind::Arcanum).is_empty());
    assert!(g.tile_building_zone_for(P0, TileBuildingKind::Siegeworks).is_empty());

    // Town CAN build Armory and Tower on its 3 tiles.
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: town_tiles[0] }, &mut rng)
        .expect("town builds armory locally without castle");
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Tower, tile: town_tiles[1] }, &mut rng)
        .expect("town builds tower locally without castle");

    // Town CANNOT build Castle-tier buildings (Arcanum / Siegeworks) on its remaining tile.
    assert_eq!(
        g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: town_tiles[2] }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );
    assert_eq!(
        g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Siegeworks, tile: town_tiles[2] }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );

    // Town CANNOT build even Town-tier buildings on outer (2R) tiles.
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, outer_tile),
        Err(RuleError::LocalUnlockRequired)
    );
}

#[test]
fn distant_castle_does_not_unlock_town_tiles_globally() {
    let mut rng = Rng::new(2);
    let board = Board::hexagon(3);
    let castle_v = find_deep_interior_vertex(&board);
    let castle_tiles = board.castle_influence_tiles(castle_v);
    // Pick a Town vertex whose 3 tiles are completely disjoint from the Castle's 6 tiles.
    let town_v = board
        .vertices
        .iter()
        .find(|v| {
            v.tiles.len() == 3 && v.tiles.iter().all(|t| !castle_tiles.contains(t))
        })
        .expect("disjoint town vertex")
        .id;
    let town_tiles = board.town_influence_tiles(town_v);

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, castle_v, BuildingKind::City);
    place_building(&mut g, P0, town_v, BuildingKind::Town);

    // Castle unlocks Arcanum & Siegeworks on BOTH inner (1R) and outer (2R) Castle tiles.
    let castle_inner = g.board.town_influence_tiles(castle_v)[0];
    let castle_outer = castle_tiles.iter().copied().find(|t| !g.board.town_influence_tiles(castle_v).contains(t)).unwrap();
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: castle_inner }, &mut rng)
        .expect("castle unlocks arcanum on inner tile");
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Siegeworks, tile: castle_outer }, &mut rng)
        .expect("castle unlocks siegeworks on outer 2R tile");

    // Distant Castle does NOT unlock Arcanum/Siegeworks on the Town's tiles!
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Arcanum, town_tiles[0]),
        Err(RuleError::LocalUnlockRequired)
    );
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Siegeworks, town_tiles[0]),
        Err(RuleError::LocalUnlockRequired)
    );

    // Zone queries reflect exact local tiers.
    let mut expected_town_tier = castle_tiles.clone();
    expected_town_tier.extend_from_slice(&town_tiles);
    expected_town_tier.sort();
    expected_town_tier.dedup();
    assert_eq!(g.tile_building_zone(P0), expected_town_tier);
    assert_eq!(g.tile_building_zone_for(P0, TileBuildingKind::Armory), expected_town_tier);
    assert_eq!(g.tile_building_zone_for(P0, TileBuildingKind::Arcanum), castle_tiles);

    // tile_building_spots excludes occupied tiles (castle_inner & castle_outer).
    let arcanum_spots = g.tile_building_spots(P0, TileBuildingKind::Arcanum);
    assert_eq!(arcanum_spots.len(), 4);
    assert!(!arcanum_spots.contains(&castle_inner));
    assert!(!arcanum_spots.contains(&castle_outer));
    assert!(g.has_tile_building_spot(P0, TileBuildingKind::Arcanum));
}

#[test]
fn placement_blockers_barren_structure_robber_units_and_funds() {
    let mut rng = Rng::new(3);
    let mut board = Board::hexagon(2);
    let v = find_deep_interior_vertex(&board);
    let tiles = board.town_influence_tiles(v);
    board.tiles[tiles[0].index()].barren = true;
    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, v, BuildingKind::City);

    // Out-of-bounds tile.
    assert_eq!(g.can_build_tile_building(P0, TileBuildingKind::Armory, TileId(999)), Err(RuleError::InvalidTarget));

    // Barren tile.
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, tiles[0]),
        Err(RuleError::InvalidTileBuildingSpot)
    );

    // Neutral structure on tile.
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: tiles[1] });
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, tiles[1]),
        Err(RuleError::InvalidTileBuildingSpot)
    );

    // Robber blocks placement.
    g.robbers.push(Robber { id: RobberId(1), tile: tiles[2], hp: 3, frozen_through_round: 0 });
    assert_eq!(g.can_build_tile_building(P0, TileBuildingKind::Armory, tiles[2]), Err(RuleError::TileOccupied));
    g.robbers.clear();

    // Enemy unit blocks placement.
    let enemy = place_unit(&mut g, P1, UnitKind::Knight, tiles[2]);
    assert_eq!(g.can_build_tile_building(P0, TileBuildingKind::Armory, tiles[2]), Err(RuleError::TileOccupied));
    g.units.retain(|u| u.id != enemy);

    // Insufficient funds checked after local unlock & occupancy.
    g.players[0].resources = Resources::ZERO;
    assert_eq!(g.can_build_tile_building(P0, TileBuildingKind::Armory, tiles[2]), Err(RuleError::CannotAfford));
    g.players[0].resources = balance::res(20, 20, 20, 20);

    // Friendly unit standing on tile DOES allow placement.
    place_unit(&mut g, P0, UnitKind::Villager, tiles[2]);
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: tiles[2] }, &mut rng)
        .expect("friendly unit does not block tile building");
    assert_eq!(g.tile_building(tiles[2]).unwrap().hp, balance::TILE_BUILDING_HP);
}

#[test]
fn overlapping_influence_same_player_and_multi_player_exclusive_placement() {
    let mut rng = Rng::new(4);
    let board = Board::hexagon(2);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let verts = board.tile(center).vertices;
    // Opposite corners of center tile (distance >= 2 so both can be settlements).
    let v0 = verts[0];
    let v2 = verts[2];
    let v4 = verts[4];

    let mut g = blank_playing_game(board);

    // Same-player Town + Castle overlapping on `center` yields Castle tier.
    place_building(&mut g, P0, v0, BuildingKind::Town);
    place_building(&mut g, P0, v2, BuildingKind::City);
    assert_eq!(g.local_unlock_tier(P0, center), Some(BuildingKind::City));
    let summary = g.influence_at(center, P0);
    assert_eq!(summary.tile, center);
    assert_eq!(summary.owner_tiers, vec![(P0, BuildingKind::City)]);
    assert_eq!(summary.unlocked_for_viewer, TileBuildingKind::ALL.to_vec());
    assert_eq!(summary.ring_owner, None);

    // Multi-player overlap: P0 has Town at v0, P1 has Castle at v4.
    g.buildings[v2.index()] = None;
    place_building(&mut g, P1, v4, BuildingKind::City);
    assert_eq!(g.local_unlock_tier(P0, center), Some(BuildingKind::Town));
    assert_eq!(g.local_unlock_tier(P1, center), Some(BuildingKind::City));

    let s0 = g.influence_at(center, P0);
    assert_eq!(s0.owner_tiers, vec![(P0, BuildingKind::Town), (P1, BuildingKind::City)]);
    assert_eq!(s0.unlocked_for_viewer, vec![TileBuildingKind::Armory, TileBuildingKind::Tower]);

    let s1 = g.influence_at(center, P1);
    assert_eq!(s1.owner_tiers, vec![(P0, BuildingKind::Town), (P1, BuildingKind::City)]);
    assert_eq!(s1.unlocked_for_viewer, TileBuildingKind::ALL.to_vec());

    // P0 builds Armory on `center` first.
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: center }, &mut rng).unwrap();
    // P0 cannot place a second building on `center`.
    assert_eq!(
        g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Tower, tile: center }, &mut rng),
        Err(RuleError::TileOccupied)
    );
    // P1 also blocked by exclusive 1-building-per-tile rule.
    g.current = P1;
    assert_eq!(
        g.apply(P1, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: center }, &mut rng),
        Err(RuleError::TileOccupied)
    );
}

#[test]
fn destroying_supporting_town_deactivates_building_and_rebuilding_restores_it() {
    let mut rng = Rng::new(5);
    let board = Board::hexagon(3);
    let v_support = find_deep_interior_vertex(&board);
    let support_tiles = board.town_influence_tiles(v_support);
    let target_tile = support_tiles[0];

    // Give P0 a distant second Town so v_support is not last-settlement-protected.
    let v_far = board
        .vertices
        .iter()
        .find(|v| !board.castle_influence_tiles(v.id).contains(&target_tile))
        .expect("distant vertex")
        .id;

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, v_support, BuildingKind::Town);
    place_building(&mut g, P0, v_far, BuildingKind::Town);

    // P0 builds an Armory on target_tile.
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: target_tile }, &mut rng).unwrap();
    assert_eq!(g.tile_building(target_tile).unwrap().inactive, None);

    // P1 destroys P0's supporting Town at v_support.
    g.events.clear();
    destroy_building_with_ram(&mut g, P1, v_support, &mut rng);

    // Armory stays on the board but transitions to Inactive(NoInfluence).
    let tb = g.tile_building(target_tile).expect("armory remains on board");
    assert_eq!(tb.kind, TileBuildingKind::Armory);
    assert_eq!(tb.inactive, Some(InactiveReason::NoInfluence));
    assert!(g.events.iter().any(|e| {
        e.event
            == Event::TileBuildingStatusChanged {
                tile: target_tile,
                owner: P0,
                kind: TileBuildingKind::Armory,
                inactive: Some(InactiveReason::NoInfluence),
            }
    }));

    // Build an Outpost touching target_tile: Outpost does NOT restore influence.
    g.current = P0;
    let rebuild_v = v_support;
    // Connect rebuild_v to v_far via a road touching rebuild_v, or place a road from an adjacent outpost.
    // Easiest legal path: place a P0 Outpost at a vertex 2 hops away with roads leading to rebuild_v.
    let n1 = g.board.vertex_neighbors(rebuild_v).next().unwrap();
    let n2 = g.board.vertex_neighbors(n1).find(|&n| n != rebuild_v).unwrap();
    let e_a = find_edge_between(&g.board, n2, n1).unwrap();
    let e_b = find_edge_between(&g.board, n1, rebuild_v).unwrap();
    place_building(&mut g, P0, n2, BuildingKind::Outpost);
    place_road(&mut g, P0, e_a);
    place_road(&mut g, P0, e_b);

    g.events.clear();
    g.apply(P0, Action::BuildOutpost(rebuild_v), &mut rng).unwrap();
    assert_eq!(
        g.tile_building(target_tile).unwrap().inactive,
        Some(InactiveReason::NoInfluence),
        "outpost does not restore town influence"
    );

    // Upgrade rebuild_v from Outpost -> Town: Armory immediately reactivates!
    g.events.clear();
    g.apply(P0, Action::UpgradeTown(rebuild_v), &mut rng).unwrap();
    assert_eq!(g.tile_building(target_tile).unwrap().inactive, None);
    assert!(g.events.iter().any(|e| {
        e.event
            == Event::TileBuildingStatusChanged {
                tile: target_tile,
                owner: P0,
                kind: TileBuildingKind::Armory,
                inactive: None,
            }
    }));
}

#[test]
fn castle_loss_deactivates_castle_tier_while_town_keeps_town_tier_active() {
    let mut rng = Rng::new(6);
    let board = Board::hexagon(3);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let verts = board.tile(center).vertices;
    let v_castle = verts[0];
    let v_town = verts[2];
    // Pick a second tile covered by both v_castle (6 tiles) and v_town (3 tiles).
    let town_tiles = board.town_influence_tiles(v_town);
    let castle_tiles = board.castle_influence_tiles(v_castle);
    let shared_other = town_tiles
        .iter()
        .copied()
        .find(|&t| t != center && castle_tiles.contains(&t))
        .expect("second tile shared by town and castle");
    let v_far = board
        .vertices
        .iter()
        .find(|v| {
            !board.castle_influence_tiles(v.id).contains(&center)
                && !board.castle_influence_tiles(v.id).contains(&shared_other)
        })
        .expect("distant vertex")
        .id;

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, v_castle, BuildingKind::City);
    place_building(&mut g, P0, v_town, BuildingKind::Town);
    place_building(&mut g, P0, v_far, BuildingKind::Town);

    // Build Arcanum (Castle-tier) on center, Tower (Town-tier) on shared_other.
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: center }, &mut rng).unwrap();
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Tower, tile: shared_other }, &mut rng).unwrap();

    // Destroy v_castle: Arcanum loses Castle-tier support (only Town remains), Tower stays Active!
    g.events.clear();
    destroy_building_with_ram(&mut g, P1, v_castle, &mut rng);

    assert_eq!(g.tile_building(center).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert_eq!(g.tile_building(shared_other).unwrap().inactive, None);
    assert!(g.events.iter().any(|e| {
        e.event
            == Event::TileBuildingStatusChanged {
                tile: center,
                owner: P0,
                kind: TileBuildingKind::Arcanum,
                inactive: Some(InactiveReason::NoInfluence),
            }
    }));
    assert!(!g.events.iter().any(|e| {
        matches!(e.event, Event::TileBuildingStatusChanged { tile, .. } if tile == shared_other)
    }));

    // Upgrade v_town to Castle: Arcanum immediately reactivates!
    g.current = P0;
    g.events.clear();
    g.apply(P0, Action::UpgradeCity(v_town), &mut rng).unwrap();
    assert_eq!(g.tile_building(center).unwrap().inactive, None);
    assert!(g.events.iter().any(|e| {
        e.event
            == Event::TileBuildingStatusChanged {
                tile: center,
                owner: P0,
                kind: TileBuildingKind::Arcanum,
                inactive: None,
            }
    }));
}

#[test]
fn redundant_second_castle_prevents_inactivity_and_unfunded_is_preserved() {
    let mut rng = Rng::new(7);
    let board = Board::hexagon(3);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let verts = board.tile(center).vertices;
    let v_castle_a = verts[0];
    let v_castle_b = verts[2];
    let v_other = verts[4];

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, v_castle_a, BuildingKind::City);
    place_building(&mut g, P0, v_castle_b, BuildingKind::City);
    place_building(&mut g, P0, v_other, BuildingKind::Outpost);

    // Build Arcanum covered by BOTH Castles.
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: center }, &mut rng).unwrap();

    // Destroying Castle A leaves Arcanum Active due to redundant Castle B.
    g.events.clear();
    destroy_building_with_ram(&mut g, P1, v_castle_a, &mut rng);
    assert_eq!(g.tile_building(center).unwrap().inactive, None);
    assert!(!g.events.iter().any(|e| matches!(e.event, Event::TileBuildingStatusChanged { .. })));

    // Simulate Economy marking Arcanum as Inactive(Unfunded).
    g.tile_buildings[center.index()].as_mut().unwrap().inactive = Some(InactiveReason::Unfunded);

    // Unrelated upgrade triggers reconcile_influence: Unfunded must NOT be overwritten to None!
    g.current = P0;
    g.events.clear();
    g.apply(P0, Action::UpgradeTown(v_other), &mut rng).unwrap();
    assert_eq!(
        g.tile_building(center).unwrap().inactive,
        Some(InactiveReason::Unfunded),
        "reconcile_influence must preserve Unfunded status when influence is still present"
    );
    assert!(!g.events.iter().any(|e| matches!(e.event, Event::TileBuildingStatusChanged { .. })));

    // Destroying the LAST supporting Castle (Castle B) while Unfunded switches status to NoInfluence.
    g.events.clear();
    destroy_building_with_ram(&mut g, P1, v_castle_b, &mut rng);
    assert_eq!(g.tile_building(center).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert!(g.events.iter().any(|e| {
        e.event
            == Event::TileBuildingStatusChanged {
                tile: center,
                owner: P0,
                kind: TileBuildingKind::Arcanum,
                inactive: Some(InactiveReason::NoInfluence),
            }
    }));
}

#[test]
fn production_ring_with_six_outposts_and_no_territory_expansion() {
    let board = Board::hexagon(2);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let t = board.tile(center).clone();

    let mut g = blank_playing_game(board);
    // Complete ring around `center` with 6 Outposts + 6 Roads (no Castle, no Town!).
    for &e in &t.edges {
        place_road(&mut g, P0, e);
    }
    for &v in &t.vertices {
        place_building(&mut g, P0, v, BuildingKind::Outpost);
    }

    assert_eq!(g.ring_owner(center), Some(P0));
    assert_eq!(g.ringed_tiles(P0), vec![center]);
    assert_eq!(g.influence_at(center, P0).ring_owner, Some(P0));

    // Rings do NOT expand territorial influence or unlock special buildings.
    assert!(g.tile_building_zone(P0).is_empty());
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, center),
        Err(RuleError::LocalUnlockRequired)
    );

    // Even with a Castle on one corner of the ringed tile, tile_building_zone is ONLY that Castle's 6 tiles
    // (NOT legacy ringed tile + all 6 of its neighbors = 7 tiles!).
    let castle_v = t.vertices[0];
    place_building(&mut g, P0, castle_v, BuildingKind::City);
    let castle_only = g.board.castle_influence_tiles(castle_v);
    assert_eq!(castle_only.len(), 6);
    assert_eq!(g.tile_building_zone(P0), castle_only);
    // Confirm the opposite neighbor of `center` (not in castle's 6 tiles) is NOT unlocked by the ring.
    let opposite_neighbor = t
        .neighbors
        .iter()
        .copied()
        .find(|nb| !castle_only.contains(nb))
        .expect("ring neighbor outside single castle's 6-tile footprint");
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Armory, opposite_neighbor),
        Err(RuleError::LocalUnlockRequired)
    );
}

#[test]
fn breaking_and_restoring_production_ring() {
    let mut rng = Rng::new(8);
    let board = Board::hexagon(2);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let t = board.tile(center).clone();

    let mut g = blank_playing_game(board);
    for &e in &t.edges {
        place_road(&mut g, P0, e);
    }
    for &v in &t.vertices {
        place_building(&mut g, P0, v, BuildingKind::Outpost);
    }
    assert_eq!(g.ring_owner(center), Some(P0));

    // Destroy one road -> ring breaks immediately.
    let broken_edge = t.edges[0];
    let ram = place_unit(&mut g, P1, UnitKind::BatteringRam, center);
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram, target: Target::Road(broken_edge) }, &mut rng).unwrap();
    assert!(g.road(broken_edge).is_none());
    assert_eq!(g.ring_owner(center), None);
    assert!(g.ringed_tiles(P0).is_empty());

    // Rebuild the broken road -> ring restores immediately.
    g.current = P0;
    g.apply(P0, Action::BuildRoad(broken_edge), &mut rng).unwrap();
    assert_eq!(g.ring_owner(center), Some(P0));

    // Destroy one Outpost -> ring breaks immediately.
    let broken_v = t.vertices[0];
    g.units.retain(|u| u.id != ram);
    destroy_building_with_ram(&mut g, P1, broken_v, &mut rng);
    assert!(g.building(broken_v).is_none());
    assert_eq!(g.ring_owner(center), None);

    // Rebuild Outpost -> ring restores immediately.
    g.current = P0;
    g.apply(P0, Action::BuildOutpost(broken_v), &mut rng).unwrap();
    assert_eq!(g.ring_owner(center), Some(P0));
}

#[test]
fn orphaned_roads_do_not_collapse_and_cannot_expand_until_reconnected() {
    let mut rng = Rng::new(9);
    let board = Board::hexagon(2);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let verts = board.tile(center).vertices;
    let edges = board.tile(center).edges;
    // Walk along edges of center tile: v0 --e0-- v1 --e1-- v2 --e2-- v3 --e3-- v4.
    let (v0, v1, v2, v3, v4) = (verts[0], verts[1], verts[2], verts[3], verts[4]);
    let (e0, e1, e2, e3) = (edges[0], edges[1], edges[2], edges[3]);

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, v0, BuildingKind::Town);
    place_road(&mut g, P0, e0);
    place_road(&mut g, P0, e1);
    place_road(&mut g, P0, e2);

    assert!(g.is_connected_to_settlement(P0, v3));
    assert!(g.can_build_road(P0, e3).is_ok());
    assert!(g.can_build_outpost(P0, v2).is_ok());

    // Enemy destroys e0, severing e1 & e2 from P0's Town at v0.
    let ram = place_unit(&mut g, P1, UnitKind::BatteringRam, center);
    g.current = P1;
    g.events.clear();
    g.apply(P1, Action::Attack { unit: ram, target: Target::Road(e0) }, &mut rng).unwrap();

    // e1 and e2 MUST remain on the board (no supply-line road collapse!).
    assert!(g.road(e0).is_none());
    assert!(g.road(e1).is_some(), "orphaned road e1 must remain on board");
    assert!(g.road(e2).is_some(), "orphaned road e2 must remain on board");

    // Connectivity queries accurately distinguish connected vs orphaned vertices.
    assert!(g.is_connected_to_settlement(P0, v0));
    assert!(!g.is_connected_to_settlement(P0, v1));
    assert!(!g.is_connected_to_settlement(P0, v2));
    assert!(!g.is_connected_to_settlement(P0, v3));
    assert!(!g.is_connected_to_settlement(P0, v4));

    // Cannot expand roads or build outposts from the orphaned fragment!
    g.current = P0;
    assert_eq!(g.can_build_road(P0, e3), Err(RuleError::NotConnected));
    assert_eq!(g.apply(P0, Action::BuildRoad(e3), &mut rng), Err(RuleError::NotConnected));
    assert_eq!(g.can_build_outpost(P0, v1), Err(RuleError::NotConnected));
    assert_eq!(g.can_build_outpost(P0, v2), Err(RuleError::NotConnected));
    assert_eq!(g.can_build_outpost(P0, v3), Err(RuleError::NotConnected));

    // Rebuilding e0 (touching v0's Town) IS legal and reconnects the orphaned fragment!
    g.apply(P0, Action::BuildRoad(e0), &mut rng).expect("can reconnect road from owned settlement");
    assert!(g.is_connected_to_settlement(P0, v3));

    // Expansion from the reconnected fragment now works again!
    g.apply(P0, Action::BuildRoad(e3), &mut rng).expect("reconnected road network allows expansion");
    g.apply(P0, Action::BuildOutpost(v2), &mut rng).expect("reconnected road network allows outpost");
    assert_eq!(g.building(v2).unwrap().kind, BuildingKind::Outpost);
    assert_eq!(g.building(v2).unwrap().hp, balance::OUTPOST_HP);
}

#[test]
fn settlement_nearby_distance_two_rule_preserved() {
    let mut rng = Rng::new(10);
    let board = Board::hexagon(2);
    let center = TileId(board.tiles.iter().position(|t| t.q == 0 && t.r == 0).unwrap() as u16);
    let verts = board.tile(center).vertices;
    let edges = board.tile(center).edges;

    let mut g = blank_playing_game(board);
    place_building(&mut g, P0, verts[0], BuildingKind::Town);
    place_road(&mut g, P0, edges[0]);
    place_road(&mut g, P0, edges[1]);

    // Outpost adjacent to Town is allowed.
    g.apply(P0, Action::BuildOutpost(verts[1]), &mut rng).unwrap();
    // Upgrading that adjacent Outpost to Town is rejected by distance-2 rule.
    assert!(g.settlement_nearby(verts[1]));
    assert_eq!(g.apply(P0, Action::UpgradeTown(verts[1]), &mut rng), Err(RuleError::SettlementTooClose));

    // Outpost at distance 2 (verts[2]) CAN upgrade to Town and then Castle.
    g.apply(P0, Action::BuildOutpost(verts[2]), &mut rng).unwrap();
    assert!(!g.settlement_nearby(verts[2]));
    g.apply(P0, Action::UpgradeTown(verts[2]), &mut rng).unwrap();
    assert_eq!(g.building(verts[2]).unwrap().hp, balance::TOWN_HP);
    g.apply(P0, Action::UpgradeCity(verts[2]), &mut rng).unwrap();
    assert_eq!(g.building(verts[2]).unwrap().hp, balance::CITY_HP);
}

#[test]
fn tile_building_status_changed_emitted_in_ascending_tile_id_order() {
    let mut rng = Rng::new(12);
    let board = Board::hexagon(3);
    let v_castle = find_deep_interior_vertex(&board);
    let castle_tiles = board.castle_influence_tiles(v_castle);
    let v_far = board
        .vertices
        .iter()
        .find(|v| board.castle_influence_tiles(v.id).iter().all(|t| !castle_tiles.contains(t)))
        .expect("distant vertex")
        .id;

    let mut g = blank_playing_game(board);
    // Ensure all tiles are non-barren productive wood.
    for t in &mut g.board.tiles {
        t.barren = false;
        t.resource = Resource::Wood;
    }
    place_building(&mut g, P0, v_castle, BuildingKind::City);
    place_building(&mut g, P0, v_far, BuildingKind::Town);

    // Place special buildings on 3 distinct tiles in reverse TileId order.
    let (t0, t1, t2) = (castle_tiles[0], castle_tiles[2], castle_tiles[5]);
    g.tile_buildings[t2.index()] = Some(TileBuilding {
        owner: P0,
        kind: TileBuildingKind::Arcanum,
        hp: balance::TILE_BUILDING_HP,
        garrisoned: false,
        inactive: None,
    });
    g.tile_buildings[t1.index()] = Some(TileBuilding {
        owner: P0,
        kind: TileBuildingKind::Siegeworks,
        hp: balance::TILE_BUILDING_HP,
        garrisoned: false,
        inactive: None,
    });
    g.tile_buildings[t0.index()] = Some(TileBuilding {
        owner: P0,
        kind: TileBuildingKind::Armory,
        hp: balance::TILE_BUILDING_HP,
        garrisoned: false,
        inactive: None,
    });

    // Destroying v_castle emits TileBuildingStatusChanged strictly in ascending TileId order.
    g.events.clear();
    destroy_building_with_ram(&mut g, P1, v_castle, &mut rng);
    let changed_tiles: Vec<TileId> = g
        .events
        .iter()
        .filter_map(|e| match e.event {
            Event::TileBuildingStatusChanged { tile, inactive: Some(InactiveReason::NoInfluence), .. } => Some(tile),
            _ => None,
        })
        .collect();
    assert_eq!(changed_tiles, vec![t0, t1, t2]);
}
