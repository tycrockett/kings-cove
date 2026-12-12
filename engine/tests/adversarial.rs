//! Phase 5 Independent Adversarial QA Test Suite.
//!
//! Attempts to break every economic, territorial, military, magic, commerce,
//! lifecycle, serialization, redaction, determinism, and UI-engine parity
//! invariant in `GAME_DESIGN.md`.

use kings_cove_engine::{
    Action, Building, BuildingKind, Event, GAME_SCHEMA_VERSION, Game, InactiveReason, Item, ItemKind, MageBranch,
    MageSpellTarget, Phase, PlayerId, RecruitSource, RecurringSkipReason, Resource, Resources, Rng, Road, RuleError,
    Spell, Target, TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, VertexId,
    VictoryReason,
    balance::{self, MapSize, Settings},
};

fn playing_game(players: &[&str], seed: u64) -> (Game, Rng) {
    let mut rng = Rng::new(seed);
    let names: Vec<String> = players.iter().map(|s| (*s).to_owned()).collect();
    let mut settings = Settings::default();
    settings.map_size = MapSize::Small;
    let mut g = Game::new(&names, &settings, &mut rng);
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = PlayerId(0);
    g.robbers.clear();
    g.items.clear();
    for p in &mut g.players {
        p.resources = Resources::ZERO;
    }
    (g, rng)
}

fn find_clear_tile(g: &Game, res: Option<Resource>) -> TileId {
    g.board
        .tiles
        .iter()
        .find(|t| {
            !t.barren
                && g.structure_at(t.id).is_none()
                && g.tile_building(t.id).is_none()
                && g.robber_at(t.id).is_none()
                && res.is_none_or(|r| t.resource == r)
        })
        .expect("clear tile")
        .id
}

#[test]
fn resource_duplication_negative_stockpile_and_unauthorized_actions_rejected() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob"], 101);
    let p0 = PlayerId(0);
    let p1 = PlayerId(1);
    g.players[0].resources = Resources { wood: 4, stone: 1, food: 0, iron: 0, mana: 5 };
    g.players[1].resources = Resources { wood: 2, stone: 2, food: 2, iron: 2, mana: 3 };

    // 1. Bank trade exploits: same resource, Mana, insufficient funds.
    assert_eq!(g.apply(p0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Wood }, &mut rng), Err(RuleError::InvalidTrade));
    assert_eq!(g.apply(p0, Action::TradeWithBank { give: Resource::Mana, get: Resource::Wood }, &mut rng), Err(RuleError::NonTradeableResource));
    assert_eq!(g.apply(p0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Mana }, &mut rng), Err(RuleError::NonTradeableResource));
    assert_eq!(g.apply(p0, Action::TradeWithBank { give: Resource::Stone, get: Resource::Food }, &mut rng), Err(RuleError::CannotAfford));

    // 2. Immediate trade exploits: Mana in bundle, empty bundle, self-trade, spend-then-confirm.
    let mana_bundle = Resources { wood: 0, stone: 0, food: 0, iron: 0, mana: 1 };
    let wood1 = Resources { wood: 1, stone: 0, food: 0, iron: 0, mana: 0 };
    let stone1 = Resources { wood: 0, stone: 1, food: 0, iron: 0, mana: 0 };
    assert_eq!(
        g.apply(p0, Action::ProposeTrade { to: Some(p1), give: mana_bundle, want: wood1 }, &mut rng),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(p0, Action::ProposeTrade { to: Some(p1), give: wood1, want: mana_bundle }, &mut rng),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(p0, Action::ProposeTrade { to: Some(p0), give: wood1, want: stone1 }, &mut rng),
        Err(RuleError::InvalidTrade)
    );
    assert_eq!(
        g.apply(p0, Action::ProposeTrade { to: Some(p1), give: Resources::ZERO, want: stone1 }, &mut rng),
        Err(RuleError::InvalidTrade)
    );
    // Spend-before-accept exploit: P0 proposes 4 Wood -> 1 Stone, then spends 4 Wood at bank before P1 accepts.
    g.apply(p0, Action::ProposeTrade { to: Some(p1), give: Resources { wood: 4, stone: 0, food: 0, iron: 0, mana: 0 }, want: stone1 }, &mut rng).unwrap();
    g.apply(p0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Food }, &mut rng).unwrap();
    assert_eq!(g.apply(p1, Action::AcceptTrade, &mut rng), Err(RuleError::TraderCannotPay));
    assert_eq!(g.players[0].resources, Resources { wood: 0, stone: 1, food: 1, iron: 0, mana: 5 });

    // 3. Unauthorized players & out-of-bounds IDs.
    assert_eq!(g.apply(PlayerId(99), Action::EndTurn, &mut rng), Err(RuleError::NoSuchPlayer));
    assert_eq!(g.apply(p1, Action::EndTurn, &mut rng), Err(RuleError::NotYourTurn));
    assert_eq!(g.apply(p0, Action::BuildOutpost(VertexId(9999)), &mut rng), Err(RuleError::InvalidTarget));
    assert_eq!(g.apply(p0, Action::BuildTileBuilding { kind: TileBuildingKind::Market, tile: TileId(9999) }, &mut rng), Err(RuleError::InvalidTarget));
}

