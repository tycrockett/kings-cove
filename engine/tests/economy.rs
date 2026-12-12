use kings_cove_engine::{
    Action, Blockade, Board, Building, BuildingKind, EconomyProjection, Enchantment, Event, Game, InactiveReason,
    ItemKind, Phase, PlayerId, Resource, ResourceDelta, Resources, Rng, Road, Robber, RobberId, Spell, Structure,
    StructureKind, TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, VertexId,
    balance::{self, MapSize, Settings},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

/// Builds a clean 7-tile (radius 1) Playing game with deterministic non-rich,
/// non-barren tiles, zero starting reserves, and no robbers/items.
fn custom_game() -> Game {
    let mut board = Board::hexagon(1);
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
    }
    let mut g = Game::with_board(&names(2), board);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    for p in &mut g.players {
        p.resources = Resources::ZERO;
    }
    g
}

fn place_ring(g: &mut Game, owner: PlayerId, tile: TileId, kinds: [BuildingKind; 6]) {
    let t = g.board.tile(tile).clone();
    for &e in &t.edges {
        g.roads[e.index()] = Some(Road { owner, hp: balance::ROAD_HP });
    }
    for (&v, kind) in t.vertices.iter().zip(kinds) {
        g.buildings[v.index()] = Some(Building::new(owner, kind));
    }
}

fn spawn_unit(g: &mut Game, id: u32, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let uid = UnitId(id);
    g.units.push(Unit::new(uid, owner, kind, tile));
    uid
}

fn place_tile_building(
    g: &mut Game,
    tile: TileId,
    owner: PlayerId,
    kind: TileBuildingKind,
    inactive: Option<InactiveReason>,
) {
    let mut tb = TileBuilding::new(owner, kind);
    tb.inactive = inactive;
    g.tile_buildings[tile.index()] = Some(tb);
}

fn events_since(g: &Game, seq_before: u64) -> Vec<Event> {
    g.events.iter().filter(|e| e.seq > seq_before).map(|e| e.event.clone()).collect()
}

#[test]
fn starting_resources_and_base_yields_match_spec() {
    assert_eq!(balance::STARTING_RESOURCES, balance::res(2, 2, 2, 1));
    assert_eq!(balance::OUTPOST_YIELD, 1);
    assert_eq!(balance::TOWN_YIELD, 2);
    assert_eq!(balance::CITY_YIELD, 3);
    assert_eq!(BuildingKind::Outpost.yield_per_tile(), 1);
    assert_eq!(BuildingKind::Town.yield_per_tile(), 2);
    assert_eq!(BuildingKind::City.yield_per_tile(), 3);
}

#[test]
fn round_one_harvests_all_adjacent_tiles_immediately_after_setup() {
    let mut rng = Rng::new(42);
    let settings = Settings { map_size: MapSize::ExtraSmall, victory_points: 10, ..Settings::default() };
    let mut g = Game::new(&names(2), &settings, &mut rng);

    while matches!(g.phase, Phase::Setup { .. }) {
        let p = g.current;
        let v = g.setup_vertices(p)[0];
        g.apply(p, Action::SetupBuilding(v), &mut rng).unwrap();
        let e = g.setup_edges(p)[0];
        g.apply(p, Action::SetupRoad(e), &mut rng).unwrap();
    }

    assert_eq!(g.phase, Phase::Playing);
    assert_eq!(g.round, 1);
    assert_eq!(g.current, P0);

    // Compute exact expected Round 1 harvest for P0 (starting Town + starting Outpost).
    let mut expected_p0 = balance::STARTING_RESOURCES;
    for (i, b) in g.buildings.iter().enumerate() {
        let Some(b) = b else { continue };
        if b.owner != P0 {
            continue;
        }
        for &tile in &g.board.vertex(VertexId(i as u16)).tiles {
            if g.board.tile(tile).barren || g.robber_at(tile).is_some() {
                continue;
            }
            let res = g.board.tile(tile).resource;
            *expected_p0.get_mut(res) += g.tile_yield_for(P0, tile, b.kind);
        }
    }
    expected_p0.mana += balance::BASE_MANA_INCOME;
    assert_eq!(g.players[0].resources, expected_p0);
    assert!(
        g.players[0].resources.total() > balance::STARTING_RESOURCES.total(),
        "Round 1 must harvest immediately on Turn 1"
    );

    // P1 also harvests immediately on Round 1 when P0 ends turn.
    let proj_p1 = g.economy_projection(P1);
    assert_eq!(g.players[1].resources, balance::STARTING_RESOURCES);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.round, 1);
    assert_eq!(g.current, P1);
    assert_eq!(g.players[1].resources, proj_p1.projected_stockpile);
    assert!(g.players[1].resources.total() > balance::STARTING_RESOURCES.total());
}

