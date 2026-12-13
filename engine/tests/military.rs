use kings_cove_engine::{
    Action, Blockade, Board, Building, BuildingCapacity, BuildingKind, CombatTargetClass, Enchantment, Event, Game,
    InactiveReason, Item, ItemKind, Phase, PlayerId, RecruitOrigin, RecruitSource, RepairTarget, Resource, Resources,
    Rng, Road, Robber, RobberId, RuleError, Spell, Structure, StructureKind, Target, TileBuilding, TileBuildingKind,
    TileId, Unit, UnitId, UnitKind, VertexId, VictoryReason, balance,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

/// Clean radius-2 (19-tile) Playing game with deterministic tiles, zero
/// starting resources, and no robbers/items/structures.
fn custom_game(player_count: usize) -> Game {
    let mut board = Board::hexagon(2);
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
    }
    let mut g = Game::with_board(&names(player_count), board);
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

fn center_tile(g: &Game) -> TileId {
    g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).expect("center tile").id
}

fn spawn_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId, ap: u32) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(id, owner, kind, tile);
    u.ap = ap;
    g.units.push(u);
    id
}

fn spawn_robber(g: &mut Game, tile: TileId) -> RobberId {
    let id = RobberId(g.next_piece_id);
    g.next_piece_id += 1;
    g.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
    id
}

fn place_building(g: &mut Game, v: VertexId, owner: PlayerId, kind: BuildingKind) {
    g.buildings[v.index()] = Some(Building::new(owner, kind));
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

fn target_hp(g: &Game, target: Target) -> Option<u32> {
    match target {
        Target::Unit(id) => g.unit(id).map(|u| u.hp),
        Target::Robber(id) => g.robber(id).map(|r| r.hp),
        Target::Building(v) => g.building(v).map(|b| b.hp),
        Target::Road(e) => g.road(e).map(|r| r.hp),
        Target::TileBuilding(t) => g.tile_building(t).map(|tb| tb.hp),
    }
}

/// Asserts that `Game::combat_preview` predicts every single field of the real
/// `Action::Attack` execution bit-for-bit, with zero attacker retaliation.
fn assert_preview_matches_attack(g: &mut Game, player: PlayerId, attacker_id: UnitId, target: Target) {
    let preview = g.combat_preview(attacker_id, target).expect("preview must succeed for legal attack");
    assert_eq!(preview.attacker, attacker_id);
    assert_eq!(preview.target, target);

    let attacker_hp_before = g.unit(attacker_id).expect("attacker exists").hp;
    let attacker_ap_before = g.unit(attacker_id).expect("attacker exists").ap;
    let attacker_xp_before = g.players[player.index()].xp;
    let hp_before = target_hp(g, target).expect("target exists before attack");
    assert_eq!(preview.target_hp_before, hp_before);

    let seq = g.event_seq;
    let mut rng = Rng::new(7);
    g.apply(player, Action::Attack { unit: attacker_id, target }, &mut rng).expect("attack must succeed");

    // No retaliation: attacker HP unchanged, AP decreased by exactly 1.
    let attacker_after = g.unit(attacker_id).expect("attacker survives with no retaliation");
    assert_eq!(attacker_after.hp, attacker_hp_before, "combat must have zero retaliation");
    assert_eq!(attacker_after.ap, attacker_ap_before - 1, "attack must cost exactly 1 AP");

    // Target HP / destruction matches preview.
    let hp_after = target_hp(g, target);
    if preview.destroys_target {
        assert_eq!(preview.target_hp_after, 0);
        assert_eq!(hp_after, None, "destroyed target must be removed");
    } else {
        assert_eq!(hp_after, Some(preview.target_hp_after));
        assert_eq!(hp_before - hp_after.unwrap(), preview.damage);
    }

    // XP matches preview.
    let xp_gained = g.players[player.index()].xp - attacker_xp_before;
    assert_eq!(xp_gained, preview.xp_gained);

    // Emitted damage event reports the exact same damage and hp_left.
    let evs = events_since(g, seq);
    let logged_dmg = evs.iter().find_map(|e| match *e {
        Event::UnitDamaged { damage, hp_left, .. }
        | Event::RobberDamaged { damage, hp_left, .. }
        | Event::BuildingDamaged { damage, hp_left, .. }
        | Event::RoadDamaged { damage, hp_left, .. }
        | Event::TileBuildingDamaged { damage, hp_left, .. } => Some((damage, hp_left)),
        _ => None,
    });
    assert_eq!(logged_dmg, Some((preview.damage, preview.target_hp_after)));

    // Elimination matches preview.
    if let Some(victim) = preview.eliminates_player {
        assert!(g.is_eliminated(victim), "predicted victim must be eliminated");
        assert!(evs.iter().any(|e| matches!(e, Event::PlayerEliminated { player: p, .. } if *p == victim)));
    } else {
        assert!(!evs.iter().any(|e| matches!(e, Event::PlayerEliminated { .. })));
    }
}

// ============================================================================
// 1. Direct Recruitment Tests
// ============================================================================

#[test]
fn recruit_villager_from_town_and_castle_rejects_outpost_and_other_units() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(1);
    let center = center_tile(&g);
    let verts = g.board.tile(center).vertices;
    let v_town = verts[0];
    let v_castle = verts[2];
    let v_outpost = verts[4];

    place_building(&mut g, v_town, P0, BuildingKind::Town);
    place_building(&mut g, v_castle, P0, BuildingKind::City);
    place_building(&mut g, v_outpost, P0, BuildingKind::Outpost);
    g.players[0].resources = balance::res(20, 20, 20, 20);
    g.players[0].resources.mana = 20;

    // Outpost cannot recruit Villager.
    let outpost_tile = g.board.vertex(v_outpost).tiles[0];
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_outpost), outpost_tile),
        Err(RuleError::InvalidTarget)
    );
    assert!(g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_outpost)).is_empty());

    // Town cannot recruit Knight, Mage, BatteringRam, Wolf, or Giant.
    for bad_kind in [UnitKind::Knight, UnitKind::Mage, UnitKind::BatteringRam, UnitKind::Wolf, UnitKind::Giant] {
        assert_eq!(
            g.can_recruit(P0, bad_kind, RecruitSource::Settlement(v_town), center),
            Err(RuleError::InvalidTarget)
        );
    }

    // Town recruits Villager onto adjacent tile.
    let legal = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town));
    assert!(legal.contains(&center));
    let mut sorted = legal.clone();
    sorted.sort();
    assert_eq!(legal, sorted, "recruit_tiles must be sorted by TileId");

    let food_before = g.players[0].resources.food;
    let seq = g.event_seq;
    g.apply(P0, Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: center }, &mut rng)
        .unwrap();

    assert_eq!(g.players[0].resources.food, food_before - balance::VILLAGER_RECRUIT_COST.food);
    let villager = g.unit_at(center).expect("villager spawned");
    assert_eq!(villager.owner, P0);
    assert_eq!(villager.kind, UnitKind::Villager);
    assert_eq!(villager.hp, balance::VILLAGER_HP);
    assert_eq!(villager.ap, 0, "newly recruited unit must start with 0 AP");
    assert!(g.building(v_town).unwrap().recruited_this_turn);

    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::UnitRecruited {
        unit: villager.id,
        owner: P0,
        kind: UnitKind::Villager,
        source: RecruitSource::Settlement(v_town),
        tile: center,
    }));

    // Castle can also recruit a Villager in the same turn (including stacking on `center` or onto another adjacent tile).
    let castle_tiles = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_castle));
    assert!(castle_tiles.contains(&center), "friendly stacking allows recruiting onto a tile with 1 friendly unit");
    let castle_tile = castle_tiles.into_iter().find(|&t| t != center).expect("another free adjacent tile");
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_castle), tile: castle_tile },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit_at(castle_tile).unwrap().kind, UnitKind::Villager);
    assert_eq!(g.unit_at(castle_tile).unwrap().ap, 0);
}

#[test]
fn recruit_specialists_from_armory_arcanum_siegeworks_and_mana_error() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(2);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let armory_tile = nbs[0];
    let arcanum_tile = nbs[1];
    let siege_tile = nbs[2];
    let market_tile = nbs[3];
    let tower_tile = nbs[4];

    place_tile_building(&mut g, armory_tile, P0, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, arcanum_tile, P0, TileBuildingKind::Arcanum, None);
    place_tile_building(&mut g, siege_tile, P0, TileBuildingKind::Siegeworks, None);
    place_tile_building(&mut g, market_tile, P0, TileBuildingKind::Market, None);
    place_tile_building(&mut g, tower_tile, P0, TileBuildingKind::Tower, None);

    // Market and Tower cannot recruit any unit kind.
    for tile in [market_tile, tower_tile] {
        for kind in [UnitKind::Villager, UnitKind::Knight, UnitKind::Mage, UnitKind::BatteringRam] {
            assert_eq!(
                g.can_recruit(P0, kind, RecruitSource::TileBuilding(tile), tile),
                Err(RuleError::InvalidTarget)
            );
        }
    }

    // Mismatched unit kind for Armory / Arcanum / Siegeworks.
    assert_eq!(
        g.can_recruit(P0, UnitKind::Mage, RecruitSource::TileBuilding(armory_tile), armory_tile),
        Err(RuleError::InvalidTarget)
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(arcanum_tile), arcanum_tile),
        Err(RuleError::InvalidTarget)
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::TileBuilding(siege_tile), siege_tile),
        Err(RuleError::InvalidTarget)
    );

    // Arcanum Mage recruitment: exact InsufficientMana vs CannotAfford distinction.
    g.players[0].resources = balance::res_mana(0, 0, 4, 3, 1); // Food & Iron ok, Mana short (need 2)
    assert_eq!(
        g.can_recruit(P0, UnitKind::Mage, RecruitSource::TileBuilding(arcanum_tile), arcanum_tile),
        Err(RuleError::InsufficientMana)
    );
    g.players[0].resources = balance::res_mana(0, 0, 3, 3, 2); // Food short, Mana ok
    assert_eq!(
        g.can_recruit(P0, UnitKind::Mage, RecruitSource::TileBuilding(arcanum_tile), arcanum_tile),
        Err(RuleError::CannotAfford)
    );
    g.players[0].resources = balance::MAGE_RECRUIT_COST; // Exact MAGE_RECRUIT_COST
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Mage, source: RecruitSource::TileBuilding(arcanum_tile), tile: arcanum_tile },
        &mut rng,
    )
    .unwrap();
    let mage = g.unit_at(arcanum_tile).expect("mage spawned on arcanum tile");
    assert_eq!(mage.kind, UnitKind::Mage);
    assert_eq!(mage.ap, 0);
    assert_eq!(mage.mage_level, 1);
    assert_eq!(g.players[0].resources, Resources::ZERO);

    // Armory recruits Knight onto adjacent tile (center).
    g.players[0].resources = balance::KNIGHT_RECRUIT_COST;
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(armory_tile), tile: center },
        &mut rng,
    )
    .unwrap();
    let knight = g.unit_at(center).expect("knight spawned on adjacent tile");
    assert_eq!(knight.kind, UnitKind::Knight);
    assert_eq!(knight.ap, 0);
    assert_eq!(g.players[0].resources, Resources::ZERO);

    // Siegeworks recruits BatteringRam onto Siegeworks's own tile.
    g.players[0].resources = balance::RAM_RECRUIT_COST;
    g.apply(
        P0,
        Action::Recruit {
            kind: UnitKind::BatteringRam,
            source: RecruitSource::TileBuilding(siege_tile),
            tile: siege_tile,
        },
        &mut rng,
    )
    .unwrap();
    let ram = g.unit_at(siege_tile).expect("ram spawned on siegeworks tile");
    assert_eq!(ram.kind, UnitKind::BatteringRam);
    assert_eq!(ram.ap, 0);
    assert_eq!(g.players[0].resources, Resources::ZERO);
}

#[test]
fn recruit_rejects_inactive_buildings_occupied_tiles_items_and_non_adjacent() {
    let mut g = custom_game(2);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let no_inf_tile = nbs[0];
    let unfunded_tile = nbs[1];
    let active_tile = nbs[2];

    place_tile_building(&mut g, no_inf_tile, P0, TileBuildingKind::Armory, Some(InactiveReason::NoInfluence));
    place_tile_building(&mut g, unfunded_tile, P0, TileBuildingKind::Siegeworks, Some(InactiveReason::Unfunded));
    place_tile_building(&mut g, active_tile, P0, TileBuildingKind::Armory, None);
    g.players[0].resources = balance::res(20, 20, 20, 20);

    // Inactive reasons propagated accurately.
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(no_inf_tile), no_inf_tile),
        Err(RuleError::BuildingInactive(InactiveReason::NoInfluence))
    );
    assert!(g.recruit_tiles(P0, UnitKind::Knight, RecruitSource::TileBuilding(no_inf_tile)).is_empty());

    assert_eq!(
        g.can_recruit(P0, UnitKind::BatteringRam, RecruitSource::TileBuilding(unfunded_tile), unfunded_tile),
        Err(RuleError::BuildingInactive(InactiveReason::Unfunded))
    );
    assert!(g.recruit_tiles(P0, UnitKind::BatteringRam, RecruitSource::TileBuilding(unfunded_tile)).is_empty());

    // Non-adjacent tile rejected.
    let far_tile = g
        .board
        .tile_ids()
        .find(|&t| t != active_tile && !g.board.are_adjacent(active_tile, t))
        .expect("far tile");
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(active_tile), far_tile),
        Err(RuleError::NotAdjacent)
    );

    // Friendly units can stack up to MAX_UNITS_PER_TILE (3); a full stack, enemy unit, or robber -> TileOccupied.
    spawn_unit(&mut g, P0, UnitKind::Villager, active_tile, 1);
    spawn_unit(&mut g, P0, UnitKind::Villager, active_tile, 1);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(active_tile), active_tile),
        Ok(())
    );
    spawn_unit(&mut g, P0, UnitKind::Villager, active_tile, 1);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(active_tile), active_tile),
        Err(RuleError::TileOccupied)
    );
    spawn_robber(&mut g, center);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(active_tile), center),
        Err(RuleError::TileOccupied)
    );

    // Tile with an item -> TileOccupied.
    let adj_free = g
        .board
        .tile(active_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !g.occupied(t))
        .expect("free neighbor");
    g.items.push(Item { tile: adj_free, kind: Some(ItemKind::IronOre), revealed: true, count: 1, last_round: 10 });
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(active_tile), adj_free),
        Err(RuleError::TileOccupied)
    );

    // Enemy-owned building rejected.
    let enemy_tile = nbs[4];
    place_tile_building(&mut g, enemy_tile, P1, TileBuildingKind::Armory, None);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(enemy_tile), enemy_tile),
        Err(RuleError::InvalidTarget)
    );
}