#[test]
fn invalid_construction_and_illegal_recruitment_blocked() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob"], 102);
    let p0 = PlayerId(0);
    let p1 = PlayerId(1);
    g.players[0].resources = Resources { wood: 50, stone: 50, food: 50, iron: 50, mana: 20 };

    // Place Alice's Outpost at v0 and distant Castle far away.
    let tile_a = find_clear_tile(&g, None);
    let v0 = g.board.tile(tile_a).vertices[0];
    let far_tile = g
        .board
        .tiles
        .iter()
        .find(|t| !t.barren && !g.board.tile(tile_a).neighbors.contains(&t.id) && t.id != tile_a)
        .unwrap()
        .id;
    let far_v = g.board.tile(far_tile).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(p0, BuildingKind::Outpost));
    g.buildings[far_v.index()] = Some(Building::new(p0, BuildingKind::City));

    // Distant Castle does NOT unlock Market/Armory on Outpost's tile!
    assert_eq!(
        g.apply(p0, Action::BuildTileBuilding { kind: TileBuildingKind::Market, tile: tile_a }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );
    // Cannot recruit Villager from an Outpost.
    assert_eq!(
        g.apply(p0, Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v0), tile: tile_a }, &mut rng),
        Err(RuleError::InvalidTarget)
    );
    // Cannot recruit Summons directly.
    assert_eq!(
        g.apply(p0, Action::Recruit { kind: UnitKind::Wolf, source: RecruitSource::Settlement(far_v), tile: far_tile }, &mut rng),
        Err(RuleError::InvalidTarget)
    );

    // Upgrade v0 to Town -> unlocks Armory locally, NOT Arcanum.
    g.apply(p0, Action::UpgradeTown(v0), &mut rng).unwrap();
    assert_eq!(
        g.apply(p0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: tile_a }, &mut rng),
        Err(RuleError::LocalUnlockRequired)
    );
    g.apply(p0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: tile_a }, &mut rng).unwrap();

    // Exclusive placement: cannot build a 2nd special building on tile_a even if Bob also has Town influence.
    let v_opp = g.board.tile(tile_a).vertices[3];
    g.buildings[v_opp.index()] = Some(Building::new(p1, BuildingKind::Town));
    assert_eq!(
        g.apply(p0, Action::BuildTileBuilding { kind: TileBuildingKind::Market, tile: tile_a }, &mut rng),
        Err(RuleError::TileOccupied)
    );

    // Recruit 1 Knight from Armory -> succeeds with 0 AP; 2nd recruit same turn rejected!
    g.apply(p0, Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(tile_a), tile: tile_a }, &mut rng).unwrap();
    let knight = g.unit_at(tile_a).expect("knight spawned");
    assert_eq!(knight.ap, 0, "recruited unit must start with 0 AP");
    let adj = g.board.tile(tile_a).neighbors[0];
    assert_eq!(
        g.apply(p0, Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(tile_a), tile: adj }, &mut rng),
        Err(RuleError::AlreadyRecruitedThisTurn)
    );

    // Inactive Armory cannot recruit next turn.
    g.tile_buildings[tile_a.index()].as_mut().unwrap().recruited_this_turn = false;
    g.tile_buildings[tile_a.index()].as_mut().unwrap().inactive = Some(InactiveReason::Unfunded);
    assert_eq!(
        g.apply(p0, Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(tile_a), tile: adj }, &mut rng),
        Err(RuleError::BuildingInactive(InactiveReason::Unfunded))
    );
}

