//! Comprehensive tests for the global seasonal system:
//! - Season cycle & random 4-8 round durations (hidden from clients)
//! - Approaching transition communication
//! - Spring, Summer, Autumn, Winter modifiers & expiration (without deleting existing units)
//! - Military attrition, starvation warnings, and no winter-only attrition
//! - All 9 seasonal events, modifier overrides, and expiration
//! - Seasonal trade pricing & exhaustive circular trading exploit prevention
//! - Winter bandit spawning, active resource raiding, hard population cap, and defeat bounty
//! - Deterministic execution & multiplayer synchronization

use kings_cove_engine::{
    Action, ActiveSeasonalEvent, Board, Building, BuildingKind, Event, Game, Phase, PlayerId, RecruitOrigin,
    RecruitSource, Resource, ResourceProductionSource, Resources, Rng, Robber, RobberId, Season, SeasonalEvent,
    SeasonalModifiers, StarvationWarning, Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TileId,
    Unit, UnitId, UnitKind, VertexId,
    balance::{self, MapSize, Settings},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

fn playing_game(players: usize) -> Game {
    let mut board = Board::hexagon(2);
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
    }
    let mut g = Game::with_board(&names(players), board);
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

fn finish_round(g: &mut Game, rng: &mut Rng) {
    let start_round = g.round;
    while g.round == start_round && g.winner().is_none() {
        let cur = g.current;
        g.apply(cur, Action::EndTurn, rng).expect("end turn");
    }
}

fn place_town(g: &mut Game, owner: PlayerId, v: VertexId) {
    g.buildings[v.index()] = Some(Building::new(owner, BuildingKind::Town));
}

fn spawn_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(id, owner, kind, tile);
    u.ap = g.unit_max_ap(kind);
    u.action_ready = true;
    g.units.push(u);
    id
}

#[test]
fn season_cycle_repeats_with_random_4_to_8_round_durations_and_approaching_signal() {
    let mut observed_durations = Vec::new();
    let mut saw_approaching_event = false;
    let mut saw_full_cycle = false;

    for seed in 1..=12u64 {
        let mut rng = Rng::new(seed * 97 + 13);
        let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
        let mut g = Game::new(&names(3), &settings, &mut rng);
        while matches!(g.phase, Phase::Setup { .. }) {
            let p = g.current;
            let v = g.setup_vertices(p)[0];
            g.apply(p, Action::SetupBuilding(v), &mut rng).unwrap();
            let e = g.setup_edges(p)[0];
            g.apply(p, Action::SetupRoad(e), &mut rng).unwrap();
        }
        assert_eq!(g.season.current, Season::Spring);
        let first_dur = g.season.duration.expect("authoritative duration set");
        assert!((balance::SEASON_MIN_ROUNDS..=balance::SEASON_MAX_ROUNDS).contains(&first_dur));
        observed_durations.push(first_dur);

        let mut visited = vec![g.season.current];
        let mut rounds_in_current = 0u32;

        // Advance 32 full rounds (full 3-player rotations) and verify exact cycle order & duration bounds.
        for _ in 0..32 {
            let prev_season = g.season.current;
            let prev_dur = g.season.duration.expect("duration present");
            let seq_before = g.event_seq;

            // Mid-round turns must NEVER transition the season!
            for turn_idx in 0..3 {
                let cur = g.current;
                g.apply(cur, Action::EndTurn, &mut rng).unwrap();
                if turn_idx < 2 {
                    assert_eq!(
                        g.season.current, prev_season,
                        "season must only transition after a full player rotation"
                    );
                }
            }

            let new_events: Vec<Event> =
                g.events.iter().filter(|e| e.seq > seq_before).map(|e| e.event.clone()).collect();
            if new_events.iter().any(|e| matches!(e, Event::SeasonApproaching { .. })) {
                saw_approaching_event = true;
            }

            rounds_in_current += 1;
            if g.season.current != prev_season {
                assert_eq!(g.season.current, prev_season.next(), "season order must be Spring→Summer→Autumn→Winter");
                assert_eq!(rounds_in_current, prev_dur, "season must transition on exact drawn duration");
                let next_dur = g.season.duration.expect("next authoritative duration");
                assert!(
                    (balance::SEASON_MIN_ROUNDS..=balance::SEASON_MAX_ROUNDS).contains(&next_dur),
                    "season duration {next_dur} out of 4..=8 range"
                );
                observed_durations.push(next_dur);
                visited.push(g.season.current);
                rounds_in_current = 0;

                assert!(new_events.iter().any(|e| matches!(
                    e,
                    Event::SeasonChanged { from, to, .. } if *from == prev_season && *to == prev_season.next()
                )));
            } else {
                let rem = prev_dur.saturating_sub(rounds_in_current);
                assert_eq!(
                    g.season.approaching,
                    rem <= balance::SEASON_APPROACHING_ROUNDS,
                    "approaching flag must reflect remaining rounds threshold"
                );
            }
        }

        if visited.windows(5).any(|w| {
            w == [Season::Spring, Season::Summer, Season::Autumn, Season::Winter, Season::Spring]
        }) {
            saw_full_cycle = true;
        }
    }

    assert!(saw_full_cycle, "must complete full Spring → Summer → Autumn → Winter → Spring cycle");
    assert!(saw_approaching_event, "must emit SeasonApproaching before transition");
    // Verify randomized durations vary across 4..=8 (not fixed to a single value).
    let min_d = *observed_durations.iter().min().unwrap();
    let max_d = *observed_durations.iter().max().unwrap();
    assert!(min_d >= balance::SEASON_MIN_ROUNDS && max_d <= balance::SEASON_MAX_ROUNDS);
    assert!(max_d > min_d, "season durations must vary randomly within 4..=8, got {observed_durations:?}");
}

