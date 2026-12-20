use kings_cove_engine::{
    Action, Blockade, Board, Building, BuildingKind, EconomyProjection, Enchantment, Event, Game, InactiveReason,
    Phase, PlayerId, Resource, ResourceDelta, Resources, Rng, Road, Robber, RobberId, Season, Spell,
    Structure, StructureKind, TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, VertexId,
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
    let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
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

    // Compute exact expected Round 1 harvest for P0 (starting Town + starting Outpost),
    // applying Round 1's seasonal production modifier to each resource's total.
    let mut raw_harvest = Resources::ZERO;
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
            *raw_harvest.get_mut(res) += g.tile_yield_for(P0, tile, b.kind);
        }
    }
    let mods = g.seasonal_modifiers();
    let mut expected_p0 = balance::STARTING_RESOURCES;
    for r in Resource::TRADEABLE {
        *expected_p0.get_mut(r) += mods.apply_production(r, raw_harvest.get(r));
    }
    expected_p0.mana += balance::BASE_MANA_INCOME;
    expected_p0.food = expected_p0
        .food
        .saturating_sub(balance::STARTING_VILLAGERS as u32 * balance::unit_upkeep(UnitKind::Villager).food);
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

    // Expected total across 1 Castle + 1 Town + 4 Outposts, clamped to storage_capacity (8 + 2 + 3 = 13).
    let expected_iron = city_y + town_y + 4 * outpost_y;
    let cap = g.storage_capacity(P1);
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    assert_eq!(g.players[1].resources, balance::res_mana(0, 0, 0, expected_iron.min(cap), balance::BASE_MANA_INCOME));
    assert!(evs.contains(&Event::Produced {
        player: P1,
        tile: center,
        resource: Resource::Iron,
        amount: expected_iron,
    }));
    assert!(evs.contains(&Event::StorageClamped {
        player: P1,
        lost: balance::res(0, 0, 0, expected_iron.saturating_sub(cap)),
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
    g.structures.push(Structure { kind: StructureKind::LumberMill, tile: t_mill, owner: Some(P1), capturing: None });
    g.structures.push(Structure { kind: StructureKind::Mine, tile: t_mine, owner: Some(P1), capturing: None });
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: t_shrine, owner: Some(P1), capturing: None });

    // Place P1 villagers on each structure (Villagers have 0 upkeep).
    spawn_unit(&mut g, 1, P1, UnitKind::Villager, t_mill);
    spawn_unit(&mut g, 2, P1, UnitKind::Villager, t_mine);
    spawn_unit(&mut g, 3, P1, UnitKind::Villager, t_shrine);
    g.players[1].resources = Resources::ZERO;

    let proj = g.economy_projection(P1);
    // LumberMill Wood (+1 Wood), passive Mana (+1) + Shrine Mana (+1), and Mine listed with resource: None.
    assert_eq!(
        proj.production.total,
        balance::res_mana(balance::MILL_YIELD, 0, 0, 0, balance::BASE_MANA_INCOME + balance::SHRINE_YIELD)
    );
    assert_eq!(proj.production.structures.len(), 3);
    assert_eq!(proj.production.structures[0].kind, StructureKind::LumberMill);
    assert_eq!(proj.production.structures[0].resource, Some(Resource::Wood));
    assert_eq!(proj.production.structures[1].kind, StructureKind::Mine);
    assert_eq!(proj.production.structures[1].resource, None);
    assert_eq!(proj.production.structures[2].kind, StructureKind::Shrine);
    assert_eq!(proj.production.structures[2].resource, Some(Resource::Mana));

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    // LumberMill paid Wood, Mine paid either Iron or Stone, Shrine paid Mana.
    assert_eq!(g.players[1].resources.wood, balance::MILL_YIELD);
    assert_eq!(g.players[1].resources.food, 0);
    assert_eq!(g.players[1].resources.stone + g.players[1].resources.iron, balance::MINE_YIELD);
    assert_eq!(g.players[1].resources.mana, balance::BASE_MANA_INCOME + balance::SHRINE_YIELD);
    assert_eq!(evs.iter().filter(|e| matches!(e, Event::StructurePaid { .. })).count(), 3);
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
    // Tile 1: Supported ArcheryRange (2W + 2F upkeep)
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::ArcheryRange, None);
    // Tile 2: Supported Armory (2F + 2I upkeep)
    place_tile_building(&mut g, TileId(2), P1, TileBuildingKind::Armory, None);
    // Tile 3: Supported Siegeworks (3W + 1I upkeep)
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Siegeworks, None);
    // Tile 4: Supported Arcanum (2F upkeep, 0 Mana upkeep)
    place_tile_building(&mut g, TileId(4), P1, TileBuildingKind::Arcanum, None);

    // Give P1 2 Wood + 4 Food (0 Stone, 0 Iron) and cap Mana at 3 -> ArcheryRange (2W,2F) & Arcanum (2F) funded;
    // Armory (2F,2I) & Siegeworks (3W,1I) go Unfunded; Tile 0 (NoInfluence) untouched!
    g.players[1].resources = balance::res_mana(2, 0, 4, 0, balance::BASE_MANA_CAPACITY);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    assert_eq!(g.players[1].resources, balance::mana(balance::BASE_MANA_CAPACITY));
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(2)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.tile_building(TileId(4)).unwrap().inactive, None);

    assert!(evs.contains(&Event::UpkeepPaid { player: P1, resources: balance::res(2, 0, 4, 0) }));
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

    // Next round: P1 still has 0 material resources -> ArcheryRange & Arcanum become Unfunded;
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
        "only newly-unfunded ArcheryRange and Arcanum should emit status change"
    );

    // Next round: give P1 exact combined upkeep (ArcheryRange 2W,2F + Armory 2F,2I + Siegeworks 3W,1I + Arcanum 2F = 5W,6F,3I) ->
    // all 4 supported Unfunded buildings pay upkeep and reactivate, while Tile 0 (NoInfluence) stays NoInfluence!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let total_upkeep = balance::res(5, 0, 6, 3);
    g.players[1].resources = balance::res_mana(5, 0, 6, 3, balance::BASE_MANA_CAPACITY);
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

    // Step 1 priority: Armories on TileId(1), TileId(3), TileId(5) (each costs 2F + 2I).
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(5), P1, TileBuildingKind::Armory, None);

    // Attach Knights to Armory 1 and Armory 5 to verify live unsupplied status.
    let k1 = spawn_unit(&mut g, 10, P1, UnitKind::Knight, TileId(2));
    g.units.iter_mut().find(|u| u.id == k1).unwrap().recruit_origin =
        Some(kings_cove_engine::RecruitOrigin::TileBuilding(TileId(1)));
    let k5 = spawn_unit(&mut g, 11, P1, UnitKind::Knight, TileId(4));
    g.units.iter_mut().find(|u| u.id == k5).unwrap().recruit_origin =
        Some(kings_cove_engine::RecruitOrigin::TileBuilding(TileId(5)));

    // Step 2 priority (summoned Mana upkeep): push UnitId(20) BEFORE UnitId(5) to prove sorting by UnitId ascending!
    let wolf_high = spawn_unit(&mut g, 20, P1, UnitKind::Wolf, TileId(6));
    let wolf_low = spawn_unit(&mut g, 5, P1, UnitKind::Wolf, TileId(0));

    // Give 4 Food, 4 Iron, 0 Mana (+1 passive Mana = 1M total):
    // - Armories 1 and 3 take 4F + 4I -> funded; Armory 5 misses -> Unfunded (k5 becomes unsupplied).
    // - Wolf 5 (lower ID) takes 1M -> funded; Wolf 20 (higher ID) misses Mana -> ManaCollapse!
    g.players[1].resources = balance::res(0, 0, 4, 4);

    let proj = g.economy_projection(P1);
    assert_eq!(proj.projected_stockpile, Resources::ZERO);
    assert_eq!(proj.projected_inactive_buildings, vec![TileId(5)]);
    assert_eq!(
        proj.projected_unit_deficits,
        vec![(wolf_high, vec![UnitDeficit::ManaCollapse])]
    );

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();

    assert_eq!(g.players[1].resources, Resources::ZERO);
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None, "TileId(1) funded first");
    assert_eq!(g.tile_building(TileId(3)).unwrap().inactive, None, "TileId(3) funded second");
    assert_eq!(
        g.tile_building(TileId(5)).unwrap().inactive,
        Some(InactiveReason::Unfunded),
        "TileId(5) goes unfunded last"
    );
    assert!(!g.is_unit_unsupplied(g.unit(k1).unwrap()), "funded Armory supplies its Knight");
    assert!(g.is_unit_unsupplied(g.unit(k5).unwrap()), "unfunded Armory makes its Knight unsupplied");
    assert!(g.unit(wolf_low).is_some(), "lower-ID Wolf funded first");
    assert!(g.unit(wolf_high).is_none(), "higher-ID Wolf collapsed from Mana deficit");
}