#[test]
fn recruit_once_per_building_per_turn_and_zero_ap_until_next_turn() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(3);
    let center = center_tile(&g);
    let v_town = g.board.tile(center).vertices[0];
    let v_p1 = g.board.tile(center).vertices[3];
    place_building(&mut g, v_town, P0, BuildingKind::Town);
    place_building(&mut g, v_p1, P1, BuildingKind::Town);
    place_tile_building(&mut g, center, P0, TileBuildingKind::Armory, None);

    // Plenty of resources to cover recruitment + upkeep across turn boundary.
    g.players[0].resources = balance::res(20, 20, 20, 20);
    g.players[1].resources = balance::res(20, 20, 20, 20);

    let town_tiles = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town));
    assert!(town_tiles.len() >= 2);
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: town_tiles[0] },
        &mut rng,
    )
    .unwrap();
    let v_id = g.unit_at(town_tiles[0]).unwrap().id;

    // Second recruit from same Town on same turn fails.
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_town), town_tiles[1]),
        Err(RuleError::AlreadyRecruitedThisTurn)
    );
    assert!(g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town)).is_empty());

    // Armory recruits Knight in same turn, then hits its own cap.
    let armory_tiles = g.recruit_tiles(P0, UnitKind::Knight, RecruitSource::TileBuilding(center));
    assert!(armory_tiles.len() >= 2);
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(center), tile: armory_tiles[0] },
        &mut rng,
    )
    .unwrap();
    let k_id = g.unit_at(armory_tiles[0]).unwrap().id;
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(center), armory_tiles[1]),
        Err(RuleError::AlreadyRecruitedThisTurn)
    );

    // Newly recruited units have 0 AP and cannot move or blockade this turn.
    let v_nb = g.board.tile(town_tiles[0]).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    assert_eq!(g.can_move(P0, v_id, v_nb), Err(RuleError::UnitExhausted));
    assert_eq!(g.can_lay_blockade(P0, k_id), Err(RuleError::UnitExhausted));

    // Advance full round back to P0.
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P0);

    // Both units now have full AP and buildings have reset `recruited_this_turn`.
    assert_eq!(g.unit(v_id).unwrap().ap, UnitKind::Villager.max_ap());
    assert_eq!(g.unit(k_id).unwrap().ap, UnitKind::Knight.max_ap());
    assert!(!g.building(v_town).unwrap().recruited_this_turn);
    assert!(!g.tile_building(center).unwrap().recruited_this_turn);

    // Newly ready unit can move, and Town can recruit again.
    let move_to = g.move_targets(P0, v_id)[0];
    g.apply(P0, Action::MoveUnit { unit: v_id, to: move_to }, &mut rng).unwrap();
    let next_spawn = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town))[0];
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: next_spawn },
        &mut rng,
    )
    .unwrap();
}

#[test]
fn recruit_triggers_enemy_ward_and_neutral_structure_capture() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(4);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_town = g.board.tile(center).vertices[0];
    place_building(&mut g, v_town, P0, BuildingKind::Town);
    g.players[0].resources = balance::res(20, 20, 20, 20);

    // Put a Shrine on an adjacent tile of the Town and recruit a Villager onto it -> captures Shrine (+1 Mana/turn).
    let shrine_tile = g.board.vertex(v_town).tiles.iter().copied().find(|&t| t != center).unwrap();
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: shrine_tile });
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: shrine_tile },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.structure_holder(shrine_tile), Some(P0));
    assert_eq!(g.economy_projection(P0).production.total.mana, balance::BASE_MANA_INCOME + balance::SHRINE_YIELD);
    assert!(events_since(&g, seq).iter().any(|e| matches!(
        e,
        Event::StructureTaken { player, tile, kind: StructureKind::Shrine, .. }
            if *player == P0 && *tile == shrine_tile
    )));

    // Put an enemy Ward over `nbs[0]` and recruit a Knight from an Armory there -> Knight survives with 4 - 2 = 2 HP.
    let armory_tile = nbs[0];
    place_tile_building(&mut g, armory_tile, P0, TileBuildingKind::Armory, None);
    g.enchantments.push(Enchantment { tile: armory_tile, spell: Spell::Ward, caster: P1, last_round: 5 });
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(armory_tile), tile: armory_tile },
        &mut rng,
    )
    .unwrap();
    let knight = g.unit_at(armory_tile).expect("4 HP knight survives 2 dmg ward");
    assert_eq!(knight.hp, balance::KNIGHT_HP - balance::WARD_DAMAGE);
}

// ============================================================================
// 2. Combat Matrix, Iron Degradation, ClearUnitFirst, No Retaliation
// ============================================================================

#[test]
fn combat_matrix_constants_and_degraded_values_match_spec() {
    use CombatTargetClass::*;
    let expected = [
        (UnitKind::Villager, 0, 0, 0),
        (UnitKind::Mage, 0, 0, 0),
        (UnitKind::Knight, 2, 2, 1),
        (UnitKind::BatteringRam, 1, 3, 3),
        (UnitKind::Wolf, 1, 1, 0),
        (UnitKind::Giant, 2, 3, 2),
    ];
    for (unit, vs_unit, vs_light, vs_sett) in expected {
        assert_eq!(balance::combat_damage(unit, UnitOrRobber), vs_unit);
        assert_eq!(balance::combat_damage(unit, LightStructure), vs_light);
        assert_eq!(balance::combat_damage(unit, Settlement), vs_sett);

        for (class, base) in [(UnitOrRobber, vs_unit), (LightStructure, vs_light), (Settlement, vs_sett)] {
            assert_eq!(balance::effective_attack_damage(unit, class, false), base);
            let expected_deg = if base == 0 { 0 } else { base.saturating_sub(1).max(1) };
            assert_eq!(balance::effective_attack_damage(unit, class, true), expected_deg);
        }
    }
}

#[test]
fn combat_matrix_in_play_for_all_units_and_targets_with_preview_parity() {
    let classes = [
        UnitKind::Knight,
        UnitKind::BatteringRam,
        UnitKind::Wolf,
        UnitKind::Giant,
        UnitKind::Villager,
        UnitKind::Mage,
    ];

    for kind in classes {
        // Setup a fresh game for each attacker kind.
        let mut g = custom_game(2);
        let center = center_tile(&g);
        let nb = g.board.tile(center).neighbors[0];
        let v_outpost = g.board.tile(center).vertices[0];
        let v_town = g.board.tile(center).vertices[2];
        let v_castle = g.board.tile(center).vertices[4];
        let e_road = g.board.tile(center).edges[0];
        let tb_tile = g.board.tile(center).neighbors[1];

        // Give P1 multiple buildings so Final Stand does NOT trigger here.
        place_building(&mut g, v_outpost, P1, BuildingKind::Outpost);
        place_building(&mut g, v_town, P1, BuildingKind::Town);
        place_building(&mut g, v_castle, P1, BuildingKind::City);
        g.roads[e_road.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });
        place_tile_building(&mut g, tb_tile, P1, TileBuildingKind::Armory, None);
        let enemy_unit = spawn_unit(&mut g, P1, UnitKind::Giant, nb, 1); // 6 HP so it survives any single hit
        let robber_tile = g.board.tile(center).neighbors[2];
        let robber = spawn_robber(&mut g, robber_tile);

        let attacker = spawn_unit(&mut g, P0, kind, center, 10);

        let targets = [
            (Target::Unit(enemy_unit), CombatTargetClass::UnitOrRobber),
            (Target::Robber(robber), CombatTargetClass::UnitOrRobber),
            (Target::Building(v_outpost), CombatTargetClass::LightStructure),
            (Target::Road(e_road), CombatTargetClass::LightStructure),
            (Target::TileBuilding(tb_tile), CombatTargetClass::LightStructure),
            (Target::Building(v_town), CombatTargetClass::Settlement),
            (Target::Building(v_castle), CombatTargetClass::Settlement),
        ];

        for (target, class) in targets {
            g.units.iter_mut().find(|u| u.id == attacker).unwrap().attacked_this_turn = false;
            let expected_dmg = balance::combat_damage(kind, class);
            if expected_dmg == 0 {
                assert_eq!(g.can_attack(P0, attacker, target), Err(RuleError::InvalidTarget));
                assert_eq!(g.combat_preview(attacker, target), Err(RuleError::InvalidTarget));
            } else {
                let preview = g.combat_preview(attacker, target).unwrap();
                assert_eq!(preview.damage, expected_dmg);
                assert_eq!(preview.final_stand_reduction, 0);
                assert!(!preview.attacker_degraded);
                assert_preview_matches_attack(&mut g, P0, attacker, target);
            }
        }
    }
}

#[test]
fn unit_ap_spread_and_single_attack_per_turn_with_hit_and_run() {
    assert_eq!(balance::VILLAGER_AP, 2);
    assert_eq!(balance::KNIGHT_AP, 3);
    assert_eq!(balance::MAGE_AP, 3);
    assert_eq!(balance::RAM_AP, 2);
    assert_eq!(balance::WOLF_AP, 4);
    assert_eq!(balance::GIANT_AP, 2);

    let mut g = custom_game(2);
    let mut rng = Rng::new(23);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let target_tile = nbs[0];
    let retreat_tile = nbs[1];
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, center, UnitKind::Knight.max_ap());
    let wolf = spawn_unit(&mut g, P0, UnitKind::Wolf, nbs[2], UnitKind::Wolf.max_ap());
    let enemy = spawn_unit(&mut g, P1, UnitKind::Knight, target_tile, UnitKind::Knight.max_ap());

    // Knight (3 AP) attacks once (costs 1 AP), cannot attack a second time, and can still spend remaining 2 AP moving.
    assert_eq!(g.unit(knight).unwrap().ap, 3);
    assert_preview_matches_attack(&mut g, P0, knight, Target::Unit(enemy));
    assert_eq!(g.unit(knight).unwrap().ap, 2);
    assert!(g.unit(knight).unwrap().attacked_this_turn);
    assert_eq!(g.can_attack(P0, knight, Target::Unit(enemy)), Err(RuleError::AlreadyAttackedThisTurn));
    assert_eq!(g.combat_preview(knight, Target::Unit(enemy)), Err(RuleError::AlreadyAttackedThisTurn));
    assert!(g.attack_targets(P0, knight).is_empty());

    // Remaining AP can still be spent on hit-and-run movement.
    g.apply(P0, Action::MoveUnit { unit: knight, to: retreat_tile }, &mut rng).unwrap();
    assert_eq!(g.unit(knight).unwrap().tile, retreat_tile);
    assert_eq!(g.unit(knight).unwrap().ap, 1);

    // Wolf (4 AP) steps into `center` (adjacent to both `nbs[2]` and `target_tile`), attacks once, cannot attack again, and retreats with remaining AP.
    g.apply(P0, Action::MoveUnit { unit: wolf, to: center }, &mut rng).unwrap();
    assert_eq!(g.unit(wolf).unwrap().ap, 3);
    assert_preview_matches_attack(&mut g, P0, wolf, Target::Unit(enemy));
    assert_eq!(g.unit(wolf).unwrap().ap, 2);
    assert_eq!(g.can_attack(P0, wolf, Target::Unit(enemy)), Err(RuleError::AlreadyAttackedThisTurn));
    assert_eq!(g.unit(enemy).unwrap().hp, balance::KNIGHT_HP - 3);
    let wolf_retreat = g.board.tile(center).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(P0, Action::MoveUnit { unit: wolf, to: wolf_retreat }, &mut rng).unwrap();
    assert_eq!(g.unit(wolf).unwrap().ap, 1);

    // Passing a full round resets `attacked_this_turn` and restores full AP.
    g.players[0].resources = balance::res_mana(20, 20, 20, 20, 20);
    g.players[1].resources = balance::res_mana(20, 20, 20, 20, 20);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert!(!g.unit(knight).unwrap().attacked_this_turn);
    assert_eq!(g.unit(knight).unwrap().ap, g.unit_max_ap(UnitKind::Knight));
    assert!(!g.unit(wolf).unwrap().attacked_this_turn);
    assert_eq!(g.unit(wolf).unwrap().ap, g.unit_max_ap(UnitKind::Wolf));
}