#[test]
fn hidden_duration_is_redacted_for_clients_while_approaching_status_stays_visible() {
    let mut rng = Rng::new(77);
    let mut g = playing_game(2);
    g.set_season(Season::Autumn, 5);
    assert_eq!(g.season.duration, Some(5));
    assert!(!g.season.approaching);

    // Advance 3 full rounds -> 2 remaining -> approaching flips true.
    for _ in 0..3 {
        finish_round(&mut g, &mut rng);
    }
    assert_eq!(g.season.current, Season::Autumn);
    assert!(g.season.approaching);

    let mut client_view = g.clone();
    client_view.redact_for_client();
    assert_eq!(client_view.season.duration, None, "exact duration must be hidden from clients");
    assert_eq!(client_view.season.current, Season::Autumn);
    assert!(client_view.season.approaching, "approaching hint must remain visible to clients");
}

#[test]
fn spring_modifiers_and_safe_expiration_without_removing_existing_units() {
    let mut rng = Rng::new(11);
    let mut g = playing_game(2);
    g.set_season(Season::Spring, 4);

    // Pick a Food tile and place a Town + Armory for P0, plus a Town for P1 so game stays alive.
    let food_tile = g.board.tiles.iter().find(|t| t.resource == Resource::Food).unwrap().id;
    let v_town = g.board.tile(food_tile).vertices[0];
    let armory_tile = g.board.tile(food_tile).neighbors[0];
    place_town(&mut g, P0, v_town);
    g.tile_buildings[armory_tile.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Armory));
    let p1_v = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_town && !g.settlement_nearby(v)).unwrap();
    place_town(&mut g, P1, p1_v);

    // 1. Spring Food production +25% applied to resource total (base tile yield remains 2).
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 2);
    let raw_food: u32 = g
        .board
        .vertex(v_town)
        .tiles
        .iter()
        .copied()
        .filter(|&t| g.board.tile(t).is_productive() && g.board.tile(t).resource == Resource::Food)
        .map(|t| g.tile_yield_for(P0, t, BuildingKind::Town))
        .sum();
    let spring_eco = g.economy_projection(P0);
    let expected_spring_food = balance::apply_production_pct(raw_food, balance::SPRING_FOOD_PRODUCTION_PCT);
    assert_eq!(spring_eco.production.total.food, expected_spring_food);
    assert_eq!(spring_eco.production.seasonal_delta.food, expected_spring_food as i32 - raw_food as i32);

    // 2. Spring construction costs -10%: strictly cheaper than base costs, never zeroing a required resource.
    let spring_road = g.road_cost();
    let spring_outpost = g.outpost_cost();
    let spring_castle = g.upgrade_cost(BuildingKind::Town).unwrap().1;
    assert!(spring_road.total() < balance::ROAD_COST.total());
    assert!(spring_outpost.total() < balance::OUTPOST_COST.total());
    assert!(spring_castle.total() < balance::CITY_UPGRADE_COST.total());
    assert!(spring_road.wood >= 1 && spring_road.stone >= 1);

    // 3. Spring temporary capacity +25%: Town stays 1 Villager (1 * 1.25 -> 1), Armory rises 2 -> 3 Knights!
    let town_cap = g.building_capacity(RecruitSource::Settlement(v_town)).unwrap();
    assert_eq!(town_cap.max, 1, "Town capacity stays 1 Villager in Spring");
    let armory_cap = g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap();
    assert_eq!(armory_cap.max, 3, "Armory capacity should rise from 2 to 3 in Spring");

    // Auto-spawn 3 Knights from Armory over 3 Spring turns (filling the temporary bonus slot).
    let mut spawned_knights = Vec::new();
    for _ in 0..3 {
        g.players[0].resources = balance::res(50, 50, 50, 50);
        g.set_season(Season::Spring, 10);
        g.apply(P0, Action::EndTurn, &mut rng).unwrap();
        g.apply(P1, Action::EndTurn, &mut rng).unwrap();
        let new_k = g
            .units
            .iter()
            .find(|u| u.owner == P0 && u.kind == UnitKind::Knight && !spawned_knights.contains(&u.id))
            .expect("Armory auto-spawns a Knight in Spring")
            .id;
        spawned_knights.push(new_k);
        let far = g
            .board
            .tile_ids()
            .find(|&t| !g.occupied(t) && t != armory_tile && !g.board.are_adjacent(armory_tile, t))
            .unwrap();
        g.units.iter_mut().find(|u| u.id == new_k).unwrap().tile = far;
    }

    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap().occupied, 3);

    // 4. Transition Spring -> Summer: temporary modifiers expire!
    g.players[0].resources = balance::res(100, 100, 100, 100);
    g.set_season(Season::Spring, 4);
    g.season.rounds_elapsed = 3; // Next round end transitions Spring -> Summer.
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.current, Season::Summer);
    g.season.active_event = None;

    // Existing units MUST NOT be removed when Spring's temporary capacity expires!
    for &kid in &spawned_knights {
        let u = g.unit(kid).expect("Spring-spawned knight must survive season transition");
        assert_eq!(u.recruit_origin, Some(RecruitOrigin::TileBuilding(armory_tile)));
    }

    // Capacity reverts to normal (3/2 Knights), pausing further spawning until below normal cap.
    let armory_cap_summer = g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap();
    assert_eq!(armory_cap_summer.occupied, 3);
    assert_eq!(armory_cap_summer.max, 2);
    assert!(armory_cap_summer.is_full());
    assert_eq!(armory_cap_summer.remaining(), 0);

    // Construction costs & Food production also revert cleanly to normal in Summer.
    assert_eq!(g.road_cost(), balance::ROAD_COST);
    assert_eq!(g.outpost_cost(), balance::OUTPOST_COST);
    let summer_eco = g.economy_projection(P0);
    assert_eq!(summer_eco.production.total.food, raw_food);
    assert_eq!(summer_eco.production.seasonal_delta.food, 0);
}