#[test]
fn spawner_pause_resume_option_b_and_unsupplied_status_lifecycle() {
    let mut g = custom_game();
    let mut rng = Rng::new(37);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Armory, None);
    let knight = spawn_unit(&mut g, 1, P1, UnitKind::Knight, TileId(2));
    g.units.iter_mut().find(|u| u.id == knight).unwrap().recruit_origin =
        Some(kings_cove_engine::RecruitOrigin::TileBuilding(TileId(1)));
    // Give P1 a Town so P1 is active and can pause/resume on its turn.
    let v_p1 = g.board.tile(TileId(1)).vertices[0];
    place_building(&mut g, v_p1, P1, BuildingKind::Town);
    g.players[1].resources = balance::res(0, 0, 6, 6);

    // Advance to P1's turn: Armory pays 2F, 2I -> 4F, 4I left; Knight is supplied.
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources.food, 4);
    assert_eq!(g.players[1].resources.iron, 4);
    assert!(!g.is_unit_unsupplied(g.unit(knight).unwrap()));

    // P1 pauses Armory: immediately Paused, 0 upkeep projected, Knight immediately Unsupplied!
    g.apply(P1, Action::SetTileBuildingPaused { tile: TileId(1), paused: true }, &mut rng).unwrap();
    let tb = g.tile_building(TileId(1)).unwrap();
    assert_eq!(tb.inactive, Some(InactiveReason::Paused));
    assert!(!tb.resume_pending);
    assert!(g.is_unit_unsupplied(g.unit(knight).unwrap()));
    assert_eq!(g.economy_projection(P1).upkeep.total, Resources::ZERO);

    // Next round while Paused: 0 upkeep paid, stays Paused, Knight still Unsupplied.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources.food, 4);
    assert_eq!(g.players[1].resources.iron, 4);
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, Some(InactiveReason::Paused));
    assert!(g.is_unit_unsupplied(g.unit(knight).unwrap()));

    // Option B Resume: queuing resume does NOT reactivate mid-turn (prevents free-upkeep exploit)!
    g.apply(P1, Action::SetTileBuildingPaused { tile: TileId(1), paused: false }, &mut rng).unwrap();
    let tb = g.tile_building(TileId(1)).unwrap();
    assert_eq!(tb.inactive, Some(InactiveReason::Paused), "remains Paused until next turn-start upkeep");
    assert!(tb.resume_pending, "resume queued for next turn start");
    assert!(g.is_unit_unsupplied(g.unit(knight).unwrap()), "still Unsupplied until upkeep is paid");
    assert_eq!(
        g.economy_projection(P1).upkeep.total,
        balance::tile_building_upkeep(TileBuildingKind::Armory),
        "economy projection includes queued resume upkeep"
    );

    // Next turn start: upkeep is paid (2F, 2I), Armory reactivates, Knight is supplied again!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let tb = g.tile_building(TileId(1)).unwrap();
    assert_eq!(tb.inactive, None);
    assert!(!tb.resume_pending);
    assert_eq!(g.players[1].resources.food, 2);
    assert_eq!(g.players[1].resources.iron, 2);
    assert!(!g.is_unit_unsupplied(g.unit(knight).unwrap()));
}