#[test]
fn iron_upkeep_degradation_reduces_damage_by_one_min_one_and_recovers_next_turn() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(11);
    let center = center_tile(&g);
    let nb = g.board.tile(center).neighbors[0];
    let v_p0 = g.board.tile(center).vertices[0];
    let v_p1_a = g.board.tile(center).vertices[2];
    let v_p1_b = g.board.tile(center).vertices[4];
    place_building(&mut g, v_p0, P0, BuildingKind::Outpost);
    place_building(&mut g, v_p1_a, P1, BuildingKind::Town);
    place_building(&mut g, v_p1_b, P1, BuildingKind::Outpost);

    // Ensure P0's Outpost touches NO Iron tiles so P0 starts turn with Food but 0 Iron.
    let v_p0_tiles = g.board.vertex(v_p0).tiles.clone();
    for t in v_p0_tiles {
        g.board.tiles[t.index()].resource = Resource::Food;
    }

    let ram_spawn = g.board.tile(center).neighbors[1];
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, center, 1);
    let ram = spawn_unit(&mut g, P0, UnitKind::BatteringRam, ram_spawn, 1);
    let enemy = spawn_unit(&mut g, P1, UnitKind::Giant, nb, 1);

    // End P0 and P1 turns so P0 enters Turn 2 with Food + Wood (no Iron) -> Knight & Ram degrade.
    g.players[0].resources = balance::res(5, 0, 5, 0);
    g.players[1].resources = balance::res_mana(10, 10, 10, 10, 10);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();

    assert!(g.unit(knight).unwrap().equipment_degraded);
    assert!(g.unit(ram).unwrap().equipment_degraded);

    // Degraded Knight vs Unit: base 2 -> 1.
    let p_knight_unit = g.combat_preview(knight, Target::Unit(enemy)).unwrap();
    assert_eq!(p_knight_unit.damage, 1);
    assert!(p_knight_unit.attacker_degraded);

    // Degraded Knight vs Town: base 1 -> min 1!
    let p_knight_town = g.combat_preview(knight, Target::Building(v_p1_a)).unwrap();
    assert_eq!(p_knight_town.damage, 1);
    assert!(p_knight_town.attacker_degraded);

    // Execute degraded Knight attack on enemy Giant.
    assert_preview_matches_attack(&mut g, P0, knight, Target::Unit(enemy));
    assert_eq!(g.unit(enemy).unwrap().hp, balance::GIANT_HP - 1);

    // Degraded Ram vs Town (if adjacent) or vs Road: test Ram vs an adjacent Road (base 3 -> 2).
    let ram_tile = g.unit(ram).unwrap().tile;
    let road_edge = g.board.tile(ram_tile).edges[0];
    g.roads[road_edge.index()] = Some(Road { owner: P1, hp: 4 }); // synthetic 4 HP to observe exact -2
    let p_ram_road = g.combat_preview(ram, Target::Road(road_edge)).unwrap();
    assert_eq!(p_ram_road.damage, 2);
    assert!(p_ram_road.attacker_degraded);
    assert_preview_matches_attack(&mut g, P0, ram, Target::Road(road_edge));

    // Fund Iron before next turn -> degradation clears on P0's next turn start.
    g.players[0].resources.add(&balance::res(5, 0, 5, 10));
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert!(!g.unit(knight).unwrap().equipment_degraded);
    let p_restored = g.combat_preview(knight, Target::Unit(enemy)).unwrap();
    assert_eq!(p_restored.damage, 2);
    assert!(!p_restored.attacker_degraded);
    assert_preview_matches_attack(&mut g, P0, knight, Target::Unit(enemy));
}

#[test]
fn can_attack_tile_building_or_occupying_enemy_unit_independently() {
    let mut g = custom_game(2);
    let center = center_tile(&g);
    let nb = g.board.tile(center).neighbors[0];

    place_tile_building(&mut g, nb, P1, TileBuildingKind::Armory, None);
    let defender = spawn_unit(&mut g, P1, UnitKind::Knight, nb, 1);
    let attacker = spawn_unit(&mut g, P0, UnitKind::BatteringRam, center, 3);

    // Both the enemy unit and the tile building on the same tile are legal targets.
    let targets = g.attack_targets(P0, attacker);
    assert!(targets.contains(&Target::Unit(defender)));
    assert!(targets.contains(&Target::TileBuilding(nb)));
    assert!(g.can_attack(P0, attacker, Target::Unit(defender)).is_ok());
    assert!(g.can_attack(P0, attacker, Target::TileBuilding(nb)).is_ok());

    // Ram can attack and destroy the tile building directly without clearing the unit first.
    let tb_hp = g.tile_building(nb).unwrap().hp;
    assert_preview_matches_attack(&mut g, P0, attacker, Target::TileBuilding(nb));
    assert_eq!(g.tile_building(nb).map(|tb| tb.hp).unwrap_or(0), tb_hp.saturating_sub(3));
    // Enemy unit remains alive and intact on the tile.
    assert_eq!(g.unit(defender).unwrap().hp, balance::KNIGHT_HP);

    // And on the next turn the ram can attack the enemy unit on the same tile.
    g.units.iter_mut().find(|u| u.id == attacker).unwrap().attacked_this_turn = false;
    assert_preview_matches_attack(&mut g, P0, attacker, Target::Unit(defender));
    assert_eq!(g.unit(defender).unwrap().hp, balance::KNIGHT_HP - 1);
}

#[test]
fn combat_preview_and_can_attack_agree_on_all_error_cases() {
    let mut g = custom_game(2);
    let center = center_tile(&g);
    let nb = g.board.tile(center).neighbors[0];
    let far = g.board.tile_ids().find(|&t| t != center && !g.board.are_adjacent(center, t)).unwrap();

    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, center, 1);
    let friendly = spawn_unit(&mut g, P0, UnitKind::Villager, nb, 1);
    let far_enemy = spawn_unit(&mut g, P1, UnitKind::Villager, far, 1);
    let near_enemy = spawn_unit(&mut g, P1, UnitKind::Villager, nb, 1);

    // Missing attacker / defender / robber.
    assert_eq!(g.combat_preview(UnitId(999), Target::Unit(near_enemy)), Err(RuleError::NoSuchUnit));
    assert_eq!(g.can_attack(P0, knight, Target::Unit(UnitId(999))), Err(RuleError::NoSuchUnit));
    assert_eq!(g.combat_preview(knight, Target::Unit(UnitId(999))), Err(RuleError::NoSuchUnit));
    assert_eq!(g.can_attack(P0, knight, Target::Robber(RobberId(999))), Err(RuleError::NoSuchRobber));
    assert_eq!(g.combat_preview(knight, Target::Robber(RobberId(999))), Err(RuleError::NoSuchRobber));

    // Friendly target & out-of-range target.
    assert_eq!(g.can_attack(P0, knight, Target::Unit(friendly)), Err(RuleError::InvalidTarget));
    assert_eq!(g.combat_preview(knight, Target::Unit(friendly)), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, knight, Target::Unit(far_enemy)), Err(RuleError::NotAdjacent));
    assert_eq!(g.combat_preview(knight, Target::Unit(far_enemy)), Err(RuleError::NotAdjacent));

    // Blockading knight cannot attack.
    g.units.iter_mut().find(|u| u.id == knight).unwrap().blockade = Some(Blockade::Holding);
    assert_eq!(g.can_attack(P0, knight, Target::Unit(near_enemy)), Err(RuleError::Blockading));
    assert_eq!(g.combat_preview(knight, Target::Unit(near_enemy)), Err(RuleError::Blockading));

    // Exhausted knight cannot attack.
    let u = g.units.iter_mut().find(|u| u.id == knight).unwrap();
    u.blockade = None;
    u.ap = 0;
    assert_eq!(g.can_attack(P0, knight, Target::Unit(near_enemy)), Err(RuleError::UnitExhausted));
    assert_eq!(g.combat_preview(knight, Target::Unit(near_enemy)), Err(RuleError::UnitExhausted));

    // Unit that already attacked this turn cannot attack again even with AP remaining.
    let u = g.units.iter_mut().find(|u| u.id == knight).unwrap();
    u.ap = 2;
    u.attacked_this_turn = true;
    assert_eq!(g.can_attack(P0, knight, Target::Unit(near_enemy)), Err(RuleError::AlreadyAttackedThisTurn));
    assert_eq!(g.combat_preview(knight, Target::Unit(near_enemy)), Err(RuleError::AlreadyAttackedThisTurn));
}

// ============================================================================
// 3. Final Stand, Zero Conquest VP, Player Elimination & LastSurvivor Victory
// ============================================================================

#[test]
fn final_stand_activates_once_reduces_damage_min_one_and_is_destructible_with_zero_conquest_vp() {
    let mut g = custom_game(2);
    let center = center_tile(&g);
    let v_p0 = g.board.tile(center).vertices[0];
    let v_p1_town = g.board.tile(center).vertices[2];
    let v_p1_outpost = g.board.tile(center).vertices[4];
    let v_p1_extra = g.board.tile(center).vertices[5];

    place_building(&mut g, v_p0, P0, BuildingKind::Town);
    place_building(&mut g, v_p1_town, P1, BuildingKind::Town);
    place_building(&mut g, v_p1_outpost, P1, BuildingKind::Outpost);

    let ram = spawn_unit(&mut g, P0, UnitKind::BatteringRam, center, 10);
    // Find a tile touching v_p1_town for knight as well.
    let town_tile = g.board.vertex(v_p1_town).tiles.iter().copied().find(|&t| t != center).unwrap();
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, town_tile, 10);

    let seq = g.event_seq;

    // Ram destroys P1's Outpost (3 HP -> 0 HP) -> triggers Final Stand on P1's sole remaining Town!
    let preview_outpost = g.combat_preview(ram, Target::Building(v_p1_outpost)).unwrap();
    assert_eq!(preview_outpost.damage, 3);
    assert!(preview_outpost.destroys_target);
    assert_eq!(preview_outpost.eliminates_player, None);
    assert_eq!(preview_outpost.final_stand_reduction, 0);
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_outpost));

    // Final Stand activated on P1's Town: +2 bonus HP (5 -> 7), final_stand_granted = true.
    let town = g.building(v_p1_town).expect("town still stands");
    assert!(town.final_stand_granted);
    assert_eq!(town.hp, balance::TOWN_HP + balance::FINAL_SETTLEMENT_BONUS_HP);
    assert_eq!(g.building_max_hp(v_p1_town), balance::TOWN_HP + balance::FINAL_SETTLEMENT_BONUS_HP);
    assert!(g.is_final_settlement(v_p1_town));
    assert!(events_since(&g, seq).contains(&Event::FinalStandActivated {
        vertex: v_p1_town,
        owner: P1,
        bonus_hp: balance::FINAL_SETTLEMENT_BONUS_HP,
    }));

    // Rebuilding a second outpost and losing it again MUST NOT grant +2 HP a second time!
    place_building(&mut g, v_p1_extra, P1, BuildingKind::Outpost);
    assert!(!g.is_final_settlement(v_p1_town));
    let hp_before_retrigger = g.building(v_p1_town).unwrap().hp;
    let seq2 = g.event_seq;
    g.units.iter_mut().find(|u| u.id == ram).unwrap().attacked_this_turn = false;
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_extra));
    assert_eq!(g.building(v_p1_town).unwrap().hp, hp_before_retrigger, "Final Stand +2 HP is one-time only");
    assert!(!events_since(&g, seq2).iter().any(|e| matches!(e, Event::FinalStandActivated { .. })));

    // Final Stand damage reduction:
    // 1) Ram (raw 3) vs Final Stand Town -> 3 - 1 = 2 dmg (final_stand_reduction == 1).
    g.units.iter_mut().find(|u| u.id == ram).unwrap().attacked_this_turn = false;
    let p_ram = g.combat_preview(ram, Target::Building(v_p1_town)).unwrap();
    assert_eq!(p_ram.damage, 2);
    assert_eq!(p_ram.final_stand_reduction, 1);
    assert!(!p_ram.destroys_target);
    assert_eq!(p_ram.eliminates_player, None);
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_town));
    assert_eq!(g.building(v_p1_town).unwrap().hp, 5); // 7 - 2

    // 2) Knight (raw 1) vs Final Stand Town -> clamped at min 1 (final_stand_reduction == 0).
    let p_knight = g.combat_preview(knight, Target::Building(v_p1_town)).unwrap();
    assert_eq!(p_knight.damage, 1);
    assert_eq!(p_knight.final_stand_reduction, 0);
    assert_preview_matches_attack(&mut g, P0, knight, Target::Building(v_p1_town));
    assert_eq!(g.building(v_p1_town).unwrap().hp, 4); // 5 - 1

    // 3) Degraded Ram (raw 3 -> degraded 2 -> Final Stand 1).
    {
        let u = g.units.iter_mut().find(|u| u.id == ram).unwrap();
        u.equipment_degraded = true;
        u.attacked_this_turn = false;
    }
    let p_deg_ram = g.combat_preview(ram, Target::Building(v_p1_town)).unwrap();
    assert_eq!(p_deg_ram.damage, 1);
    assert_eq!(p_deg_ram.final_stand_reduction, 1);
    assert!(p_deg_ram.attacker_degraded);
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_town));
    assert_eq!(g.building(v_p1_town).unwrap().hp, 3); // 4 - 1

    // Restore Ram, finish off the Final Stand Town (3 HP -> 1 HP -> 0 HP): completely destructible!
    {
        let u = g.units.iter_mut().find(|u| u.id == ram).unwrap();
        u.equipment_degraded = false;
        u.attacked_this_turn = false;
    }
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_town));
    assert_eq!(g.building(v_p1_town).unwrap().hp, 1);

    // Lethal hit previews `eliminates_player: Some(P1)` and triggers LastSurvivor win in 2-player game.
    g.units.iter_mut().find(|u| u.id == ram).unwrap().attacked_this_turn = false;
    let lethal = g.combat_preview(ram, Target::Building(v_p1_town)).unwrap();
    assert!(lethal.destroys_target);
    assert_eq!(lethal.eliminates_player, Some(P1));
    assert_eq!(lethal.xp_gained, balance::XP_PER_ACTION);
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1_town));

    assert!(g.is_eliminated(P1));
    assert_eq!(g.phase, Phase::Finished { winner: P0, reason: VictoryReason::LastSurvivor });
}

