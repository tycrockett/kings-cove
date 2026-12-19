use kings_cove_engine::{
    Action, Board, Building, BuildingKind, Event, Game, InactiveReason, Item, ItemKind, MageBranch, MageSpellTarget,
    Phase, PlayerId, RepairTarget, Resource, Resources, Rng, Road, Robber, RobberId, RuleError, Spell, Structure,
    StructureKind, TileBuilding, TileBuildingKind, TileId, Unit, UnitDeficit, UnitId, UnitKind, balance,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

/// Builds a deterministic 19-tile (radius 2) Playing game with non-rich,
/// non-barren tiles, zero starting reserves, and no robbers/items/structures.
fn custom_game() -> Game {
    let mut board = Board::hexagon(2);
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

fn spawn_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(id, owner, kind, tile);
    u.ap = kind.max_ap();
    u.action_ready = true;
    g.units.push(u);
    id
}

fn spawn_robber(g: &mut Game, tile: TileId) -> RobberId {
    let id = RobberId(g.next_piece_id);
    g.next_piece_id += 1;
    g.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
    id
}

fn events_since(g: &Game, seq_before: u64) -> Vec<Event> {
    g.events.iter().filter(|e| e.seq > seq_before).map(|e| e.event.clone()).collect()
}

fn advance_to_player(g: &mut Game, target: PlayerId, rng: &mut Rng) {
    for _ in 0..8 {
        if g.current == target {
            return;
        }
        let cur = g.current;
        g.apply(cur, Action::EndTurn, rng).unwrap();
    }
    panic!("failed to reach player {target:?}");
}

fn full_round_back_to(g: &mut Game, player: PlayerId, rng: &mut Rng) {
    assert_eq!(g.current, player);
    g.apply(player, Action::EndTurn, rng).unwrap();
    advance_to_player(g, player, rng);
}

#[test]
fn passive_mana_rate_capacity_castles_overflow_and_projection() {
    let mut g = custom_game();
    let mut rng = Rng::new(1);

    // Find 2 distinct vertices for P1.
    let v0 = g.board.tile(TileId(0)).vertices[0];
    let v1 = g.board.tile(TileId(0)).vertices[3];

    // 0 Castles (only a Town): base capacity is 3, passive rate is +1/turn.
    g.buildings[v0.index()] = Some(Building::new(P1, BuildingKind::Town));
    assert_eq!(g.mana_capacity(P1), balance::BASE_MANA_CAPACITY);
    assert_eq!(g.projected_mana_income(P1), balance::BASE_MANA_INCOME);
    let proj0 = g.economy_projection(P1);
    assert_eq!(proj0.mana_capacity, 3);
    assert_eq!(proj0.production.passive_mana, 1);
    assert_eq!(proj0.production.total.mana, 1);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P1);
    assert_eq!(g.players[P1.index()].resources.mana, 1);
    assert_eq!(g.players[P1.index()].resources, proj0.projected_stockpile);
    assert!(events_since(&g, seq).contains(&Event::ManaGenerated {
        player: P1,
        castles: 0,
        amount: balance::BASE_MANA_INCOME,
    }));

    // Fill to base capacity (3/3): next turn generates 0 mana and emits no ManaGenerated event.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.players[P1.index()].resources.mana = balance::BASE_MANA_CAPACITY;
    assert_eq!(g.projected_mana_income(P1), 0);
    let proj_full = g.economy_projection(P1);
    assert_eq!(proj_full.production.passive_mana, 0);
    assert_eq!(proj_full.projected_stockpile.mana, 3);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[P1.index()].resources.mana, 3);
    assert!(!events_since(&g, seq).iter().any(|e| matches!(e, Event::ManaGenerated { .. })));

    // Upgrade Town to 1 Castle: capacity jumps 3 -> 6, rate stays +1/turn!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.buildings[v0.index()] = Some(Building::new(P1, BuildingKind::City));
    assert_eq!(g.mana_capacity(P1), balance::BASE_MANA_CAPACITY + balance::CASTLE_MANA_CAPACITY);
    assert_eq!(g.projected_mana_income(P1), balance::BASE_MANA_INCOME);
    let proj1 = g.economy_projection(P1);
    assert_eq!(proj1.mana_capacity, 6);
    assert_eq!(proj1.production.passive_mana, 1);
    assert_eq!(proj1.production.total.mana, 1);
    assert_eq!(proj1.net_income.mana, 1);
    assert_eq!(proj1.projected_stockpile.mana, 4);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[P1.index()].resources.mana, 4);
    assert_eq!(g.players[P1.index()].resources, proj1.projected_stockpile);
    assert!(events_since(&g, seq).contains(&Event::ManaGenerated {
        player: P1,
        castles: 1,
        amount: balance::BASE_MANA_INCOME,
    }));

    // Add a 2nd Castle (cap 9) + an active Arcanum (1F upkeep, +1M/turn): rate is 1 base + 1 Arcanum = +2/turn!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.players[P1.index()].resources.food = 2;
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::City));
    g.tile_buildings[TileId(0).index()] = Some(TileBuilding::new(P1, TileBuildingKind::Arcanum));
    assert_eq!(g.mana_capacity(P1), 9);
    assert_eq!(g.projected_mana_income(P1), balance::BASE_MANA_INCOME + balance::ARCANUM_MANA_INCOME);
    let proj2 = g.economy_projection(P1);
    assert_eq!(proj2.mana_capacity, 9);
    assert_eq!(proj2.production.passive_mana, 2);
    assert_eq!(proj2.production.total.mana, 2);
    assert_eq!(proj2.upkeep.total.mana, 0);
    assert_eq!(proj2.net_income.mana, 2);
    assert_eq!(proj2.projected_stockpile.mana, 6);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[P1.index()].resources.mana, 6);
    assert_eq!(g.players[P1.index()].resources, proj2.projected_stockpile);
    assert!(events_since(&g, seq).contains(&Event::ManaGenerated { player: P1, castles: 2, amount: 2 }));

    // Destroy both Castles: cap drops back to 3, existing 6 mana is preserved (not deleted),
    // and passive regen pauses (0/turn) until mana drops below cap.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.buildings[v0.index()] = None;
    g.buildings[v1.index()] = None;
    g.tile_buildings[TileId(0).index()] = None;
    assert_eq!(g.mana_capacity(P1), 3);
    assert_eq!(g.projected_mana_income(P1), 0);
    assert_eq!(g.players[P1.index()].resources.mana, 6);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[P1.index()].resources.mana, 6);
    assert!(!events_since(&g, seq).iter().any(|e| matches!(e, Event::ManaGenerated { .. })));
}