#[test]
fn reserves_cover_operating_deficit_without_penalties_until_exhausted() {
    let mut g = custom_game();
    let mut rng = Rng::new(41);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    // 2 Armories need 4 Food + 4 Iron/turn (2F + 2I each); P1 produces 0 Food/Iron but holds 6F + 6I reserve.
    place_tile_building(&mut g, TileId(0), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(1), P1, TileBuildingKind::Armory, None);
    let k2 = spawn_unit(&mut g, 2, P1, UnitKind::Knight, TileId(2));
    g.units.iter_mut().find(|u| u.id == k2).unwrap().recruit_origin =
        Some(kings_cove_engine::RecruitOrigin::TileBuilding(TileId(1)));
    g.players[1].resources = balance::res(0, 0, 6, 6);

    // Turn 1: net_income = -4F, -4I, +1M; reserves cover upkeep -> 2F, 2I, 1M left.
    let proj1 = g.economy_projection(P1);
    assert_eq!(proj1.net_income, ResourceDelta { wood: 0, stone: 0, food: -4, iron: -4, mana: 1 });
    assert_eq!(proj1.projected_stockpile, balance::res_mana(0, 0, 2, 2, 1));
    assert!(proj1.projected_inactive_buildings.is_empty());

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, balance::res_mana(0, 0, 2, 2, 1));
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, None);
    assert!(!g.is_unit_unsupplied(g.unit(k2).unwrap()));

    // Turn 2: reserves (2F, 2I) cover Armory 0 only -> 0F, 0I left, Armory 1 goes Unfunded and k2 becomes Unsupplied.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let proj2 = g.economy_projection(P1);
    assert_eq!(proj2.projected_stockpile, balance::mana(2));
    assert_eq!(proj2.projected_inactive_buildings, vec![TileId(1)]);

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, balance::mana(2));
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, None);
    assert_eq!(g.tile_building(TileId(1)).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert!(g.is_unit_unsupplied(g.unit(k2).unwrap()));
}