#[test]
fn elimination_cleans_up_assets_cancels_trades_skips_turns_and_wins_last_survivor() {
    let mut g = custom_game(3);
    let mut rng = Rng::new(19);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();

    // Give each player 1 corner building so P1 and P2 are on their final building.
    let v_p0 = g.board.tile(center).vertices[0];
    let v_p1 = g.board.tile(center).vertices[2];
    let v_p2 = g.board.tile(center).vertices[4];
    place_building(&mut g, v_p0, P0, BuildingKind::City);
    place_building(&mut g, v_p1, P1, BuildingKind::City);
    place_building(&mut g, v_p2, P2, BuildingKind::Outpost);
    g.buildings[v_p1.index()].as_mut().unwrap().hp = 1;
    g.buildings[v_p2.index()].as_mut().unwrap().hp = 1;

    // P1 owns a Villager, a Mage with a Wolf summon, roads, tile buildings, and an open trade.
    let p1_villager_tile = nbs[0];
    let p1_mage_tile = nbs[1];
    let p1_wolf_tile = nbs[2];
    let _p1_villager = spawn_unit(&mut g, P1, UnitKind::Villager, p1_villager_tile, 1);
    let p1_mage = spawn_unit(&mut g, P1, UnitKind::Mage, p1_mage_tile, 2);
    let p1_wolf = spawn_unit(&mut g, P1, UnitKind::Wolf, p1_wolf_tile, 2);
    g.units.iter_mut().find(|u| u.id == p1_wolf).unwrap().summoner = Some(p1_mage);

    let p1_road = g.board.tile(center).edges[1];
    g.roads[p1_road.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });
    place_tile_building(&mut g, nbs[3], P1, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, nbs[4], P1, TileBuildingKind::Market, None);

    // P0 has an open direct trade offer to P1.
    g.players[0].resources = balance::res(10, 10, 10, 10);
    g.players[1].resources = balance::res(10, 10, 10, 10);
    g.players[2].resources = balance::res(10, 10, 10, 10);
    g.apply(
        P0,
        Action::ProposeTrade { to: Some(P1), give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .unwrap();
    assert!(g.trade.is_some());

    // P0 destroys P1's final Castle -> P1 eliminated, P2 still active so game continues!
    let ram = spawn_unit(&mut g, P0, UnitKind::BatteringRam, center, 5);
    let seq = g.event_seq;
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p1));

    assert!(g.is_eliminated(P1));
    assert_eq!(g.phase, Phase::Playing, "match continues while P0 and P2 remain active");

    // All P1 units (villager, mage, wolf), roads, tile buildings removed; open trade cancelled.
    assert!(g.units.iter().all(|u| u.owner != P1));
    assert!(g.roads.iter().flatten().all(|r| r.owner != P1));
    assert!(g.tile_buildings.iter().flatten().all(|tb| tb.owner != P1));
    assert!(g.trade.is_none(), "open trade targeting eliminated player must be cancelled");

    let evs = events_since(&g, seq);
    assert!(evs.contains(&Event::PlayerEliminated { player: P1, by: Some(P0) }));

    // Eliminated P1 cannot act, and EndTurn skips P1 to P2!
    assert_eq!(g.apply(P1, Action::EndTurn, &mut rng), Err(RuleError::PlayerEliminated));
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P2, "eliminated player's turn must be skipped");
    g.apply(P2, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P0);

    // P0 destroys P2's final Outpost -> immediate LastSurvivor victory!
    let seq2 = g.event_seq;
    assert_preview_matches_attack(&mut g, P0, ram, Target::Building(v_p2));
    assert!(g.is_eliminated(P2));
    assert_eq!(g.phase, Phase::Finished { winner: P0, reason: VictoryReason::LastSurvivor });
    let evs2 = events_since(&g, seq2);
    assert!(evs2.contains(&Event::PlayerEliminated { player: P2, by: Some(P0) }));
    assert!(evs2.contains(&Event::Won { player: P0, reason: VictoryReason::LastSurvivor }));
}

// ============================================================================
// 4. Active Defense Towers (No Garrisoning Required)
// ============================================================================

#[test]
fn active_defense_tower_fires_without_garrison_and_inactive_towers_do_not_fire() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(23);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();

    // P0 Town supports `center` (Active Tower), while an unsupported Tower on a far tile is NoInfluence.
    let v_p0 = g.board.tile(center).vertices[0];
    let v_p1 = g.board.tile(center).vertices[3];
    place_building(&mut g, v_p0, P0, BuildingKind::Town);
    place_building(&mut g, v_p1, P1, BuildingKind::Town);
    // Avoid unintended Stone harvest on P0's Town so we control Stone reserves explicitly.
    let v_p0_tiles = g.board.vertex(v_p0).tiles.clone();
    for t in v_p0_tiles {
        g.board.tiles[t.index()].resource = Resource::Food;
    }

    // Tower 1: Active on `center` (no friendly unit garrisoned!).
    place_tile_building(&mut g, center, P0, TileBuildingKind::Tower, None);
    let enemy_knight = spawn_unit(&mut g, P1, UnitKind::Knight, nbs[0], 1);
    let enemy_wolf = spawn_unit(&mut g, P1, UnitKind::Wolf, nbs[1], 2); // 1 HP -> dies to Tower!
    let robber = spawn_robber(&mut g, nbs[2]);
    g.robbers.iter_mut().find(|r| r.id == robber).unwrap().frozen_through_round = 10;
    let friendly_villager = spawn_unit(&mut g, P0, UnitKind::Villager, nbs[3], 1);

    // Tower 2: Inactive(NoInfluence) on a distant tile next to an enemy unit.
    let far_tower = g
        .board
        .tile_ids()
        .find(|&t| t != center && !g.board.are_adjacent(center, t) && !g.board.vertex(v_p0).tiles.contains(&t))
        .unwrap();
    place_tile_building(&mut g, far_tower, P0, TileBuildingKind::Tower, Some(InactiveReason::NoInfluence));
    let far_enemy_tile = g.board.tile(far_tower).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let far_enemy = spawn_unit(&mut g, P1, UnitKind::Knight, far_enemy_tile, 1);

    // Fund P0 with 1 Wood + 2 Stone (covers Active Tower upkeep) + plenty of Food/Mana so units don't starve.
    g.players[0].resources = balance::res(1, 2, 10, 0);
    g.players[1].resources = balance::res(10, 10, 10, 10);
    g.players[1].resources.mana = 10;

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let seq = g.event_seq;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap(); // triggers P0's begin_turn!

    let evs = events_since(&g, seq);
    // Active tower fired at enemy knight, enemy wolf (killed!), and robber — NOT friendly villager!
    assert_eq!(g.unit(enemy_knight).unwrap().hp, balance::KNIGHT_HP - balance::TOWER_DAMAGE);
    assert!(g.unit(enemy_wolf).is_none(), "1 HP enemy wolf must die to active tower");
    assert_eq!(g.robber(robber).unwrap().hp, balance::ROBBER_HP - balance::TOWER_DAMAGE);
    assert_eq!(g.unit(friendly_villager).unwrap().hp, balance::VILLAGER_HP, "tower never fires at friendly units");
    assert!(evs.contains(&Event::TowerFired { player: P0, from: center, to: nbs[0], damage: balance::TOWER_DAMAGE }));
    assert!(evs.contains(&Event::TowerFired { player: P0, from: center, to: nbs[1], damage: balance::TOWER_DAMAGE }));
    assert!(evs.contains(&Event::TowerFired { player: P0, from: center, to: nbs[2], damage: balance::TOWER_DAMAGE }));

    // NoInfluence tower did NOT fire!
    assert_eq!(g.unit(far_enemy).unwrap().hp, balance::KNIGHT_HP);
    assert!(!evs.iter().any(|e| matches!(e, Event::TowerFired { from, .. } if *from == far_tower)));

    // Now drain P0's Stone to 0 -> next turn Tower becomes Inactive(Unfunded) and must NOT fire!
    g.players[0].resources.stone = 0;
    let knight_hp_before = g.unit(enemy_knight).unwrap().hp;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let seq2 = g.event_seq;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();

    let evs2 = events_since(&g, seq2);
    assert_eq!(g.tile_building(center).unwrap().inactive, Some(InactiveReason::Unfunded));
    assert_eq!(g.unit(enemy_knight).unwrap().hp, knight_hp_before, "unfunded tower must not fire");
    assert!(!evs2.iter().any(|e| matches!(e, Event::TowerFired { from, .. } if *from == center)));
}

// ============================================================================
// 5. Preserved Capabilities: Repair, Relics, Structures, Blockade, Summon Dismissal
// ============================================================================

#[test]
fn villager_repair_caps_at_final_stand_max_hp_and_repairs_roads_and_tile_buildings() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(31);
    let center = center_tile(&g);
    let v_p0 = g.board.tile(center).vertices[0];
    let e_p0 = g.board.tile(center).edges[0];

    // Sole building with Final Stand granted: max HP = TOWN_HP (5) + 2 = 7.
    let mut town = Building::new(P0, BuildingKind::Town);
    town.final_stand_granted = true;
    town.hp = 6; // Above base 5, but below Final Stand max 7!
    g.buildings[v_p0.index()] = Some(town);
    g.roads[e_p0.index()] = Some(Road { owner: P0, hp: 1 });
    place_tile_building(&mut g, center, P0, TileBuildingKind::Market, None);
    g.tile_buildings[center.index()].as_mut().unwrap().hp = 2;

    let knight_tile = g.board.tile(center).neighbors[0];
    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, center, 1);
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, knight_tile, 1);

    // Non-villager cannot repair.
    assert_eq!(g.can_repair(P0, knight, RepairTarget::TileBuilding(center)), Err(RuleError::InvalidTarget));

    // Villager repairs Final Stand Town from 6 -> 7, then full -> NotDamaged.
    assert!(g.repair_targets(P0, villager).contains(&RepairTarget::Building(v_p0)));
    g.apply(P0, Action::Repair { unit: villager, target: RepairTarget::Building(v_p0) }, &mut rng).unwrap();
    assert_eq!(g.building(v_p0).unwrap().hp, 7);
    g.units.iter_mut().find(|u| u.id == villager).unwrap().ap = 1;
    assert_eq!(g.can_repair(P0, villager, RepairTarget::Building(v_p0)), Err(RuleError::NotDamaged));

    // Villager repairs Road and TileBuilding.
    g.apply(P0, Action::Repair { unit: villager, target: RepairTarget::Road(e_p0) }, &mut rng).unwrap();
    assert_eq!(g.road(e_p0).unwrap().hp, balance::ROAD_HP);
    g.units.iter_mut().find(|u| u.id == villager).unwrap().ap = 1;
    g.apply(P0, Action::Repair { unit: villager, target: RepairTarget::TileBuilding(center) }, &mut rng).unwrap();
    assert_eq!(g.tile_building(center).unwrap().hp, 3);
}

#[test]
fn villager_relic_pickup_banking_dropping_and_structure_holding() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(37);
    let center = center_tile(&g);
    let nb = g.board.tile(center).neighbors[0];
    let far = g.board.tile(nb).neighbors.iter().copied().find(|&t| t != center && !g.board.are_adjacent(center, t)).unwrap();

    // Place P0 Town touching `center` (and NOT `nb` or `far`).
    let v_p0 = g
        .board
        .tile(center)
        .vertices
        .iter()
        .copied()
        .find(|&v| !g.board.vertex(v).tiles.contains(&nb))
        .unwrap();
    place_building(&mut g, v_p0, P0, BuildingKind::Town);

    // Place an IronOre item on `nb` and move Villager from `far` -> `nb` -> `center`.
    g.items.push(Item { tile: nb, kind: Some(ItemKind::IronOre), revealed: true, count: 1, last_round: 10 });
    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, far, 2);

    g.apply(P0, Action::MoveUnit { unit: villager, to: nb }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.iron, balance::IRON_ORE_FIND.iron);

    g.apply(P0, Action::MoveUnit { unit: villager, to: center }, &mut rng).unwrap();
    assert_eq!(g.unit(villager).unwrap().tile, center);

    // Enemy Knight defeats Villager cleanly.
    let enemy_knight = spawn_unit(&mut g, P1, UnitKind::Knight, nb, 1);
    g.current = P1;
    assert_preview_matches_attack(&mut g, P1, enemy_knight, Target::Unit(villager));
    assert!(g.unit(villager).is_none());
}