#[test]
fn distributed_harvest_collects_all_adjacent_tiles_and_aggregates_per_tile() {
    let mut g = custom_game();
    // Use Summer (normal resource production) to verify exact base aggregation formula.
    g.set_season(kings_cove_engine::Season::Summer, 100);
    let mut rng = Rng::new(7);

    // Pick an interior vertex touching 3 tiles.
    let v_center = g.board.vertices.iter().find(|v| v.tiles.len() == 3).unwrap().id;
    let adj = g.board.vertex(v_center).tiles.clone();
    // Assign distinct resources to the 3 adjacent tiles: Wood, Stone, Food.
    g.board.tiles[adj[0].index()].resource = Resource::Wood;
    g.board.tiles[adj[1].index()].resource = Resource::Stone;
    g.board.tiles[adj[2].index()].resource = Resource::Food;

    // Make one adjacent tile barren on a separate check later; first test all 3 productive.
    // Put a Town on v_center (yields 2 from each of the 3 tiles) and an Outpost on another
    // vertex of adj[0] (yields +1 on adj[0] plus its other adjacent tiles).
    let shared_tile = adj[0];
    let other_v = g
        .board
        .tile(shared_tile)
        .vertices
        .iter()
        .copied()
        .find(|&v| v != v_center && g.board.vertex(v).tiles.len() == 1)
        .or_else(|| g.board.tile(shared_tile).vertices.iter().copied().find(|&v| v != v_center))
        .unwrap();

    // Mark any extra tiles touched by other_v (not in adj) as barren so we isolate exact yields.
    let other_tiles = g.board.vertex(other_v).tiles.clone();
    for t in other_tiles {
        if !adj.contains(&t) {
            g.board.tiles[t.index()].barren = true;
        }
    }

    g.buildings[v_center.index()] = Some(Building::new(P1, BuildingKind::Town));
    g.buildings[other_v.index()] = Some(Building::new(P1, BuildingKind::Outpost));

    // Compute exact expected per-tile amounts.
    let mut expected_tiles: Vec<(TileId, Resource, u32)> = Vec::new();
    for &t in &adj {
        let mut amt = 2; // Town on v_center
        if g.board.vertex(other_v).tiles.contains(&t) {
            amt += 1; // Outpost on other_v
        }
        expected_tiles.push((t, g.board.tile(t).resource, amt));
    }
    expected_tiles.sort_by_key(|(t, _, _)| *t);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let produced: Vec<(TileId, Resource, u32)> = events_since(&g, seq)
        .into_iter()
        .filter_map(|e| match e {
            Event::Produced { player: P1, tile, resource, amount } => Some((tile, resource, amount)),
            _ => None,
        })
        .collect();

    // Single aggregated event per tile, sorted by TileId ascending, barren tiles skipped.
    assert_eq!(produced, expected_tiles);
    let mut expected_total = balance::mana(balance::BASE_MANA_INCOME);
    for (_, r, amt) in expected_tiles {
        *expected_total.get_mut(r) += amt;
    }
    assert_eq!(g.players[1].resources, expected_total);
}

#[test]
fn yield_formula_stacks_rich_ring_and_bounty_with_no_legacy_ring_paid() {
    let mut g = custom_game();
    let mut rng = Rng::new(9);

    // Center tile (6 vertices, 6 edges) of the radius-1 hexagon.
    let center = TileId(0);
    g.board.tiles[center.index()].resource = Resource::Iron;
    g.board.tiles[center.index()].rich = true;
    // Mark all outer tiles barren so P1's harvest comes exclusively from `center`.
    for i in 1..g.board.tiles.len() {
        g.board.tiles[i].barren = true;
    }

    // 1) Rich without ring or bounty: Outpost=1, Town=4, Castle=6.
    assert_eq!(g.tile_yield(center, BuildingKind::Outpost), 1);
    assert_eq!(g.tile_yield(center, BuildingKind::Town), 4);
    assert_eq!(g.tile_yield(center, BuildingKind::City), 6);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Outpost), 1);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Town), 4);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::City), 6);

    // 2) Complete a production ring owned by P1: 1 Castle, 1 Town, 4 Outposts.
    place_ring(
        &mut g,
        P1,
        center,
        [
            BuildingKind::City,
            BuildingKind::Town,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
        ],
    );
    assert_eq!(g.ring_owner(center), Some(P1));

    // P1 gets +RING_PRODUCTION_BONUS per building; P0 does NOT get P1's ring bonus.
    let rb = balance::RING_PRODUCTION_BONUS;
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Outpost), 1 + rb);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Town), 2 * 2 + rb);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::City), 3 * 2 + rb);
    assert_eq!(g.tile_yield_for(P0, center, BuildingKind::City), 3 * 2); // no ring bonus

    // 3) Add Bounty enchantment: `(rich_base + ring_bonus) * 2`.
    g.enchantments.push(Enchantment { tile: center, spell: Spell::Bounty, caster: P1, last_round: 5 });
    let outpost_y = (1 + rb) * balance::BOUNTY_MULTIPLIER;
    let town_y = (4 + rb) * balance::BOUNTY_MULTIPLIER;
    let city_y = (6 + rb) * balance::BOUNTY_MULTIPLIER;
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Outpost), outpost_y);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::Town), town_y);
    assert_eq!(g.tile_yield_for(P1, center, BuildingKind::City), city_y);

    // Expected total across 1 Castle + 1 Town + 4 Outposts.
    let expected_iron = city_y + town_y + 4 * outpost_y;
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    assert_eq!(g.players[1].resources, balance::res_mana(0, 0, 0, expected_iron, balance::BASE_MANA_INCOME));
    assert!(evs.contains(&Event::Produced {
        player: P1,
        tile: center,
        resource: Resource::Iron,
        amount: expected_iron,
    }));
}