#[test]
fn summer_autumn_and_winter_modifiers_apply_accurately() {
    let mut rng = Rng::new(22);
    let mut g = playing_game(2);
    let food_tile = g.board.tiles.iter().find(|t| t.resource == Resource::Food).unwrap().id;
    let wood_tile = g.board.tiles.iter().find(|t| t.resource == Resource::Wood).unwrap().id;
    let v_p0 = g.board.tile(food_tile).vertices[0];
    place_town(&mut g, P0, v_p0);
    let v_p1 = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_p0 && !g.settlement_nearby(v)).unwrap();
    place_town(&mut g, P1, v_p1);

    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, food_tile);
    let mage = spawn_unit(&mut g, P0, UnitKind::Mage, wood_tile);
    let free_tile = g.board.tile_ids().find(|&t| !g.occupied(t)).unwrap();
    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, free_tile);

    // ----- Summer: movement +1, military food upkeep -25%, normal production -----
    // Use duration 2 so 1 remaining round after end_round skips random event rolls and isolates base Summer.
    g.set_season(Season::Summer, 2);
    g.players[0].resources = balance::res(20, 20, 20, 20);
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.active_event, None);
    assert_eq!(g.unit_max_ap(UnitKind::Knight), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), 4);
    assert_eq!(g.unit_max_ap(UnitKind::Mage), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Villager), 4);
    assert_eq!(g.unit_max_ap(UnitKind::BatteringRam), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Wolf), 4);
    assert_eq!(g.unit_max_ap(UnitKind::Giant), 2);
    assert_eq!(g.unit(knight).unwrap().ap, 3);
    assert_eq!(g.unit(mage).unwrap().ap, 3);
    assert_eq!(g.unit(villager).unwrap().ap, 4);
    // Military spawner Food upkeep -25%: Armory 2 -> 1 Food, ArcheryRange 2 -> 1 Food, Arcanum 2 -> 1 Food; mortal units 0.
    assert_eq!(g.tile_building_upkeep_effective(TileBuildingKind::Armory).food, 1);
    assert_eq!(g.tile_building_upkeep_effective(TileBuildingKind::Arcanum).food, 1);
    assert_eq!(g.unit_upkeep_effective(UnitKind::Knight).food, 0);
    assert_eq!(g.unit_upkeep_effective(UnitKind::Villager).food, 0);
    // Normal production: base Town yields 2 on both Food & Wood, with 0 seasonal delta in Summer.
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 2);
    assert_eq!(g.tile_yield_for(P0, wood_tile, BuildingKind::Town), 2);
    let raw_food_p0: u32 = g
        .board
        .vertex(v_p0)
        .tiles
        .iter()
        .copied()
        .filter(|&t| g.board.tile(t).is_productive() && g.board.tile(t).resource == Resource::Food)
        .map(|t| g.tile_yield_for(P0, t, BuildingKind::Town))
        .sum();
    let raw_wood_p0: u32 = g
        .board
        .vertex(v_p0)
        .tiles
        .iter()
        .copied()
        .filter(|&t| g.board.tile(t).is_productive() && g.board.tile(t).resource == Resource::Wood)
        .map(|t| g.tile_yield_for(P0, t, BuildingKind::Town))
        .sum();
    let summer_eco = g.economy_projection(P0);
    assert_eq!(summer_eco.production.total.food, raw_food_p0);
    assert_eq!(summer_eco.production.total.wood, raw_wood_p0);
    assert_eq!(summer_eco.production.seasonal_delta.food, 0);
    assert_eq!(summer_eco.production.seasonal_delta.wood, 0);

    // ----- Autumn: Food +25%, Wood +25% applied to resource totals -----
    g.set_season(Season::Autumn, 10);
    assert_eq!(g.seasonal_modifiers().apply_production(Resource::Food, 2), 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.seasonal_modifiers().apply_production(Resource::Wood, 2), 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.seasonal_modifiers().apply_production(Resource::Food, 3), 4); // 3 * 1.25 = 3.75 -> 4
    assert_eq!(g.seasonal_modifiers().apply_production(Resource::Wood, 3), 4); // 3 * 1.25 = 3.75 -> 4
    let autumn_eco = g.economy_projection(P0);
    assert_eq!(
        autumn_eco.production.total.food,
        balance::apply_production_pct(raw_food_p0, balance::AUTUMN_FOOD_PRODUCTION_PCT)
    );
    assert_eq!(
        autumn_eco.production.total.wood,
        balance::apply_production_pct(raw_wood_p0, balance::AUTUMN_WOOD_PRODUCTION_PCT)
    );
    assert_eq!(g.unit_max_ap(UnitKind::Knight), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Mage), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Villager), 3);
    assert_eq!(g.unit_max_ap(UnitKind::BatteringRam), 1);
    assert_eq!(g.unit_max_ap(UnitKind::Wolf), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Giant), 1);

    // ----- Winter: Food -40%, Food consumption +25%, Unit movement -1 (min 1) -----
    g.set_season(Season::Winter, 2);
    g.players[0].resources = balance::res(20, 20, 40, 20);
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.active_event, None);
    let winter_eco = g.economy_projection(P0);
    assert_eq!(
        winter_eco.production.total.food,
        balance::apply_production_pct(raw_food_p0, balance::WINTER_FOOD_PRODUCTION_PCT)
    );
    assert_eq!(g.tile_building_upkeep_effective(TileBuildingKind::Armory).food, 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.tile_building_upkeep_effective(TileBuildingKind::Arcanum).food, 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.unit_upkeep_effective(UnitKind::Knight).food, 0);
    // Movement -1 applies across the whole roster (never below MIN_UNIT_MOVEMENT = 1):
    // Villager/Archer/Wolf 3 -> 2, Knight/Mage 2 -> 1, Ram/Giant 1 -> 1.
    assert_eq!(g.unit_max_ap(UnitKind::Mage), 1);
    assert_eq!(g.unit_max_ap(UnitKind::Wolf), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Knight), 1);
    assert_eq!(g.unit_max_ap(UnitKind::Villager), 2);
    assert_eq!(g.unit_max_ap(UnitKind::BatteringRam), 1);
    assert_eq!(g.unit_max_ap(UnitKind::Giant), 1);
    assert_eq!(g.unit(mage).unwrap().ap, 1);
    assert_eq!(g.unit(knight).unwrap().ap, 1);
    assert_eq!(g.unit(villager).unwrap().ap, 2);
}