#[test]
fn summoned_units_pay_mana_upkeep_while_mortals_pay_zero() {
    let mut g = custom_game();
    let mut rng = Rng::new(43);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    let wolf = spawn_unit(&mut g, 1, P1, UnitKind::Wolf, TileId(0));
    let giant = spawn_unit(&mut g, 2, P1, UnitKind::Giant, TileId(1));
    let _villager = spawn_unit(&mut g, 10, P1, UnitKind::Villager, TileId(2));
    // Give 0 Food (Villager costs 0!) and 2 Mana (+1 passive = 3M -> pays Wolf 1M + Giant 2M).
    g.players[1].resources = balance::mana(2);

    let proj = g.economy_projection(P1);
    // Only summoned units incur unit upkeep; mortal units cost 0.
    let unit_order: Vec<UnitId> = proj.upkeep.units.iter().map(|u| u.unit).collect();
    assert_eq!(unit_order, vec![wolf, giant]);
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
    g.structures.push(Structure { kind: StructureKind::LumberMill, tile: TileId(4), owner: Some(P1), capturing: None });
    let mill_villager = spawn_unit(&mut g, 50, P1, UnitKind::Villager, TileId(4));

    // Special buildings:
    // - TileId(0): Supported ArcheryRange (2W + 2F)
    // - TileId(2): Disconnected Armory (NoInfluence) -> skipped!
    // - TileId(3): Supported Armory (2F + 2I)
    // - TileId(5): Supported Siegeworks (3W + 1I)
    // - TileId(6): Paused Arcanum (0 upkeep)
    place_tile_building(&mut g, TileId(0), P1, TileBuildingKind::ArcheryRange, None);
    place_tile_building(&mut g, TileId(2), P1, TileBuildingKind::Armory, Some(InactiveReason::NoInfluence));
    place_tile_building(&mut g, TileId(3), P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, TileId(5), P1, TileBuildingKind::Siegeworks, None);
    place_tile_building(&mut g, TileId(6), P1, TileBuildingKind::Arcanum, Some(InactiveReason::Paused));

    // Summoned units added out of UnitId order so sorting is exercised thoroughly.
    let giant_late = spawn_unit(&mut g, 90, P1, UnitKind::Giant, TileId(5));
    let wolf_early = spawn_unit(&mut g, 10, P1, UnitKind::Wolf, TileId(6));
    let _ = mill_villager;
    // Ensure P1 has zero starting stockpile so everything depends on harvest + upkeep order.
    g.players[1].resources = Resources::ZERO;
    let proj: EconomyProjection = g.economy_projection(P1);

    // Sanity check projection internals.
    assert_eq!(proj.stockpile, Resources::ZERO);
    assert!(proj.recurring_trades.is_empty());
    let mut expected_net = ResourceDelta::from_resources(&proj.production.total);
    expected_net.sub_resources(&proj.upkeep.total);
    assert_eq!(proj.net_income, expected_net);
    // TileId(2) is NoInfluence so it must have supported=false, funded=false, cost=ZERO.
    let disconn = proj.upkeep.buildings.iter().find(|b| b.tile == TileId(2)).unwrap();
    assert!(!disconn.supported);
    assert!(!disconn.funded);
    assert_eq!(disconn.cost, Resources::ZERO);
    // Keep summoned unit ids referenced to confirm both appear in upkeep in UnitId order.
    let unit_order: Vec<UnitId> = proj.upkeep.units.iter().map(|u| u.unit).collect();
    assert_eq!(unit_order, vec![wolf_early, giant_late]);

    // Execute actual `begin_turn(P1)`.
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);

    // 1. Exact stockpile equality!
    assert_eq!(g.players[1].resources, proj.projected_stockpile);

    // 2. Exact produced resource totals match (base tiles + structures + seasonal_delta == actual harvest events)!
    let mut actual_produced = Resources::ZERO;
    for e in &evs {
        match *e {
            Event::Produced { player: P1, resource, amount, .. }
            | Event::StructurePaid { player: P1, resource, amount, .. } => {
                *actual_produced.get_mut(resource) += amount;
            }
            _ => {}
        }
    }
    let mut projected_base = Resources::ZERO;
    for t in &proj.production.tiles {
        if !t.blocked && t.amount > 0 {
            *projected_base.get_mut(t.resource) += t.amount;
        }
    }
    for s in &proj.production.structures {
        if let Some(r) = s.resource {
            *projected_base.get_mut(r) += s.amount;
        }
    }
    for r in Resource::TRADEABLE {
        assert_eq!(actual_produced.get(r), proj.production.total.get(r));
        assert_eq!(
            projected_base.get(r) as i32 + proj.production.seasonal_delta.get(r),
            proj.production.total.get(r) as i32
        );
    }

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