#[test]
fn blocking_precedence_robber_over_blockade_over_frost_emits_once_per_tile() {
    let mut g = custom_game();
    let mut rng = Rng::new(13);

    // Pick 3 distinct tiles: t_robber, t_blockade, t_frost; mark all others barren.
    let t_robber = TileId(0);
    let t_blockade = TileId(1);
    let t_frost = TileId(2);
    for i in 3..g.board.tiles.len() {
        g.board.tiles[i].barren = true;
    }

    // Place TWO P1 buildings touching EACH of the 3 tiles to verify single block event per tile.
    for &t in &[t_robber, t_blockade, t_frost] {
        let vs = g.board.tile(t).vertices;
        g.buildings[vs[0].index()] = Some(Building::new(P1, BuildingKind::Town));
        g.buildings[vs[1].index()] = Some(Building::new(P1, BuildingKind::Outpost));
    }

    // t_robber: Robber + Blockade + Frost -> Robber wins.
    g.robbers.push(Robber { id: RobberId(1), tile: t_robber, hp: balance::ROBBER_HP, frozen_through_round: 10 });
    let mut blockader_a = Unit::new(UnitId(10), P0, UnitKind::Knight, t_robber);
    blockader_a.blockade = Some(Blockade::Holding);
    g.units.push(blockader_a);
    g.enchantments.push(Enchantment { tile: t_robber, spell: Spell::Frost, caster: P0, last_round: 10 });

    // t_blockade: Blockade + Frost -> Blockade wins.
    let mut blockader_b = Unit::new(UnitId(11), P0, UnitKind::Knight, t_blockade);
    blockader_b.blockade = Some(Blockade::Holding);
    g.units.push(blockader_b);
    g.enchantments.push(Enchantment { tile: t_blockade, spell: Spell::Frost, caster: P0, last_round: 10 });

    // t_frost: Frost only -> Frost wins.
    g.enchantments.push(Enchantment { tile: t_frost, spell: Spell::Frost, caster: P0, last_round: 10 });

    let proj = g.economy_projection(P1);
    assert_eq!(proj.production.total, balance::mana(balance::BASE_MANA_INCOME));
    assert_eq!(proj.production.tiles.len(), 3);
    assert!(proj.production.tiles.iter().all(|t| t.blocked && t.amount == 0));

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_INCOME));
    assert_eq!(evs.iter().filter(|e| matches!(e, Event::Produced { .. })).count(), 0);

    let blocks: Vec<Event> = evs
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                Event::ProductionBlocked { .. }
                    | Event::ProductionBlockaded { .. }
                    | Event::ProductionStopped { .. }
            )
        })
        .collect();
    assert_eq!(
        blocks,
        vec![
            Event::ProductionBlocked { tile: t_robber },
            Event::ProductionBlockaded { player: P0, tile: t_blockade },
            Event::ProductionStopped { tile: t_frost, spell: Spell::Frost },
        ]
    );
}

#[test]
fn held_neutral_structures_pay_income_and_project_accurately() {
    let mut g = custom_game();
    let mut rng = Rng::new(19);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    let t_mill = TileId(0);
    let t_mine = TileId(1);
    let t_shrine = TileId(2);
    g.structures.push(Structure { kind: StructureKind::LumberMill, tile: t_mill });
    g.structures.push(Structure { kind: StructureKind::Mine, tile: t_mine });
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: t_shrine });

    // Place P1 villagers on each structure and give enough Food to cover their 3 Food upkeep.
    spawn_unit(&mut g, 1, P1, UnitKind::Villager, t_mill);
    spawn_unit(&mut g, 2, P1, UnitKind::Villager, t_mine);
    spawn_unit(&mut g, 3, P1, UnitKind::Villager, t_shrine);
    g.players[1].resources = balance::res(0, 0, 3, 0);

    let proj = g.economy_projection(P1);
    // LumberMill Wood is deterministic (+1 Wood); passive Mana (+1); Mine is listed with resource: None; Shrine omitted.
    assert_eq!(proj.production.total, balance::res_mana(balance::MILL_YIELD, 0, 0, 0, balance::BASE_MANA_INCOME));
    assert_eq!(proj.production.structures.len(), 2);
    assert_eq!(proj.production.structures[0].kind, StructureKind::LumberMill);
    assert_eq!(proj.production.structures[0].resource, Some(Resource::Wood));
    assert_eq!(proj.production.structures[1].kind, StructureKind::Mine);
    assert_eq!(proj.production.structures[1].resource, None);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    // LumberMill paid Wood, Mine paid either Iron or Stone, Shrine paid nothing.
    assert_eq!(g.players[1].resources.wood, balance::MILL_YIELD);
    assert_eq!(g.players[1].resources.food, 0);
    assert_eq!(g.players[1].resources.stone + g.players[1].resources.iron, balance::MINE_YIELD);
    assert_eq!(evs.iter().filter(|e| matches!(e, Event::StructurePaid { .. })).count(), 2);
}