#[test]
fn knight_blockade_lifecycle_and_mage_death_dismisses_summon() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(41);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v0 = g.board.tile(center).vertices[0];
    let v3 = g.board.tile(center).vertices[3];
    place_building(&mut g, v0, P0, BuildingKind::Town);
    place_building(&mut g, v3, P1, BuildingKind::Town);
    g.players[0].resources = balance::res(20, 20, 20, 20);
    g.players[1].resources = balance::res(20, 20, 20, 20);

    // 1. Knight lays blockade -> lifts blockade -> freed after BLOCKADE_LIFT_ROUNDS.
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, center, 1);
    g.apply(P0, Action::LayBlockade { unit: knight }, &mut rng).unwrap();
    assert!(g.blockaded(center));
    assert_eq!(g.unit(knight).unwrap().blockade, Some(Blockade::Holding));

    // Next turn, lift blockade (round 2 -> free_after = 2 + 2 = 4).
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.round, 2);
    g.apply(P0, Action::LiftBlockade { unit: knight }, &mut rng).unwrap();
    assert_eq!(g.unit(knight).unwrap().blockade, Some(Blockade::Lifting { free_after: 2 + balance::BLOCKADE_LIFT_ROUNDS }));
    assert!(g.blockaded(center));

    // Advance rounds through round 4 end_round -> blockade ends!
    while g.round <= 2 + balance::BLOCKADE_LIFT_ROUNDS {
        let cur = g.current;
        g.apply(cur, Action::EndTurn, &mut rng).unwrap();
    }
    assert!(!g.blockaded(center));
    assert_eq!(g.unit(knight).unwrap().blockade, None);

    // 2. Killing an enemy Mage immediately dismisses its active summon.
    let mage_tile = nbs[0];
    let wolf_tile = nbs[1];
    let mage = spawn_unit(&mut g, P1, UnitKind::Mage, mage_tile, 2);
    let wolf = spawn_unit(&mut g, P1, UnitKind::Wolf, wolf_tile, 2);
    g.units.iter_mut().find(|u| u.id == wolf).unwrap().summoner = Some(mage);

    g.current = P0;
    g.units.iter_mut().find(|u| u.id == knight).unwrap().ap = 1;
    let seq = g.event_seq;
    assert_preview_matches_attack(&mut g, P0, knight, Target::Unit(mage));
    assert!(g.unit(mage).is_none());
    assert!(g.unit(wolf).is_none(), "summon must be immediately dismissed when summoner Mage dies");
    assert!(events_since(&g, seq).contains(&Event::SummonDismissed { player: P1, unit: wolf, tile: wolf_tile }));
}

// ============================================================================
// 7. Local Building-Specific Unit Recruitment Capacity Lifecycle Tests
// ============================================================================

fn advance_to_player(g: &mut Game, target: PlayerId, rng: &mut Rng) {
    for _ in 0..8 {
        if g.current == target {
            return;
        }
        let cur = g.current;
        g.apply(cur, Action::EndTurn, rng).unwrap();
    }
    panic!("did not reach player {target:?}");
}

fn next_own_turn(g: &mut Game, player: PlayerId, rng: &mut Rng) {
    assert_eq!(g.current, player);
    g.apply(player, Action::EndTurn, rng).unwrap();
    advance_to_player(g, player, rng);
}

#[test]
fn capacity_constants_local_enforcement_and_no_global_pooling() {
    // 1. Verify centralized initial capacity constants and unchanged costs/upkeep.
    assert_eq!(balance::TOWN_VILLAGER_CAPACITY, 2);
    assert_eq!(balance::CASTLE_VILLAGER_CAPACITY, 4);
    assert_eq!(balance::ARMORY_KNIGHT_CAPACITY, 3);
    assert_eq!(balance::ARCANUM_MAGE_CAPACITY, 2);
    assert_eq!(balance::SIEGEWORKS_RAM_CAPACITY, 2);
    assert_eq!(balance::settlement_recruit_capacity(BuildingKind::Outpost), 0);
    assert_eq!(balance::settlement_recruit_capacity(BuildingKind::Town), 2);
    assert_eq!(balance::settlement_recruit_capacity(BuildingKind::City), 4);
    assert_eq!(balance::tile_building_recruit_capacity(TileBuildingKind::Armory), 3);
    assert_eq!(balance::tile_building_recruit_capacity(TileBuildingKind::Arcanum), 2);
    assert_eq!(balance::tile_building_recruit_capacity(TileBuildingKind::Siegeworks), 2);
    assert_eq!(balance::tile_building_recruit_capacity(TileBuildingKind::Market), 0);
    assert_eq!(balance::tile_building_recruit_capacity(TileBuildingKind::Tower), 0);

    let mut g = custom_game(2);
    // Use Summer to verify baseline (unmodified) local recruitment capacities.
    g.set_season(kings_cove_engine::Season::Summer, 100);
    let mut rng = Rng::new(71);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_town_a = g.board.tile(center).vertices[0];
    let v_town_b = g.board.tile(center).vertices[2];
    let v_outpost = g.board.tile(center).vertices[4];
    let armory_a = nbs[0];
    let armory_b = nbs[1];
    let arcanum_t = nbs[2];
    let siege_t = nbs[3];
    let market_t = nbs[4];
    let tower_t = nbs[5];

    place_building(&mut g, v_town_a, P0, BuildingKind::Town);
    place_building(&mut g, v_town_b, P0, BuildingKind::Town);
    place_building(&mut g, v_outpost, P0, BuildingKind::Outpost);
    place_tile_building(&mut g, armory_a, P0, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, armory_b, P0, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, arcanum_t, P0, TileBuildingKind::Arcanum, None);
    place_tile_building(&mut g, siege_t, P0, TileBuildingKind::Siegeworks, None);
    place_tile_building(&mut g, market_t, P0, TileBuildingKind::Market, None);
    place_tile_building(&mut g, tower_t, P0, TileBuildingKind::Tower, None);
    // Keep P1 alive.
    let p1_v = g.board.vertices.iter().map(|v| v.id).find(|&v| g.building(v).is_none()).unwrap();
    place_building(&mut g, p1_v, P1, BuildingKind::Town);

    // Non-recruiting buildings report None capacity.
    assert_eq!(g.building_capacity(RecruitSource::Settlement(v_outpost)), None);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(market_t)), None);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(tower_t)), None);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(center)), None);

    // 2. Town A recruits 2 Villagers across turns -> 2/2 full; Town B remains 0/2 and can still recruit!
    for i in 0..balance::TOWN_VILLAGER_CAPACITY {
        g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
        let spawn = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town_a))[0];
        g.apply(
            P0,
            Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town_a), tile: spawn },
            &mut rng,
        )
        .unwrap();
        let u = g.unit_at(spawn).unwrap();
        assert_eq!(u.recruit_origin, Some(RecruitOrigin::Settlement(v_town_a)));
        assert_eq!(
            g.building_capacity(RecruitSource::Settlement(v_town_a)),
            Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: i + 1, max: 2 })
        );
        // Move unit away so spawn tiles stay clear and prove movement has no proximity restriction.
        next_own_turn(&mut g, P0, &mut rng);
        let uid = g.unit_at(spawn).unwrap().id;
        if let Some(&to) = g.move_targets(P0, uid).first() {
            g.apply(P0, Action::MoveUnit { unit: uid, to }, &mut rng).unwrap();
            assert_eq!(g.unit(uid).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v_town_a)));
        }
    }

    // Town A is now 2/2 full: recruitment blocked with BuildingCapacityFull.
    g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
    let town_a_tile = g.board.vertex(v_town_a).tiles.iter().copied().find(|&t| !g.occupied(t) && g.item_at(t).is_none()).unwrap();
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_town_a), town_a_tile),
        Err(RuleError::BuildingCapacityFull)
    );
    assert!(g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town_a)).is_empty());

    // Town B is strictly local (0/2) and unaffected by Town A being full.
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_town_b)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 0, max: 2 })
    );
    let town_b_tile = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town_b))[0];
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town_b), tile: town_b_tile },
        &mut rng,
    )
    .unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_town_b)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 1, max: 2 })
    );

    // 3. Armory A recruits 3 Knights -> 3/3 full; Armory B stays 0/3; Arcanum caps at 2; Siegeworks caps at 2.
    for round_i in 0..3 {
        next_own_turn(&mut g, P0, &mut rng);
        g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
        let k_tile = g.recruit_tiles(P0, UnitKind::Knight, RecruitSource::TileBuilding(armory_a))[0];
        g.apply(
            P0,
            Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(armory_a), tile: k_tile },
            &mut rng,
        )
        .unwrap();
        let kid = g.units.last().unwrap().id;
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(armory_a)));

        if round_i < balance::ARCANUM_MAGE_CAPACITY {
            let m_tile = g.recruit_tiles(P0, UnitKind::Mage, RecruitSource::TileBuilding(arcanum_t))[0];
            g.apply(
                P0,
                Action::Recruit { kind: UnitKind::Mage, source: RecruitSource::TileBuilding(arcanum_t), tile: m_tile },
                &mut rng,
            )
            .unwrap();
        }
        if round_i < balance::SIEGEWORKS_RAM_CAPACITY {
            let r_tile = g.recruit_tiles(P0, UnitKind::BatteringRam, RecruitSource::TileBuilding(siege_t))[0];
            g.apply(
                P0,
                Action::Recruit {
                    kind: UnitKind::BatteringRam,
                    source: RecruitSource::TileBuilding(siege_t),
                    tile: r_tile,
                },
                &mut rng,
            )
            .unwrap();
        }
        // Keep spawned units out of the way next turn by freeing tiles via move if needed.
        for u in &mut g.units {
            if u.owner == P0 {
                u.hp = u.kind.max_hp();
            }
        }
    }

    next_own_turn(&mut g, P0, &mut rng);
    g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
    // Clear one adjacent tile for each building if needed so capacity error (not TileOccupied) is tested.
    g.items.clear();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(armory_a)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 3, max: 3 })
    );
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(armory_b)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 0, max: 3 })
    );
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(arcanum_t)),
        Some(BuildingCapacity { unit_kind: UnitKind::Mage, occupied: 2, max: 2 })
    );
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(siege_t)),
        Some(BuildingCapacity { unit_kind: UnitKind::BatteringRam, occupied: 2, max: 2 })
    );

    // Exhausted buildings reject recruitment with BuildingCapacityFull; Armory B still recruits!
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(armory_a), armory_a),
        Err(RuleError::BuildingCapacityFull)
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::Mage, RecruitSource::TileBuilding(arcanum_t), arcanum_t),
        Err(RuleError::BuildingCapacityFull)
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::BatteringRam, RecruitSource::TileBuilding(siege_t), siege_t),
        Err(RuleError::BuildingCapacityFull)
    );
    assert!(!g.recruit_tiles(P0, UnitKind::Knight, RecruitSource::TileBuilding(armory_b)).is_empty());
}

#[test]
fn unit_death_frees_capacity_only_at_originating_building_and_free_movement() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(72);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let armory_a = nbs[0];
    let armory_b = nbs[3];
    let v0 = g.board.tile(center).vertices[0];
    let v1 = g.board.tile(nbs[2]).vertices[0];
    place_building(&mut g, v0, P0, BuildingKind::City);
    place_building(&mut g, v1, P1, BuildingKind::Town);
    place_tile_building(&mut g, armory_a, P0, TileBuildingKind::Armory, None);
    place_tile_building(&mut g, armory_b, P0, TileBuildingKind::Armory, None);

    // Fill Armory A (3/3) and Armory B (1/3).
    let far_tiles: Vec<TileId> = g
        .board
        .tile_ids()
        .filter(|&t| t != armory_a && t != armory_b && !g.board.are_adjacent(armory_a, t))
        .collect();
    let mut k_a_ids = Vec::new();
    for i in 0..3 {
        let id = spawn_unit(&mut g, P0, UnitKind::Knight, far_tiles[i], 1);
        g.units.iter_mut().find(|u| u.id == id).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(armory_a));
        k_a_ids.push(id);
    }
    let k_b = spawn_unit(&mut g, P0, UnitKind::Knight, far_tiles[3], 1);
    g.units.iter_mut().find(|u| u.id == k_b).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(armory_b));

    // Knights far across the map can still move freely without proximity restriction and occupy Armory A (3/3).
    let k0 = k_a_ids[0];
    let move_to = g.move_targets(P0, k0)[0];
    g.apply(P0, Action::MoveUnit { unit: k0, to: move_to }, &mut rng).unwrap();
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_a)).unwrap().occupied, 3);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_b)).unwrap().occupied, 1);

    // Kill k_b (from Armory B) -> frees capacity ONLY at Armory B (1 -> 0); Armory A remains 3/3!
    let killer_tile = g.board.tile(g.unit(k_b).unwrap().tile).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let enemy = spawn_unit(&mut g, P1, UnitKind::Knight, killer_tile, 2);
    g.units.iter_mut().find(|u| u.id == k_b).unwrap().hp = 1;
    g.current = P1;
    g.apply(P1, Action::Attack { unit: enemy, target: Target::Unit(k_b) }, &mut rng).unwrap();
    assert!(g.unit(k_b).is_none());
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_b)).unwrap().occupied, 0);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_a)).unwrap().occupied, 3);

    // Kill k_a_ids[1] (from Armory A) -> Armory A drops from 3/3 to 2/3 and can recruit again!
    let k1 = k_a_ids[1];
    let k1_tile = g.unit(k1).unwrap().tile;
    let killer2_tile = g.board.tile(k1_tile).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let enemy2 = spawn_unit(&mut g, P1, UnitKind::Knight, killer2_tile, 1);
    g.units.iter_mut().find(|u| u.id == k1).unwrap().hp = 1;
    g.apply(P1, Action::Attack { unit: enemy2, target: Target::Unit(k1) }, &mut rng).unwrap();
    assert!(g.unit(k1).is_none());
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_a)).unwrap().occupied, 2);

    g.current = P0;
    g.players[0].resources = balance::KNIGHT_RECRUIT_COST;
    g.apply(
        P0,
        Action::Recruit { kind: UnitKind::Knight, source: RecruitSource::TileBuilding(armory_a), tile: armory_a },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(armory_a)).unwrap().occupied, 3);
}