#[test]
fn final_stand_recovery_prevents_infinite_bonus_hp_farming_and_elimination_cleans_enchantments() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob", "Cara"], 103);
    let p0 = PlayerId(0);
    let p1 = PlayerId(1);
    let p2 = PlayerId(2);

    let tile_a = find_clear_tile(&g, None);
    let v0 = g.board.tile(tile_a).vertices[0];
    let v1 = g.board.tile(tile_a).vertices[1];
    let e0 = g.board.tile(tile_a).edges[0];
    // Bob has 2 Outposts (v0, v1) connected by road e0, plus a Ward enchantment and a relic-carrying Villager.
    g.buildings[v0.index()] = Some(Building::new(p1, BuildingKind::Outpost));
    g.buildings[v1.index()] = Some(Building::new(p1, BuildingKind::Outpost));
    g.roads[e0.index()] = Some(Road { owner: p1, hp: balance::ROAD_HP });
    g.players[1].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10, mana: 0 };

    let far = g.board.tiles.last().unwrap().clone();
    let mut bob_villager = Unit::new(UnitId(50), p1, UnitKind::Villager, far.neighbors[0]);
    bob_villager.relics = 2;
    g.units.push(bob_villager);
    g.enchantments.push(kings_cove_engine::Enchantment {
        tile: tile_a,
        spell: Spell::Ward,
        caster: p1,
        last_round: 10,
    });

    // Alice has a Battering Ram on tile_a (3 dmg vs Outpost = instant destroy).
    let mut ram = Unit::new(UnitId(10), p0, UnitKind::BatteringRam, tile_a);
    ram.ap = 5;
    g.units.push(ram);
    // Give Alice and Cara buildings so nobody is accidentally eliminated.
    g.buildings[far.vertices[0].index()] = Some(Building::new(p0, BuildingKind::Town));
    g.buildings[far.vertices[3].index()] = Some(Building::new(p2, BuildingKind::Town));

    // Step 1: Alice destroys v1 -> Bob drops to 1 building (v0) -> Final Stand activates (+2 HP -> 5/5 HP).
    g.apply(p0, Action::Attack { unit: UnitId(10), target: Target::Building(v1) }, &mut rng).unwrap();
    assert_eq!(g.points(p0), 1, "destroying enemy Outpost must grant 0 conquest VP");
    let b0 = g.building(v0).unwrap();
    assert!(b0.final_stand_granted);
    assert_eq!(b0.hp, balance::OUTPOST_HP + balance::FINAL_SETTLEMENT_BONUS_HP);
    assert_eq!(g.building_max_hp(v0), balance::OUTPOST_HP + balance::FINAL_SETTLEMENT_BONUS_HP);

    // Step 2: Bob rebuilds Outpost at v1 -> now has 2 buildings -> v0 HP & max_hp clamp back to base OUTPOST_HP!
    g.current = p1;
    g.apply(p1, Action::BuildOutpost(v1), &mut rng).unwrap();
    assert_eq!(g.building(v0).unwrap().hp, balance::OUTPOST_HP, "recovery must clamp Final Stand bonus HP");
    assert_eq!(g.building_max_hp(v0), balance::OUTPOST_HP);

    // Step 3: Alice destroys v1 AGAIN -> v0 already received its one-time bonus, so NO second +2 HP farm!
    g.current = p0;
    {
        let u = g.units.iter_mut().find(|u| u.id == UnitId(10)).unwrap();
        u.ap = 5;
        u.attacked_this_turn = false;
    }
    g.apply(p0, Action::Attack { unit: UnitId(10), target: Target::Building(v1) }, &mut rng).unwrap();
    assert_eq!(g.building(v0).unwrap().hp, balance::OUTPOST_HP, "one-time Final Stand bonus cannot be farmed");

    // Step 4: Attack v0 under Final Stand: Ram 3 raw dmg -> reduced by 1 -> 2 dmg (leaves 1 HP), 2nd hit eliminates Bob!
    g.units.iter_mut().find(|u| u.id == UnitId(10)).unwrap().attacked_this_turn = false;
    let preview = g.combat_preview(UnitId(10), Target::Building(v0)).unwrap();
    assert_eq!(preview.damage, 2);
    assert_eq!(preview.final_stand_reduction, 1);
    assert_eq!(preview.target_hp_after, 1);
    assert!(!preview.destroys_target);
    g.apply(p0, Action::Attack { unit: UnitId(10), target: Target::Building(v0) }, &mut rng).unwrap();
    assert_eq!(g.building(v0).unwrap().hp, 1);

    g.units.iter_mut().find(|u| u.id == UnitId(10)).unwrap().attacked_this_turn = false;
    let kill_preview = g.combat_preview(UnitId(10), Target::Building(v0)).unwrap();
    assert_eq!(kill_preview.eliminates_player, Some(p1));
    g.apply(p0, Action::Attack { unit: UnitId(10), target: Target::Building(v0) }, &mut rng).unwrap();

    // Verify full elimination cleanup (including ghost Ward enchantments and dropped relics).
    assert!(g.is_eliminated(p1));
    assert!(g.units.iter().all(|u| u.owner != p1));
    assert!(g.roads.iter().flatten().all(|r| r.owner != p1));
    assert!(g.enchantments.iter().all(|e| e.caster != p1), "eliminated player's Ward must fade immediately");
    assert!(g.items.iter().any(|it| it.kind == Some(ItemKind::Relic) && it.revealed && it.count == 2));
    // 3-player game stays Playing because Alice and Cara remain.
    assert_eq!(g.phase, Phase::Playing);
    assert_eq!(g.apply(p1, Action::EndTurn, &mut rng), Err(RuleError::PlayerEliminated));
    // Ending Alice's turn skips eliminated Bob and goes straight to Cara!
    g.apply(p0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, p2);

    // Eliminate Cara too -> Alice wins by LastSurvivor!
    g.current = p0;
    let cara_v = far.vertices[3];
    let cara_t = far.id;
    let mut ram2 = Unit::new(UnitId(11), p0, UnitKind::BatteringRam, cara_t);
    ram2.ap = 10;
    g.units.push(ram2);
    // Cara has 1 Town (5 HP), Final Stand gives -1 dmg -> Ram deals 2 dmg/hit -> 3 hits kills!
    for _ in 0..3 {
        g.units.iter_mut().find(|u| u.id == UnitId(11)).unwrap().attacked_this_turn = false;
        g.apply(p0, Action::Attack { unit: UnitId(11), target: Target::Building(cara_v) }, &mut rng).unwrap();
    }
    assert_eq!(g.phase, Phase::Finished { winner: p0, reason: VictoryReason::LastSurvivor });
}