#[test]
fn global_spells_spend_shared_mana_with_no_cooldown_or_per_turn_cap() {
    let mut g = custom_game();
    let mut rng = Rng::new(2);

    // Give P0 a Town on an interior vertex touching 3 tiles and an Outpost sharing one tile.
    let center = TileId(9); // interior tile on radius-2 board
    let v_town = g.board.tile(center).vertices[0];
    let v_outpost = g.board.tile(center).vertices[3];
    g.buildings[v_town.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v_outpost.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    g.board.tiles[center.index()].resource = Resource::Wood;
    g.board.tiles[center.index()].rich = true; // Town yields 2*2 = 4, Outpost yields 1 -> 5 normal, 10 with Luck!

    // Place a robber on a tile not touching P0's buildings, and an item on a destination tile.
    let robber_start = TileId(0);
    let robber_dest = TileId(1);
    let rid = spawn_robber(&mut g, robber_start);
    g.items.push(Item { tile: robber_dest, kind: Some(ItemKind::IronOre), revealed: true, count: 1, last_round: 10 });

    // 0 Mana -> all Global spells rejected with InsufficientMana and has_spell_target == false.
    assert!(!g.has_spell_target(P0, Spell::Windfall));
    assert!(!g.has_spell_target(P0, Spell::Luck));
    assert!(!g.has_spell_target(P0, Spell::Lure));
    assert_eq!(g.can_cast(P0, Spell::Windfall, &[]), Err(RuleError::InsufficientMana));
    assert_eq!(g.can_cast(P0, Spell::Luck, &[center]), Err(RuleError::InsufficientMana));
    assert_eq!(g.can_cast(P0, Spell::Lure, &[robber_start, robber_dest]), Err(RuleError::InsufficientMana));

    // Passing a Mage spell to CastSpell returns SpellNotKnown.
    assert_eq!(g.can_cast(P0, Spell::Bolt, &[center]), Err(RuleError::SpellNotKnown));
    // Wrong tile count returns InvalidTarget.
    assert_eq!(g.can_cast(P0, Spell::Windfall, &[center]), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_cast(P0, Spell::Luck, &[]), Err(RuleError::InvalidTarget));

    // Give P0 exactly enough mana to cast ALL THREE Global spells on the SAME turn (4 + 3 + 2 = 9M)!
    g.players[P0.index()].resources.mana = balance::spell_mana_cost(Spell::Windfall)
        + balance::spell_mana_cost(Spell::Luck)
        + balance::spell_mana_cost(Spell::Lure);
    assert!(g.has_spell_target(P0, Spell::Windfall));
    assert!(g.has_spell_target(P0, Spell::Luck));
    assert!(g.has_spell_target(P0, Spell::Lure));

    // 1) Cast Lure (2M): relocates robber, freezes through current round, steals item on landing.
    let seq = g.event_seq;
    g.apply(P0, Action::CastSpell { spell: Spell::Lure, tiles: vec![robber_start, robber_dest] }, &mut rng).unwrap();
    assert_eq!(
        g.players[P0.index()].resources.mana,
        balance::spell_mana_cost(Spell::Windfall) + balance::spell_mana_cost(Spell::Luck)
    );
    let r = g.robber(rid).unwrap();
    assert_eq!(r.tile, robber_dest);
    assert_eq!(r.frozen_through_round, g.round);
    assert!(g.item_at(robber_dest).is_none(), "robber landing should steal item");
    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::SpellCast {
        player: P0,
        spell: Spell::Lure,
        tiles: vec![robber_start, robber_dest],
    }));
    assert!(evs.contains(&Event::RobberRelocated { player: P0, robber: rid, from: robber_start, to: robber_dest }));
    assert!(evs.contains(&Event::ItemStolen { tile: robber_dest }));

    // 2) Cast Luck (3M) on the SAME turn: 2x normal yield across Town (4) + Outpost (1) = 10 Wood.
    let wood_before = g.players[P0.index()].resources.wood;
    let seq = g.event_seq;
    g.apply(P0, Action::CastSpell { spell: Spell::Luck, tiles: vec![center] }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, balance::spell_mana_cost(Spell::Windfall));
    assert_eq!(g.players[P0.index()].resources.wood, wood_before + 10);
    assert!(events_since(&g, seq).contains(&Event::Produced {
        player: P0,
        tile: center,
        resource: Resource::Wood,
        amount: 10,
    }));

    // 3) Cast Windfall (4M) on the SAME turn: harvests all adjacent unblocked non-barren tiles in TileId order!
    let seq = g.event_seq;
    g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 0);
    let evs = events_since(&g, seq);
    let produced_tiles: Vec<TileId> = evs
        .iter()
        .filter_map(|e| match e {
            Event::Produced { player: P0, tile, .. } => Some(*tile),
            _ => None,
        })
        .collect();
    let mut sorted_tiles = produced_tiles.clone();
    sorted_tiles.sort();
    assert_eq!(produced_tiles, sorted_tiles, "Windfall must emit Event::Produced in ascending TileId order");
    assert!(evs.iter().any(|e| matches!(e, Event::WindfallPaid { player: P0, gained } if !gained.is_empty())));

    // Consecutive round check: give 2M and cast Lure again on Round 2 with zero cooldown.
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.round, 2);
    let robber_pos = g.robber(rid).unwrap().tile;
    let open_tile = g.board.tile_ids().find(|&t| !g.occupied(t) && t != robber_pos).unwrap();
    g.players[P0.index()].resources.mana = balance::spell_mana_cost(Spell::Lure);
    g.apply(P0, Action::CastSpell { spell: Spell::Lure, tiles: vec![robber_pos, open_tile] }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 0);
    assert_eq!(g.robber(rid).unwrap().tile, open_tile);
}

#[test]
fn global_spell_scroll_bypasses_mana_cost_and_consumes_single_scroll() {
    let mut g = custom_game();
    let mut rng = Rng::new(3);

    let v0 = g.board.tile(TileId(0)).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.players[P0.index()].resources.mana = 0;
    g.players[P0.index()].scrolls = vec![Spell::Windfall, Spell::Windfall];

    assert_eq!(g.spell_mana_cost(P0, Spell::Windfall), 0);
    assert_eq!(g.spell_price(P0, Spell::Windfall), Resources::ZERO);
    assert!(g.has_spell_target(P0, Spell::Windfall));

    // Cast twice for 0 Mana using the two scrolls.
    g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].scrolls.len(), 1);
    assert_eq!(g.players[P0.index()].resources.mana, 0);

    g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    assert!(g.players[P0.index()].scrolls.is_empty());
    assert_eq!(g.players[P0.index()].resources.mana, 0);

    // Third cast fails with InsufficientMana.
    assert_eq!(g.spell_mana_cost(P0, Spell::Windfall), balance::spell_mana_cost(Spell::Windfall));
    assert!(!g.has_spell_target(P0, Spell::Windfall));
    assert_eq!(
        g.apply(P0, Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng),
        Err(RuleError::InsufficientMana)
    );
}