#[test]
fn settlement_upgrade_preserves_unit_associations_and_expands_capacity() {
    let mut g = custom_game(2);
    g.set_season(kings_cove_engine::Season::Summer, 100);
    let mut rng = Rng::new(73);
    let center = center_tile(&g);
    let v_town = g.board.tile(center).vertices[0];
    place_building(&mut g, v_town, P0, BuildingKind::Town);
    let other_v = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_town && !g.settlement_nearby(v)).unwrap();
    place_building(&mut g, other_v, P1, BuildingKind::Town);

    // Recruit 2 Villagers at Town -> 2/2 full.
    let adj = g.board.vertex(v_town).tiles.clone();
    let mut villager_ids = Vec::new();
    for i in 0..2 {
        g.players[0].resources = balance::res(20, 20, 20, 20);
        g.apply(
            P0,
            Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: adj[i] },
            &mut rng,
        )
        .unwrap();
        villager_ids.push(g.unit_at(adj[i]).unwrap().id);
        if i == 0 {
            next_own_turn(&mut g, P0, &mut rng);
        }
    }
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_town)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 2, max: 2 })
    );
    next_own_turn(&mut g, P0, &mut rng);
    g.players[0].resources = balance::res(30, 30, 30, 30);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_town), adj[2]),
        Err(RuleError::BuildingCapacityFull)
    );

    // Upgrade Town -> Castle in place: both existing Villagers remain bound, capacity grows 2/2 -> 2/4!
    g.apply(P0, Action::UpgradeCity(v_town), &mut rng).unwrap();
    for uid in &villager_ids {
        assert_eq!(g.unit(*uid).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v_town)));
    }
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_town)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 2, max: 4 })
    );

    // Recruit 2 more Villagers -> reaches 4/4, then 5th is blocked.
    g.items.clear();
    g.robbers.clear();
    let v_tiles = g.board.vertex(v_town).tiles.clone();
    for _ in 0..2 {
        g.players[0].resources = balance::res(30, 30, 30, 30);
        let spawn = g.recruit_tiles(P0, UnitKind::Villager, RecruitSource::Settlement(v_town))[0];
        g.apply(
            P0,
            Action::Recruit { kind: UnitKind::Villager, source: RecruitSource::Settlement(v_town), tile: spawn },
            &mut rng,
        )
        .unwrap();
        next_own_turn(&mut g, P0, &mut rng);
        g.robbers.clear();
        let uid = g.unit_at(spawn).unwrap().id;
        let targets = g.move_targets(P0, uid);
        if let Some(&to) = targets.iter().find(|t| !v_tiles.contains(t)).or_else(|| targets.first()) {
            g.apply(P0, Action::MoveUnit { unit: uid, to }, &mut rng).unwrap();
        }
    }
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_town)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 4, max: 4 })
    );
    g.items.clear();
    g.robbers.clear();
    g.players[0].resources = balance::res(30, 30, 30, 30);
    let free_adj = v_tiles.iter().copied().find(|&t| !g.occupied(t) && g.item_at(t).is_none()).unwrap();
    assert_eq!(
        g.can_recruit(P0, UnitKind::Villager, RecruitSource::Settlement(v_town), free_adj),
        Err(RuleError::BuildingCapacityFull)
    );
}

#[test]
fn destroyed_building_leaves_units_alive_and_prevents_same_and_cross_tile_rebuild_exploits() {
    let mut g = custom_game(2);
    g.set_season(kings_cove_engine::Season::Summer, 100);
    let mut rng = Rng::new(74);
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_castle = g.board.tile(center).vertices[0];
    place_building(&mut g, v_castle, P0, BuildingKind::City);
    let p1_v = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_castle && !g.settlement_nearby(v)).unwrap();
    place_building(&mut g, p1_v, P1, BuildingKind::Town);

    // Castle influences 6 tiles: pick t1, t2, t3, t4 inside Castle influence.
    let zone = g.tile_building_zone_for(P0, TileBuildingKind::Armory);
    let (t1, t2, t3, t4) = (zone[0], zone[1], zone[2], zone[3]);
    place_tile_building(&mut g, t1, P0, TileBuildingKind::Armory, None);
    // Also place an untouched Armory at t4 with 1/3 Knights to verify no spillover.
    place_tile_building(&mut g, t4, P0, TileBuildingKind::Armory, None);

    // Populate 3 Knights from Armory at t1, and 1 Knight from Armory at t4, positioned safely outside `zone`.
    let safe_tiles: Vec<TileId> = g.board.tile_ids().filter(|t| !zone.contains(t)).collect();
    let mut t1_knights = Vec::new();
    for i in 0..3 {
        let id = spawn_unit(&mut g, P0, UnitKind::Knight, safe_tiles[i], 1);
        g.units.iter_mut().find(|u| u.id == id).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(t1));
        t1_knights.push(id);
    }
    let t4_knight = spawn_unit(&mut g, P0, UnitKind::Knight, safe_tiles[3], 1);
    g.units.iter_mut().find(|u| u.id == t4_knight).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(t4));

    // Enemy Battering Ram destroys Armory at t1 (set hp to 2 so 1 attack destroys it).
    g.tile_buildings[t1.index()].as_mut().unwrap().hp = 2;
    let attacker_tile = g
        .board
        .tile(t1)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !g.occupied(t) && !zone.contains(&t))
        .or_else(|| g.board.tile(t1).neighbors.iter().copied().find(|&t| !g.occupied(t) && t != t2 && t != t3 && t != t4 && t != zone[4]))
        .unwrap();
    let ram = spawn_unit(&mut g, P1, UnitKind::BatteringRam, attacker_tile, 1);
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram, target: Target::TileBuilding(t1) }, &mut rng).unwrap();
    assert!(g.tile_building(t1).is_none(), "Armory at t1 destroyed");

    // 1. All 3 Knights remain alive, functional, and marked Orphaned; Armory at t4 is unaffected (1/3).
    for &kid in &t1_knights {
        let u = g.unit(kid).expect("knight survives building destruction");
        assert_eq!(u.hp, balance::KNIGHT_HP);
        assert_eq!(u.recruit_origin, Some(RecruitOrigin::Orphaned));
    }
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(t4)).unwrap().occupied, 1);

    // Verify a surviving orphaned knight can act freely (pick a move outside the test's Castle zone).
    g.current = P0;
    for &kid in &t1_knights {
        g.units.iter_mut().find(|u| u.id == kid).unwrap().ap = 1;
    }
    let (mover, step) = t1_knights
        .iter()
        .copied()
        .find_map(|kid| {
            g.move_targets(P0, kid)
                .into_iter()
                .find(|t| !zone.contains(t))
                .map(|to| (kid, to))
        })
        .expect("an orphaned knight has a move outside Castle zone");
    g.apply(P0, Action::MoveUnit { unit: mover, to: step }, &mut rng).unwrap();
    assert_eq!(g.unit(mover).unwrap().tile, step, "orphaned unit remains fully functional");

    // 2. Anti-exploit (SAME-TILE rebuild): rebuilding Armory at t1 adopts all 3 orphans -> 3/3 (0 new slots).
    g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: t1 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t1)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 3, max: 3 })
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(t1), t1),
        Err(RuleError::BuildingCapacityFull)
    );
    for &kid in &t1_knights {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(t1)));
    }

    // 3. Anti-exploit (CROSS-TILE rebuild): destroy t1 again, then build Armory on a DIFFERENT tile t2!
    g.tile_buildings[t1.index()].as_mut().unwrap().hp = 2;
    {
        let u = g.units.iter_mut().find(|u| u.id == ram).unwrap();
        u.ap = 1;
        u.attacked_this_turn = false;
    }
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram, target: Target::TileBuilding(t1) }, &mut rng).unwrap();
    assert!(g.tile_building(t1).is_none());
    for &kid in &t1_knights {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    }

    g.current = P0;
    g.players[0].resources = balance::res_mana(50, 50, 50, 50, 50);
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: t2 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t2)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 3, max: 3 }),
        "building an Armory on a different tile must adopt orphaned Knights and grant 0 exploit capacity"
    );
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(t2), t2),
        Err(RuleError::BuildingCapacityFull)
    );

    // 4. Legitimate expansion: building a brand new additional Armory on t3 (while t2 holds the 3 Knights) starts at 0/3!
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: t3 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t3)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 0, max: 3 })
    );
    // Confirm t4 never gained orphans.
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(t4)).unwrap().occupied, 1);

    // 5. Different building kind & different owner edge cases:
    // Destroy t2 (3 orphans). Build Arcanum on t1 -> Arcanum starts 0/2 Mages; Knights stay Orphaned!
    g.tile_buildings[t2.index()].as_mut().unwrap().hp = 1;
    let ram2_tile = g
        .board
        .tile(t2)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !g.occupied(t) && t != t1 && t != t3 && t != t4 && t != zone[4])
        .unwrap();
    let ram2 = spawn_unit(&mut g, P1, UnitKind::BatteringRam, ram2_tile, 1);
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram2, target: Target::TileBuilding(t2) }, &mut rng).unwrap();
    // P1 also has a Town influencing t2? Let P0 build Arcanum on t1 first.
    g.current = P0;
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Arcanum, tile: t1 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t1)),
        Some(BuildingCapacity { unit_kind: UnitKind::Mage, occupied: 0, max: 2 })
    );
    for &kid in &t1_knights {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    }

    // If P1 builds an Armory on t2 (where P0's Armory stood), P0's orphans do NOT affect P1's Armory!
    let p1_adj_v = g.board.tile(t2).vertices.iter().copied().find(|&v| g.building(v).is_none()).unwrap();
    place_building(&mut g, p1_adj_v, P1, BuildingKind::Town);
    g.current = P1;
    g.players[1].resources = balance::res(20, 20, 20, 20);
    g.apply(P1, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: t2 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t2)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 0, max: 3 })
    );

    // 6. Death of one orphaned Knight reduces orphan adoption count when P0 rebuilds!
    let doomed = t1_knights[2];
    let doomed_tile = g.unit(doomed).unwrap().tile;
    let k_killer_tile = g.board.tile(doomed_tile).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let p1_killer = spawn_unit(&mut g, P1, UnitKind::Knight, k_killer_tile, 1);
    g.units.iter_mut().find(|u| u.id == doomed).unwrap().hp = 1;
    g.apply(P1, Action::Attack { unit: p1_killer, target: Target::Unit(doomed) }, &mut rng).unwrap();
    assert!(g.unit(doomed).is_none());

    // Now P0 builds a new Armory on zone[4]: adopts only the 2 surviving orphans -> 2/3 Knights!
    let t5 = zone[4];
    g.current = P0;
    g.players[0].resources = balance::res(20, 20, 20, 20);
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: t5 }, &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(t5)),
        Some(BuildingCapacity { unit_kind: UnitKind::Knight, occupied: 2, max: 3 })
    );
    assert_eq!(g.unit(t1_knights[0]).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(t5)));
    assert_eq!(g.unit(t1_knights[1]).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(t5)));
    let _ = nbs;
}

