//! Tests for authoritative board-first contextual queries (`engine/src/queries.rs`).

use kings_cove_engine::{
    Action, BlockerReason, Board, Building, BuildingCapacity, BuildingKind, DeficitConsequence, Game, MageBranch,
    MageSpellTarget, Phase, PlayerId, RecruitOrigin, RecruitSource, RecurringTrade, RecurringTradeId, Resource,
    ResourceConsumptionSource, ResourceProductionSource, Resources, Rng, Road, Spell, Structure, StructureKind, Target,
    TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, balance,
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

    // During Setup without Mana/Castle: show_mana is false.
    g.phase = Phase::Setup { step: 0, placing: kings_cove_engine::SetupPlacing::Building };
    assert!(!g.hud_summary(P0).show_mana);

    // During Playing: Mana is always shown (base capacity 3, passive +1/turn).
    g.phase = Phase::Playing;
    let hud = g.hud_summary(P0);
    assert!(hud.show_mana);
    assert_eq!(hud.economy.mana_capacity, balance::BASE_MANA_CAPACITY);
    assert_eq!(hud.economy.production.passive_mana, balance::BASE_MANA_INCOME);
    assert_eq!(hud.economy.net_income.mana, balance::BASE_MANA_INCOME as i32);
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
    assert!(hud2.show_mana);
    assert!(hud2.has_active_market);
    assert!(hud2.can_propose_recurring_trade);
    assert_eq!(hud2.bank_rates, [(Resource::Wood, 4), (Resource::Stone, 4), (Resource::Food, 4), (Resource::Iron, 4)]);
    assert_eq!(g.tile_context(P0, center).market_rate, Some(2));

    // Upgrade to Castle -> Mana capacity expands by +3 (3 -> 6) while passive rate stays +1/turn.
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::City));
    let hud3 = g.hud_summary(P0);
    assert!(hud3.show_mana);
    assert_eq!(hud3.economy.mana_capacity, balance::BASE_MANA_CAPACITY + balance::CASTLE_MANA_CAPACITY);
    assert_eq!(hud3.economy.production.passive_mana, balance::BASE_MANA_INCOME);
    assert_eq!(hud3.economy.net_income.mana, balance::BASE_MANA_INCOME as i32);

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

    // Tile context under Town influence: shows all 5 special buildings; Town-tier (Market, Armory,
    // Tower) are available while Castle-tier (Arcanum, Siegeworks) are locked with NoLocalInfluence.
    let tc = g.tile_context(P0, center);
    assert_eq!(tc.build_options.len(), TileBuildingKind::ALL.len());
    assert_eq!(tc.build_options.iter().filter(|o| o.available && o.blocker.is_none()).count(), 3);
    assert_eq!(
        tc.build_options
            .iter()
            .filter(|o| {
                !o.available
                    && o.blocker == Some(BlockerReason::NoLocalInfluence { required_tier: BuildingKind::City })
            })
            .count(),
        2
    );

    // Vertex context on Town: shows Castle upgrade + Villager recruit option.
    let vc = g.vertex_context(P0, v_town);
    let up = vc.upgrade.expect("town can upgrade to castle");
    assert_eq!(up.to, BuildingKind::City);
    assert_eq!(up.yield_before, 2);
    assert_eq!(up.yield_after, 3);
    assert_eq!(up.mana_capacity_bonus, balance::CASTLE_MANA_CAPACITY);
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