#[test]
fn mage_xp_upgrades_all_three_branches_and_errors() {
    let mut g = custom_game();
    let mut rng = Rng::new(4);

    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, TileId(0));
    let enemy_mage = spawn_unit(&mut g, P1, UnitKind::Mage, TileId(1));

    // Invalid targets / ownership / XP errors.
    assert_eq!(
        g.can_upgrade_mage(P0, villager, Some(MageBranch::Warden)),
        Err(RuleError::InvalidTarget)
    );
    assert_eq!(
        g.can_upgrade_mage(P0, enemy_mage, Some(MageBranch::Warden)),
        Err(RuleError::NotYourUnit)
    );
    assert_eq!(
        g.can_upgrade_mage(P0, UnitId(999), Some(MageBranch::Warden)),
        Err(RuleError::NoSuchUnit)
    );

    let branches = [
        (MageBranch::Warden, Spell::Mend, Spell::Ward, TileId(2)),
        (MageBranch::Battlemage, Spell::Bolt, Spell::Shatter, TileId(3)),
        (MageBranch::Summoner, Spell::SummonWolf, Spell::SummonGiant, TileId(4)),
    ];

    for (branch, lv2_spell, lv3_spell, tile) in branches {
        let mage = spawn_unit(&mut g, P0, UnitKind::Mage, tile);
        // Upgrade does NOT require AP: set AP to 0 to verify.
        g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 0;

        // Lv1 without branch rejected; Lv1 without enough per-unit XP rejected.
        assert_eq!(g.can_upgrade_mage(P0, mage, None), Err(RuleError::InvalidTarget));
        g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = balance::MAGE_LV2_XP - 1;
        assert_eq!(g.can_upgrade_mage(P0, mage, Some(branch)), Err(RuleError::NotEnoughXp));

        // Grant exact cumulative XP for Lv2 (2 XP).
        g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = balance::MAGE_LV2_XP;

        let seq = g.event_seq;
        g.apply(P0, Action::UpgradeMage { unit: mage, branch: Some(branch) }, &mut rng).unwrap();
        let u = g.unit(mage).unwrap();
        assert_eq!(u.level, 2);
        assert_eq!(u.mage_branch, Some(branch));
        assert!(u.knows_spell(Spell::HexWard));
        assert!(u.knows_spell(Spell::Bounty));
        assert!(u.knows_spell(lv2_spell));
        assert!(!u.knows_spell(lv3_spell));
        assert_eq!(u.xp, balance::MAGE_LV2_XP);
        assert!(events_since(&g, seq).contains(&Event::MageUpgraded {
            player: P0,
            unit: mage,
            branch,
            level: 2,
        }));

        // Casting spells grants +1 XP per cast; upon hitting MAGE_LV3_XP (5), Lv3 auto-unlocks!
        g.players[P0.index()].resources.mana = 20;
        let adj_tile = g.board.tile(tile).neighbors[0];
        let needed = balance::MAGE_LV3_XP - balance::MAGE_LV2_XP;
        for step in 0..needed {
            {
                let u = g.units.iter_mut().find(|u| u.id == mage).unwrap();
                u.cast_this_turn = false;
                u.action_ready = true;
            }
            let seq = g.event_seq;
            g.apply(
                P0,
                Action::CastMageSpell { unit: mage, spell: Spell::Bounty, target: MageSpellTarget::Tile(adj_tile) },
                &mut rng,
            )
            .unwrap();
            if step + 1 == needed {
                let evs = events_since(&g, seq);
                assert!(evs.contains(&Event::MageUpgraded {
                    player: P0,
                    unit: mage,
                    branch,
                    level: 3,
                }));
            }
        }
        let u = g.unit(mage).unwrap();
        assert_eq!(u.level, 3);
        assert_eq!(u.mage_branch, Some(branch));
        assert!(u.knows_spell(lv3_spell));
        assert_eq!(u.xp, balance::MAGE_LV3_XP);

        // Lv3 is max level.
        g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = 10;
        assert_eq!(g.can_upgrade_mage(P0, mage, None), Err(RuleError::MageMaxLevel));
    }
}