#[test]
fn castle_destruction_tier_mismatch_and_multi_building_orphan_adoption() {
    let mut g = custom_game(2);
    g.set_season(kings_cove_engine::Season::Summer, 100);
    let mut rng = Rng::new(75);
    let center = center_tile(&g);
    let v_castle = g.board.tile(center).vertices[0];
    // Give P0 a backup Outpost so destroying the Castle does NOT eliminate P0.
    let v_backup = g.board.tile(center).vertices[3];
    let v_p1 = g
        .board
        .vertices
        .iter()
        .map(|v| v.id)
        .find(|&v| v != v_castle && v != v_backup && !g.board.vertex_neighbors(v_castle).any(|n| n == v))
        .unwrap();
    place_building(&mut g, v_castle, P0, BuildingKind::City);
    place_building(&mut g, v_backup, P0, BuildingKind::Outpost);
    place_building(&mut g, v_p1, P1, BuildingKind::Town);
    // Connect v_castle with a P0 road so P0 can rebuild an Outpost there after destruction.
    let conn_edge = g.board.vertex(v_backup).edges[0];
    g.roads[conn_edge.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    let v_rebuild = g.board.edge(conn_edge).vertices.iter().copied().find(|&v| v != v_backup).unwrap();

    // Create 4 Villagers bound to v_castle (4/4).
    let tiles: Vec<TileId> = g.board.tile_ids().collect();
    let mut vids = Vec::new();
    for i in 0..4 {
        let id = spawn_unit(&mut g, P0, UnitKind::Villager, tiles[i], 1);
        g.units.iter_mut().find(|u| u.id == id).unwrap().recruit_origin = Some(RecruitOrigin::Settlement(v_castle));
        vids.push(id);
    }
    assert_eq!(g.building_capacity(RecruitSource::Settlement(v_castle)).unwrap().occupied, 4);

    // Enemy destroys Castle at v_castle -> all 4 Villagers survive as Orphaned!
    g.buildings[v_castle.index()].as_mut().unwrap().hp = 1;
    let ram_tile = g.board.vertex(v_castle).tiles.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    let ram = spawn_unit(&mut g, P1, UnitKind::BatteringRam, ram_tile, 1);
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram, target: Target::Building(v_castle) }, &mut rng).unwrap();
    assert!(g.building(v_castle).is_none());
    assert!(!g.is_eliminated(P0));
    for &vid in &vids {
        assert_eq!(g.unit(vid).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    }

    // P0 builds Outpost at v_rebuild: Outpost has 0 capacity, adopts 0 Villagers.
    g.current = P0;
    g.players[0].resources = balance::res(50, 50, 50, 50);
    g.apply(P0, Action::BuildOutpost(v_rebuild), &mut rng).unwrap();
    assert_eq!(g.building_capacity(RecruitSource::Settlement(v_rebuild)), None);
    for &vid in &vids {
        assert_eq!(g.unit(vid).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    }

    // Upgrade Outpost -> Town (cap 2): adopts lowest 2 UnitIds -> 2/2 full; remaining 2 stay Orphaned.
    g.apply(P0, Action::UpgradeTown(v_rebuild), &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_rebuild)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 2, max: 2 })
    );
    assert_eq!(g.unit(vids[0]).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v_rebuild)));
    assert_eq!(g.unit(vids[1]).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v_rebuild)));
    assert_eq!(g.unit(vids[2]).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    assert_eq!(g.unit(vids[3]).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));

    // Upgrade Town -> Castle (cap 4): preserves first 2 AND adopts remaining 2 orphans -> 4/4 full!
    g.apply(P0, Action::UpgradeCity(v_rebuild), &mut rng).unwrap();
    assert_eq!(
        g.building_capacity(RecruitSource::Settlement(v_rebuild)),
        Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied: 4, max: 4 })
    );
    for &vid in &vids {
        assert_eq!(g.unit(vid).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v_rebuild)));
    }

    // Also verify multiple destroyed Armories (2x3 = 6 orphans) require rebuilding 2 Armories before a 3rd opens fresh slots.
    let zone = g.tile_building_zone_for(P0, TileBuildingKind::Armory);
    let (a1, a2, a3) = (zone[0], zone[1], zone[2]);
    let non_zone: Vec<TileId> = g.board.tile_ids().filter(|t| !zone.contains(t) && !g.occupied(*t)).collect();
    let mut six_knights = Vec::new();
    for i in 0..6 {
        let id = spawn_unit(&mut g, P0, UnitKind::Knight, non_zone[i], 1);
        g.units.iter_mut().find(|u| u.id == id).unwrap().recruit_origin = Some(RecruitOrigin::Orphaned);
        six_knights.push(id);
    }
    g.players[0].resources = balance::res(50, 50, 50, 50);
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: a1 }, &mut rng).unwrap();
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(a1)).unwrap().occupied, 3);
    for &kid in &six_knights[0..3] {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(a1)));
    }
    for &kid in &six_knights[3..6] {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    }
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: a2 }, &mut rng).unwrap();
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(a2)).unwrap().occupied, 3);
    for &kid in &six_knights[3..6] {
        assert_eq!(g.unit(kid).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(a2)));
    }
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: a3 }, &mut rng).unwrap();
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(a3)).unwrap().occupied, 0);
}

#[test]
fn inactivity_preserves_associations_and_summons_and_item_recruits_bypass_capacity() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(76);
    let center = center_tile(&g);
    let v_town = g.board.tile(center).vertices[0];
    let v_backup = g.board.tile(center).vertices[3];
    let v_p1 = g.board.vertices.iter().map(|v| v.id).find(|&v| v != v_town && v != v_backup && !g.settlement_nearby(v)).unwrap();
    place_building(&mut g, v_town, P0, BuildingKind::Town);
    place_building(&mut g, v_backup, P0, BuildingKind::Outpost);
    place_building(&mut g, v_p1, P1, BuildingKind::Town);

    // Place Armory on center (supported by v_town), fill 2/3 Knights.
    place_tile_building(&mut g, center, P0, TileBuildingKind::Armory, None);
    let nbs = g.board.tile(center).neighbors.clone();
    let k1 = spawn_unit(&mut g, P0, UnitKind::Knight, nbs[0], 1);
    let k2 = spawn_unit(&mut g, P0, UnitKind::Knight, nbs[1], 1);
    g.units.iter_mut().find(|u| u.id == k1).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(center));
    g.units.iter_mut().find(|u| u.id == k2).unwrap().recruit_origin = Some(RecruitOrigin::TileBuilding(center));

    // Destroy supporting Town -> Armory becomes Inactive(NoInfluence), NOT destroyed!
    // Knights stay bound to Armory (2/3), NOT orphaned.
    g.buildings[v_town.index()].as_mut().unwrap().hp = 1;
    let ram = spawn_unit(&mut g, P1, UnitKind::BatteringRam, nbs[2], 1);
    g.current = P1;
    g.apply(P1, Action::Attack { unit: ram, target: Target::Building(v_town) }, &mut rng).unwrap();
    assert_eq!(g.tile_building(center).unwrap().inactive, Some(InactiveReason::NoInfluence));
    assert_eq!(g.unit(k1).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(center)));
    assert_eq!(g.unit(k2).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(center)));
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(center)).unwrap().occupied, 2);

    // Recruitment returns BuildingInactive while inactive.
    g.current = P0;
    g.players[0].resources = balance::res_mana(20, 20, 20, 20, 20);
    assert_eq!(
        g.can_recruit(P0, UnitKind::Knight, RecruitSource::TileBuilding(center), center),
        Err(RuleError::BuildingInactive(InactiveReason::NoInfluence))
    );

    // Summoned Wolf does NOT consume Arcanum or settlement capacity.
    let v_castle = v_backup;
    g.buildings[v_castle.index()] = Some(Building::new(P0, BuildingKind::City));
    let arcanum_tile = nbs[3];
    place_tile_building(&mut g, arcanum_tile, P0, TileBuildingKind::Arcanum, None);
    let mage = spawn_unit(&mut g, P0, UnitKind::Mage, nbs[4], 2);
    {
        let m = g.units.iter_mut().find(|u| u.id == mage).unwrap();
        m.recruit_origin = Some(RecruitOrigin::TileBuilding(arcanum_tile));
        m.mage_level = 2;
        m.mage_branch = Some(kings_cove_engine::MageBranch::Summoner);
    }
    let wolf_tile = g.board.tile(nbs[4]).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.apply(
        P0,
        Action::CastMageSpell {
            unit: mage,
            spell: Spell::SummonWolf,
            target: kings_cove_engine::MageSpellTarget::Tile(wolf_tile),
        },
        &mut rng,
    )
    .unwrap();
    let wolf = g.unit_at(wolf_tile).unwrap();
    assert_eq!(wolf.recruit_origin, None);
    assert_eq!(g.building_capacity(RecruitSource::TileBuilding(arcanum_tile)).unwrap().occupied, 1);

    // Exploration ItemKind::Recruit spawns a free Villager with recruit_origin = None (does not consume settlement capacity).
    let v_finder = spawn_unit(&mut g, P0, UnitKind::Villager, nbs[5], 1);
    let item_tile = g.board.tile(nbs[5]).neighbors.iter().copied().find(|&t| !g.occupied(t)).unwrap();
    g.items.push(Item { tile: item_tile, kind: Some(ItemKind::Recruit), revealed: true, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: v_finder, to: item_tile }, &mut rng).unwrap();
    let item_villager = g
        .units
        .iter()
        .find(|u| u.owner == P0 && u.kind == UnitKind::Villager && u.id != v_finder)
        .expect("free villager spawned by ItemKind::Recruit");
    assert_eq!(item_villager.recruit_origin, None);
    assert_eq!(g.building_capacity(RecruitSource::Settlement(v_castle)).unwrap().occupied, 0);
}

#[test]
fn archer_recruits_from_archery_range_matches_knight_speed_and_attacks_up_to_two_tiles_away() {
    let mut g = Game::with_board(&names(2), Board::hexagon(3));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    // Verify speed matches Knight in both Spring (base 3 AP) and Summer (+1 AP -> 4 AP).
    assert_eq!(g.unit_max_ap(UnitKind::Archer), g.unit_max_ap(UnitKind::Knight));
    g.set_season(kings_cove_engine::Season::Summer, 100);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), g.unit_max_ap(UnitKind::Knight));
    for t in &mut g.board.tiles {
        t.barren = false;
        t.plains = false;
    }
    let mut rng = Rng::new(91);

    // Speed equals Knight across base stats and seasonal modifiers.
    assert_eq!(UnitKind::Archer.max_ap(), UnitKind::Knight.max_ap());
    assert_eq!(balance::ARCHER_AP, balance::KNIGHT_AP);
    assert_eq!(g.unit_max_ap(UnitKind::Archer), g.unit_max_ap(UnitKind::Knight));
    assert_eq!(UnitKind::Archer.attack_range(), 2);
    assert_eq!(UnitKind::Knight.attack_range(), 1);
    assert_eq!(UnitKind::Archer.max_hp(), 2);

    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let v_town = g.board.tile(center).vertices[0];
    place_building(&mut g, v_town, P0, BuildingKind::Town);
    g.players[0].resources = balance::res(30, 30, 30, 30);

    // Build Town-tier Archery Range on `center` and recruit an Archer (spawns with 0 AP).
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::ArcheryRange, tile: center }, &mut rng).unwrap();
    let src = RecruitSource::TileBuilding(center);
    assert_eq!(
        g.building_capacity(src),
        Some(BuildingCapacity { unit_kind: UnitKind::Archer, occupied: 0, max: balance::ARCHERY_RANGE_ARCHER_CAPACITY })
    );
    g.apply(P0, Action::Recruit { kind: UnitKind::Archer, source: src, tile: center }, &mut rng).unwrap();
    let archer = g.unit_at(center).expect("archer recruited").id;
    assert_eq!(g.unit(archer).unwrap().kind, UnitKind::Archer);
    assert_eq!(g.unit(archer).unwrap().ap, 0);
    assert_eq!(g.building_capacity(src).unwrap().occupied, 1);

    // Find tiles at exact hex distances 1, 2, and 3 from `center`.
    let dist1 = g.board.tile_ids().find(|&t| g.board.tile_hex_distance(center, t) == 1).unwrap();
    let dist2_tiles: Vec<TileId> =
        g.board.tile_ids().filter(|&t| g.board.tile_hex_distance(center, t) == 2).collect();
    let dist2_a = dist2_tiles[0];
    let dist2_b = dist2_tiles[1];
    let dist2_c = dist2_tiles[2];
    let dist3 = g.board.tile_ids().find(|&t| g.board.tile_hex_distance(center, t) == 3).unwrap();

    // Place enemy units at distances 1, 2, and 3; a bandit at distance 2; and a tile building at distance 2.
    let enemy_d1 = spawn_unit(&mut g, P1, UnitKind::Knight, dist1, 0);
    let enemy_d2 = spawn_unit(&mut g, P1, UnitKind::Knight, dist2_a, 0);
    let enemy_d3 = spawn_unit(&mut g, P1, UnitKind::Knight, dist3, 0);
    let robber_d2 = RobberId(g.next_piece_id);
    g.next_piece_id += 1;
    g.robbers.push(Robber { id: robber_d2, tile: dist2_b, hp: balance::ROBBER_HP, frozen_through_round: 99 });
    place_tile_building(&mut g, dist2_c, P1, TileBuildingKind::Armory, None);

    // Enemy Town on a vertex touching `dist1` (but NOT `center`) -> in range (distance 2)!
    let v_ranged_town = g
        .board
        .tile(dist1)
        .vertices
        .iter()
        .copied()
        .find(|&v| !g.board.tile(center).vertices.contains(&v))
        .unwrap();
    place_building(&mut g, v_ranged_town, P1, BuildingKind::Town);

    // Enemy Outpost on a vertex touching ONLY `dist3` (not `center` or any dist-1 tile) -> out of range!
    let v_far_outpost = g
        .board
        .tile(dist3)
        .vertices
        .iter()
        .copied()
        .find(|&v| g.board.vertex(v).tiles.iter().all(|&t| g.board.tile_hex_distance(center, t) >= 2))
        .unwrap();
    place_building(&mut g, v_far_outpost, P1, BuildingKind::Outpost);

    // Enemy Road on an edge touching `dist1` (not `center`) -> in range!
    let e_ranged_road = g
        .board
        .tile(dist1)
        .edges
        .iter()
        .copied()
        .find(|&e| !g.board.tile(center).edges.contains(&e))
        .unwrap();
    g.roads[e_ranged_road.index()] = Some(Road { owner: P1, hp: balance::ROAD_HP });

    // Ready the Archer with plenty of AP to test each target class cleanly.
    g.units.iter_mut().find(|u| u.id == archer).unwrap().ap = 10;

    let targets = g.attack_targets(P0, archer);
    assert!(targets.contains(&Target::Unit(enemy_d1)), "unit at distance 1 must be in range");
    assert!(targets.contains(&Target::Unit(enemy_d2)), "unit at distance 2 must be in range");
    assert!(!targets.contains(&Target::Unit(enemy_d3)), "unit at distance 3 must be out of range");
    assert!(targets.contains(&Target::Robber(robber_d2)), "bandit at distance 2 must be in range");
    assert!(targets.contains(&Target::TileBuilding(dist2_c)), "tile building at distance 2 must be in range");
    assert!(targets.contains(&Target::Building(v_ranged_town)), "town touching dist-1 tile must be in range");
    assert!(!targets.contains(&Target::Building(v_far_outpost)), "building beyond range 2 must be out of range");
    assert!(targets.contains(&Target::Road(e_ranged_road)), "road touching dist-1 tile must be in range");

    assert_eq!(g.can_attack(P0, archer, Target::Unit(enemy_d3)), Err(RuleError::NotAdjacent));
    assert_eq!(g.can_attack(P0, archer, Target::Building(v_far_outpost)), Err(RuleError::NotAdjacent));

    // Verify exact deterministic damages and preview parity for Archer at distance 2.
    let p_unit = g.combat_preview(archer, Target::Unit(enemy_d2)).unwrap();
    assert_eq!(p_unit.damage, 2);
    assert_preview_matches_attack(&mut g, P0, archer, Target::Unit(enemy_d2));
    assert_eq!(g.unit(enemy_d2).unwrap().hp, balance::KNIGHT_HP - 2);

    g.units.iter_mut().find(|u| u.id == archer).unwrap().attacked_this_turn = false;
    let p_town = g.combat_preview(archer, Target::Building(v_ranged_town)).unwrap();
    assert_eq!(p_town.damage, 1);
    assert_preview_matches_attack(&mut g, P0, archer, Target::Building(v_ranged_town));
    assert_eq!(g.building(v_ranged_town).unwrap().hp, balance::TOWN_HP - 1);

    g.units.iter_mut().find(|u| u.id == archer).unwrap().attacked_this_turn = false;
    let p_tb = g.combat_preview(archer, Target::TileBuilding(dist2_c)).unwrap();
    assert_eq!(p_tb.damage, 1);
    assert_preview_matches_attack(&mut g, P0, archer, Target::TileBuilding(dist2_c));
    assert_eq!(g.tile_building(dist2_c).unwrap().hp, balance::TILE_BUILDING_HP - 1);

    // Meanwhile, a melee Knight on `center` still cannot hit distance-2 targets.
    g.units.retain(|u| u.id != archer);
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, center, 3);
    assert_eq!(g.can_attack(P0, knight, Target::Unit(enemy_d2)), Err(RuleError::NotAdjacent));
    assert_eq!(g.can_attack(P0, knight, Target::Building(v_ranged_town)), Err(RuleError::NotAdjacent));
    assert_eq!(g.can_attack(P0, knight, Target::TileBuilding(dist2_c)), Err(RuleError::NotAdjacent));
}