#[test]
fn settlements_and_roads_have_zero_upkeep() {
    let mut g = custom_game();
    let mut rng = Rng::new(23);
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    place_ring(
        &mut g,
        P1,
        TileId(0),
        [
            BuildingKind::Outpost,
            BuildingKind::Town,
            BuildingKind::City,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
        ],
    );

    let proj = g.economy_projection(P1);
    assert_eq!(proj.upkeep.total, Resources::ZERO);
    assert!(proj.projected_inactive_buildings.is_empty());
    assert!(proj.projected_unit_deficits.is_empty());

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);
    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_INCOME));
    assert!(!evs.iter().any(|e| matches!(e, Event::UpkeepPaid { .. })));
}

#[test]
fn special_building_upkeep_handles_unfunded_reactivation_and_no_influence_skip() {
    let mut g = custom_game();
    let mut rng = Rng::new(29);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // Tile 0: Disconnected Armory (NoInfluence) -> MUST pay 0 upkeep and stay NoInfluence.
    place_tile_building(&mut g, TileId(0), P1, TileBuildingKind::Armory, Some(InactiveReason::NoInfluence));
    // Tile 1: Supported Tower (1 Stone upkeep)
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Tower, None);
    // Tile 2: Supported Armory (1 Iron upkeep)
    place_tile_building(&mut g, TileId(2), P1, TileBuildingKind::Armory, None);
    // Tile 3: Supported Siegeworks (1 Wood upkeep)
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Siegeworks, None);
    // Tile 4: Supported Arcanum (1 Food upkeep, 0 Mana upkeep)
    place_tile_building(&mut g, TileId(4), P1, TileBuildingKind::Arcanum, None);

    // Give P1 1 Wood, 3 Stone, 2 Food (0 Iron) and cap Mana at 3 -> Tower (1W,2S) & Arcanum (1S,2F) funded;
    // Armory (1S,1F,1I) & Siegeworks (2W,1S,1I) go Unfunded; Tile 0 (NoInfluence) untouched!
    g.players[1].resources = balance::res_mana(1, 3, 2, 0, balance::BASE_MANA_CAPACITY);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_CAPACITY));
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(2)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.tile_building(TileId(4)).unwrap().inactive, None);

    assert!(evs.contains(&Event::UpkeepPaid { player: P1, resources: balance::res(1, 3, 2, 0) }));
    assert!(evs.contains(&Event::TileBuildingStatusChanged {
        tile: TileId(2),
        owner: P1,
        kind: TileBuildingKind::Armory,
        inactive: Some(InactiveReason::Unfunded),
    }));
    assert!(evs.contains(&Event::TileBuildingStatusChanged {
        tile: TileId(3),
        owner: P1,
        kind: TileBuildingKind::Siegeworks,
        inactive: Some(InactiveReason::Unfunded),
    }));
    assert!(!evs.iter().any(|e| matches!(e, Event::TileBuildingStatusChanged { tile: TileId(0), .. })));

    // Next round: P1 still has 0 material resources -> Tower & Arcanum become Unfunded;
    // Armory & Siegeworks stay Unfunded WITHOUT emitting duplicate status-change events.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let seq2 = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs2 = events_since(&g, seq2);

    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.tile_building(TileId(4)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(
        evs2.iter().filter(|e| matches!(e, Event::TileBuildingStatusChanged { .. })).count(),
        2,
        "only newly-unfunded Tower and Arcanum should emit status change"
    );

    // Next round: give P1 exact combined upkeep (Tower 1W2S + Armory 1S1F1I + Siegeworks 2W1S1I + Arcanum 1S2F) ->
    // all 4 supported Unfunded buildings pay upkeep and reactivate, while Tile 0 (NoInfluence) stays NoInfluence!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let total_upkeep = balance::res(3, 5, 3, 2);
    g.players[1].resources = balance::res_mana(3, 5, 3, 2, balance::BASE_MANA_CAPACITY);
    let seq3 = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs3 = events_since(&g, seq3);

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_CAPACITY));
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(2)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(4)).unwrap().inactive, None);
    assert!(evs3.contains(&Event::UpkeepPaid { player: P1, resources: total_upkeep }));
    assert_eq!(
        evs3.iter().filter(|e| matches!(e, Event::TileBuildingStatusChanged { inactive: None, .. })).count(),
        4
    );
}