fn place_building(g: &mut Game, vertex: VertexId, owner: PlayerId, kind: BuildingKind) {
    g.buildings[vertex.index()] = Some(Building::new(owner, kind));
}

#[test]
fn plains_tiles_are_non_productive_allow_military_buildings_and_block_markets() {
    let mut rng = Rng::new(77);
    let settings = Settings { map_size: MapSize::Medium, ..Settings::default() };
    let mut g = Game::new(&["A".into(), "B".into()], &settings, &mut rng);
    let total = g.board.tiles.len();
    let plains_count = g.board.tiles.iter().filter(|t| t.plains).count();
    let expected = (total * balance::PLAINS_TILE_PCT as usize + 50) / 100;
    assert_eq!(plains_count, expected, "Medium board should have ~25% Plains tiles");
    assert!(g.board.rich_balanced(), "no Plains tile may be rich");
    assert!(g.board.tiles.iter().filter(|t| t.plains).all(|t| !t.rich && !t.is_productive()));

    // Place a Town adjacent to a Plains tile: Plains yields 0, rejects Market, accepts Armory.
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.robbers.clear();
    let plains_tile = g.board.tiles.iter().find(|t| t.plains).expect("plains tile").id;
    let v = g.board.tile(plains_tile).vertices[0];
    g.buildings[v.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.players[0].resources = balance::res(10, 10, 10, 10);

    assert_eq!(g.tile_yield(plains_tile, BuildingKind::Town), 0);
    assert_eq!(g.tile_yield_for(P0, plains_tile, BuildingKind::Town), 0);
    assert_eq!(
        g.can_build_tile_building(P0, TileBuildingKind::Market, plains_tile),
        Err(kings_cove_engine::RuleError::InvalidTileBuildingSpot)
    );
    assert!(g.can_build_tile_building(P0, TileBuildingKind::Armory, plains_tile).is_ok());
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: plains_tile }, &mut rng).unwrap();
    assert_eq!(g.tile_building(plains_tile).unwrap().kind, TileBuildingKind::Armory);
}