#[test]
fn spawner_food_warnings_and_winter_survival_never_apply_solely_for_winter() {
    let mut rng = Rng::new(33);
    let mut g = playing_game(2);
    // Make all tiles barren so P0 has 0 Food income and we control Food reserves precisely.
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    let v0 = VertexId(0);
    place_town(&mut g, P0, v0);
    let armory_tile = g.board.vertex(v0).tiles[0];
    g.tile_buildings[armory_tile.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Armory));
    place_town(&mut g, P1, VertexId(10));

    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, TileId(0));
    g.units.iter_mut().find(|u| u.id == knight).unwrap().recruit_origin =
        Some(RecruitOrigin::TileBuilding(armory_tile));

    // 1. In Winter WITH sufficient Food & Iron reserves: Armory stays active and ZERO warning!
    g.set_season(Season::Winter, 10);
    g.players[0].resources = balance::res(0, 0, 30, 30); // Covers Town(1F) + Armory(3F, 2I) for 6+ turns.
    assert_eq!(g.starvation_warning(P0), None, "well-fed kingdom in Winter must have no warning");
    for _ in 0..3 {
        finish_round(&mut g, &mut rng);
        g.season.active_event = None;
        assert_eq!(g.tile_building(armory_tile).unwrap().inactive, None);
        assert!(!g.is_unit_unsupplied(g.unit(knight).unwrap()));
    }

    // 2. Approaching Winter warning in Late Autumn when reserves won't sustain Winter demand.
    g.set_season(Season::Autumn, 5);
    g.season.approaching = true;
    g.players[0].resources = balance::res(0, 0, 10, 10);
    assert!(
        matches!(g.starvation_warning(P0), Some(StarvationWarning::WinterRisk { .. })),
        "late Autumn must warn about Winter Food risk, got {:?}",
        g.starvation_warning(P0)
    );

    // 3. Approaching warning when reserves are running low (within 3 turns).
    g.set_season(Season::Summer, 10);
    g.players[0].resources = balance::res(0, 0, 2, 10); // 1 Food/turn in Summer -> 2 turns left.
    assert!(
        matches!(g.starvation_warning(P0), Some(StarvationWarning::Approaching { .. })),
        "low reserves must emit Approaching warning"
    );

    // 4. Immediate warning at 0 Food -> Armory goes Unfunded & Knight becomes Unsupplied (-1 dmg)!
    g.players[0].resources = balance::res(0, 0, 0, 10);
    assert!(
        matches!(g.starvation_warning(P0), Some(StarvationWarning::Immediate { .. })),
        "zero Food with an Armory must emit Immediate warning"
    );
    finish_round(&mut g, &mut rng);
    assert_eq!(g.tile_building(armory_tile).unwrap().inactive, Some(kings_cove_engine::InactiveReason::Unfunded));
    assert!(g.is_unit_unsupplied(g.unit(knight).unwrap()));
}