#[test]
fn deficit_resolution_follows_deterministic_priority_and_never_underflows() {
    let mut g = custom_game();
    let mut rng = Rng::new(31);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // Step 1 priority: Armories on TileId(1), TileId(3), TileId(5) (each costs 1 Iron).
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(5), P1, TileBuildingKind::Armory, None);

    // Step 2 priority: push UnitId(20) BEFORE UnitId(5) to prove sorting by UnitId ascending!
    let knight_high = spawn_unit(&mut g, 20, P1, UnitKind::Knight, TileId(2));
    let knight_low = spawn_unit(&mut g, 5, P1, UnitKind::Knight, TileId(4));

    // Give 3 Stone, 5 Food, 3 Iron:
    // - Armories 1, 3, 5 take 3 Stone + 3 Food + 3 Iron (2 Food, 0 Iron left).
    // - Knight 5 (lower ID) takes 2 Food (0 Food left), misses Iron -> EquipmentDegraded only.
    // - Knight 20 (higher ID) misses Food AND Iron -> Starving (-1 HP) AND EquipmentDegraded.
    g.players[1].resources = balance::res(0, 3, 5, 3);

    let proj = g.economy_projection(P1);
    assert_eq!(proj.projected_stockpile, balance::mana(balance::BASE_MANA_INCOME));
    assert!(proj.projected_inactive_buildings.is_empty());
    assert_eq!(
        proj.projected_unit_deficits,
        vec![
            (knight_low, vec![UnitDeficit::EquipmentDegraded]),
            (knight_high, vec![UnitDeficit::Starving, UnitDeficit::EquipmentDegraded]),
        ]
    );

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_INCOME));
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(5)).unwrap().inactive, None);

    let u_low = g.unit(knight_low).unwrap();
    assert_eq!(u_low.hp, UnitKind::Knight.max_hp());
    assert!(u_low.equipment_degraded);

    let u_high = g.unit(knight_high).unwrap();
    assert_eq!(u_high.hp, UnitKind::Knight.max_hp() - balance::STARVATION_DAMAGE);
    assert!(u_high.equipment_degraded);

    // Now test building-vs-building TileId ordering when only 2 Stone + 2 Iron available for 3 Armories.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.players[1].resources = balance::res(0, 2, 6, 2);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_INCOME));
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None, "TileId(1) funded first");
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, None, "TileId(3) funded second");
    assert_eq!(
        g.tile_building(TileId(5)).unwrap().inactive,
        Some(InactiveReason::Unfunded),
        "TileId(5) goes unfunded last"
    );
}

#[test]
fn unit_starvation_kills_and_drops_relics_and_degradation_resets_when_funded() {
    let mut g = custom_game();
    let mut rng = Rng::new(37);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // Villager with 1 HP carrying 2 relics -> starves to 0 HP, dies, drops relics!
    let dying_v = spawn_unit(&mut g, 1, P1, UnitKind::Villager, TileId(0));
    if let Some(u) = g.units.iter_mut().find(|u| u.id == dying_v) {
        u.hp = 1;
        u.relics = 2;
    }
    // Mage with full HP -> survives starvation with -1 HP.
    let mage = spawn_unit(&mut g, 2, P1, UnitKind::Mage, TileId(1));
    // BatteringRam with full HP -> suffers Disrepair (-1 HP) and EquipmentDegraded.
    let ram = spawn_unit(&mut g, 3, P1, UnitKind::BatteringRam, TileId(2));

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    // Villager died and dropped 2 revealed relics on TileId(0).
    assert!(g.unit(dying_v).is_none());
    assert!(evs.contains(&Event::UnitUpkeepDeficit {
        unit: dying_v,
        owner: P1,
        deficit: UnitDeficit::Starving,
        damage: balance::STARVATION_DAMAGE,
    }));
    assert!(evs.contains(&Event::UnitDied {
        player: P1,
        unit: dying_v,
        tile: TileId(0),
        kind: UnitKind::Villager,
    }));
    assert!(evs.contains(&Event::RelicDropped { player: P1, tile: TileId(0), count: 2 }));
    assert!(g.items.iter().any(|it| {
        it.tile == TileId(0) && it.kind == Some(ItemKind::Relic) && it.revealed && it.count == 2
    }));

    // Mage took 1 starvation damage.
    assert_eq!(g.unit(mage).unwrap().hp, UnitKind::Mage.max_hp() - balance::STARVATION_DAMAGE);

    // Ram took 1 disrepair damage and is equipment_degraded.
    let r = g.unit(ram).unwrap();
    assert_eq!(r.hp, UnitKind::BatteringRam.max_hp() - balance::DISREPAIR_DAMAGE);
    assert!(r.equipment_degraded);
    assert!(evs.contains(&Event::UnitUpkeepDeficit {
        unit: ram,
        owner: P1,
        deficit: UnitDeficit::Disrepair,
        damage: balance::DISREPAIR_DAMAGE,
    }));
    assert!(evs.contains(&Event::UnitUpkeepDeficit {
        unit: ram,
        owner: P1,
        deficit: UnitDeficit::EquipmentDegraded,
        damage: 0,
    }));

    // Next turn with full funding (Mage 3F + Ram 3W,1I): `equipment_degraded` clears cleanly!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.players[1].resources = balance::res(3, 0, 3, 1);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_INCOME));
    assert!(!g.unit(ram).unwrap().equipment_degraded, "funded turn clears equipment_degraded");
    assert_eq!(g.unit(ram).unwrap().hp, UnitKind::BatteringRam.max_hp() - balance::DISREPAIR_DAMAGE);
}