#[test]
fn mage_hex_ward_bounty_ap_limit_mana_cost_replacement_and_no_cross_round_cooldown() {
    let mut g = custom_game();
    let mut rng = Rng::new(5);

    let center = TileId(9);
    let adj = g.board.tile(center).neighbors[0];
    let adj_other = g.board.tile(adj).neighbors.iter().copied().find(|&t| t != center && !g.board.are_adjacent(center, t)).unwrap();
    let barren_tile = g.board.tile(center).neighbors[1];
    g.board.tiles[barren_tile.index()].barren = true;
    let far_tile = g
        .board
        .tile_ids()
        .find(|&t| t != center && !g.board.are_adjacent(center, t))
        .unwrap();

    // Give P0 a Town touching `adj` plus Food to cover Mage upkeep across rounds.
    let v_adj = g.board.tile(adj).vertices[0];
    g.buildings[v_adj.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.players[P0.index()].resources.food = 10;

    let mage2_tile = g.board.tile(center).neighbors[2];
    let mage1 = spawn_unit(&mut g, P0, UnitKind::Mage, center);
    let mage2 = spawn_unit(&mut g, P0, UnitKind::Mage, mage2_tile);
    let enemy_on_adj = spawn_unit(&mut g, P1, UnitKind::Knight, adj);
    let enemy_adjacent = spawn_unit(&mut g, P1, UnitKind::Knight, adj_other);

    // 0 Mana -> InsufficientMana and empty mage_spell_targets.
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::HexWard, MageSpellTarget::Tile(adj)),
        Err(RuleError::InsufficientMana)
    );
    assert!(g.mage_spell_targets(P0, mage1, Spell::HexWard).is_empty());

    // Give plenty of Mana.
    g.players[P0.index()].resources.mana = 20;

    // HexWard works on barren tiles too (unlike Bounty), and rejects out-of-range tiles.
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::HexWard, MageSpellTarget::Tile(barren_tile)),
        Ok(())
    );
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::Bounty, MageSpellTarget::Tile(barren_tile)),
        Err(RuleError::SpellTarget)
    );
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::HexWard, MageSpellTarget::Tile(far_tile)),
        Err(RuleError::NotAdjacent)
    );
    // Global spell rejected in CastMageSpell.
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::Windfall, MageSpellTarget::Tile(adj)),
        Err(RuleError::SpellNotKnown)
    );

    // Mage 1 casts Hex Ward (2M) on `adj`: strikes ONLY `adj` (not `adj_other`)!
    g.apply(P0, Action::CastMageSpell { unit: mage1, spell: Spell::HexWard, target: MageSpellTarget::Tile(adj) }, &mut rng)
        .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 18);
    assert_eq!(
        g.unit(mage1).unwrap().ap,
        balance::MAGE_AP,
        "casting consumes the per-turn Action without spending movement points"
    );
    assert!(!g.unit(mage1).unwrap().action_ready);
    assert!(g.unit(mage1).unwrap().cast_this_turn);
    assert_eq!(g.enchantment_at(adj).unwrap().spell, Spell::HexWard);
    assert_eq!(g.enchantment_at(adj).unwrap().last_round, 1 + balance::WARD_ROUNDS - 1);
    assert_eq!(
        g.unit(enemy_on_adj).unwrap().hp,
        balance::KNIGHT_HP - balance::WARD_DAMAGE,
        "Hex Ward must strike enemy standing on target tile"
    );
    assert_eq!(
        g.unit(enemy_adjacent).unwrap().hp,
        balance::KNIGHT_HP,
        "single-tile Hex Ward must NOT strike enemies on neighboring tiles"
    );
    assert!(g.warded_against(adj, P1));
    assert!(!g.warded_against(adj_other, P1));

    // Mage 1 cannot cast a second spell this turn even with 1 AP and 18 Mana.
    assert_eq!(
        g.can_cast_mage_spell(P0, mage1, Spell::Bounty, MageSpellTarget::Tile(center)),
        Err(RuleError::AlreadyCastThisTurn)
    );

    // Mage 2 CAN cast Bounty (3M) on the SAME turn on `center`!
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage2, spell: Spell::Bounty, target: MageSpellTarget::Tile(center) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 15);
    assert_eq!(g.enchantment_at(center).unwrap().spell, Spell::Bounty);
    assert!(events_since(&g, seq).contains(&Event::MageSpellCast {
        player: P0,
        unit: mage2,
        spell: Spell::Bounty,
        target: MageSpellTarget::Tile(center),
    }));

    // Next round (Round 2): Hex Ward is still active at start of Round 2, AND mage1 has NO cross-round cooldown!
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.round, 2);
    assert_eq!(g.enchantment_at(adj).unwrap().spell, Spell::HexWard);
    assert!(!g.unit(mage1).unwrap().cast_this_turn);

    // Mage 1 immediately casts Bounty (3M) on `adj`, replacing Hex Ward (emits SpellFaded for HexWard).
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage1, spell: Spell::Bounty, target: MageSpellTarget::Tile(adj) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 12);
    assert_eq!(g.enchantment_at(adj).unwrap().spell, Spell::Bounty);
    assert_eq!(g.enchantment_at(adj).unwrap().last_round, 2 + balance::BOUNTY_ROUNDS - 1);
    assert!(events_since(&g, seq).contains(&Event::SpellFaded { tile: adj, spell: Spell::HexWard }));

    // After Round 2 ends (moving to Round 3), center's Round-1 Bounty expires while adj's Round-2 Bounty lasts through Round 3.
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.round, 3);
    assert!(g.enchantment_at(center).is_none());
    assert_eq!(g.enchantment_at(adj).unwrap().spell, Spell::Bounty);
}

#[test]
fn warden_mend_heals_units_buildings_final_stand_and_roads_and_ward_strikes_zone() {
    let mut g = custom_game();
    let mut rng = Rng::new(6);

    let center = TileId(9);
    let adj_friendly = g.board.tile(center).neighbors[0];
    let adj_enemy = g.board.tile(center).neighbors[1];
    let adj_robber = g.board.tile(center).neighbors[2];
    let adj_entry = g.board.tile(center).neighbors[3];
    let v_home = g.board.tile(center).vertices[0];
    let e_road = g.board.tile(center).edges[0];

    // Create Lv3 Warden Mage for P0.
    let mage = spawn_unit(&mut g, P0, UnitKind::Mage, center);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = balance::MAGE_LV3_XP;
    g.apply(P0, Action::UpgradeMage { unit: mage, branch: Some(MageBranch::Warden) }, &mut rng).unwrap();
    assert_eq!(g.unit(mage).unwrap().level, 3);
    g.players[P0.index()].resources.mana = 30;
    g.players[P0.index()].resources.food = 20;
    g.players[P0.index()].resources.iron = 20;

    // 1) Mend hurt friendly unit on adj tile.
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, adj_friendly);
    g.units.iter_mut().find(|u| u.id == knight).unwrap().hp = 1;
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Mend, target: MageSpellTarget::Tile(adj_friendly) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit(knight).unwrap().hp, 1 + balance::MEND_HEAL);
    assert_eq!(g.players[P0.index()].resources.mana, 28);
    assert!(events_since(&g, seq).contains(&Event::UnitHealed {
        player: P0,
        unit: knight,
        tile: adj_friendly,
        hp: 3,
    }));

    // 2) Mend Final Stand building above base max HP up to building_max_hp(v_home)!
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    let mut final_stand_town = Building::new(P0, BuildingKind::Town);
    final_stand_town.final_stand_granted = true;
    final_stand_town.hp = balance::TOWN_HP; // Full base HP (5), but Final Stand max HP is 7!
    g.buildings[v_home.index()] = Some(final_stand_town);
    assert_eq!(g.building_max_hp(v_home), balance::TOWN_HP + balance::FINAL_SETTLEMENT_BONUS_HP);

    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Mend, target: MageSpellTarget::Building(v_home) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.building(v_home).unwrap().hp, balance::TOWN_HP + balance::FINAL_SETTLEMENT_BONUS_HP);
    assert!(events_since(&g, seq).contains(&Event::Repaired {
        player: P0,
        target: RepairTarget::Building(v_home),
        hp: balance::TOWN_HP + balance::FINAL_SETTLEMENT_BONUS_HP,
    }));

    // Undamaged Final Stand building now returns NotDamaged.
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    assert_eq!(
        g.can_cast_mage_spell(P0, mage, Spell::Mend, MageSpellTarget::Building(v_home)),
        Err(RuleError::NotDamaged)
    );

    // 3) Mend damaged road & damaged tile building.
    g.roads[e_road.index()] = Some(Road { owner: P0, hp: 1 });
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Mend, target: MageSpellTarget::Road(e_road) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.road(e_road).unwrap().hp, balance::ROAD_HP);

    let mut damaged_armory = TileBuilding::new(P0, TileBuildingKind::Armory);
    damaged_armory.hp = 1;
    g.tile_buildings[center.index()] = Some(damaged_armory);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Mend, target: MageSpellTarget::Tile(center) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.tile_building(center).unwrap().hp, 1 + balance::MEND_HEAL);

    // 4) Ward (4M): strikes enemy unit (Knight 4 -> 2) and kills bandit (2 -> 0) in 7-tile zone immediately!
    let enemy_knight = spawn_unit(&mut g, P1, UnitKind::Knight, adj_enemy);
    let robber = spawn_robber(&mut g, adj_robber);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    let mana_before_ward = g.players[P0.index()].resources.mana;

    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Ward, target: MageSpellTarget::Tile(center) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, mana_before_ward - balance::spell_mana_cost(Spell::Ward));
    assert_eq!(g.unit(enemy_knight).unwrap().hp, balance::KNIGHT_HP - balance::WARD_DAMAGE);
    assert!(g.robber(robber).is_none(), "2-HP robber should be killed by Ward");
    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::WardStruck {
        caster: P0,
        tile: adj_enemy,
        victim: Some(P1),
        damage: balance::WARD_DAMAGE,
    }));
    assert!(evs.contains(&Event::WardStruck {
        caster: P0,
        tile: adj_robber,
        victim: None,
        damage: balance::WARD_DAMAGE,
    }));

    // Moving an enemy villager into the warded zone kills it (2 HP - 2 Ward dmg = 0).
    let outside = g
        .board
        .tile(adj_entry)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != center && !g.board.are_adjacent(center, t) && !g.occupied(t))
        .unwrap();
    let enemy_villager = spawn_unit(&mut g, P1, UnitKind::Villager, outside);
    g.players[P1.index()].resources.food = 10;
    g.players[P1.index()].resources.iron = 10;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P1);
    g.units.retain(|u| u.tile != adj_entry);

    g.apply(P1, Action::MoveUnit { unit: enemy_villager, to: adj_entry }, &mut rng).unwrap();
    assert!(g.unit(enemy_villager).is_none(), "Ward must strike and kill enemy entering zone");
}