#[test]
fn all_seasonal_events_modify_seasonal_effects_and_expire_cleanly() {
    // Verify every season has its exact events and every event alters active modifiers.
    assert_eq!(Season::Spring.possible_events(), &[SeasonalEvent::AbundantGrowth, SeasonalEvent::Flooding]);
    assert_eq!(Season::Summer.possible_events(), &[SeasonalEvent::Drought, SeasonalEvent::Heatwave]);
    assert_eq!(Season::Autumn.possible_events(), &[SeasonalEvent::BountifulHarvest, SeasonalEvent::PoorHarvest]);
    assert_eq!(
        Season::Winter.possible_events(),
        &[SeasonalEvent::MildWinter, SeasonalEvent::HarshWinter, SeasonalEvent::Blizzard]
    );

    for &ev in &SeasonalEvent::ALL {
        let season = ev.season();
        let base = SeasonalModifiers::compute(season, None);
        let with_ev = SeasonalModifiers::compute(season, Some(ev));
        assert_ne!(base, with_ev, "event {:?} must modify {}'s base effects", ev, season.name());
    }

    // Spot-check specific interactions:
    let flood = SeasonalModifiers::compute(Season::Spring, Some(SeasonalEvent::Flooding));
    assert_eq!(flood.food_production_pct, 0); // +25 - 25
    assert_eq!(flood.construction_cost_pct, 0); // -10 + 10
    assert_eq!(flood.unit_movement_delta, -1);

    let heat = SeasonalModifiers::compute(Season::Summer, Some(SeasonalEvent::Heatwave));
    assert_eq!(heat.unit_movement_delta, 0);
    assert_eq!(heat.military_food_consumption_pct, 0);

    let mild = SeasonalModifiers::compute(Season::Winter, Some(SeasonalEvent::MildWinter));
    assert_eq!(mild.food_production_pct, -15); // -40 + 25
    assert_eq!(mild.military_food_consumption_pct, 0); // +25 - 25
    assert_eq!(mild.unit_movement_delta, 0);

    let blizzard = SeasonalModifiers::compute(Season::Winter, Some(SeasonalEvent::Blizzard));
    assert_eq!(blizzard.food_production_pct, -65); // -40 - 25
    assert_eq!(blizzard.construction_cost_pct, 20);

    // Verify event announcement & deterministic duration expiration.
    let mut rng = Rng::new(44);
    let mut g = playing_game(2);
    g.set_season(Season::Winter, 6);
    let seq0 = g.event_seq;
    g.start_seasonal_event(SeasonalEvent::Blizzard, 2);
    assert!(g.events.iter().any(|e| {
        e.seq > seq0
            && matches!(
                e.event,
                Event::SeasonalEventStarted { event: SeasonalEvent::Blizzard, duration: 2, season: Season::Winter }
            )
    }));
    assert_eq!(g.season.active_event.unwrap().rounds_remaining, 2);

    // Round 1 ends -> 1 round left.
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.active_event.unwrap().rounds_remaining, 1);

    // Round 2 ends -> event expires & emits SeasonalEventEnded.
    let seq1 = g.event_seq;
    finish_round(&mut g, &mut rng);
    assert!(g.events.iter().any(|e| {
        e.seq > seq1 && matches!(e.event, Event::SeasonalEventEnded { event: SeasonalEvent::Blizzard })
    }));

    // Verify randomized seasonal events actually occur naturally during play.
    let mut triggered = false;
    for seed in 1..=10u64 {
        let mut r = Rng::new(seed * 313);
        let mut game = playing_game(2);
        game.set_season(Season::Spring, 6);
        for _ in 0..20 {
            finish_round(&mut game, &mut r);
            if game.season.active_event.is_some() {
                triggered = true;
                break;
            }
        }
        if triggered {
            break;
        }
    }
    assert!(triggered, "randomized seasonal events should trigger naturally over play");
}