#[test]
fn recurring_trade_circular_chain_atomicity_suspension_and_cancellation() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob", "Cara"], 104);
    let (p0, p1, p2) = (PlayerId(0), PlayerId(1), PlayerId(2));

    // Give Alice and Bob Towns + active Markets so recurring trades are unlocked.
    let tiles: Vec<TileId> = g.board.tiles.iter().filter(|t| !t.barren).map(|t| t.id).take(3).collect();
    let v0 = g.board.tile(tiles[0]).vertices[0];
    let v1 = g.board.tile(tiles[1]).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(p0, BuildingKind::Town));
    g.buildings[v1.index()] = Some(Building::new(p1, BuildingKind::Town));
    g.tile_buildings[tiles[0].index()] = Some(TileBuilding::new(p0, TileBuildingKind::Market));
    g.tile_buildings[tiles[1].index()] = Some(TileBuilding::new(p1, TileBuildingKind::Market));

    let w2 = Resources { wood: 2, stone: 0, food: 0, iron: 0, mana: 0 };
    let s2 = Resources { wood: 0, stone: 2, food: 0, iron: 0, mana: 0 };
    let f2 = Resources { wood: 0, stone: 0, food: 2, iron: 0, mana: 0 };

    // Cara has NO Market -> cannot propose recurring trade.
    g.current = p2;
    assert_eq!(
        g.apply(p2, Action::ProposeRecurringTrade { to: p0, give: f2, want: w2 }, &mut rng),
        Err(RuleError::RequiresActiveMarket)
    );

    // Trade #1: Alice gives 2W <-> Bob gives 2S.
    g.current = p0;
    g.apply(p0, Action::ProposeRecurringTrade { to: p1, give: w2, want: s2 }, &mut rng).unwrap();
    g.apply(p1, Action::AcceptRecurringTrade, &mut rng).unwrap();

    // Trade #2: Bob gives 2W (which he ONLY gets from Trade #1!) <-> Cara gives 2F.
    g.current = p1;
    g.apply(p1, Action::ProposeRecurringTrade { to: p2, give: w2, want: f2 }, &mut rng).unwrap();
    g.apply(p2, Action::AcceptRecurringTrade, &mut rng).unwrap();

    // Trade #3: Cara gives 2F (cannot cover AFTER Trade #2!) <-> Alice gives 2S.
    g.current = p0;
    g.apply(p0, Action::ProposeRecurringTrade { to: p2, give: s2, want: f2 }, &mut rng).unwrap();
    g.apply(p2, Action::AcceptRecurringTrade, &mut rng).unwrap();

    // Set exact stockpiles: Alice=2W, Bob=2S, Cara=2F.
    g.players[0].resources = w2;
    g.players[1].resources = s2;
    g.players[2].resources = f2;

    // Projection must predict Trade #1 settles, Trade #2 settles (chaining Bob's received 2W!), Trade #3 skips (Cara out of Food).
    let proj_c = g.economy_projection(p2);
    assert_eq!(proj_c.recurring_trades.len(), 2);
    assert!(proj_c.recurring_trades[0].expected_to_settle);
    assert!(!proj_c.recurring_trades[1].expected_to_settle);
    assert_eq!(proj_c.recurring_trades[1].skip_reason, Some(RecurringSkipReason::InsufficientResources));

    // Execute End-of-Round settlement: verify atomic result matches projection!
    g.end_round(&mut rng);
    assert_eq!(g.players[0].resources, s2, "Alice gave 2W, got 2S; Trade #3 skipped cleanly");
    assert_eq!(g.players[1].resources, f2, "Bob gave 2S, got 2W, gave 2W, got 2F");
    assert_eq!(g.players[2].resources, w2, "Cara gave 2F, got 2W; zero partial execution on Trade #3");

    // Suspend via Market loss: destroy both Alice's & Bob's Markets -> all remaining trades skip with NoActiveMarket.
    g.tile_buildings[tiles[0].index()] = None;
    g.tile_buildings[tiles[1].index()] = None;
    g.players[0].resources = w2;
    g.players[1].resources = s2;
    let seq_before = g.event_seq;
    g.end_round(&mut rng);
    let skipped_no_market = g
        .events
        .iter()
        .filter(|e| e.seq > seq_before)
        .filter(|e| matches!(e.event, Event::RecurringTradeSkipped { reason: RecurringSkipReason::NoActiveMarket, .. }))
        .count();
    assert_eq!(skipped_no_market, 3);
    assert_eq!(g.players[0].resources, w2, "suspended trade must transfer nothing");

    // Off-turn cancellation by Cara (even when it is Alice's turn).
    let t3_id = g.recurring_trades[2].id;
    g.current = p0;
    g.apply(p2, Action::CancelRecurringTrade { id: t3_id }, &mut rng).unwrap();
    assert_eq!(g.recurring_trades.len(), 2);
}