#[test]
fn reserves_cover_operating_deficit_without_penalties_until_exhausted() {
    let mut g = custom_game();
    let mut rng = Rng::new(41);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // 2 Mages (2 HP each) need 6 Food/turn; P1 produces 0 Food but holds 9 Food reserve.
    let m1 = spawn_unit(&mut g, 1, P1, UnitKind::Mage, TileId(0));
    let m2 = spawn_unit(&mut g, 2, P1, UnitKind::Mage, TileId(1));
    g.players[1].resources = balance::res(0, 0, 9, 0);

    // Turn 1: net_income.food == -6, passive mana +1; reserves (9 Food) cover upkeep (6) -> 3 Food, 1 Mana left.
    let proj1 = g.economy_projection(P1);
    assert_eq!(proj1.net_income, ResourceDelta { wood: 0, stone: 0, food: -6, iron: 0, mana: 1 });
    assert_eq!(proj1.projected_stockpile, balance::res_mana(0, 0, 3, 0, 1));
    assert!(proj1.projected_unit_deficits.is_empty());

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, balance::res_mana(0, 0, 3, 0, 1));
    assert_eq!(g.unit(m1).unwrap().hp, UnitKind::Mage.max_hp());
    assert_eq!(g.unit(m2).unwrap().hp, UnitKind::Mage.max_hp());

    // Turn 2: reserves (3) cover m1 only -> 0 Food left, m2 starves (-1 HP), passive mana reaches 2.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let proj2 = g.economy_projection(P1);
    assert_eq!(proj2.projected_stockpile, balance::mana(2));
    assert_eq!(proj2.projected_unit_deficits, vec![(m2, vec![UnitDeficit::Starving])]);

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, balance::mana(2));
    assert_eq!(g.unit(m1).unwrap().hp, UnitKind::Mage.max_hp());
    assert_eq!(g.unit(m2).unwrap().hp, UnitKind::Mage.max_hp() - balance::STARVATION_DAMAGE);
}

#[test]
fn summoned_units_are_included_in_step_three_after_mortals() {
    let mut g = custom_game();
    let mut rng = Rng::new(43);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    let wolf = spawn_unit(&mut g, 1, P1, UnitKind::Wolf, TileId(0));
    let giant = spawn_unit(&mut g, 2, P1, UnitKind::Giant, TileId(1));
    let villager = spawn_unit(&mut g, 10, P1, UnitKind::Villager, TileId(2));
    g.players[1].resources = balance::res_mana(0, 0, 1, 0, 3);

    let proj = g.economy_projection(P1);
    // Mortal unit comes before summoned units regardless of UnitId!
    let unit_order: Vec<UnitId> = proj.upkeep.units.iter().map(|u| u.unit).collect();
    assert_eq!(unit_order, vec![villager, wolf, giant]);
    assert!(proj.projected_unit_deficits.is_empty());

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, Resources::ZERO);
    assert_eq!(g.unit(wolf).unwrap().hp, UnitKind::Wolf.max_hp());
    assert_eq!(g.unit(giant).unwrap().hp, UnitKind::Giant.max_hp());
}