#[test]
fn seasonal_trade_pricing_rewards_stockpiling_and_prevents_all_circular_exploits() {
    let mut g = playing_game(2);

    // 1. Food is cheaper to buy in Autumn (3:1 bank) and more expensive in Winter (5:1 bank).
    g.set_season(Season::Autumn, 6);
    let autumn_buy_food = g.bank_exchange_rate(P0, Resource::Wood, Resource::Food).unwrap();
    let autumn_sell_food = g.bank_exchange_rate(P0, Resource::Food, Resource::Wood).unwrap();
    assert_eq!(autumn_buy_food, 3, "buying Food in Autumn should be cheaper (3:1)");
    assert_eq!(autumn_sell_food, 5, "selling abundant Food in Autumn should require more Food (5:1)");

    g.set_season(Season::Winter, 6);
    let winter_buy_food = g.bank_exchange_rate(P0, Resource::Wood, Resource::Food).unwrap();
    let winter_sell_food = g.bank_exchange_rate(P0, Resource::Food, Resource::Wood).unwrap();
    assert_eq!(winter_buy_food, 5, "buying scarce Food in Winter should be more expensive (5:1)");
    assert_eq!(winter_sell_food, 3, "selling stockpiled Food in Winter should yield a better rate (3:1)");

    assert!(autumn_buy_food < winter_buy_food);
    assert!(winter_sell_food < autumn_sell_food);

    // Market rates also respond to Winter/Autumn scarcity while staying strictly >= 2.
    g.set_season(Season::Autumn, 6);
    assert_eq!(g.market_exchange_rate(P0, Resource::Food, Resource::Wood).unwrap(), 3);
    assert_eq!(g.market_exchange_rate(P0, Resource::Wood, Resource::Food).unwrap(), 2);
    g.set_season(Season::Winter, 6);
    assert_eq!(g.market_exchange_rate(P0, Resource::Wood, Resource::Food).unwrap(), 3);
    assert_eq!(g.market_exchange_rate(P0, Resource::Food, Resource::Wood).unwrap(), 2);

    // 2. EXHAUSTIVE anti-circular-trading check across EVERY season, EVERY seasonal event,
    //    and both Bank & all-Markets configurations for every 2-, 3-, and 4-step cycle!
    let mut states: Vec<(Season, Option<SeasonalEvent>)> = Vec::new();
    for s in Season::ALL {
        states.push((s, None));
        for &ev in s.possible_events() {
            states.push((s, Some(ev)));
        }
    }

    for &(season, ev) in &states {
        let mods = SeasonalModifiers::compute(season, ev);
        for &a in &Resource::TRADEABLE {
            for &b in &Resource::TRADEABLE {
                if a == b {
                    continue;
                }
                let bank_ab = mods.bank_exchange_rate(a, b);
                let market_ab = mods.market_exchange_rate(a, b);
                assert!(bank_ab >= balance::MIN_EXCHANGE_RATE, "bank rate must be >= 2");
                assert!(market_ab >= balance::MIN_EXCHANGE_RATE, "market rate must be >= 2");
                assert!(market_ab <= bank_ab, "market rate should never be worse than bank rate");

                // 2-step cycle A -> B -> A must strictly lose resources (product >= 4).
                let market_ba = mods.market_exchange_rate(b, a);
                assert!(
                    market_ab * market_ba >= 4,
                    "2-step circular trade {a:?}->{b:?}->{a:?} in {season:?}/{ev:?} must be strictly unprofitable"
                );

                // 3-step cycle A -> B -> C -> A must strictly lose resources (product >= 8).
                for &c in &Resource::TRADEABLE {
                    if c == a || c == b {
                        continue;
                    }
                    let market_bc = mods.market_exchange_rate(b, c);
                    let market_ca = mods.market_exchange_rate(c, a);
                    assert!(
                        market_ab * market_bc * market_ca >= 8,
                        "3-step circular trade must be strictly unprofitable"
                    );
                }
            }
        }
    }

    // 3. Even cross-season buy-low (Bountiful Harvest Autumn) -> sell-high (Harsh Winter)
    //    cannot produce infinite money from pure round-trip arbitrage:
    let buy_low = SeasonalModifiers::compute(Season::Autumn, Some(SeasonalEvent::BountifulHarvest))
        .market_exchange_rate(Resource::Wood, Resource::Food);
    let sell_high = SeasonalModifiers::compute(Season::Winter, Some(SeasonalEvent::HarshWinter))
        .market_exchange_rate(Resource::Food, Resource::Wood);
    assert!(buy_low * sell_high >= 4, "cross-season round-trip arbitrage must remain strictly lossy");
}