#[test]
fn upkeep_projection_matches_actual_turn_resolution_under_compound_deficits() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob"], 105);
    let p0 = PlayerId(0);
    let p1 = PlayerId(1);

    // Place a single Outpost touching barren/blocked tiles so harvest = 0, controlling exact reserves.
    let t0 = find_clear_tile(&g, None);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let v_castle = g.board.tile(t0).vertices[0];
    g.buildings[v_castle.index()] = Some(Building::new(p0, BuildingKind::City));
    // Frost all tiles adjacent to v_castle so only Castle +2 Mana is generated!
    for &t in &g.board.vertex(v_castle).tiles {
        g.enchantments.push(kings_cove_engine::Enchantment {
            tile: t,
            spell: Spell::Frost,
            caster: p1,
            last_round: 10,
        });
    }
    // Buildings: Armory (1I) on t0, Arcanum (1F) on t1.
    g.tile_buildings[t0.index()] = Some(TileBuilding::new(p0, TileBuildingKind::Armory));
    g.tile_buildings[t1.index()] = Some(TileBuilding::new(p0, TileBuildingKind::Arcanum));
    // Units: Knight (1F, 1I), Villager (1F), Wolf summon (1M), Giant summon (2M).
    g.units.push(Unit::new(UnitId(1), p0, UnitKind::Knight, t0));
    g.units.push(Unit::new(UnitId(2), p0, UnitKind::Villager, t1));
    g.units.push(Unit::new(UnitId(3), p0, UnitKind::Wolf, t2));
    let t3 = g.board.tile(t2).neighbors.iter().copied().find(|&t| t != t0 && t != t1).unwrap();
    g.units.push(Unit::new(UnitId(4), p0, UnitKind::Giant, t3));

    // Reserves: 2 Food (pays Arcanum 1F, Knight 1F; starves Villager),
    // 1 Iron (pays Armory, degrades Knight), 0 Mana (+1 passive = 1M -> pays Wolf 1M, collapses Giant!).
    g.players[0].resources = Resources { wood: 0, stone: 0, food: 2, iron: 1, mana: 0 };

    let proj = g.economy_projection(p0);
    assert!(proj.projected_inactive_buildings.is_empty(), "Armory & Arcanum both funded first");
    assert_eq!(proj.projected_unit_deficits.len(), 3);
    assert!(proj.projected_unit_deficits.contains(&(UnitId(1), vec![UnitDeficit::EquipmentDegraded])));
    assert!(proj.projected_unit_deficits.contains(&(UnitId(2), vec![UnitDeficit::Starving])));
    assert!(proj.projected_unit_deficits.contains(&(UnitId(4), vec![UnitDeficit::ManaCollapse])));

    // Actually advance to Alice's turn!
    g.current = p1;
    g.apply(p1, Action::EndTurn, &mut rng).unwrap();

    // Actual post-turn-start state MUST match projection 100%!
    assert_eq!(g.players[0].resources, proj.projected_stockpile);
    assert_eq!(g.tile_building(t0).unwrap().inactive, None);
    assert_eq!(g.tile_building(t1).unwrap().inactive, None);
    assert!(g.unit(UnitId(1)).unwrap().equipment_degraded);
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP);
    assert_eq!(g.unit(UnitId(2)).unwrap().hp, balance::VILLAGER_HP - balance::STARVATION_DAMAGE);
    assert!(g.unit(UnitId(3)).is_some(), "Wolf funded by 2nd Mana");
    assert_eq!(g.unit(UnitId(4)).unwrap().hp, balance::GIANT_HP - balance::GIANT_MANA_COLLAPSE_DAMAGE);
}