#[test]
fn resource_breakdown_reports_sources_trades_runway_and_consequences() {
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 3;
    g.current = P0;
    g.robbers.clear();
    for t in &mut g.board.tiles {
        t.barren = false;
        t.rich = false;
        t.resource = Resource::Stone;
    }

    let center = TileId(9);
    let wood_tile = g.board.tile(center).neighbors[0];
    let food_tile = g.board.tile(center).neighbors[1];
    let mill_tile = g.board.tile(center).neighbors[2];
    let mine_tile = g.board.tile(center).neighbors[3];

    g.board.tiles[center.index()].resource = Resource::Wood;
    g.board.tiles[center.index()].rich = true;
    g.board.tiles[wood_tile.index()].resource = Resource::Wood;
    g.board.tiles[food_tile.index()].resource = Resource::Food;
    g.board.tiles[mill_tile.index()].barren = true;
    g.board.tiles[mine_tile.index()].barren = true;
    g.structures.push(Structure { kind: StructureKind::LumberMill, tile: mill_tile });
    g.structures.push(Structure { kind: StructureKind::Mine, tile: mine_tile });

    // Castle on vertex touching center (Wood, Rich) + neighbors, plus Market + Armory + Defense Tower.
    let v0 = g.board.tile(center).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::City));
    g.tile_buildings[center.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Market));
    g.tile_buildings[wood_tile.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Armory));
    g.tile_buildings[food_tile.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Tower));

    // Units: Villager holding LumberMill (1 Food upkeep), Knight holding Mine (1 Food + 1 Iron upkeep),
    // plus another Villager (1 Food upkeep) => total Food upkeep 3, Iron upkeep 2 (Armory + Knight).
    let u1 = Unit::new(UnitId(1), P0, UnitKind::Villager, mill_tile);
    let u2 = Unit::new(UnitId(2), P0, UnitKind::Knight, mine_tile);
    let u3 = Unit::new(UnitId(3), P0, UnitKind::Villager, wood_tile);
    g.units.extend([u1, u2, u3]);

    // Recurring trades: P0 gives 1 Wood -> gets 1 Food with P1 (both can cover).
    g.recurring_trades.push(RecurringTrade {
        id: RecurringTradeId(1),
        party_a: P0,
        party_b: P1,
        a_gives: Resources { wood: 1, ..Resources::ZERO },
        b_gives: Resources { food: 1, ..Resources::ZERO },
        created_round: 2,
    });
    g.players[0].resources = Resources { wood: 3, stone: 2, food: 1, iron: 0, mana: 0 };
    g.players[1].resources = Resources { wood: 0, stone: 0, food: 5, iron: 0, mana: 0 };

    // 1. Wood breakdown: surplus (tile harvest + LumberMill - outgoing trade), no deficit runway.
    let wood = g.resource_breakdown(P0, Resource::Wood);
    assert_eq!(wood.reserves, 3);
    assert!(wood.total_production >= 6 + balance::MILL_YIELD);
    assert!(wood.production_sources.iter().any(|s| matches!(
        s,
        ResourceProductionSource::HeldStructure { kind: StructureKind::LumberMill, random_pool: false, .. }
    )));
    assert_eq!(wood.total_outgoing_trades, 1);
    assert_eq!(wood.outgoing_trades.len(), 1);
    assert!(wood.net_income > 0);
    assert_eq!(wood.turns_until_insufficient, None);
    assert!(!wood.immediate_deficit);
    assert!(wood
        .deficit_consequences
        .iter()
        .any(|c| matches!(c, DeficitConsequence::RecurringTradeSkips { count: 1, next_turn_count: 0 })));

    // 2. Food breakdown: 0 tile prod + 1 incoming trade - 6 upkeep (Market 1 + Armory 1 + Villager 1 + Knight 2 + Villager 1) = -5 net.
    // Reserves = 1 < deficit 5 => insufficient next turn (1 turn), with Starving consequence!
    // (Ensure v0 does not touch food_tile for deterministic 0 food tile harvest.)
    if g.board.vertex(v0).tiles.contains(&food_tile) {
        g.board.tiles[food_tile.index()].resource = Resource::Stone;
    }
    let food = g.resource_breakdown(P0, Resource::Food);
    assert_eq!(food.reserves, 1);
    assert_eq!(food.total_production, 0);
    assert_eq!(food.total_incoming_trades, 1);
    assert_eq!(food.total_consumption, 6);
    assert_eq!(food.consumption_sources.len(), 5);
    assert_eq!(food.net_income, -5);
    assert_eq!(food.turns_until_insufficient, Some(1));
    assert!(food.immediate_deficit);
    assert!(food.deficit_consequences.iter().any(|c| matches!(
        c,
        DeficitConsequence::UnitPenalty {
            deficit: UnitDeficit::Starving,
            damage,
            count: 3,
            next_turn_count: 2,
        } if *damage == balance::STARVATION_DAMAGE
    )));

    // Give P0 10 Food reserves with net -5 => Turn 1: 10+1-6=5, Turn 2: 5+1-6=0, Turn 3: 0+1<6 => 3 turns!
    g.players[0].resources.food = 10;
    let food_multi = g.resource_breakdown(P0, Resource::Food);
    assert_eq!(food_multi.net_income, -5);
    assert!(!food_multi.immediate_deficit);
    assert_eq!(food_multi.turns_until_insufficient, Some(3));

    // 3. Iron breakdown: 0 prod, Mine random pool listed, Armory (1) + Knight (2) = 3 consumption,
    // 0 reserves => immediate deficit (1 turn), both BuildingInactive(Armory) & EquipmentDegraded!
    let iron = g.resource_breakdown(P0, Resource::Iron);
    assert_eq!(iron.reserves, 0);
    assert_eq!(iron.total_production, 0);
    assert!(iron.production_sources.iter().any(|s| matches!(
        s,
        ResourceProductionSource::HeldStructure { kind: StructureKind::Mine, random_pool: true, .. }
    )));
    assert_eq!(iron.total_consumption, 3);
    assert!(iron.consumption_sources.iter().any(|s| matches!(
        s,
        ResourceConsumptionSource::SpecialBuilding { kind: TileBuildingKind::Armory, funded: false, .. }
    )));
    assert!(iron.consumption_sources.iter().any(|s| matches!(
        s,
        ResourceConsumptionSource::Unit { kind: UnitKind::Knight, deficit: Some(UnitDeficit::EquipmentDegraded), .. }
    )));
    assert_eq!(iron.net_income, -3);
    assert_eq!(iron.turns_until_insufficient, Some(1));
    assert!(iron.immediate_deficit);
    assert!(iron.deficit_consequences.iter().any(|c| matches!(
        c,
        DeficitConsequence::BuildingInactive { kind: TileBuildingKind::Armory, count: 1, next_turn_count: 1 }
    )));
    assert!(iron.deficit_consequences.iter().any(|c| matches!(
        c,
        DeficitConsequence::UnitPenalty {
            deficit: UnitDeficit::EquipmentDegraded,
            damage: 0,
            count: 1,
            next_turn_count: 1,
        }
    )));

    // 4. Mana breakdown: passive +1 Mana/turn (cap 6 with 1 Castle); adding a Giant (2 Mana) + Wolf (1 Mana)
    // causes -2 Mana/turn net with distinct Wolf (1 dmg) and Giant (2 dmg) collapse consequences.
    let mut wolf = Unit::new(UnitId(10), P0, UnitKind::Wolf, center);
    wolf.summoner = Some(UnitId(99));
    let mut giant = Unit::new(UnitId(11), P0, UnitKind::Giant, wood_tile);
    giant.summoner = Some(UnitId(98));
    g.units.extend([wolf, giant]);
    g.players[0].resources.mana = 2; // Turn 1: 2 + 1 = 3 covers 1+2 => stock 0; Turn 2 fails!
    let mana = g.resource_breakdown(P0, Resource::Mana);
    assert_eq!(mana.capacity, Some(balance::BASE_MANA_CAPACITY + balance::CASTLE_MANA_CAPACITY));
    assert_eq!(mana.total_production, balance::BASE_MANA_INCOME);
    assert!(mana.production_sources.iter().any(|s| matches!(
        s,
        ResourceProductionSource::PassiveMana { amount, capacity, at_cap: false }
            if *amount == balance::BASE_MANA_INCOME
                && *capacity == balance::BASE_MANA_CAPACITY + balance::CASTLE_MANA_CAPACITY
    )));
    assert_eq!(mana.total_consumption, 3);
    assert_eq!(mana.net_income, -2);
    assert_eq!(mana.turns_until_insufficient, Some(2));
    assert!(mana.deficit_consequences.iter().any(|c| matches!(
        c,
        DeficitConsequence::UnitPenalty {
            deficit: UnitDeficit::ManaCollapse,
            damage,
            count: 1,
            ..
        } if *damage == balance::WOLF_MANA_COLLAPSE_DAMAGE
    )));
    assert!(mana.deficit_consequences.iter().any(|c| matches!(
        c,
        DeficitConsequence::UnitPenalty {
            deficit: UnitDeficit::ManaCollapse,
            damage,
            count: 1,
            ..
        } if *damage == balance::GIANT_MANA_COLLAPSE_DAMAGE
    )));
}