#[test]
fn storage_capacity_scales_with_settlements_caps_at_max_and_clamps_turn_surplus() {
    let mut g = custom_game();
    let mut rng = Rng::new(88);
    assert_eq!(g.storage_capacity(P1), balance::BASE_STORAGE_CAPACITY); // 8

    // 1 Town -> 8 + 2 = 10
    let v0 = g.board.tiles[0].vertices[0];
    place_building(&mut g, v0, P1, BuildingKind::Town);
    assert_eq!(g.storage_capacity(P1), 10);

    // 1 Town + 1 Castle -> 8 + 2 + 3 = 13
    let v1 = g.board.tiles[5].vertices[0];
    place_building(&mut g, v1, P1, BuildingKind::City);
    assert_eq!(g.storage_capacity(P1), 13);

    // 4 Castles + 1 Town -> capped at MAX_STORAGE_CAPACITY (18)
    for vi in [6usize, 10, 14] {
        place_building(&mut g, VertexId(vi as u16), P1, BuildingKind::City);
    }
    assert_eq!(g.storage_capacity(P1), balance::MAX_STORAGE_CAPACITY);

    // Overflow after harvest + upkeep clamps to storage_capacity and matches projection bit-for-bit.
    g.players[1].resources = balance::res(25, 0, 0, 0);
    let proj = g.economy_projection(P1);
    assert_eq!(proj.storage_capacity, balance::MAX_STORAGE_CAPACITY);
    assert_eq!(proj.projected_stockpile.wood, balance::MAX_STORAGE_CAPACITY);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let evs = events_since(&g, seq);
    assert_eq!(g.players[1].resources, proj.projected_stockpile);
    assert!(evs.iter().any(|e| matches!(e, Event::StorageClamped { player, .. } if *player == P1)));
}