#[test]
fn battlemage_bolt_and_shatter_hit_units_roads_buildings_and_final_settlement() {
    let mut g = custom_game();
    let mut rng = Rng::new(7);

    let center = TileId(9);
    let adj_enemy_unit = g.board.tile(center).neighbors[0];
    let adj_enemy_tb = g.board.tile(center).neighbors[1];
    let adj_robber = g.board.tile(center).neighbors[2];
    let v_enemy_sole = g.board.tile(center).vertices[0];
    let e_enemy_road = g.board.tile(center).edges[0];

    // Lv3 Battlemage for P0.
    let mage = spawn_unit(&mut g, P0, UnitKind::Mage, center);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = balance::MAGE_LV3_XP;
    g.apply(P0, Action::UpgradeMage { unit: mage, branch: Some(MageBranch::Battlemage) }, &mut rng).unwrap();
    assert_eq!(g.unit(mage).unwrap().level, 3);
    g.players[P0.index()].resources.mana = 30;

    // Place enemy targets: Knight (4 HP), Robber (2 HP), Armory (4 HP), Road (2 HP),
    // and P1's SOLE remaining Outpost (3 HP, player_corner_buildings == 1 -> no LastSettlementProtected!).
    let enemy_knight = spawn_unit(&mut g, P1, UnitKind::Knight, adj_enemy_unit);
    let robber = spawn_robber(&mut g, adj_robber);
    g.tile_buildings[adj_enemy_tb.index()] = Some(TileBuilding::new(P1, TileBuildingKind::Armory));
    g.roads[e_enemy_road.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });
    g.buildings[v_enemy_sole.index()] = Some(Building::new(P1, BuildingKind::Outpost));
    assert_eq!(g.player_corner_buildings(P1), 1);

    // Verify mage_spell_targets includes the sole enemy building, enemy road, enemy unit, robber, and enemy tile building.
    let shatter_targets = g.mage_spell_targets(P0, mage, Spell::Shatter);
    assert!(shatter_targets.contains(&MageSpellTarget::Building(v_enemy_sole)));
    assert!(shatter_targets.contains(&MageSpellTarget::Road(e_enemy_road)));
    assert!(shatter_targets.contains(&MageSpellTarget::Tile(adj_enemy_unit)));
    assert!(shatter_targets.contains(&MageSpellTarget::Tile(adj_enemy_tb)));
    assert!(shatter_targets.contains(&MageSpellTarget::Tile(adj_robber)));

    // 1) Bolt (2M) on enemy Knight (4 -> 2).
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Bolt, target: MageSpellTarget::Tile(adj_enemy_unit) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit(enemy_knight).unwrap().hp, balance::KNIGHT_HP - balance::BOLT_DAMAGE);
    assert_eq!(g.players[P0.index()].resources.mana, 28);

    // 1b) Bolt (2M) kills adjacent robber (2 HP -> 0).
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Bolt, target: MageSpellTarget::Tile(adj_robber) },
        &mut rng,
    )
    .unwrap();
    assert!(g.robber(robber).is_none(), "Bolt (2 dmg) kills 2-HP robber");
    assert_eq!(g.players[P0.index()].resources.mana, 26);

    // 2) Shatter (4M) on enemy tile building (4 -> 1).
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Shatter, target: MageSpellTarget::Tile(adj_enemy_tb) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.tile_building(adj_enemy_tb).unwrap().hp, balance::TILE_BUILDING_HP - balance::SHATTER_DAMAGE);
    assert_eq!(g.players[P0.index()].resources.mana, 22);

    // 3) Shatter (4M) on enemy road (2 HP -> destroyed).
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Shatter, target: MageSpellTarget::Road(e_enemy_road) },
        &mut rng,
    )
    .unwrap();
    assert!(g.road(e_enemy_road).is_none());

    // 4) Shatter (4M) on P1's SOLE remaining building (NO LastSettlementProtected and 0 Final Stand damage reduction!).
    // Give the sole Outpost its Final Stand +2 bonus HP (5 HP) so first Shatter leaves 2 HP and second destroys it!
    g.buildings[v_enemy_sole.index()].as_mut().unwrap().hp = balance::OUTPOST_HP + balance::FINAL_SETTLEMENT_BONUS_HP;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    assert_eq!(
        g.can_cast_mage_spell(P0, mage, Spell::Shatter, MageSpellTarget::Building(v_enemy_sole)),
        Ok(())
    );
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Shatter, target: MageSpellTarget::Building(v_enemy_sole) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(
        g.building(v_enemy_sole).unwrap().hp,
        2,
        "Shatter deals full 3 dmg with 0 Final Stand damage reduction (5 -> 2 HP)"
    );

    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Shatter, target: MageSpellTarget::Building(v_enemy_sole) },
        &mut rng,
    )
    .unwrap();
    assert!(g.building(v_enemy_sole).is_none(), "second Shatter destroys final settlement cleanly");
    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::BuildingDestroyed {
        attacker: P0,
        owner: P1,
        vertex: v_enemy_sole,
        kind: BuildingKind::Outpost,
    }));
    assert!(evs.contains(&Event::PlayerEliminated { player: P1, by: Some(P0) }));
    assert_eq!(g.winner(), Some(P0));
}

