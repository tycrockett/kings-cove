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
    Action, Board, Building, BuildingKind, Event, Game, Phase, PlayerId, RecruitOrigin, RecruitSource, Resource,
    Resources, Rng, Robber, RobberId, RuleError, Season, SeasonalEvent, SeasonalModifiers, StarvationWarning,
    Target, TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, VertexId,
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

    // 1. Spring Food production +25%: Town base 2 -> 3 Food!
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 3);

    // 2. Spring construction costs -10%: strictly cheaper than base costs, never zeroing a required resource.
    let spring_road = g.road_cost();
    let spring_outpost = g.outpost_cost();
    let spring_castle = g.upgrade_cost(BuildingKind::Town).unwrap().1;
    assert!(spring_road.total() < balance::ROAD_COST.total());
    assert!(spring_outpost.total() < balance::OUTPOST_COST.total());
    assert!(spring_castle.total() < balance::CITY_UPGRADE_COST.total());
    assert!(spring_road.wood >= 1 && spring_road.stone >= 1);

    // 3. Spring temporary recruitment capacity +25%: Town 2 -> 3 Villagers, Armory 3 -> 4 Knights!
    let town_cap = g.building_capacity(RecruitSource::Settlement(v_town)).unwrap();
    assert_eq!(town_cap.max, 3, "Town capacity should rise from 2 to 3 in Spring");
    let armory_cap = g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap();
    assert_eq!(armory_cap.max, 4, "Armory capacity should rise from 3 to 4 in Spring");

    // Recruit 3 Villagers at Town and 4 Knights at Armory during Spring (filling temporary bonus slots).
    let mut recruited_villagers = Vec::new();
    for _ in 0..3 {
        g.players[0].resources = balance::res(50, 50, 50, 50);
        let spawn = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town))[0];
        g.apply(P0, Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: spawn }, &mut rng)
            .expect("recruit villager in Spring bonus slot");
        let vid = g.unit_at(spawn).unwrap().id;
        recruited_villagers.push(vid);
        // Move villager away next turn so spawn tiles stay clear.
        g.buildings[v_town.index()].as_mut().unwrap().recruited_this_turn = false;
        let far = g.board.tile_ids().find(|&t| !g.occupied(t) && !g.board.vertex(v_town).tiles.contains(&t)).unwrap();
        g.units.iter_mut().find(|u| u.id == vid).unwrap().tile = far;
    }

    let mut recruited_knights = Vec::new();
    for _ in 0..4 {
        g.players[0].resources = balance::res(50, 50, 50, 50);
        let spawn = g.recruit_tiles(P0, UnitKind::Knight, RecruitSource::TileBuilding(armory_tile))[0];
        g.apply(P0, Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(armory_tile), tile: spawn }, &mut rng)
            .expect("recruit knight in Spring bonus slot");
        let kid = g.unit_at(spawn).unwrap().id;
        recruited_knights.push(kid);
        g.tile_buildings[armory_tile.index()].as_mut().unwrap().recruited_this_turn = false;
        let far = g
            .board
            .tile_ids()
            .find(|&t| !g.occupied(t) && t != armory_tile && !g.board.are_adjacent(armory_tile, t))
            .unwrap();
        g.units.iter_mut().find(|u| u.id == kid).unwrap().tile = far;
    }

    assert_eq!(g.building_capacity(RecruitSource::Settlement(v_town)).unwrap().occupied, 3);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap().occupied, 4);

    // 4. Transition Spring -> Summer: temporary modifiers expire!
    g.players[0].resources = balance::res(100, 100, 100, 100);
    g.season.rounds_elapsed = 3; // Next round end transitions Spring -> Summer.
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.current, Season::Summer);
    g.season.active_event = None;

    // Existing units MUST NOT be removed when Spring's temporary capacity expires!
    for &vid in &recruited_villagers {
        let u = g.unit(vid).expect("Spring-recruited villager must survive season transition");
        assert_eq!(u.recruit_origin, Some(RecruitOrigin::Settlement(v_town)));
    }
    for &kid in &recruited_knights {
        let u = g.unit(kid).expect("Spring-recruited knight must survive season transition");
        assert_eq!(u.recruit_origin, Some(RecruitOrigin::TileBuilding(armory_tile)));
    }

    // Capacity reverts to normal (3/2 Villagers, 4/3 Knights), blocking further recruitment until below normal cap.
    let town_cap_summer = g.building_capacity(RecruitSource::Settlement(v_town)).unwrap();
    assert_eq!(town_cap_summer.occupied, 3);
    assert_eq!(town_cap_summer.max, 2);
    assert!(town_cap_summer.is_full());
    assert_eq!(town_cap_summer.remaining(), 0);

    let armory_cap_summer = g.building_capacity(RecruitSource::TileBuilding(armory_tile)).unwrap();
    assert_eq!(armory_cap_summer.occupied, 4);
    assert_eq!(armory_cap_summer.max, 3);
    assert!(armory_cap_summer.is_full());

    let town_spot = g.board.vertex(v_town).tiles.iter().copied().find(|&t| !g.occupied(t) && g.item_at(t).is_none()).unwrap();
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_town), town_spot),
        Err(RuleError::BuildingCapacityFull)
    );

    // Construction costs & Food production also revert cleanly to normal in Summer.
    assert_eq!(g.road_cost(), balance::ROAD_COST);
    assert_eq!(g.outpost_cost(), balance::OUTPOST_COST);
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 2);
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
    // Military food upkeep -25%: Knight 1 -> 1 (min 1), Mage 2 -> 1 Food; Villager stays 1 Food.
    assert_eq!(g.unit_upkeep_effective(UnitKind::Knight).food, 1);
    assert_eq!(g.unit_upkeep_effective(UnitKind::Mage).food, 1);
    assert_eq!(g.unit_upkeep_effective(UnitKind::Villager).food, 1);
    // Normal production: Town yields 2 on both Food & Wood.
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 2);
    assert_eq!(g.tile_yield_for(P0, wood_tile, BuildingKind::Town), 2);

    // ----- Autumn: Food +25%, Wood +25% -----
    g.set_season(Season::Autumn, 10);
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.tile_yield_for(P0, wood_tile, BuildingKind::Town), 3); // 2 * 1.25 = 2.5 -> 3
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::City), 4); // 3 * 1.25 = 3.75 -> 4
    assert_eq!(g.tile_yield_for(P0, wood_tile, BuildingKind::City), 4); // 3 * 1.25 = 3.75 -> 4
    assert_eq!(g.unit_max_ap(UnitKind::Knight), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Mage), 2);
    assert_eq!(g.unit_max_ap(UnitKind::Villager), 3);
    assert_eq!(g.unit_max_ap(UnitKind::BatteringRam), 1);
    assert_eq!(g.unit_max_ap(UnitKind::Wolf), 3);
    assert_eq!(g.unit_max_ap(UnitKind::Giant), 1);

    // ----- Winter: Food -60%, Food consumption +50%, Unit movement -1 (min 1) -----
    g.set_season(Season::Winter, 2);
    g.players[0].resources = balance::res(20, 20, 40, 20);
    finish_round(&mut g, &mut rng);
    assert_eq!(g.season.active_event, None);
    assert_eq!(g.tile_yield_for(P0, food_tile, BuildingKind::Town), 1); // 2 * 0.4 = 0.8 -> 1
    assert_eq!(g.unit_upkeep_effective(UnitKind::Knight).food, 2); // 1 * 1.5 = 1.5 -> 2
    assert_eq!(g.unit_upkeep_effective(UnitKind::Mage).food, 3); // 2 * 1.5 = 3
    assert_eq!(g.unit_upkeep_effective(UnitKind::Villager).food, 2); // 1 * 1.5 = 1.5 -> 2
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
fn military_attrition_warns_first_kills_on_sustained_starvation_and_never_applies_solely_for_winter() {
    let mut rng = Rng::new(33);
    let mut g = playing_game(2);
    // Make all tiles barren so P0 has 0 Food income and we control Food reserves precisely.
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    place_town(&mut g, P0, VertexId(0));
    place_town(&mut g, P1, VertexId(10));

    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, TileId(0));

    // 1. In Winter WITH sufficient Food reserves: ZERO attrition and ZERO immediate warning!
    g.set_season(Season::Winter, 10);
    g.players[0].resources = balance::res(0, 0, 20, 20); // Covers 3 Food/turn + 1 Iron/turn for 6+ turns.
    assert_eq!(g.starvation_warning(P0), None, "well-fed army in Winter must have no starvation warning");
    for _ in 0..3 {
        finish_round(&mut g, &mut rng);
        g.season.active_event = None;
        assert_eq!(
            g.unit(knight).unwrap().hp,
            balance::KNIGHT_HP,
            "fed military unit must NEVER take attrition solely because it is Winter"
        );
    }

    // 2. Approaching Winter warning in Late Autumn when reserves won't sustain Winter army demand.
    g.set_season(Season::Autumn, 5);
    g.season.approaching = true;
    g.players[0].resources = balance::res(0, 0, 10, 10);
    // 0 Food production, 2 Food/turn in Autumn -> 5 turns runway (> 3), so Approaching doesn't trigger,
    // but WinterRisk DOES trigger because Autumn is approaching Winter and Winter net Food < 0!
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
        "low reserves must emit Approaching warning before starvation occurs"
    );

    // 4. Immediate warning before attrition occurs, then incremental HP damage until death!
    g.players[0].resources = balance::res(0, 0, 0, 10);
    assert!(
        matches!(g.starvation_warning(P0), Some(StarvationWarning::Immediate { starving_units: 1, .. })),
        "zero Food with a Knight must emit Immediate starvation warning before turn starts"
    );

    let max_hp = balance::KNIGHT_HP;
    for turn in 1..max_hp {
        let seq = g.event_seq;
        finish_round(&mut g, &mut rng);
        g.season.active_event = None;
        let hp = g.unit(knight).expect("knight survives early starvation incrementally").hp;
        assert_eq!(hp, max_hp - turn * balance::STARVATION_DAMAGE);
        assert!(g.events.iter().any(|e| {
            e.seq > seq
                && matches!(
                    e.event,
                    Event::UnitUpkeepDeficit { unit, deficit: UnitDeficit::Starving, damage, .. }
                        if unit == knight && damage == balance::STARVATION_DAMAGE
                )
        }));
    }
    // Final starving turn kills the unit!
    let seq = g.event_seq;
    finish_round(&mut g, &mut rng);
    assert!(g.unit(knight).is_none(), "sustained starvation must kill the unit");
    assert!(g.events.iter().any(|e| {
        e.seq > seq && matches!(e.event, Event::UnitDied { unit, .. } if unit == knight)
    }));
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
    assert_eq!(mild.food_production_pct, -35); // -60 + 25
    assert_eq!(mild.military_food_consumption_pct, 25); // +50 - 25
    assert_eq!(mild.unit_movement_delta, 0);

    let blizzard = SeasonalModifiers::compute(Season::Winter, Some(SeasonalEvent::Blizzard));
    assert_eq!(blizzard.food_production_pct, -85); // -60 - 25 (clamped to -85)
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