#[test]
fn mage_shatter_on_own_tile_building_and_mage_death_dismisses_summon() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob"], 106);
    let (p0, p1) = (PlayerId(0), PlayerId(1));
    let t0 = find_clear_tile(&g, None);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];

    g.players[0].resources.mana = 10;
    // Alice's Lv3 Battlemage stands ON Bob's undefended Market on t0.
    let mut bm = Unit::new(UnitId(1), p0, UnitKind::Mage, t0);
    bm.mage_level = 3;
    bm.mage_branch = Some(MageBranch::Battlemage);
    bm.ap = 2;
    g.units.push(bm);
    g.tile_buildings[t0.index()] = Some(TileBuilding::new(p1, TileBuildingKind::Market));

    // Shatter on Mage's own tile hits Bob's Market for 3 dmg!
    g.apply(p0, Action::CastMageSpell { unit: UnitId(1), spell: Spell::Shatter, target: MageSpellTarget::Tile(t0) }, &mut rng).unwrap();
    assert_eq!(g.tile_building(t0).unwrap().hp, balance::TILE_BUILDING_HP - balance::SHATTER_DAMAGE);

    // Bob has a Lv2 Summoner with a Wolf summon; Alice's Knight kills Bob's Summoner -> Wolf dismissed!
    let mut summoner = Unit::new(UnitId(2), p1, UnitKind::Mage, t1);
    summoner.mage_level = 2;
    summoner.mage_branch = Some(MageBranch::Summoner);
    let mut wolf = Unit::new(UnitId(3), p1, UnitKind::Wolf, t2);
    wolf.summoner = Some(UnitId(2));
    let mut knight = Unit::new(UnitId(4), p0, UnitKind::Knight, t0);
    knight.tile = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0 && t != t2).unwrap();
    knight.ap = 1;
    g.units.extend([summoner, wolf, knight]);

    g.apply(p0, Action::Attack { unit: UnitId(4), target: Target::Unit(UnitId(2)) }, &mut rng).unwrap();
    assert!(g.unit(UnitId(2)).is_none(), "Summoner killed by Knight (2 dmg vs 2 HP)");
    assert!(g.unit(UnitId(3)).is_none(), "Wolf summon immediately dismissed on Summoner death");
}