#[test]
fn economy_projection_matches_actual_begin_turn_execution_bit_for_bit() {
    let mut g = custom_game();
    let mut rng = Rng::new(99);

    // Configure rich / ringed / bountied / blocked / barren tiles + Lumber Mill.
    g.board.tiles[0].resource = Resource::Food;
    g.board.tiles[0].rich = true;
    g.board.tiles[1].resource = Resource::Wood;
    g.board.tiles[2].resource = Resource::Stone;
    g.board.tiles[3].resource = Resource::Iron;
    g.board.tiles[4].barren = true;
    g.board.tiles[5].resource = Resource::Food;
    g.board.tiles[6].resource = Resource::Wood;

    // P1 owns a ring around TileId(0) (1 Castle + 5 Outposts) with Bounty!
    place_ring(
        &mut g,
        P1,
        TileId(0),
        [
            BuildingKind::City,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
            BuildingKind::Outpost,
        ],
    );
    g.enchantments.push(Enchantment { tile: TileId(0), spell: Spell::Bounty, caster: P1, last_round: 10 });

    // Block TileId(1) with a Robber and TileId(2) with Frost.
    g.robbers.push(Robber { id: RobberId(1), tile: TileId(1), hp: balance::ROBBER_HP, frozen_through_round: 10 });
    g.enchantments.push(Enchantment { tile: TileId(2), spell: Spell::Frost, caster: P0, last_round: 10 });

    // Held LumberMill on barren TileId(4) (+1 Wood).
    g.structures.push(Structure { kind: StructureKind::LumberMill, tile: TileId(4) });
    let mill_villager = spawn_unit(&mut g, 50, P1, UnitKind::Villager, TileId(4));

    // Special buildings:
    // - TileId(0): Supported Tower (1 Stone) -> will go Unfunded (0 Stone income, 0 Stone reserve)
    // - TileId(2): Disconnected Armory (NoInfluence) -> skipped!
    // - TileId(3): Supported Armory (1 Iron) -> funded by TileId(3) Iron harvest!
    // - TileId(5): Supported Siegeworks (1 Wood) -> funded by LumberMill + TileId(6)!
    place_tile_building(&mut g, TileId(0), P1, TileBuildingKind::Tower, None);
    place_tile_building(&mut g, TileId(2), P1, TileBuildingKind::Armory, Some(InactiveReason::NoInfluence));
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(5), P1, TileBuildingKind::Siegeworks, None);

    // Extra units added out of UnitId order so sorting is exercised thoroughly.
    // Give tight Iron so higher-ID units suffer EquipmentDegraded while lower-ID units are funded.
    let ram_late = spawn_unit(&mut g, 90, P1, UnitKind::BatteringRam, TileId(5));
    let knight_mid = spawn_unit(&mut g, 30, P1, UnitKind::Knight, TileId(3));
    let knight_early = spawn_unit(&mut g, 10, P1, UnitKind::Knight, TileId(6));
    let knight_extra = spawn_unit(&mut g, 70, P1, UnitKind::Knight, TileId(2));
    // Ensure P1 has zero starting stockpile so everything depends on harvest + upkeep order.
    // TileId(0) Tower (1W,1S) fails Stone; TileId(3) Armory (1F,1I) & TileId(5) Siegeworks (2W,1I) are funded.
    g.players[1].resources = Resources::ZERO;
    let proj: EconomyProjection = g.economy_projection(P1);

    // Sanity check projection internals.
    assert_eq!(proj.stockpile, Resources::ZERO);
    assert!(proj.recurring_trades.is_empty());
    let mut expected_net = ResourceDelta::from_resources(&proj.production.total);
    expected_net.sub_resources(&proj.upkeep.total);
    assert_eq!(proj.net_income, expected_net);
    assert!(proj.projected_inactive_buildings.contains(&TileId(0)));
    // TileId(2) is NoInfluence so it must have supported=false, funded=false, cost=ZERO.
    let disconn = proj.upkeep.buildings.iter().find(|b| b.tile == TileId(2)).unwrap();
    assert!(!disconn.supported);
    assert!(!disconn.funded);
    assert_eq!(disconn.cost, Resources::ZERO);
    // Keep unit ids referenced to confirm all units appear in upkeep.
    for uid in [knight_early, knight_mid, mill_villager, knight_extra, ram_late] {
        assert!(proj.upkeep.units.iter().any(|u| u.unit == uid));
    }

    // Execute actual `begin_turn(P1)`.
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    // 1. Exact stockpile equality!
    assert_eq!(g.players[1].resources, proj.projected_stockpile);

    // 2. Exact produced tiles match!
    let actual_produced: Vec<(TileId, Resource, u32)> = evs
        .iter()
        .filter_map(|e| match *e {
            Event::Produced { player: P1, tile, resource, amount } => Some((tile, resource, amount)),
            _ => None,
        })
        .collect();
    let projected_produced: Vec<(TileId, Resource, u32)> = proj
        .production
        .tiles
        .iter()
        .filter(|t| t.amount > 0)
        .map(|t| (t.tile, t.resource, t.amount))
        .collect();
    assert_eq!(actual_produced, projected_produced);

    // 3. Exact unfunded building list match!
    let actual_unfunded: Vec<TileId> = g
        .tile_buildings
        .iter()
        .enumerate()
        .filter_map(|(i, tb)| {
            tb.filter(|tb| tb.owner == P1 && tb.inactive == Some(InactiveReason::Unfunded))
                .map(|_| TileId(i as u16))
        })
        .collect();
    assert_eq!(actual_unfunded, proj.projected_inactive_buildings);
    assert_eq!(g.tile_building(TileId(2)).unwrap().inactive, Some(InactiveReason::NoInfluence));

    // 4. Exact unit deficit events match (in exact deterministic UnitId order)!
    let mut actual_deficits: Vec<(UnitId, Vec<UnitDeficit>)> = Vec::new();
    for e in &evs {
        if let Event::UnitUpkeepDeficit { unit, owner: P1, deficit, .. } = *e {
            if let Some(last) = actual_deficits.last_mut().filter(|(u, _)| *u == unit) {
                last.1.push(deficit);
            } else {
                actual_deficits.push((unit, vec![deficit]));
            }
        }
    }
    assert_eq!(actual_deficits, proj.projected_unit_deficits);
}