#[test]
fn summoner_wolf_giant_max_one_replacement_and_ward_interaction() {
    let mut g = custom_game();
    let mut rng = Rng::new(8);

    let center = TileId(9);
    let t1 = g.board.tile(center).neighbors[0];
    let t2 = g.board.tile(center).neighbors[1];
    let t3 = g.board.tile(center).neighbors[2];

    let mage = spawn_unit(&mut g, P0, UnitKind::Mage, center);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().xp = balance::MAGE_LV3_XP;
    g.apply(P0, Action::UpgradeMage { unit: mage, branch: Some(MageBranch::Summoner) }, &mut rng).unwrap();
    assert_eq!(g.unit(mage).unwrap().level, 3);
    g.players[P0.index()].resources.mana = 20;

    // 1) Summon Wolf (2M) onto t1: spawns with 0 AP, summoner = Some(mage).
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::SummonWolf, target: MageSpellTarget::Tile(t1) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 18);
    let wolf_id = g.unit_at(t1).unwrap().id;
    let wolf = g.unit(wolf_id).unwrap();
    assert_eq!(wolf.kind, UnitKind::Wolf);
    assert_eq!(wolf.hp, balance::WOLF_HP);
    assert_eq!(wolf.ap, 0);
    assert_eq!(wolf.summoner, Some(mage));
    assert!(events_since(&g, seq).contains(&Event::Summoned {
        player: P0,
        mage,
        unit: wolf_id,
        kind: UnitKind::Wolf,
        tile: t1,
    }));

    // Can stack up to MAX_UNITS_PER_TILE (3) friendly units on t1, then a 4th is rejected as TileOccupied.
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    assert_eq!(
        g.can_cast_mage_spell(P0, mage, Spell::SummonGiant, MageSpellTarget::Tile(t1)),
        Ok(())
    );
    let filler1 = UnitId(9001);
    g.units.push(Unit::new(filler1, P0, UnitKind::Villager, t1));
    let filler2 = UnitId(9002);
    g.units.push(Unit::new(filler2, P0, UnitKind::Villager, t1));
    assert_eq!(g.tile_unit_count(t1), balance::MAX_UNITS_PER_TILE);
    assert_eq!(
        g.can_cast_mage_spell(P0, mage, Spell::SummonGiant, MageSpellTarget::Tile(t1)),
        Err(RuleError::TileOccupied)
    );
    g.units.retain(|u| u.id != filler1 && u.id != filler2);

    // 2) Summon Giant (5M) onto t2: dismisses previous Wolf (max 1 summon per Mage)!
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::SummonGiant, target: MageSpellTarget::Tile(t2) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 13);
    assert!(g.unit(wolf_id).is_none(), "old Wolf must be dismissed");
    let giant_id = g.unit_at(t2).unwrap().id;
    let giant = g.unit(giant_id).unwrap();
    assert_eq!(giant.kind, UnitKind::Giant);
    assert_eq!(giant.hp, balance::GIANT_HP);
    assert_eq!(giant.ap, 0);
    assert_eq!(giant.summoner, Some(mage));
    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::SummonDismissed { player: P0, unit: wolf_id, tile: t1 }));
    assert!(evs.contains(&Event::Summoned {
        player: P0,
        mage,
        unit: giant_id,
        kind: UnitKind::Giant,
        tile: t2,
    }));

    // 3) Summoning Giant onto an enemy-warded Shrine tile takes Ward damage (6 -> 4) and begins 1-turn capture!
    g.structures.push(Structure::new(StructureKind::Shrine, t3));
    g.enchantments.push(kings_cove_engine::Enchantment {
        tile: t3,
        spell: Spell::Ward,
        caster: P1,
        last_round: 5,
    });
    g.units.iter_mut().find(|u| u.id == mage).unwrap().cast_this_turn = false;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().action_ready = true;
    g.units.iter_mut().find(|u| u.id == mage).unwrap().ap = 2;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::SummonGiant, target: MageSpellTarget::Tile(t3) },
        &mut rng,
    )
    .unwrap();
    let warded_giant = g.unit_at(t3).unwrap();
    let giant_id = warded_giant.id;
    assert_eq!(warded_giant.hp, balance::GIANT_HP - balance::WARD_DAMAGE);
    assert_eq!(g.structure_holder(t3), None);
    assert_eq!(g.structure_capturer(t3), Some(P0));
    // Give P0 enough Mana to cover Giant upkeep across turn start, then pass 1 full turn to finish capture.
    g.players[0].resources.mana = 20;
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t3), Some(P0));
    assert!(events_since(&g, seq).contains(&Event::StructureTaken {
        player: P0,
        unit: giant_id,
        tile: t3,
        kind: StructureKind::Shrine,
    }));
}