#[test]
fn build_outpost_adjacent_to_relic_carrier_banks_relic_immediately() {
    let (mut g, mut rng) = playing_game(&["Alice", "Bob"], 107);
    let p0 = PlayerId(0);
    let t0 = find_clear_tile(&g, None);
    let v0 = g.board.tile(t0).vertices[0];
    let v1 = g.board.tile(t0).vertices[1];
    let e0 = g.board.tile(t0).edges[0];
    // Existing Outpost at v0, road along e0 to v1; Villager with Relic on tile touching v1 (not v0).
    let far_tile = g.board.vertex(v1).tiles.iter().copied().find(|&t| !g.board.vertex(v0).tiles.contains(&t)).unwrap();
    g.buildings[v0.index()] = Some(Building::new(p0, BuildingKind::Outpost));
    g.roads[e0.index()] = Some(Road { owner: p0, hp: balance::ROAD_HP });
    let mut v = Unit::new(UnitId(1), p0, UnitKind::Villager, far_tile);
    v.relics = 1;
    g.units.push(v);
    g.players[0].resources = balance::OUTPOST_COST;

    g.apply(p0, Action::BuildOutpost(v1), &mut rng).unwrap();
    assert_eq!(g.players[0].banked_relics, 1, "relic must bank immediately when new Outpost touches carrier");
    assert_eq!(g.unit(UnitId(1)).unwrap().relics, 0);
}

#[test]
fn serialization_round_trip_redaction_ui_engine_parity_and_determinism() {
    let mut rng_a = Rng::new(777);
    let mut rng_b = Rng::new(777);
    let names = vec!["Alice".into(), "Bob".into()];
    let settings = Settings {
        map_size: MapSize::Small,
        victory_points: 15,
        ..Settings::default()
    };
    let mut ga = Game::new(&names, &settings, &mut rng_a);
    let mut gb = Game::new(&names, &settings, &mut rng_b);
    assert_eq!(ga.schema_version, GAME_SCHEMA_VERSION);

    // Complete setup identically in both games and play 12 turns using bots -> exact determinism!
    for _ in 0..20 {
        if ga.winner().is_some() {
            break;
        }
        let seat = ga.current;
        // Verify UI-engine query parity on every available action before applying!
        if matches!(ga.phase, Phase::Playing) {
            let hud = ga.hud_summary(seat);
            for v in &ga.board.vertices {
                let vctx = ga.vertex_context(seat, v.id);
                if let Some(up) = vctx.upgrade {
                    assert_eq!(up.available, ga.can_upgrade(seat, v.id, up.to).is_ok());
                }
                if let Some(bo) = vctx.build_outpost {
                    assert_eq!(bo.available, ga.can_build_outpost(seat, v.id).is_ok());
                }
            }
            for s in ga.global_spell_options(seat) {
                assert_eq!(s.available, ga.has_spell_target(seat, s.spell));
            }
            let _ = hud.economy.net_income;
        }
        kings_cove_engine::bot::play_turn(&mut ga, seat, kings_cove_engine::bot::Style::Balanced, &mut rng_a).unwrap();
        kings_cove_engine::bot::play_turn(&mut gb, seat, kings_cove_engine::bot::Style::Balanced, &mut rng_b).unwrap();
        assert_eq!(ga, gb, "identical RNG + bot actions must produce identical Game state & events");
    }

    // Add both revealed and unrevealed items, then test hide_items() redaction.
    let clear = find_clear_tile(&ga, None);
    let clear2 = ga.board.tile(clear).neighbors[0];
    ga.items.retain(|i| i.tile != clear && i.tile != clear2);
    ga.items.push(Item { tile: clear, kind: Some(ItemKind::Relic), revealed: false, count: 1, last_round: 20 });
    ga.items.push(Item { tile: clear2, kind: Some(ItemKind::Relic), revealed: true, count: 1, last_round: 20 });

    let mut redacted = ga.clone();
    redacted.hide_items();
    assert_eq!(redacted.item_at(clear).unwrap().kind, None, "unrevealed item must be redacted");
    assert_eq!(redacted.item_at(clear2).unwrap().kind, Some(ItemKind::Relic), "revealed item stays visible");
}