#[test]
fn winter_settlement_upkeep_locks_cold_recruitment_decays_min_1_hp_and_clears_in_spring() {
    let mut g = custom_game();
    let mut rng = Rng::new(99);
    for t in &mut g.board.tiles {
        t.barren = true;
    }

    let v_town = g.board.tiles[0].vertices[0];
    let v_castle = g.board.tiles[6].vertices[0];
    place_building(&mut g, v_town, P1, BuildingKind::Town);
    place_building(&mut g, v_castle, P1, BuildingKind::City);

    // Outside Winter: 0 settlement upkeep.
    g.set_season(Season::Spring, 6);
    assert_eq!(g.settlement_upkeep_effective(BuildingKind::Town), Resources::ZERO);
    assert_eq!(g.settlement_upkeep_effective(BuildingKind::City), Resources::ZERO);

    // In Winter: Town = 1 Food, Castle = 1 Wood + 1 Food.
    g.set_season(Season::Winter, 10);
    assert_eq!(g.settlement_upkeep_effective(BuildingKind::Town), balance::WINTER_TOWN_UPKEEP);
    assert_eq!(g.settlement_upkeep_effective(BuildingKind::City), balance::WINTER_CASTLE_UPKEEP);

    // Give P1 1 Food, 0 Wood -> Town (lower VertexId) funded, Castle drains 0 Wood & goes cold!
    g.players[1].resources = balance::res(0, 0, 1, 0);
    let proj = g.economy_projection(P1);
    assert_eq!(proj.projected_cold_settlements, vec![v_castle]);

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources, proj.projected_stockpile);
    assert!(!g.building(v_town).unwrap().cold);
    assert!(g.building(v_castle).unwrap().cold);
    assert_eq!(g.building(v_castle).unwrap().hp, BuildingKind::City.max_hp(), "grace turn deals 0 HP damage");

    // Cold Castle does NOT auto-spawn Villagers at end of turn!
    g.players[1].resources = balance::res(0, 0, 6, 0);
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert!(
        !g.units.iter().any(|u| u.owner == P1 && u.recruit_origin == Some(kings_cove_engine::RecruitOrigin::Settlement(v_castle))),
        "cold Castle must not auto-spawn a Villager"
    );
    // Advance back to P1 before Winter decay test.
    g.players[1].resources = Resources::ZERO;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    // Reset winter_unfunded_turns to 1 so the loop below tests decay down to 1 HP cleanly.
    g.buildings[v_castle.index()].as_mut().unwrap().winter_unfunded_turns = 1;

    // Keep starving the Castle past its 1-turn grace period: HP decays -1/turn down to 1 HP minimum (never 0!).
    g.buildings[v_castle.index()].as_mut().unwrap().hp = 2;
    for expected_hp in [1u32, 1] {
        g.apply(P1, Action::EndTurn, &mut rng).unwrap();
        g.players[1].resources = Resources::ZERO;
        g.apply(P0, Action::EndTurn, &mut rng).unwrap();
        assert_eq!(g.building(v_castle).unwrap().hp, expected_hp, "Winter decay clamps at 1 HP min");
        assert!(g.building(v_castle).unwrap().cold);
    }

    // Transitioning out of Winter clears cold & unfunded counter immediately.
    g.set_season(Season::Winter, 1);
    g.apply(P1, Action::EndTurn, &mut rng).unwrap(); // triggers end_round -> Spring
    assert_eq!(g.season.current, Season::Spring);
    assert!(!g.building(v_castle).unwrap().cold);
    assert_eq!(g.building(v_castle).unwrap().winter_unfunded_turns, 0);
}

#[test]
fn winter_bank_trade_limit_and_windfall_tile_cap() {
    let mut g = custom_game();
    let mut rng = Rng::new(101);
    g.current = P0;
    g.set_season(Season::Winter, 6);
    g.players[0].resources = balance::res(20, 0, 0, 0);

    // Execute up to WINTER_BANK_TRADE_LIMIT (2) bank trades in Winter; 3rd is blocked.
    for _ in 0..balance::WINTER_BANK_TRADE_LIMIT {
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Stone }, &mut rng).unwrap();
    }
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Stone }, &mut rng),
        Err(kings_cove_engine::RuleError::WinterTradeLimitReached)
    );

    // Windfall caps to WINDFALL_MAX_TILES (6) highest-yielding tiles (use 19-tile board so >6 tiles are harvested).
    let mut g2 = Game::with_board(&names(2), Board::hexagon(2));
    g2.phase = Phase::Playing;
    g2.round = 2;
    g2.current = P0;
    g2.set_season(Season::Summer, 6);
    for t in &mut g2.board.tiles {
        t.barren = false;
        t.plains = false;
        t.rich = false;
        t.resource = Resource::Wood;
    }
    // Place Towns on spaced vertices touching >6 distinct tiles -> Windfall must harvest at most 6 tiles.
    let mut placed = 0usize;
    for v in 0..g2.board.vertices.len() {
        let vid = VertexId(v as u16);
        if g2.board.vertex(vid).tiles.len() == 3 && !g2.settlement_nearby(vid) {
            place_building(&mut g2, vid, P0, BuildingKind::Town);
            placed += 1;
            if placed == 5 {
                break;
            }
        }
    }
    g2.players[0].resources = balance::mana(balance::spell_mana_cost(Spell::Windfall));
    let seq = g2.event_seq;
    g2.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    let produced_tiles = events_since(&g2, seq)
        .iter()
        .filter(|e| matches!(e, Event::Produced { .. }))
        .count();
    assert_eq!(produced_tiles, balance::WINDFALL_MAX_TILES, "Windfall must cap at top {} tiles", balance::WINDFALL_MAX_TILES);
}