#[test]
fn unfunded_building_decays_after_grace_turns_resets_when_funded_and_collapses_at_zero_hp() {
    let mut g = custom_game();
    let mut rng = Rng::new(71);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // Supported Armory on TileId(1) (upkeep 1F, 1I, 4 HP) + NoInfluence Armory on TileId(2).
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(2), P1, TileBuildingKind::Armory, Some(InactiveReason::NoInfluence));
    // Attach a Knight recruited from TileId(1) so collapse orphans it cleanly.
    let mut knight = Unit::new(UnitId(1), P1, UnitKind::Knight, TileId(3));
    knight.recruit_origin = Some(kings_cove_engine::RecruitOrigin::TileBuilding(TileId(1)));
    g.units.push(knight);

    let advance_to_p1 = |g: &mut Game, rng: &mut Rng| {
        if g.current == P1 {
            g.apply(P1, Action::EndTurn, rng).unwrap();
        }
        let seq = g.event_seq;
        g.apply(P0, Action::EndTurn, rng).unwrap();
        events_since(g, seq)
    };

    // Grace turns 1 & 2: Armory turns Unfunded with 0 HP damage.
    for turn in 1..=balance::BUILDING_UNFUNDED_GRACE_TURNS {
        // Keep Knight fed so it stays alive while Armory misses Iron.
        g.players[1].resources = balance::res(0, 0, 10, 0);
        let evs = advance_to_p1(&mut g, &mut rng);
        let tb = g.tile_building(TileId(1)).unwrap();
        assert_eq!(tb.inactive, Some(InactiveReason::Unfunded));
        assert_eq!(tb.unfunded_turns, turn);
        assert_eq!(tb.hp, balance::TILE_BUILDING_HP, "no decay during grace turn {turn}");
        assert!(!evs.iter().any(|e| matches!(e, Event::TileBuildingDecayed { .. })));
    }

    // Turn 3 unfunded (past grace): Armory takes -1 HP decay!
    g.players[1].resources = balance::res(0, 0, 10, 0);
    let evs = advance_to_p1(&mut g, &mut rng);
    let tb = g.tile_building(TileId(1)).unwrap();
    assert_eq!(tb.unfunded_turns, balance::BUILDING_UNFUNDED_GRACE_TURNS + 1);
    assert_eq!(tb.hp, balance::TILE_BUILDING_HP - balance::BUILDING_DECAY_DAMAGE);
    assert!(evs.contains(&Event::TileBuildingDecayed {
        tile: TileId(1),
        owner: P1,
        kind: TileBuildingKind::Armory,
        damage: balance::BUILDING_DECAY_DAMAGE,
        destroyed: false,
    }));

    // Funding on the next turn reactivates Armory (1S,1F,1I) and resets unfunded_turns to 0 (no decay).
    g.players[1].resources = balance::res(0, 1, 10, 3);
    let evs = advance_to_p1(&mut g, &mut rng);
    let tb = g.tile_building(TileId(1)).unwrap();
    assert_eq!(tb.inactive, None);
    assert_eq!(tb.unfunded_turns, 0);
    assert_eq!(tb.hp, balance::TILE_BUILDING_HP - balance::BUILDING_DECAY_DAMAGE);
    assert!(!evs.iter().any(|e| matches!(e, Event::TileBuildingDecayed { .. })));

    // Going unfunded again starts a fresh grace window, then decays remaining 3 HP to 0 -> collapses!
    for _ in 0..balance::BUILDING_UNFUNDED_GRACE_TURNS {
        g.players[1].resources = balance::res(0, 0, 10, 0);
        advance_to_p1(&mut g, &mut rng);
    }
    assert_eq!(g.tile_building(TileId(1)).unwrap().hp, 3);
    for expected_hp in [2, 1] {
        g.players[1].resources = balance::res(0, 0, 10, 0);
        advance_to_p1(&mut g, &mut rng);
        assert_eq!(g.tile_building(TileId(1)).unwrap().hp, expected_hp);
    }
    g.players[1].resources = balance::res(0, 0, 10, 0);
    let evs = advance_to_p1(&mut g, &mut rng);
    assert!(g.tile_building(TileId(1)).is_none(), "building collapses at 0 HP");
    assert!(evs.contains(&Event::TileBuildingDecayed {
        tile: TileId(1),
        owner: P1,
        kind: TileBuildingKind::Armory,
        damage: balance::BUILDING_DECAY_DAMAGE,
        destroyed: true,
    }));
    assert_eq!(
        g.unit(UnitId(1)).unwrap().recruit_origin,
        Some(kings_cove_engine::RecruitOrigin::Orphaned),
        "units recruited from collapsed building are orphaned"
    );

    // NoInfluence building never decays from upkeep.
    let no_inf = g.tile_building(TileId(2)).unwrap();
    assert_eq!(no_inf.hp, balance::TILE_BUILDING_HP);
    assert_eq!(no_inf.unfunded_turns, 0);
}