#[test]
fn action_economy_impact_previews_construction_recruitment_summons_rings_and_trades() {
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    g.robbers.clear();
    for t in &mut g.board.tiles {
        t.barren = false;
        t.rich = false;
        t.resource = Resource::Wood;
    }

    let center = TileId(9);
    g.board.tiles[center.index()].resource = Resource::Food;
    let v0 = g.board.tile(center).vertices[0];
    let v1 = g.board.tile(center).vertices[1];
    let e0 = g.board.tile(center).edges[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.roads[e0.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    // Give P0 resources to afford actions, with 0 Iron production so Armory/Knight introduce deficits.
    g.players[0].resources = balance::res_mana(10, 10, 10, 10, 5);

    // Use Summer (normal construction costs & production) to assert exact baseline economy impacts.
    g.set_season(kings_cove_engine::Season::Summer, 100);
    // 1. VertexContext: Upgrade Town -> Castle boosts Food + Wood production AND raises Mana cap 3 -> 6
    // (at 5 Mana reserves, currently capped at 0/turn; Castle raises cap to 6 so next turn generates +1!).
    let vc = g.vertex_context(P0, v0);
    let up = vc.upgrade.expect("upgrade to castle");
    assert_eq!(up.mana_capacity_bonus, balance::CASTLE_MANA_CAPACITY);
    assert_eq!(up.economy_impact.one_time_cost, balance::CITY_UPGRADE_COST);
    assert_eq!(up.economy_impact.production_delta.mana, balance::BASE_MANA_INCOME as i32);
    assert_eq!(up.economy_impact.net_before.mana, 0);
    assert_eq!(up.economy_impact.net_after.mana, balance::BASE_MANA_INCOME as i32);
    assert!(up.economy_impact.production_delta.food > 0);
    assert_eq!(
        up.economy_impact.net_after.food,
        up.economy_impact.net_before.food + up.economy_impact.production_delta.food
    );

    // 2. Recruit Villager: shows 1 Food upkeep and exact net before -> after.
    let rv = vc.recruit_villager.expect("recruit villager");
    assert_eq!(rv.economy_impact.one_time_cost, balance::VILLAGER_RECRUIT_COST);
    assert_eq!(rv.economy_impact.upkeep_delta.food, 1);
    assert_eq!(rv.economy_impact.net_after.food, rv.economy_impact.net_before.food - 1);
    assert!(rv.available);

    // 3. Build Armory introduces an Iron deficit (0 -> -1), yet remains available (intentional deficit allowed!).
    let tc = g.tile_context(P0, center);
    let armory_opt = tc
        .build_options
        .iter()
        .find(|o| matches!(o.action, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, .. }))
        .expect("armory option");
    assert!(armory_opt.available, "building at an intentional deficit must not be disabled");
    assert_eq!(armory_opt.economy_impact.one_time_cost, balance::ARMORY_COST);
    assert_eq!(armory_opt.economy_impact.upkeep_delta.iron, 1);
    assert_eq!(armory_opt.economy_impact.net_before.iron, 0);
    assert_eq!(armory_opt.economy_impact.net_after.iron, -1);
    assert!(armory_opt.economy_impact.introduces_deficit());

    // 4. Build Outpost on empty connected vertex boosts production and updates net before -> after.
    let vc_empty = g.vertex_context(P0, v1);
    let out = vc_empty.build_outpost.expect("build outpost");
    assert_eq!(out.economy_impact.one_time_cost, balance::OUTPOST_COST);
    assert_eq!(out.economy_impact.production_delta.food, 1);
    assert_eq!(out.economy_impact.net_after.food, out.economy_impact.net_before.food + 1);

    // 5. Build Road completing a Production Ring projects the ring production boost!
    for &v in &g.board.tile(center).vertices {
        if g.buildings[v.index()].is_none() {
            g.buildings[v.index()] = Some(Building::new(P0, BuildingKind::Outpost));
        }
    }
    for &e in &g.board.tile(center).edges[..5] {
        g.roads[e.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    }
    let final_edge = g.board.tile(center).edges[5];
    let ec = g.edge_context(P0, final_edge);
    let road_opt = ec.build_road.expect("final ring road");
    assert!(road_opt.economy_impact.affects_recurring());
    assert_eq!(road_opt.economy_impact.production_delta.food, (6 * balance::RING_PRODUCTION_BONUS) as i32);
    assert_eq!(
        road_opt.economy_impact.net_after.food,
        road_opt.economy_impact.net_before.food + (6 * balance::RING_PRODUCTION_BONUS) as i32
    );

    // 6. Summon Wolf & Summon Giant on a Lv 3 Summoner Mage (even with 0 Mana income -> intentional deficit!).
    let mage_tile = g.board.tile(center).neighbors[0];
    let mut mage = Unit::new(UnitId(50), P0, UnitKind::Mage, mage_tile);
    mage.ap = 2;
    mage.mage_level = 3;
    mage.mage_branch = Some(MageBranch::Summoner);
    g.units.push(mage);
    let uc = g.unit_context(P0, UnitId(50)).unwrap();
    let wolf_opt = uc.mage_spells.iter().find(|s| s.spell == Spell::SummonWolf).unwrap();
    assert!(wolf_opt.available, "summoning at an intentional Mana deficit must stay enabled");
    let wolf_imp = wolf_opt.economy_impact.as_ref().expect("wolf impact");
    assert_eq!(wolf_imp.one_time_cost, balance::mana(balance::spell_mana_cost(Spell::SummonWolf)));
    assert_eq!(wolf_imp.upkeep_delta.mana, 1);
    assert_eq!(wolf_imp.net_before.mana, 0);
    assert_eq!(wolf_imp.net_after.mana, -1);

    // If the Mage already has a Wolf, summoning a Giant replaces it: net upkeep delta is +1 (2 - 1), not +2!
    let mut existing_wolf = Unit::new(UnitId(51), P0, UnitKind::Wolf, g.board.tile(center).neighbors[1]);
    existing_wolf.summoner = Some(UnitId(50));
    g.units.push(existing_wolf);
    let uc2 = g.unit_context(P0, UnitId(50)).unwrap();
    let giant_opt = uc2.mage_spells.iter().find(|s| s.spell == Spell::SummonGiant).unwrap();
    let giant_imp = giant_opt.economy_impact.as_ref().expect("giant impact");
    assert_eq!(giant_imp.upkeep_delta.mana, 1);
    assert_eq!(giant_imp.net_before.mana, -1);
    assert_eq!(giant_imp.net_after.mana, -2);

    // 7. Recurring trade proposal preview shows exact trade delta and net before -> after.
    let prop_imp = g.action_economy_impact(
        P0,
        &Action::ProposeRecurringTrade {
            to: P1,
            give: Resources { wood: 2, ..Resources::ZERO },
            want: Resources { iron: 1, ..Resources::ZERO },
        },
    );
    assert_eq!(prop_imp.trade_delta.wood, -2);
    assert_eq!(prop_imp.trade_delta.iron, 1);
    assert_eq!(prop_imp.net_after.wood, prop_imp.net_before.wood - 2);
    assert_eq!(prop_imp.net_after.iron, prop_imp.net_before.iron + 1);

    // 8. LayBlockade on a tile touching own buildings shows negative production impact.
    let mut knight = Unit::new(UnitId(60), P0, UnitKind::Knight, center);
    knight.ap = 1;
    g.units.push(knight);
    let kuc = g.unit_context(P0, UnitId(60)).unwrap();
    assert!(kuc.can_lay_blockade);
    let blk_imp = kuc.blockade_impact.expect("blockade impact");
    assert!(blk_imp.production_delta.food < 0);
    assert_eq!(blk_imp.net_after.food, blk_imp.net_before.food + blk_imp.production_delta.food);
    let _ = MageSpellTarget::Tile(center);
}

#[test]
fn contextual_queries_report_authoritative_local_capacity_and_blockers() {
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    // Use Summer (baseline recruitment capacity without Spring +25% temporary bonus).
    g.set_season(kings_cove_engine::Season::Summer, 100);
    g.robbers.clear();

    let center = TileId(9);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_town = g.board.tile(center).vertices[0];
    let armory_tile = center;
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.tile_buildings[armory_tile.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Armory));
    g.players[0].resources = balance::KNIGHT_RECRUIT_COST; // Enough to recruit Villager or Knight, not enough to build/upgrade.

    // Initial capacity: Town 0/2 Villagers, Armory 0/3 Knights.
    let vc0 = g.vertex_context(P0, v_town);
    assert_eq!(vc0.building_capacity, Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 0, max: 2 }));
    let rv0 = vc0.recruit_villager.unwrap();
    assert_eq!(rv0.capacity, BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 0, max: 2 });
    assert!(rv0.available);
    assert_eq!(rv0.blocker, None);

    let tc0 = g.tile_context(P0, armory_tile);
    assert_eq!(
        tc0.tile_building_capacity,
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 0, max: 3 })
    );
    let rk0 = tc0.recruit_option.unwrap();
    assert_eq!(rk0.capacity, BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 0, max: 3 });
    assert!(rk0.available);
    assert_eq!(rk0.blocker, None);
    assert!(g.has_meaningful_actions(P0));

    // Bind 2 Villagers to v_town (2/2 full) and 2 Knights to armory_tile (2/3 still available).
    for i in 0..2 {
        let mut v = Unit::new(UnitId(10 + i), P0, UnitKind::Villager, nbs[i as usize]);
        v.recruit_origin = Some(RecruitOrigin::Settlement(v_town));
        g.units.push(v);
    }
    for i in 0..2 {
        let mut k = Unit::new(UnitId(20 + i), P0, UnitKind::Knight, nbs[2 + i as usize]);
        k.recruit_origin = Some(RecruitOrigin::TileBuilding(armory_tile));
        g.units.push(k);
    }

    let vc_full = g.vertex_context(P0, v_town);
    let rv_full = vc_full.recruit_villager.unwrap();
    assert_eq!(rv_full.capacity, BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 2, max: 2 });
    assert!(!rv_full.available);
    assert_eq!(rv_full.blocker, Some(BlockerReason::BuildingCapacityFull { occupied: 2, max: 2 }));
    assert!(rv_full.spawn_tiles.is_empty());

    let tc_part = g.tile_context(P0, armory_tile);
    let rk_part = tc_part.recruit_option.unwrap();
    assert_eq!(rk_part.capacity, BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 2, max: 3 });
    assert!(rk_part.available);
    assert_eq!(rk_part.blocker, None);
    assert!(g.has_meaningful_actions(P0), "Armory still has 1 free slot");

    // Fill the 3rd Knight -> Armory becomes 3/3 full, disabled, and has_meaningful_actions flips false!
    let mut k3 = Unit::new(UnitId(22), P0, UnitKind::Knight, nbs[4]);
    k3.recruit_origin = Some(RecruitOrigin::TileBuilding(armory_tile));
    g.units.push(k3);

    let tc_full = g.tile_context(P0, armory_tile);
    let rk_full = tc_full.recruit_option.unwrap();
    assert_eq!(rk_full.capacity, BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 3, max: 3 });
    assert!(!rk_full.available);
    assert_eq!(rk_full.blocker, Some(BlockerReason::BuildingCapacityFull { occupied: 3, max: 3 }));
    assert!(rk_full.spawn_tiles.is_empty());
    assert!(!g.has_meaningful_actions(P0), "no meaningful actions remain once all recruitment buildings are full");
}