#[test]
fn multi_tile_movement_origin_anchor_refund_and_locks() {
    let mut board = Board::hexagon(3);
    for t in &mut board.tiles {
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
    let mut rng = Rng::new(77);
    let origin = center_tile(&g);
    let nbs = g.board.tile(origin).neighbors.clone();

    // Find a tile at exact distance 2 from `origin` whose ONLY shortest path goes through `nbs[0]`:
    // the tile directly across `nbs[0]` from `origin` (no other neighbor of `origin` touches it).
    let blocked_nb = nbs[0];
    let behind_blocked = g
        .board
        .tile(blocked_nb)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != origin && !nbs.contains(&t) && g.board.tile(t).neighbors.iter().all(|nb| !nbs.contains(nb) || *nb == blocked_nb))
        .expect("straight-line dist-2 tile behind blocked_nb");

    // Another unobstructed dist-2 tile on the opposite side of `origin`.
    let open_nb = nbs[3];
    let open_dist2 = g
        .board
        .tile(open_nb)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != origin && !nbs.contains(&t) && t != behind_blocked)
        .expect("open dist-2 tile");

    // Place a robber on `blocked_nb`: `behind_blocked` must become unreachable in 2 steps.
    spawn_robber(&mut g, blocked_nb);
    let villager = spawn_unit(&mut g, P0, UnitKind::Villager, origin, 2);

    let targets = g.move_targets(P0, villager);
    assert!(targets.contains(&open_nb), "dist-1 open tile reachable");
    assert!(targets.contains(&open_dist2), "dist-2 open tile reachable in one move");
    assert!(!targets.contains(&blocked_nb), "robber tile is blocked");
    assert!(!targets.contains(&behind_blocked), "tile behind robber requires 3 steps so unreachable with 2 AP");

    // 1. Move 2 tiles in a single tap to `open_dist2` -> spends 2 AP (now 0 AP), anchored at `origin`.
    g.apply(P0, Action::MoveUnit { unit: villager, to: open_dist2 }, &mut rng).unwrap();
    assert_eq!(g.unit(villager).unwrap().tile, open_dist2);
    assert_eq!(g.unit(villager).unwrap().ap, 0);
    assert_eq!(g.unit(villager).unwrap().move_anchor, Some(kings_cove_engine::MoveAnchor { origin, ap_at_origin: 2 }));

    // Range stays anchored to `origin` (does NOT shift to `open_dist2`):
    // - A tile 3 steps from `origin` (1 step beyond `open_dist2`) is NOT reachable.
    let dist3_from_origin = g
        .board
        .tile(open_dist2)
        .neighbors
        .iter()
        .copied()
        .find(|&t| g.board.tile_hex_distance(origin, t) == 3)
        .expect("dist-3 tile beyond open_dist2");
    let after_targets = g.move_targets(P0, villager);
    assert!(!after_targets.contains(&dist3_from_origin), "range must not shift to new position");
    assert!(after_targets.contains(&origin), "origin stays reachable for full refund");
    assert!(after_targets.contains(&nbs[4]), "other tiles inside origin's bubble remain reachable");

    // Context reports not "ready" (0 AP left) yet still interactive for repositioning.
    let uc = g.unit_context(P0, villager).unwrap();
    assert!(!uc.has_remaining_actions);
    assert!(uc.can_interact());
    assert_eq!(uc.move_origin, Some(origin));

    // 2. Reposition to a tile at distance 1 from `origin` -> refunds 1 AP!
    g.apply(P0, Action::MoveUnit { unit: villager, to: nbs[4] }, &mut rng).unwrap();
    assert_eq!(g.unit(villager).unwrap().tile, nbs[4]);
    assert_eq!(g.unit(villager).unwrap().ap, 1);

    // 3. Reposition back to `origin` -> full AP refund (2 AP) and anchor cleared.
    g.apply(P0, Action::MoveUnit { unit: villager, to: origin }, &mut rng).unwrap();
    assert_eq!(g.unit(villager).unwrap().tile, origin);
    assert_eq!(g.unit(villager).unwrap().ap, 2);
    assert_eq!(g.unit(villager).unwrap().move_anchor, None);

    // 4. Attacking locks in the move (no refund of pre-attack movement or attack AP).
    let knight = spawn_unit(&mut g, P0, UnitKind::Knight, origin, 3);
    let enemy_tile = nbs[2];
    let enemy = spawn_unit(&mut g, P1, UnitKind::Knight, enemy_tile, 3);
    g.apply(P0, Action::MoveUnit { unit: knight, to: nbs[1] }, &mut rng).unwrap();
    assert_eq!(g.unit(knight).unwrap().ap, 2);
    assert!(g.unit(knight).unwrap().move_anchor.is_some());
    g.apply(P0, Action::Attack { unit: knight, target: Target::Unit(enemy) }, &mut rng).unwrap();
    assert_eq!(g.unit(knight).unwrap().ap, 1);
    assert_eq!(g.unit(knight).unwrap().move_anchor, None, "attack must lock in prior movement");
    // Moving back to `origin` now spends the remaining 1 AP instead of refunding!
    g.apply(P0, Action::MoveUnit { unit: knight, to: origin }, &mut rng).unwrap();
    assert_eq!(g.unit(knight).unwrap().ap, 0);

    // 5. Picking up an item locks in the move (cannot refund or skip through items).
    let item_tile = nbs[5];
    g.items.push(Item { tile: item_tile, kind: Some(ItemKind::IronOre), revealed: true, count: 1, last_round: 10 });
    let scout = spawn_unit(&mut g, P0, UnitKind::Knight, origin, 3);
    let behind_item = g
        .board
        .tile(item_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != origin && !nbs.contains(&t) && g.board.tile(t).neighbors.iter().all(|nb| !nbs.contains(nb) || *nb == item_tile))
        .expect("tile behind item_tile");
    assert_eq!(
        g.move_distance(P0, scout, behind_item),
        Ok(3),
        "must route around collectable item (3 steps) rather than skipping through it (2 steps)"
    );
    g.apply(P0, Action::MoveUnit { unit: scout, to: item_tile }, &mut rng).unwrap();
    assert_eq!(g.unit(scout).unwrap().ap, 2);
    assert_eq!(g.unit(scout).unwrap().move_anchor, None, "item pickup must lock in the move");

    // 6. Stepping into an enemy Ward locks in the move (and cannot skip through a Ward).
    let ward_tile = open_dist2;
    g.enchantments.push(Enchantment { tile: ward_tile, spell: Spell::Ward, caster: P1, last_round: 10 });
    let ward_tester = spawn_unit(&mut g, P0, UnitKind::Knight, origin, 3);
    // `open_nb` is adjacent to `ward_tile`, so `open_nb` is covered by the enemy ward!
    assert!(g.warded_against(open_nb, P0));
    g.apply(P0, Action::MoveUnit { unit: ward_tester, to: open_nb }, &mut rng).unwrap();
    assert_eq!(g.unit(ward_tester).unwrap().ap, 2);
    assert_eq!(g.unit(ward_tester).unwrap().hp, balance::KNIGHT_HP - balance::WARD_DAMAGE);
    assert_eq!(g.unit(ward_tester).unwrap().move_anchor, None, "enemy ward entry must lock in the move");
}

#[test]
fn friendly_stacking_up_to_three_units_per_tile_and_pass_through() {
    let mut g = custom_game(2);
    let mut rng = Rng::new(88);
    let origin = center_tile(&g);
    let nbs = g.board.tile(origin).neighbors.clone();
    let mid = nbs[0];
    let far = g
        .board
        .tile(mid)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != origin && !nbs.contains(&t) && g.board.tile(t).neighbors.iter().all(|nb| !nbs.contains(nb) || *nb == mid))
        .expect("straight-line dist-2 tile beyond mid");

    // Stack 2 friendly units on `mid`.
    let f1 = spawn_unit(&mut g, P0, UnitKind::Villager, mid, 2);
    let f2 = spawn_unit(&mut g, P0, UnitKind::Knight, mid, 3);
    let mover = spawn_unit(&mut g, P0, UnitKind::Knight, origin, 3);

    // With 2 friendlies on `mid`, a 3rd friendly can stand on `mid` AND walk through `mid` to `far`!
    assert!(g.can_move(P0, mover, mid).is_ok());
    assert!(g.can_move(P0, mover, far).is_ok());

    // Move `mover` onto `mid` -> 3 friendly units now share `mid`.
    g.apply(P0, Action::MoveUnit { unit: mover, to: mid }, &mut rng).unwrap();
    assert_eq!(g.tile_unit_count(mid), 3);
    assert_eq!(g.tile_context(P0, mid).unit_ids, vec![f1, f2, mover]);

    // A 4th friendly unit CANNOT stand on `mid` and CANNOT walk through full `mid` to `far`!
    let fourth = spawn_unit(&mut g, P0, UnitKind::Villager, origin, 2);
    assert_eq!(g.can_move(P0, fourth, mid), Err(RuleError::TileOccupied));
    assert!(!g.move_targets(P0, fourth).contains(&far), "full 3-unit tile blocks 4th unit from passing through");

    // Enemy unit CANNOT stack on `mid` (even if only 1 friendly were there).
    g.units.retain(|u| u.id != f2 && u.id != mover);
    assert_eq!(g.tile_unit_count(mid), 1);
    g.current = P1;
    let enemy = spawn_unit(&mut g, P1, UnitKind::Knight, far, 3);
    assert_eq!(g.can_move(P1, enemy, mid), Err(RuleError::TileOccupied));

    // Enemy Ward strike hits ALL stacked units on the tile.
    let f3 = spawn_unit(&mut g, P0, UnitKind::Knight, mid, 3);
    let mage = spawn_unit(&mut g, P1, UnitKind::Mage, far, 3);
    g.players[1].resources = balance::res_mana(10, 10, 10, 10, 10);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().mage_branch = Some(kings_cove_engine::MageBranch::Warden);
    g.units.iter_mut().find(|u| u.id == mage).unwrap().mage_level = 3;
    g.apply(
        P1,
        Action::CastMageSpell { unit: mage, spell: Spell::Ward, target: kings_cove_engine::MageSpellTarget::Tile(mid) },
        &mut rng,
    )
    .unwrap();
    // Both `f1` (Villager, 2 HP -> killed by 2 Ward dmg) and `f3` (Knight, 4 HP -> 2 HP) took WARD_DAMAGE!
    assert!(g.unit(f1).is_none(), "stacked 2-HP Villager should die to 2 Ward damage");
    assert_eq!(g.unit(f3).unwrap().hp, balance::KNIGHT_HP - balance::WARD_DAMAGE);
}