#[test]
fn summon_mana_upkeep_funded_unfunded_collapse_and_summoner_death_dismissal() {
    let mut g = custom_game();
    let mut rng = Rng::new(9);

    // Place a Castle for P0 (+2M/turn) and a Town for P1.
    let v_castle = g.board.tile(TileId(0)).vertices[0];
    g.buildings[v_castle.index()] = Some(Building::new(P0, BuildingKind::City));
    g.players[P0.index()].resources.food = 30;

    // Two Summoner Mages for P0: Mage A summons a Wolf (1M/turn), Mage B summons a Giant (2M/turn).
    let mage_a = spawn_unit(&mut g, P0, UnitKind::Mage, TileId(9));
    let mage_b = spawn_unit(&mut g, P0, UnitKind::Mage, TileId(10));
    for m in [mage_a, mage_b] {
        g.units.iter_mut().find(|u| u.id == m).unwrap().xp = balance::MAGE_LV3_XP;
        g.apply(P0, Action::UpgradeMage { unit: m, branch: Some(MageBranch::Summoner) }, &mut rng).unwrap();
    }

    let wolf_tile = g.board.tile(TileId(9)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.players[P0.index()].resources.mana = 7;
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage_a, spell: Spell::SummonWolf, target: MageSpellTarget::Tile(wolf_tile) },
        &mut rng,
    )
    .unwrap();
    let wolf_id = g.unit_at(wolf_tile).unwrap().id;

    let giant_tile = g.board.tile(TileId(10)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage_b, spell: Spell::SummonGiant, target: MageSpellTarget::Tile(giant_tile) },
        &mut rng,
    )
    .unwrap();
    let giant_id = g.unit_at(giant_tile).unwrap().id;

    // 1) Funded upkeep: reserves 2M + passive +1M = 3M -> pays Wolf (1M) + Giant (2M) -> 0M remaining, both full HP!
    g.players[P0.index()].resources.mana = 2;
    let proj = g.economy_projection(P0);
    assert_eq!(proj.production.passive_mana, 1);
    assert_eq!(proj.upkeep.total.mana, 3);
    assert_eq!(proj.projected_stockpile.mana, 0);
    assert!(proj.projected_unit_deficits.is_empty());

    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.players[P0.index()].resources.mana, 0);
    assert_eq!(g.unit(wolf_id).unwrap().hp, balance::WOLF_HP);
    assert_eq!(g.unit(giant_id).unwrap().hp, balance::GIANT_HP);

    // 2) With 0M reserves, passive +1M funds wolf_id (1M), leaving 0M:
    //    - A second Wolf (higher UnitId) collapses immediately (UnitUpkeepDeficit(ManaCollapse, 1) + SummonDismissed).
    //    - Giant (6 HP, 2M upkeep) loses 2 HP (6 -> 4) and emits UnitUpkeepDeficit(ManaCollapse, 2).
    g.buildings[v_castle.index()] = None;
    let wolf2_tile = g.board.tile(TileId(11)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let wolf2_id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut wolf2 = Unit::new(wolf2_id, P0, UnitKind::Wolf, wolf2_tile);
    wolf2.summoner = Some(mage_a);
    g.units.push(wolf2);
    g.players[P0.index()].resources.mana = 0;

    let proj_deficit = g.economy_projection(P0);
    assert!(proj_deficit.projected_unit_deficits.contains(&(wolf2_id, vec![UnitDeficit::ManaCollapse])));
    assert!(proj_deficit.projected_unit_deficits.contains(&(giant_id, vec![UnitDeficit::ManaCollapse])));

    let seq = g.event_seq;
    full_round_back_to(&mut g, P0, &mut rng);
    let evs = events_since(&g, seq);
    assert!(g.unit(wolf_id).is_some(), "first Wolf is funded by passive +1M");
    assert!(g.unit(wolf2_id).is_none(), "second unfunded Wolf must collapse immediately");
    assert_eq!(g.unit(giant_id).unwrap().hp, 4, "unfunded Giant must take -2 HP");
    assert!(evs.contains(&Event::UnitUpkeepDeficit {
        unit: wolf2_id,
        owner: P0,
        deficit: UnitDeficit::ManaCollapse,
        damage: balance::WOLF_MANA_COLLAPSE_DAMAGE,
    }));
    assert!(evs.contains(&Event::SummonDismissed { player: P0, unit: wolf2_id, tile: wolf2_tile }));
    assert!(evs.contains(&Event::UnitUpkeepDeficit {
        unit: giant_id,
        owner: P0,
        deficit: UnitDeficit::ManaCollapse,
        damage: balance::GIANT_MANA_COLLAPSE_DAMAGE,
    }));

    // 3) Partial Mana (0M reserves + passive +1M = 1M < 2M Giant upkeep after dismissing wolf_id):
    //    atomic check deducts 0M (leaving 1M), Giant loses 2 HP (4 -> 2).
    g.units.retain(|u| u.id != wolf_id);
    g.players[P0.index()].resources.mana = 0;
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.players[P0.index()].resources.mana, 1, "partial mana must not be deducted for unfunded Giant");
    assert_eq!(g.unit(giant_id).unwrap().hp, 2);

    // 4) Third unfunded turn (0M reserves + passive +1M = 1M < 2M): Giant drops 2 -> 0 and is dismissed!
    g.players[P0.index()].resources.mana = 0;
    let seq = g.event_seq;
    full_round_back_to(&mut g, P0, &mut rng);
    let evs = events_since(&g, seq);
    assert!(g.unit(giant_id).is_none(), "Giant at 0 HP must be dismissed");
    assert!(evs.contains(&Event::SummonDismissed { player: P0, unit: giant_id, tile: giant_tile }));

    // 5) Summoner Mage death immediately dismisses its summon, leaving another Mage's summon untouched!
    g.players[P0.index()].resources.mana = 10;
    let wolf_a_tile = g.board.tile(TileId(9)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage_a, spell: Spell::SummonWolf, target: MageSpellTarget::Tile(wolf_a_tile) },
        &mut rng,
    )
    .unwrap();
    let wolf_a = g.unit_at(wolf_a_tile).unwrap().id;

    let wolf_b_tile = g.board.tile(TileId(10)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage_b, spell: Spell::SummonWolf, target: MageSpellTarget::Tile(wolf_b_tile) },
        &mut rng,
    )
    .unwrap();
    let wolf_b = g.unit_at(wolf_b_tile).unwrap().id;

    // P1's Battlemage kills P0's mage_a (2 HP) with Bolt (2 dmg).
    let p1_mage_tile = g.board.tile(TileId(9)).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let p1_mage = spawn_unit(&mut g, P1, UnitKind::Mage, p1_mage_tile);
    g.units.iter_mut().find(|u| u.id == p1_mage).unwrap().xp = balance::MAGE_LV2_XP;
    g.players[P1.index()].resources.mana = 10;
    g.players[P1.index()].resources.food = 10;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P1);
    g.apply(P1, Action::UpgradeMage { unit: p1_mage, branch: Some(MageBranch::Battlemage) }, &mut rng).unwrap();

    let seq = g.event_seq;
    g.apply(
        P1,
        Action::CastMageSpell { unit: p1_mage, spell: Spell::Bolt, target: MageSpellTarget::Tile(TileId(9)) },
        &mut rng,
    )
    .unwrap();
    let evs = events_since(&g, seq);
    assert!(g.unit(mage_a).is_none(), "mage_a should be dead");
    assert!(g.unit(wolf_a).is_none(), "mage_a's summon must be dismissed immediately on mage death");
    assert!(g.unit(wolf_b).is_some(), "mage_b's summon must remain alive");
    assert!(evs.contains(&Event::UnitDied {
        player: P0,
        unit: mage_a,
        tile: TileId(9),
        kind: UnitKind::Mage,
    }));
    assert!(evs.contains(&Event::SummonDismissed { player: P0, unit: wolf_a, tile: wolf_a_tile }));
}