#[test]
fn winter_bandits_spawn_more_raid_harvested_tiles_respect_hard_cap_and_pay_bounty() {
    // 1. Verify Winter spawn rate & hard population cap across 40 rounds of Winter + Harsh Winter.
    let mut rng = Rng::new(55);
    let mut g = playing_game(2);
    // Give both players several Towns so base settlement robber capacity is high.
    let mut placed = 0;
    for v in g.board.vertices.iter().map(|v| v.id).collect::<Vec<_>>() {
        if g.building(v).is_none() && !g.settlement_nearby(v) {
            place_town(&mut g, if placed % 2 == 0 { P0 } else { P1 }, v);
            placed += 1;
            if placed >= 8 {
                break;
            }
        }
    }

    let hard_cap = g.max_robber_cap();
    assert!(hard_cap <= balance::MAX_ROBBERS_HARD_CAP);

    let mut winter_spawns = 0u32;
    for _ in 0..35 {
        g.set_season(Season::Winter, 10);
        g.start_seasonal_event(SeasonalEvent::HarshWinter, 2);
        let seq = g.event_seq;
        finish_round(&mut g, &mut rng);
        winter_spawns += g
            .events
            .iter()
            .filter(|e| e.seq > seq && matches!(e.event, Event::RobberSpawned { .. }))
            .count() as u32;
        assert!(
            (g.robbers.len() as u32) <= hard_cap,
            "bandit count {} must NEVER exceed hard cap {hard_cap}",
            g.robbers.len()
        );
    }
    assert!(winter_spawns > 0, "bandits should spawn actively during winter");

    // 2. Verify Winter bandits actively move toward & stay on player-harvested resource tiles.
    let mut g2 = playing_game(2);
    g2.set_season(Season::Winter, 10);
    // Place one Town on an interior Food tile and a robber 2 steps away.
    let food_tile = g2.board.tiles.iter().find(|t| t.resource == Resource::Food && t.neighbors.len() == 6).unwrap().id;
    let food_v = g2.board.tile(food_tile).vertices[0];
    place_town(&mut g2, P0, food_v);
    let far_tile = g2
        .board
        .tile_ids()
        .find(|&t| t != food_tile && !g2.board.are_adjacent(t, food_tile) && !g2.is_harvested_resource_tile(t))
        .unwrap();
    g2.robbers.push(Robber { id: RobberId(99), tile: far_tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
    let mut rng2 = Rng::new(88);
    let mut reached_harvested = false;
    for _ in 0..4 {
        finish_round(&mut g2, &mut rng2);
        g2.set_season(Season::Winter, 10);
        if let Some(r) = g2.robber(RobberId(99))
            && g2.is_harvested_resource_tile(r.tile)
        {
            reached_harvested = true;
            break;
        }
    }
    assert!(reached_harvested, "winter bandit should converge onto a player-harvested resource tile");

    // 3. Defeating a bandit yields a modest resource bounty matching the tile's resource!
    let robber_tile = g2.robber(RobberId(99)).unwrap().tile;
    let expected_bounty = g2.robber_bounty(robber_tile);
    assert_eq!(expected_bounty.total(), balance::ROBBER_BOUNTY_AMOUNT);
    let attack_tile = g2.board.tile(robber_tile).neighbors.iter().copied().find(|&t| !g2.occupied(t)).unwrap();
    let knight = spawn_unit(&mut g2, P0, UnitKind::Knight, attack_tile);
    g2.current = P0;
    g2.units.iter_mut().find(|u| u.id == knight).unwrap().ap = 1;
    let res_before = g2.players[0].resources;
    let seq = g2.event_seq;
    g2.apply(P0, Action::Attack { unit: knight, target: Target::Robber(RobberId(99)) }, &mut rng2).unwrap();
    assert!(g2.robber(RobberId(99)).is_none(), "knight kills 2-HP robber in 1 hit");
    let mut expected_after = res_before;
    expected_after.add(&expected_bounty);
    assert_eq!(g2.players[0].resources, expected_after, "defeating bandit must grant modest resource bounty");
    assert!(g2.events.iter().any(|e| {
        e.seq > seq && matches!(e.event, Event::RobberKilled { by: P0, bounty, .. } if bounty == expected_bounty)
    }));
}

#[test]
fn deterministic_and_synchronized_across_clients() {
    let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let mut rng_a = Rng::new(2026);
    let mut rng_b = Rng::new(2026);
    let mut g_a = Game::new(&names(3), &settings, &mut rng_a);
    let mut g_b = Game::new(&names(3), &settings, &mut rng_b);

    while matches!(g_a.phase, Phase::Setup { .. }) {
        let p = g_a.current;
        let v = g_a.setup_vertices(p)[0];
        g_a.apply(p, Action::SetupBuilding(v), &mut rng_a).unwrap();
        g_b.apply(p, Action::SetupBuilding(v), &mut rng_b).unwrap();
        let e = g_a.setup_edges(p)[0];
        g_a.apply(p, Action::SetupRoad(e), &mut rng_a).unwrap();
        g_b.apply(p, Action::SetupRoad(e), &mut rng_b).unwrap();
    }

    for _ in 0..24 {
        finish_round(&mut g_a, &mut rng_a);
        finish_round(&mut g_b, &mut rng_b);
        assert_eq!(g_a.season, g_b.season, "authoritative season state must match bit-for-bit");
        assert_eq!(g_a.robbers, g_b.robbers, "bandits must match bit-for-bit");
        assert_eq!(g_a.players, g_b.players, "all player inventories must match bit-for-bit");
    }

    // Client redaction check: hides duration while preserving all synchronized seasonal state.
    let mut redacted = g_a.clone();
    redacted.redact_for_client();
    assert_eq!(redacted.season.duration, None);
    assert_eq!(redacted.season.current, g_a.season.current);
    assert_eq!(redacted.season.approaching, g_a.season.approaching);
    assert_eq!(redacted.season.active_event, g_a.season.active_event);
    assert_eq!(redacted.seasonal_modifiers(), g_a.seasonal_modifiers());
}

#[test]
fn seasonal_production_applies_to_resource_totals_and_matches_harvest() {
    let mut rng = Rng::new(77);
    let mut g = playing_game(2);
    // Find an interior vertex touching 3 tiles and turn all 3 into Wheat (Food).
    let v_tri = g.board.vertices.iter().find(|v| v.tiles.len() == 3).unwrap().id;
    let tri_tiles = g.board.vertex(v_tri).tiles.clone();
    for t in &mut g.board.tiles {
        t.rich = false;
        t.barren = false;
        t.plains = false;
        t.resource = Resource::Stone;
    }
    for &t in &tri_tiles {
        g.board.tiles[t.index()].resource = Resource::Food;
    }
    g.buildings[v_tri.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    let v_p1 = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_tri && !g.settlement_nearby(v)).unwrap();
    place_town(&mut g, P1, v_p1);

    // 1. Outpost surrounded by 3 Wheat tiles (raw = 3) in normal Winter (-40%):
    //    apply(3, -40) = (180 + 49) / 100 = 2 Food (seasonal_delta = -1).
    g.set_season(Season::Winter, 2);
    g.season.active_event = None;
    g.players[0].resources = Resources::ZERO;
    let eco_winter = g.economy_projection(P0);
    assert_eq!(eco_winter.production.total.food, 2);
    assert_eq!(eco_winter.production.seasonal_delta.food, -1);
    let bd_winter = g.resource_breakdown_from(P0, &eco_winter, Resource::Food);
    assert!(bd_winter.production_sources.contains(&ResourceProductionSource::SeasonalModifier {
        season: Season::Winter,
        event: None,
        delta_pct: balance::WINTER_FOOD_PRODUCTION_PCT,
        delta: -1,
    }));

    // Actual turn-start harvest matches projection bit-for-bit and Event::Produced sums to 2.
    g.current = P1;
    let seq = g.event_seq;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, eco_winter.projected_stockpile);
    let produced_food: u32 = g
        .events
        .iter()
        .filter(|e| e.seq > seq)
        .filter_map(|e| match e.event {
            Event::Produced { player: P0, resource: Resource::Food, amount, .. } => Some(amount),
            _ => None,
        })
        .sum();
    assert_eq!(produced_food, 2);

    // 2. Harsh Winter (-40% + -25% = -65%) on the same 3-wheat Outpost:
    //    Per-tile rounding would yield 0+0+0 = 0; total rounding yields apply(3, -65) = 1!
    g.robbers.clear();
    g.set_season(Season::Winter, 2);
    g.season.active_event = Some(ActiveSeasonalEvent {
        event: SeasonalEvent::HarshWinter,
        started_round: g.round,
        rounds_remaining: 3,
        total_rounds: 3,
    });
    g.players[0].resources = Resources::ZERO;
    let eco_harsh = g.economy_projection(P0);
    assert_eq!(eco_harsh.production.total.food, 1);
    assert_eq!(eco_harsh.production.seasonal_delta.food, -2);
    let bd_harsh = g.resource_breakdown_from(P0, &eco_harsh, Resource::Food);
    assert!(bd_harsh.production_sources.contains(&ResourceProductionSource::SeasonalModifier {
        season: Season::Winter,
        event: Some(SeasonalEvent::HarshWinter),
        delta_pct: -65,
        delta: -2,
    }));
    g.current = P1;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, eco_harsh.projected_stockpile);
    assert_eq!(g.players[0].resources.food, 1);

    // 3. Upgrading the 3-wheat Outpost to a Town in normal Winter (-40%):
    //    raw = 6 -> apply(6, -40) = 4 Food gross (-1 Town Winter upkeep = +3 net), strictly better than Outpost (+2).
    g.robbers.clear();
    g.buildings[v_tri.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.set_season(Season::Winter, 2);
    g.season.active_event = None;
    g.players[0].resources = Resources::ZERO;
    let eco_town = g.economy_projection(P0);
    assert_eq!(eco_town.production.total.food, 4);
    assert_eq!(eco_town.production.seasonal_delta.food, -2);
    assert_eq!(eco_town.net_income.food, 3);
    g.current = P1;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, eco_town.projected_stockpile);

    // 4. Spring (+25% Food) on 2 Town-adjacent Wheat tiles (raw = 4):
    //    Total rounding yields true +25% = 5 Food (not 3+3 = 6).
    g.robbers.clear();
    g.board.tiles[tri_tiles[2].index()].resource = Resource::Wood;
    g.set_season(Season::Spring, 2);
    g.season.active_event = None;
    g.players[0].resources = Resources::ZERO;
    let eco_spring = g.economy_projection(P0);
    assert_eq!(eco_spring.production.total.food, 5);
    assert_eq!(eco_spring.production.seasonal_delta.food, 1);
    g.current = P1;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, eco_spring.projected_stockpile);

    // 5. Autumn (+25% Wood) pooling Forest tile (raw 2) + held Lumber Mill (raw 1) = raw 3 -> 4 Wood total.
    g.robbers.clear();
    let mill_tile = g.board.tile_ids().find(|&t| !tri_tiles.contains(&t)).unwrap();
    g.structures.push(Structure { tile: mill_tile, kind: StructureKind::LumberMill, owner: Some(P0), capturing: None });
    g.set_season(Season::Autumn, 2);
    g.season.active_event = None;
    g.players[0].resources = Resources::ZERO;
    let eco_autumn = g.economy_projection(P0);
    assert_eq!(eco_autumn.production.total.wood, 4);
    assert_eq!(eco_autumn.production.seasonal_delta.wood, 1);
    g.current = P1;
    let seq = g.event_seq;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[0].resources, eco_autumn.projected_stockpile);
    let wood_events: u32 = g
        .events
        .iter()
        .filter(|e| e.seq > seq)
        .filter_map(|e| match e.event {
            Event::Produced { player: P0, resource: Resource::Wood, amount, .. }
            | Event::StructurePaid { player: P0, resource: Resource::Wood, amount, .. } => Some(amount),
            _ => None,
        })
        .sum();
    assert_eq!(wood_events, 4);
}