#[test]
fn mana_crystal_pickup_grants_three_mana_and_summon_ignores_items() {
    let mut g = custom_game();
    let mut rng = Rng::new(10);

    let start = TileId(9);
    let crystal_tile = g.board.tile(start).neighbors[0];
    let other_tile = g.board.tile(start).neighbors[1];

    g.items.push(Item {
        tile: crystal_tile,
        kind: Some(ItemKind::ManaCrystal),
        revealed: false,
        count: 1,
        last_round: 10,
    });

    // Summoned Wolf stepping onto ManaCrystal does NOT collect it.
    let wolf = spawn_unit(&mut g, P0, UnitKind::Wolf, start);
    g.apply(P0, Action::MoveUnit { unit: wolf, to: crystal_tile }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, 0);
    assert!(g.item_at(crystal_tile).is_some());
    // Move wolf away so villager can step onto crystal_tile.
    let escape = g.board.tile(crystal_tile).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(P0, Action::MoveUnit { unit: wolf, to: escape }, &mut rng).unwrap();

    // Mortal Villager stepping onto ManaCrystal receives +MANA_CRYSTAL_FIND (+3) Mana!
    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, other_tile);
    // Ensure other_tile is adjacent to crystal_tile; if not, place villager on `start`.
    if !g.board.are_adjacent(other_tile, crystal_tile) {
        g.units.iter_mut().find(|u| u.id == villager).unwrap().tile = start;
    }

    let seq = g.event_seq;
    g.apply(P0, Action::MoveUnit { unit: villager, to: crystal_tile }, &mut rng).unwrap();
    assert_eq!(g.players[P0.index()].resources.mana, balance::MANA_CRYSTAL_FIND);
    assert_eq!(g.players[P0.index()].resources.mana, 3);
    assert!(g.item_at(crystal_tile).is_none());
    assert!(events_since(&g, seq).contains(&Event::ItemFound {
        player: P0,
        tile: crystal_tile,
        kind: ItemKind::ManaCrystal,
        count: 1,
        gained: balance::mana(balance::MANA_CRYSTAL_FIND),
        scroll: None,
    }));
}

#[test]
fn arcanum_food_upkeep_becomes_inactive_without_mana_drain_and_reactivates_when_funded() {
    let mut g = custom_game();
    let mut rng = Rng::new(11);

    // Give P0 a Castle on v0 (cap 6, passive +1M/turn) and an Arcanum on TileId(0) (2 Food upkeep, +1M/turn).
    let v0 = g.board.tile(TileId(0)).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::City));
    g.tile_buildings[TileId(0).index()] = Some(TileBuilding::new(P0, TileBuildingKind::Arcanum));
    g.players[P0.index()].resources.food = 2;

    // Funded: 2 Food covers Arcanum upkeep; passive +1M + Arcanum +1M = 2M generated!
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.tile_building(TileId(0)).unwrap().inactive, None);
    assert_eq!(g.players[P0.index()].resources.food, 0);
    assert_eq!(g.players[P0.index()].resources.mana, 2);

    // Place 3 Arcanums within the 1 Castle's 6-tile influence and give 4 Food:
    // Deterministic TileId order: first 2 Arcanums funded (4F), 3rd Arcanum becomes Inactive(Unfunded).
    // Turn-start harvest sees all 3 active before upkeep: 1 base + 3 Arcanums = +4M (2 -> 6, hitting cap 6)!
    let castle_tiles = g.board.castle_influence_tiles(v0);
    assert!(castle_tiles.len() >= 3);
    for &t in &castle_tiles[..3] {
        g.tile_buildings[t.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Arcanum));
    }
    g.players[P0.index()].resources.food = 4;

    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.tile_building(castle_tiles[0]).unwrap().inactive, None);
    assert_eq!(g.tile_building(castle_tiles[1]).unwrap().inactive, None);
    assert_eq!(g.tile_building(castle_tiles[2]).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.players[P0.index()].resources.stone, 0);
    assert_eq!(g.players[P0.index()].resources.food, 0);
    assert_eq!(g.players[P0.index()].resources.mana, 6);

    // Spend Mana down to 0 and grant 6 Food -> harvest sees only the 2 active Arcanums (1 base + 2 = +3M,
    // NOT the inactive 3rd Arcanum!), then upkeep pays 6 Food and reactivates the 3rd Arcanum!
    g.players[P0.index()].resources.mana = 0;
    g.players[P0.index()].resources.food = 6;
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.tile_building(castle_tiles[2]).unwrap().inactive, None);
    assert_eq!(g.players[P0.index()].resources.food, 0);
    assert_eq!(g.players[P0.index()].resources.mana, 3);

    // Next turn with all 3 Arcanums active again -> generates 1 base + 3 = +4M (capped at 6: 3 -> 6)!
    g.players[P0.index()].resources.food = 6;
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.players[P0.index()].resources.mana, 6);
}

#[test]
fn mana_crystal_can_overfill_capacity_and_capped_runway_handles_wolf_vs_giant() {
    let mut g = custom_game();
    let mut rng = Rng::new(17);

    // 0 Castles -> base capacity 3. Put P0 at 2/3 Mana and walk a Knight onto a ManaCrystal (+3M -> 5/3).
    let start = TileId(0);
    let crystal_tile = g.board.tile(start).neighbors[0];
    let knight = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(knight, P0, UnitKind::Knight, start);
    u.ap = 1;
    g.units.push(u);
    g.items.push(Item { tile: crystal_tile, kind: Some(ItemKind::ManaCrystal), revealed: true, count: 1, last_round: 20 });
    g.players[P0.index()].resources.mana = 2;

    g.apply(P0, Action::MoveUnit { unit: knight, to: crystal_tile }, &mut rng).unwrap();
    assert_eq!(g.mana_capacity(P0), 3);
    assert_eq!(g.players[P0.index()].resources.mana, 5, "ManaCrystal must be allowed to overfill capacity");
    assert_eq!(g.projected_mana_income(P0), 0, "passive regen pauses while at or above capacity");

    // Next turn preserves overflow (5/3) without clamping or generating extra mana.
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.players[P0.index()].resources.mana, 5);

    // Wolf (1M upkeep) at 3/3 cap: drops to 2/3 next turn then stabilizes forever -> NO deficit runway warning!
    g.players[P0.index()].resources.mana = 3;
    let wolf_tile = g.board.tile(TileId(1)).neighbors[0];
    let mut wolf = Unit::new(UnitId(200), P0, UnitKind::Wolf, wolf_tile);
    wolf.summoner = Some(UnitId(199));
    g.units.push(wolf);
    let bd_wolf = g.resource_breakdown(P0, Resource::Mana);
    assert_eq!(bd_wolf.turns_until_insufficient, None, "Wolf at 3/3 cap stabilizes at 2/3 forever");

    // Replace Wolf with Giant (2M upkeep) at 3/3 cap:
    // Turn 1: 3 + 0 - 2 = 1; Turn 2: 1 + 1 - 2 = 0; Turn 3: 0 + 1 < 2 -> insufficient in 3 turns!
    g.units.retain(|u| u.id != UnitId(200));
    let mut giant = Unit::new(UnitId(201), P0, UnitKind::Giant, wolf_tile);
    giant.summoner = Some(UnitId(199));
    g.units.push(giant);
    let bd_giant = g.resource_breakdown(P0, Resource::Mana);
    assert_eq!(bd_giant.turns_until_insufficient, Some(3));
}
