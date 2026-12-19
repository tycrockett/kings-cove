use kings_cove_engine::{
    Action, Board, Building, BuildingKind, Event, Faction, Game, Item, ItemKind, MageBranch, MageSpellTarget, Phase,
    PlayerColor, PlayerId, RecruitSource, Resource, Resources, Rng, Robber, RobberId, RuleError, Season, Spell,
    Target, TeamId, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind,
    balance::{self, MapSize, Settings},
    bot::{self, Style, Turn},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn res(wood: u32, stone: u32, food: u32, iron: u32, mana: u32) -> Resources {
    Resources { wood, stone, food, iron, mana }
}

fn events_since(g: &Game, seq_before: u64) -> Vec<Event> {
    g.events.iter().filter(|e| e.seq > seq_before).map(|e| e.event.clone()).collect()
}

fn undead_vs_human_game() -> Game {
    let mut board = Board::hexagon(2);
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
    }
    let names = vec!["Salt-Bound".to_owned(), "Free Coves".to_owned()];
    let teams = vec![TeamId(1), TeamId(2)];
    let colors = vec![PlayerColor::Red, PlayerColor::Blue];
    let factions = vec![Faction::Undead, Faction::Human];
    let mut g = Game::with_board_teams_colors_and_factions(&names, &teams, &colors, &factions, board);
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

fn unit_mut(g: &mut Game, id: UnitId) -> &mut Unit {
    g.units.iter_mut().find(|u| u.id == id).expect("unit must exist")
}

fn spawn_robber(g: &mut Game, tile: TileId) -> RobberId {
    let id = RobberId(g.next_piece_id);
    g.next_piece_id += 1;
    g.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
    id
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
fn setup_spawns_thralls_for_undead_and_villagers_for_human() {
    let mut rng = Rng::new(7);
    let names = vec!["Dead".to_owned(), "Living".to_owned()];
    let teams = vec![TeamId(1), TeamId(2)];
    let colors = vec![PlayerColor::Red, PlayerColor::Blue];
    let factions = vec![Faction::Undead, Faction::Human];
    let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let mut g = Game::new_with_teams_colors_and_factions(&names, &teams, &colors, &factions, &settings, &mut rng);

    assert_eq!(g.faction_of(P0), Faction::Undead);
    assert_eq!(g.faction_of(P1), Faction::Human);

    while matches!(g.phase, Phase::Setup { .. }) {
        let p = g.current;
        let v = g.setup_vertices(p)[0];
        g.apply(p, Action::SetupBuilding(v), &mut rng).unwrap();
        let e = g.setup_edges(p)[0];
        g.apply(p, Action::SetupRoad(e), &mut rng).unwrap();
    }
    assert_eq!(g.phase, Phase::Playing);

    assert!(g.units.iter().any(|u| u.owner == P0 && u.kind == UnitKind::Thrall));
    assert!(!g.units.iter().any(|u| u.owner == P0 && u.kind == UnitKind::Villager));
    assert!(g.units.iter().any(|u| u.owner == P1 && u.kind == UnitKind::Villager));
}

#[test]
fn undead_stack_up_to_five_units_per_tile_while_humans_cap_at_three() {
    let mut g = undead_vs_human_game();
    let t_undead = TileId(0);
    let t_human = TileId(6);

    for _ in 0..4 {
        spawn_unit(&mut g, P0, UnitKind::Skeleton, t_undead);
    }
    assert!(g.can_stack_unit_on(P0, None, t_undead), "Undead should allow 5th unit on a tile");
    spawn_unit(&mut g, P0, UnitKind::Skeleton, t_undead);
    assert!(!g.can_stack_unit_on(P0, None, t_undead), "Undead should cap at 5 units per tile");

    for _ in 0..3 {
        spawn_unit(&mut g, P1, UnitKind::Knight, t_human);
    }
    assert!(!g.can_stack_unit_on(P1, None, t_human), "Humans stay capped at 3 units per tile");
}

#[test]
fn necromancer_spawns_solo_ramps_two_until_four_then_one_to_eight_and_never_adopts_orphans() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(13);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let far_tile = g
        .board
        .tile_ids()
        .find(|&t| g.board.tile_hex_distance(t0, t) >= 3)
        .unwrap();
    let v0 = g.board.tile(t0).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town)); // Barrow -> Drowned Ground at t0
    g.tile_buildings[t0.index()] = Some(TileBuilding::new(P0, TileBuildingKind::RuneVault));
    g.season.current = Season::Autumn;
    g.players[0].resources = res(10, 10, 10, 10, 5);

    // 1. Rune-Vault spawns a SOLO 4 HP Necromancer at end of turn (0 Skeletons on its birth turn!).
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let necro = g
        .units
        .iter()
        .find(|u| u.owner == P0 && u.kind == UnitKind::Necromancer)
        .expect("Rune-Vault should spawn a Necromancer")
        .id;
    assert_eq!(g.unit(necro).unwrap().hp, 4, "Necromancer must start with 4 HP");
    assert_eq!(
        g.units.iter().filter(|u| u.owner == P0 && u.kind == UnitKind::Skeleton).count(),
        0,
        "Newly spawned Necromancer must enter solo with 0 Skeletons on its spawn turn"
    );

    // 2. Starting on the next turn after, while under 4 minions, Necromancer brings in 2 Skeletons per turn.
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    // Without Salt-Crypt, toggling to Wraith is rejected.
    assert_eq!(
        g.apply(P0, Action::SetNecromancerSpawn { unit: necro, kind: UnitKind::Wraith }, &mut rng),
        Err(RuleError::RequiresSaltCrypt)
    );
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let skels: Vec<_> = g
        .units
        .iter()
        .filter(|u| u.owner == P0 && u.kind == UnitKind::Skeleton && u.recruit_origin == Some(kings_cove_engine::RecruitOrigin::Necromancer(necro)))
        .collect();
    assert_eq!(skels.len(), 2, "Necromancer brings in 2 Skeletons on its first spawn turn (0 -> 2)");
    let first_skel_id = skels[0].id;
    assert_eq!(skels[0].hp, balance::SKELETON_HP);
    assert_eq!(g.necro_retinue_used(necro), 2);

    // 3. Build Salt-Crypt on t1 and toggle Necromancer to raise Wraiths (2 per turn while < 4; each counts as 1).
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert!(!g.unit(necro).unwrap().necro_unfunded);
    g.tile_buildings[t1.index()] = Some(TileBuilding::new(P0, TileBuildingKind::SaltCrypt));
    g.apply(P0, Action::SetNecromancerSpawn { unit: necro, kind: UnitKind::Wraith }, &mut rng).unwrap();
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let wraith_count = g.necro_wraith_count(necro);
    assert_eq!(wraith_count, 2, "Salt-Crypt should let Necromancer auto-raise 2 Wraiths (2 -> 4)");
    assert_eq!(g.necro_retinue_used(necro), 4, "2 Skeletons + 2 Wraiths = 4 retinue minions");

    // 4. When `necro` dies, its orphaned Skeleton is NEVER adopted by another Necromancer standing right next to it!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    let other_necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    // Kill `necro` on P1's turn with a Human Knight (exact 2 dmg so no cleave spills onto `first_skel_id`).
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let enemy_knight = spawn_unit(&mut g, P1, UnitKind::Knight, t1);
    unit_mut(&mut g, necro).hp = UnitKind::Knight.unit_damage();
    g.apply(P1, Action::Attack { unit: enemy_knight, target: Target::Unit(necro) }, &mut rng).unwrap();
    assert!(g.unit(necro).is_none(), "master Necromancer died");
    assert!(g.unit(other_necro).is_some(), "second Necromancer is right there on t0");
    assert!(
        g.is_unbound_minion(g.unit(first_skel_id).unwrap()),
        "Orphaned Skeleton must stay Unbound and never be adopted by another Necromancer"
    );
    let hp_before = g.unit(first_skel_id).unwrap().hp;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(
        g.unit(first_skel_id).unwrap().hp,
        hp_before - balance::UNBOUND_DECAY_DAMAGE,
        "Orphaned Skeleton decays even with another Necromancer on the same tile"
    );

    // 5. Unfunded Necromancer (0 Iron / 0 Mana) halts auto-spawning instead of dying.
    let necro2 = spawn_unit(&mut g, P0, UnitKind::Necromancer, far_tile);
    g.players[0].resources = Resources::ZERO;
    for t in g.board.vertex(v0).tiles.clone() {
        g.board.tiles[t.index()].resource = Resource::Wood; // no Iron harvest
    }
    full_round_back_to(&mut g, P0, &mut rng);
    assert!(g.unit(necro2).is_some(), "Unfunded Necromancer stays alive");
    assert!(g.unit(necro2).unwrap().necro_unfunded, "Unfunded Necromancer should be marked unfunded");
    let count_before = g.units.iter().filter(|u| u.owner == P0 && u.kind.is_tethered_minion()).count();
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    let count_after = g.units.iter().filter(|u| u.owner == P0 && u.kind.is_tethered_minion()).count();
    assert_eq!(count_after, count_before, "Unfunded Necromancer must not spawn minions");
}

#[test]
fn necromancer_spawns_two_at_three_to_five_caps_at_four_wraiths_and_eight_total() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(19);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let v0 = g.board.tile(t0).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.tile_buildings[t1.index()] = Some(TileBuilding::new(P0, TileBuildingKind::SaltCrypt));
    g.season.current = Season::Autumn;

    let necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    g.apply(P0, Action::SetNecromancerSpawn { unit: necro, kind: UnitKind::Wraith }, &mut rng).unwrap();

    // Give plenty of upkeep resources every round.
    let mut advance = |g: &mut Game| {
        g.players[0].resources = res(10, 10, 10, 10, 10);
        g.apply(P0, Action::EndTurn, &mut rng).unwrap();
        g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    };

    // 0 -> 2 Wraiths.
    advance(&mut g);
    assert_eq!(g.necro_wraith_count(necro), 2);
    assert_eq!(g.necro_retinue_used(necro), 2);

    // 2 -> 4 Wraiths.
    advance(&mut g);
    assert_eq!(g.necro_wraith_count(necro), 4);
    assert_eq!(g.necro_retinue_used(necro), 4);

    // Remove 1 Wraith so Necromancer has 3 Wraiths -> next turn spawns 2 (1 Wraith to cap at 4 + 1 Skeleton = 5!).
    let one_wraith = g
        .units
        .iter()
        .find(|u| u.recruit_origin == Some(kings_cove_engine::RecruitOrigin::Necromancer(necro)) && u.kind == UnitKind::Wraith)
        .unwrap()
        .id;
    g.units.retain(|u| u.id != one_wraith);
    assert_eq!(g.necro_retinue_used(necro), 3);
    assert_eq!(g.necro_wraith_count(necro), 3);

    advance(&mut g);
    assert_eq!(g.necro_wraith_count(necro), 4, "Wraiths must cap at 4");
    assert_eq!(g.necro_retinue_used(necro), 5, "3 minions must spawn 2 next turn to reach 5 (4 Wraiths + 1 Skeleton)");

    // 5 -> 6 -> 7 -> 8 (1 Skeleton per turn), then stops at 8.
    advance(&mut g);
    assert_eq!(g.necro_retinue_used(necro), 6);
    advance(&mut g);
    assert_eq!(g.necro_retinue_used(necro), 7);
    advance(&mut g);
    assert_eq!(g.necro_retinue_used(necro), 8);
    assert_eq!(g.necro_wraith_count(necro), 4);
    advance(&mut g);
    assert_eq!(g.necro_retinue_used(necro), 8, "Auto-spawning must stop at 8 total minions");
}

#[test]
fn rune_vault_heals_adjacent_necromancers_one_hp_per_turn_even_in_summer() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(23);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let far_tile = g
        .board
        .tile_ids()
        .find(|&t| g.board.tile_hex_distance(t0, t) >= 2)
        .unwrap();
    let v0 = g.board.tile(t0).vertices[0];
    let v_far = g.board.tile(far_tile).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v_far.index()] = Some(Building::new(P0, BuildingKind::Town)); // Drowned Ground far from Rune-Vault
    g.tile_buildings[t0.index()] = Some(TileBuilding::new(P0, TileBuildingKind::RuneVault));

    let necro_adj = spawn_unit(&mut g, P0, UnitKind::Necromancer, t1);
    let necro_far = spawn_unit(&mut g, P0, UnitKind::Necromancer, far_tile);
    unit_mut(&mut g, necro_adj).hp = 1;
    unit_mut(&mut g, necro_far).hp = 1;

    // Even in Summer (Dried Mist), a Necromancer adjacent to an active Rune-Vault heals +1 HP/turn.
    g.season.current = Season::Summer;
    g.players[0].resources = res(10, 10, 10, 10, 10);
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.unit(necro_adj).unwrap().hp, 2, "Adjacent active Rune-Vault heals Necromancer +1 HP/turn");
    assert_eq!(g.unit(necro_far).unwrap().hp, 1, "Necromancer away from Rune-Vault does not heal");

    // In Autumn on Drowned Ground away from Rune-Vault, Necromancer still only heals via Rune-Vault.
    g.season.current = Season::Autumn;
    g.players[0].resources = res(10, 10, 10, 10, 10);
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.unit(necro_adj).unwrap().hp, 3, "Rune-Vault heals +1 HP per turn (not +2)");
    assert_eq!(g.unit(necro_far).unwrap().hp, 1, "Drowned Ground alone does not heal Necromancers");
}

#[test]
fn command_tether_unbound_decay_and_summer_dried_mist_weakness() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(17);
    let t0 = TileId(0);
    let t_dist1 = g.board.tile(t0).neighbors[0];
    let t_dist2 = g
        .board
        .tile_ids()
        .find(|&t| g.board.tile_hex_distance(t0, t) == 2)
        .unwrap();
    let t_dist3 = g
        .board
        .tile_ids()
        .find(|&t| g.board.tile_hex_distance(t0, t) == 3)
        .unwrap();
    let v0 = g.board.tile(t0).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));

    let necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    let skel_near = spawn_unit(&mut g, P0, UnitKind::Skeleton, t_dist2);
    let skel_far = spawn_unit(&mut g, P0, UnitKind::Skeleton, t_dist3);
    unit_mut(&mut g, skel_near).hp = 1; // wounded to test Drowned Ground regen vs Summer Dried Mist
    g.players[0].resources = res(10, 10, 10, 10, 5);

    // Autumn: tether is 2 tiles -> skel_near (dist 2) is tethered, skel_far (dist 3) is Unbound!
    g.season.current = Season::Autumn;
    assert_eq!(g.necro_tether_radius(), 2);
    assert!(!g.is_unbound_minion(g.unit(skel_near).unwrap()));
    assert!(g.is_unbound_minion(g.unit(skel_far).unwrap()));

    // First round: skel_far decays 2 -> 1 HP (1 grace turn!).
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.unit(skel_far).unwrap().hp, 1, "Unbound Skeleton decays 2 -> 1 HP on first turn");

    // Second round still Unbound: skel_far crumbles to dust (and does NOT drop a Bone Pile).
    full_round_back_to(&mut g, P0, &mut rng);
    assert!(g.unit(skel_far).is_none(), "Unbound Skeleton crumbles on second turn");
    assert!(g.bone_pile_at(t_dist3).is_none(), "Decay deaths must not loop into Bone Piles");

    // Drowned Ground healing works in Autumn on t0.
    let skel_home = spawn_unit(&mut g, P0, UnitKind::Skeleton, t0);
    unit_mut(&mut g, skel_home).hp = 1;
    full_round_back_to(&mut g, P0, &mut rng);
    assert_eq!(g.unit(skel_home).unwrap().hp, 2, "Drowned Ground regenerates +1 HP outside Summer");

    // Summer (High Sun — Dried Mist): tether shrinks to 1 tile, Drowned Ground stops healing & double-spawning!
    g.season.current = Season::Summer;
    assert_eq!(g.necro_tether_radius(), 1);
    assert!(g.is_unbound_minion(g.unit(skel_near).unwrap()), "Distance 2 becomes Unbound in Summer");
    assert!(!g.is_unbound_minion(&Unit::new(UnitId(999), P0, UnitKind::Skeleton, t_dist1)));

    unit_mut(&mut g, skel_home).hp = 1;
    unit_mut(&mut g, necro).necro_unfunded = false;
    g.players[0].resources = res(10, 10, 10, 10, 5);
    let seq = g.event_seq;
    full_round_back_to(&mut g, P0, &mut rng);
    let events = events_since(&g, seq);
    assert_eq!(g.unit(skel_home).unwrap().hp, 1, "Summer Dried Mist pauses Drowned Ground regen");
    assert!(
        events.iter().any(|e| matches!(e, Event::MinionDecayed { unit, .. } if *unit == skel_near)),
        "Summer Shrinking Tether causes distance-2 Skeleton to decay"
    );
}

#[test]
fn fallen_bones_drop_on_all_deaths_raised_via_one_mana_spell_and_cleared_by_living() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(29);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];

    let necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    let killer = spawn_unit(&mut g, P0, UnitKind::Wraith, t0);
    let civilian = spawn_unit(&mut g, P1, UnitKind::Villager, t1);
    unit_mut(&mut g, civilian).hp = 1;
    g.players[0].resources = res(10, 10, 10, 10, 0);
    g.season.current = Season::Autumn;

    // 1. Killing ANY unit (including a civilian Villager) grants +1 Mana AND drops Fallen Bones on t1.
    g.apply(P0, Action::Attack { unit: killer, target: Target::Unit(civilian) }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.mana, 1, "Any kill must grant +1 Mana via Soul Toll");
    assert!(g.bone_pile_at(t1).is_some(), "Even civilian deaths must drop a Bone Pile on that tile");

    // 2. Without a Bone Pile on t2, RaiseSkeleton is rejected.
    assert_eq!(
        g.can_cast_mage_spell(P0, necro, Spell::RaiseSkeleton, MageSpellTarget::Tile(t2)),
        Err(RuleError::SpellTarget)
    );

    // 3. Necromancer spends that 1 Mana to cast Raise Skeleton on the adjacent Bone Pile!
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro, spell: Spell::RaiseSkeleton, target: MageSpellTarget::Tile(t1) },
        &mut rng,
    )
    .unwrap();
    let events = events_since(&g, seq);
    assert_eq!(g.players[0].resources.mana, 0, "Raise Skeleton costs 1 Mana");
    assert!(g.bone_pile_at(t1).is_none(), "Raise Skeleton must consume the Bone Pile");
    assert!(
        events.iter().any(|e| matches!(e, Event::BonePileRaised { necromancer, tile, .. } if *necromancer == necro && *tile == t1)),
        "Raise Skeleton should emit BonePileRaised"
    );
    assert!(g.units.iter().any(|u| {
        u.owner == P0
            && u.kind == UnitKind::Skeleton
            && u.tile == t1
            && u.recruit_origin == Some(kings_cove_engine::RecruitOrigin::Necromancer(necro))
            && u.summoner.is_none()
    }));

    // 4. Bone Piles are NOT auto-consumed at end of turn without casting the spell; Bandits also drop Bone Piles.
    let robber = spawn_robber(&mut g, t2);
    let killer2 = spawn_unit(&mut g, P0, UnitKind::Wraith, t0);
    g.robbers.iter_mut().find(|r| r.id == robber).unwrap().hp = 1;
    g.apply(P0, Action::Attack { unit: killer2, target: Target::Robber(robber) }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.mana, 1, "Bandit kill grants +1 Mana");
    assert!(g.bone_pile_at(t2).is_some(), "Bandit death must drop a Bone Pile");
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert!(g.bone_pile_at(t2).is_some(), "End of turn must not auto-consume Bone Piles for free");

    // 5. A living Human unit stepping onto a Bone Pile clears it!
    let t2_nb = g.board.tile(t2).neighbors.iter().copied().find(|&t| !g.occupied(t) && t != t0 && t != t1).unwrap();
    let knight = spawn_unit(&mut g, P1, UnitKind::Knight, t2_nb);
    let seq2 = g.event_seq;
    g.apply(P1, Action::MoveUnit { unit: knight, to: t2 }, &mut rng).unwrap();
    assert!(g.bone_pile_at(t2).is_none(), "Living unit stepping onto Bone Pile must clear it");
    assert!(events_since(&g, seq2).iter().any(|e| matches!(e, Event::BonePileCleared { player, tile } if *player == P1 && *tile == t2)));
}

#[test]
fn faction_buildings_winter_surge_and_bonekeep_plus_rune_vault_mana() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(11);
    let tile = TileId(0);
    let tile1 = TileId(6);
    let v = g.board.tile(tile).vertices[0];
    let v1 = g.board.tile(tile1).vertices[0];

    g.buildings[v.index()] = Some(Building::new(P0, BuildingKind::City));
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::City));

    // Bonekeep adds +4 Mana cap vs Castle +3 Mana cap.
    assert_eq!(g.mana_capacity(P0), balance::BASE_MANA_CAPACITY + balance::BONEKEEP_MANA_CAPACITY);
    assert_eq!(g.mana_capacity(P1), balance::BASE_MANA_CAPACITY + balance::CASTLE_MANA_CAPACITY);

    g.players[0].resources = res(20, 20, 20, 20, 2);
    assert_eq!(g.can_build_tile_building(P0, TileBuildingKind::Armory, tile), Err(RuleError::WrongFaction));
    assert!(g.can_build_tile_building(P0, TileBuildingKind::RuneVault, tile).is_ok());

    let ctx = g.tile_context(P0, tile);
    assert_eq!(ctx.build_options.len(), TileBuildingKind::UNDEAD.len());
    assert!(ctx.build_options.iter().all(|o| {
        matches!(o.action, Action::BuildTileBuilding { kind, .. } if kind.faction() == Faction::Undead)
    }));

    // Build RuneVault (Barrow tier!) and verify +2 passive Mana/turn and Winter Surge capacity.
    g.apply(P0, Action::BuildTileBuilding { tile, kind: TileBuildingKind::RuneVault }, &mut rng).unwrap();
    g.season.current = Season::Winter;
    assert_eq!(
        g.building_capacity(RecruitSource::TileBuilding(tile)).unwrap().max,
        balance::RUNE_VAULT_NECROMANCER_CAPACITY + balance::UNDEAD_WINTER_CAPACITY_BONUS
    );
    assert_eq!(
        g.necro_retinue_max(),
        balance::NECROMANCER_RETINUE_BASE + balance::NECROMANCER_RETINUE_WINTER_BONUS,
        "Winter Surge grants +2 retinue slots per Necromancer"
    );
    assert_eq!(g.settlement_upkeep_for(P0, BuildingKind::Town), Resources::ZERO);
    assert!(!g.settlement_upkeep_for(P1, BuildingKind::Town).is_empty());

    let mana_before = g.players[0].resources.mana;
    full_round_back_to(&mut g, P0, &mut rng);
    assert!(g.players[0].resources.mana > mana_before, "Rune-Vault generates passive Mana");
}

#[test]
fn tollhouse_trading_tide_offering_soul_toll_and_global_spells() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(23);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    g.board.tiles[t0.index()].resource = Resource::Food;
    let v0 = g.board.tile(t0).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::City));
    g.tile_buildings[t0.index()] = Some(TileBuilding::new(P0, TileBuildingKind::Tollhouse));
    g.players[0].resources = res(0, 0, 6, 0, 0);

    // Tollhouse 2:1 trade + Tide-Offering (3 Food -> +1 Mana once/turn).
    assert!(g.has_active_market(P0));
    assert_eq!(g.market_exchange_rate(P0, Resource::Food, Resource::Iron), Ok(2));
    g.apply(P0, Action::TideOffering, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.food, 3);
    assert_eq!(g.players[0].resources.mana, 1);
    assert_eq!(g.apply(P0, Action::TideOffering, &mut rng), Err(RuleError::TideOfferingAlreadyUsed));

    // Soul Toll on kill grants Mana and 0 heal_on_kill.
    let skel = spawn_unit(&mut g, P0, UnitKind::Skeleton, t0);
    unit_mut(&mut g, skel).hp = 1;
    let knight = spawn_unit(&mut g, P1, UnitKind::Knight, t1);
    unit_mut(&mut g, knight).hp = 1;
    let preview = g.combat_preview(skel, Target::Unit(knight)).unwrap();
    assert_eq!(preview.heal_on_kill, 0);
    assert_eq!(preview.soul_toll_on_kill, balance::SOUL_TOLL_HEAVY);
    g.apply(P0, Action::Attack { unit: skel, target: Target::Unit(knight) }, &mut rng).unwrap();
    assert_eq!(g.players[0].resources.mana, 1 + balance::SOUL_TOLL_HEAVY);
    assert_eq!(g.unit(skel).unwrap().hp, 1);

    // Press-Gang converts bandit into loyal Skeleton; Recruit item spawns Lantern-Shade.
    let robber = spawn_robber(&mut g, t1);
    g.players[0].resources.mana = 5;
    g.apply(P0, Action::CastSpell { spell: Spell::PressGang, tiles: vec![t1] }, &mut rng).unwrap();
    assert!(!g.robbers.iter().any(|r| r.id == robber));

    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let raised = g.units.iter().find(|u| u.owner == P0 && u.kind == UnitKind::Skeleton && u.tile == t1).unwrap().id;
    unit_mut(&mut g, raised).ap = 2;
    g.items.push(Item { tile: t2, kind: Some(ItemKind::Recruit), revealed: true, count: 1, last_round: 10 });
    g.apply(P0, Action::MoveUnit { unit: raised, to: t2 }, &mut rng).unwrap();
    assert!(g.units.iter().any(|u| u.owner == P0 && u.kind == UnitKind::LanternShade));
}

#[test]
fn necromancer_xp_spell_branches_all_work() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(53);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let v0 = g.board.tile(t0).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::City));

    // Hex-Weaver: Siphon + Ruin-Tide AoE.
    let necro_hex = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    let enemy_k1 = spawn_unit(&mut g, P1, UnitKind::Knight, t1);
    let enemy_k2 = spawn_unit(&mut g, P1, UnitKind::Knight, t1);
    unit_mut(&mut g, necro_hex).xp = balance::MAGE_LV2_XP;
    g.apply(P0, Action::UpgradeMage { unit: necro_hex, branch: Some(MageBranch::HexWeaver) }, &mut rng).unwrap();
    unit_mut(&mut g, necro_hex).level = 3;
    g.players[0].resources = res(10, 10, 10, 10, 7);
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro_hex, spell: Spell::RuinTide, target: MageSpellTarget::Tile(t1) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit(enemy_k1).unwrap().hp, balance::KNIGHT_HP - balance::RUIN_TIDE_UNIT_DAMAGE);
    assert_eq!(g.unit(enemy_k2).unwrap().hp, balance::KNIGHT_HP - balance::RUIN_TIDE_UNIT_DAMAGE);

    // Grave-Keeper: Knit Bone heals friendly stack.
    let necro_gk = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    let s1 = spawn_unit(&mut g, P0, UnitKind::Skeleton, t0);
    let s2 = spawn_unit(&mut g, P0, UnitKind::Wraith, t0);
    unit_mut(&mut g, s1).hp = 1;
    unit_mut(&mut g, s2).hp = 1;
    unit_mut(&mut g, necro_gk).xp = balance::MAGE_LV2_XP;
    g.apply(P0, Action::UpgradeMage { unit: necro_gk, branch: Some(MageBranch::GraveKeeper) }, &mut rng).unwrap();
    g.players[0].resources.mana = 7;
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro_gk, spell: Spell::KnitBone, target: MageSpellTarget::Tile(t0) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(g.unit(s1).unwrap().hp, 2);
    assert_eq!(g.unit(s2).unwrap().hp, 2);

    // Bone-Caller: Raise Sea-Colossus at Lv 3.
    let necro_bc = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    unit_mut(&mut g, necro_bc).xp = balance::MAGE_LV2_XP;
    g.apply(P0, Action::UpgradeMage { unit: necro_bc, branch: Some(MageBranch::BoneCaller) }, &mut rng).unwrap();
    unit_mut(&mut g, necro_bc).level = 3;
    g.players[0].resources.mana = 7;
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro_bc, spell: Spell::RaiseSeaColossus, target: MageSpellTarget::Tile(t2) },
        &mut rng,
    )
    .unwrap();
    assert!(g.units.iter().any(|u| u.owner == P0 && u.kind == UnitKind::SeaColossus && u.summoner == Some(necro_bc)));
}

#[test]
fn ai_bots_play_undead_horde_vs_human_match_to_completion() {
    let mut rng = Rng::new(109);
    let names = vec!["Salt-Bound Bot".to_owned(), "Free Coves Bot".to_owned()];
    let teams = vec![TeamId(1), TeamId(2)];
    let colors = vec![PlayerColor::Red, PlayerColor::Blue];
    let factions = vec![Faction::Undead, Faction::Human];
    let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let mut g = Game::new_with_teams_colors_and_factions(&names, &teams, &colors, &factions, &settings, &mut rng);

    let styles = [Style::Ruthless, Style::Ruthless];
    let mut undead_built_rune_vault = false;
    let mut undead_had_skeleton_horde = false;
    let mut turns = 0;

    while g.winner().is_none() {
        let cur = g.current;
        match bot::play_turn(&mut g, cur, styles[cur.index()], &mut rng).expect("bot turn must succeed") {
            Turn::Over => turns += 1,
            Turn::Waiting => {
                for (i, &style) in styles.iter().enumerate() {
                    bot::answer_trade(&mut g, PlayerId(i as u8), style, &mut rng);
                }
            }
        }
        if g.tile_buildings.iter().flatten().any(|tb| tb.owner == P0 && tb.kind == TileBuildingKind::RuneVault) {
            undead_built_rune_vault = true;
        }
        if g.units.iter().any(|u| u.owner == P0 && u.kind == UnitKind::Skeleton) {
            undead_had_skeleton_horde = true;
        }
        assert!(turns < 2000, "Undead vs Human bot match should finish within 2000 turns");
    }

    assert!(g.winner().is_some(), "match should end in a conquest victory");
    assert!(undead_built_rune_vault, "Undead bot should build Rune-Vaults for Necromancers");
    assert!(undead_had_skeleton_horde, "Undead Necromancers should auto-raise Skeleton hordes");
}

#[test]
fn melee_cleave_spillover_protects_necromancer_and_caps_kill_heal_once() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(71);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    g.current = P1; // Human attacker

    // Lv 2 Knight deals 3 melee damage vs units; set HP = 2 so we can observe kill-healing clearly.
    let knight = spawn_unit(&mut g, P1, UnitKind::Knight, t0);
    unit_mut(&mut g, knight).level = 2;
    unit_mut(&mut g, knight).xp = balance::UNIT_LV2_XP;
    unit_mut(&mut g, knight).hp = 2;

    // Stacked Undead tile: damaged Skeleton (1 HP), healthy Skeleton (2 HP), Necromancer (2 HP).
    let skel_a = spawn_unit(&mut g, P0, UnitKind::Skeleton, t1);
    unit_mut(&mut g, skel_a).hp = 1;
    let skel_b = spawn_unit(&mut g, P0, UnitKind::Skeleton, t1);
    let necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t1);

    let preview = g.combat_preview(knight, Target::Unit(skel_a)).unwrap();
    assert_eq!(preview.damage, 3);
    assert!(preview.destroys_target);
    assert_eq!(preview.spillover_damage, 2, "2 leftover melee damage should spill onto the second Skeleton");
    assert_eq!(preview.spillover_kills, 1, "second Skeleton (2 HP) should die to spillover");
    assert_eq!(preview.xp_gained, balance::XP_KILL_LIGHT * 2, "XP should be awarded for both kills");
    assert_eq!(
        preview.heal_on_kill,
        balance::kill_heal_amount(UnitKind::Skeleton),
        "Human kill-healing must trigger at most once per attack"
    );

    g.apply(P1, Action::Attack { unit: knight, target: Target::Unit(skel_a) }, &mut rng).unwrap();

    assert!(g.unit(skel_a).is_none(), "primary Skeleton should be killed");
    assert!(g.unit(skel_b).is_none(), "frontline Skeleton should absorb spillover instead of Necromancer");
    assert_eq!(
        g.unit(necro).expect("Necromancer must be protected while frontline Skeleton absorbs cleave").hp,
        balance::NECROMANCER_HP
    );
    let k = g.unit(knight).unwrap();
    assert_eq!(k.xp, balance::UNIT_LV2_XP + balance::XP_KILL_LIGHT * 2);
    assert_eq!(
        k.hp,
        2 + balance::kill_heal_amount(UnitKind::Skeleton),
        "Knight should heal only once despite killing 2 Skeletons"
    );

    // Once no other frontline combat unit remains, spillover DOES reach the 4 HP Necromancer.
    let knight2 = spawn_unit(&mut g, P1, UnitKind::Knight, t0);
    unit_mut(&mut g, knight2).level = 2;
    let skel_c = spawn_unit(&mut g, P0, UnitKind::Skeleton, t1);
    unit_mut(&mut g, skel_c).hp = 1;

    let preview2 = g.combat_preview(knight2, Target::Unit(skel_c)).unwrap();
    assert_eq!(preview2.spillover_damage, 2);
    assert_eq!(preview2.spillover_kills, 0, "4 HP Necromancer survives 2 spillover damage");
    g.apply(P1, Action::Attack { unit: knight2, target: Target::Unit(skel_c) }, &mut rng).unwrap();
    assert!(g.unit(skel_c).is_none());
    assert_eq!(
        g.unit(necro).expect("Necromancer survives with 2 HP left").hp,
        balance::NECROMANCER_HP - 2,
        "Necromancer should take 2 cleave damage once no frontline remains"
    );
}

#[test]
fn ranged_overkill_does_not_cleave_and_undead_melee_cleave_grants_soul_toll_per_kill() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(72);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    g.current = P1; // Human ranged attacker

    // Lv 2 Archer deals 3 ranged damage at range 2 — must NOT spill over.
    let archer = spawn_unit(&mut g, P1, UnitKind::Archer, t0);
    unit_mut(&mut g, archer).level = 2;
    let skel_a = spawn_unit(&mut g, P0, UnitKind::Skeleton, t1);
    unit_mut(&mut g, skel_a).hp = 1;
    let skel_b = spawn_unit(&mut g, P0, UnitKind::Skeleton, t1);

    let rpreview = g.combat_preview(archer, Target::Unit(skel_a)).unwrap();
    assert_eq!(rpreview.spillover_damage, 0);
    assert_eq!(rpreview.spillover_kills, 0);
    g.apply(P1, Action::Attack { unit: archer, target: Target::Unit(skel_a) }, &mut rng).unwrap();
    assert!(g.unit(skel_a).is_none());
    assert_eq!(g.unit(skel_b).unwrap().hp, balance::SKELETON_HP, "ranged attacks must never cleave");

    // Undead melee cleave (Sea-Colossus deals 3 dmg) grants Soul Toll for EVERY kill in the swing.
    g.current = P0;
    g.players[0].resources.mana = 0;
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let colossus = spawn_unit(&mut g, P0, UnitKind::SeaColossus, t1);
    let h1 = spawn_unit(&mut g, P1, UnitKind::Archer, t2);
    unit_mut(&mut g, h1).hp = 1;
    let h2 = spawn_unit(&mut g, P1, UnitKind::Archer, t2);
    unit_mut(&mut g, h2).hp = 1;

    let upreview = g.combat_preview(colossus, Target::Unit(h1)).unwrap();
    assert_eq!(upreview.spillover_damage, 1);
    assert_eq!(upreview.spillover_kills, 1);
    assert_eq!(upreview.soul_toll_on_kill, balance::SOUL_TOLL_LIGHT * 2);
    g.apply(P0, Action::Attack { unit: colossus, target: Target::Unit(h1) }, &mut rng).unwrap();
    assert!(g.unit(h1).is_none());
    assert!(g.unit(h2).is_none());
    assert_eq!(g.players[0].resources.mana, balance::SOUL_TOLL_LIGHT * 2);
}

#[test]
fn uncleared_fallen_bones_turn_tile_diseased_and_hurt_only_living_units() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(73);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let v0 = g.board.tile(t0).vertices[0];
    let v1 = g.board.tile(t2).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::Town));

    // Drop a combat Bone Pile on t1 in Round 1 (last_round = 1 + 2 = 3).
    let killer = spawn_unit(&mut g, P0, UnitKind::Wraith, t0);
    let victim = spawn_unit(&mut g, P1, UnitKind::Archer, t1);
    g.apply(P0, Action::Attack { unit: killer, target: Target::Unit(victim) }, &mut rng).unwrap();
    assert!(g.bone_pile_at(t1).is_some(), "combat death should drop Fallen Bones");
    assert!(g.diseased_tile_at(t1).is_none());

    // Advance rounds without clearing the pile (keep Necromancers away) until after Round 3.
    while g.round <= 3 {
        full_round_back_to(&mut g, P0, &mut rng);
    }
    assert!(g.bone_pile_at(t1).is_none(), "bone pile should have rotted after 2 rounds");
    let dt = g.diseased_tile_at(t1).expect("uncleared bones must turn tile temporarily diseased");
    assert_eq!(dt.last_round, 3 + balance::DISEASED_TILE_DURATION);

    // Place a living Human Knight AND an Undead Thrall on the diseased tile (on P0's turn, then cycle!).
    let thrall = spawn_unit(&mut g, P0, UnitKind::Thrall, t1);
    let knight = spawn_unit(&mut g, P1, UnitKind::Knight, t1);
    let knight_hp_before = g.unit(knight).unwrap().hp;
    let thrall_hp_before = g.unit(thrall).unwrap().hp;

    // P0 ends turn -> P1's turn starts -> living Knight takes disease damage!
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(
        g.unit(knight).unwrap().hp,
        knight_hp_before - balance::DISEASED_TILE_DAMAGE,
        "living Human unit standing on diseased tile must lose HP at turn start"
    );
    // P1 ends turn -> P0's turn starts -> Undead unit is completely immune to disease!
    let seq_before_p0 = g.event_seq;
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(
        g.unit(thrall).unwrap().hp,
        thrall_hp_before,
        "Undead unit must be immune to diseased tiles"
    );
    assert!(
        !events_since(&g, seq_before_p0)
            .iter()
            .any(|e| matches!(e, Event::DiseaseStruck { player, .. } if *player == P0)),
        "Undead should never receive DiseaseStruck"
    );

    // After 2 rounds of disease (past last_round = 5), the disease clears automatically.
    while g.round <= 5 {
        full_round_back_to(&mut g, P0, &mut rng);
    }
    assert!(g.diseased_tile_at(t1).is_none(), "temporary disease must fade after 2 rounds");
}

#[test]
fn raise_skeleton_exceeds_eight_cap_and_preserves_bone_caller_summon() {
    let mut g = undead_vs_human_game();
    let mut rng = Rng::new(79);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t0).neighbors[1];
    let t3 = g.board.tile(t0).neighbors[2];

    let necro = spawn_unit(&mut g, P0, UnitKind::Necromancer, t0);
    unit_mut(&mut g, necro).mage_branch = Some(MageBranch::BoneCaller);
    unit_mut(&mut g, necro).level = 3;
    g.players[0].resources = res(10, 10, 10, 10, 10);

    // Give the Necromancer a full 8-minion auto-spawn retinue spread across nearby tiles.
    for i in 0..8 {
        let tile = if i < 4 { t1 } else { t2 };
        let id = spawn_unit(&mut g, P0, UnitKind::Skeleton, tile);
        unit_mut(&mut g, id).recruit_origin = Some(kings_cove_engine::RecruitOrigin::Necromancer(necro));
    }
    assert_eq!(g.necro_retinue_used(necro), 8);

    // Summon a Sea-Colossus on t3.
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro, spell: Spell::RaiseSeaColossus, target: MageSpellTarget::Tile(t3) },
        &mut rng,
    )
    .unwrap();
    let colossus = g
        .units
        .iter()
        .find(|u| u.owner == P0 && u.kind == UnitKind::SeaColossus && u.summoner == Some(necro))
        .expect("Sea-Colossus must be summoned")
        .id;

    // Next turn: cast Raise Skeleton (1 Mana) on a Bone Pile at t1 -> exceeds 8 cap (9!) AND keeps Sea-Colossus alive!
    g.bone_piles.push(kings_cove_engine::BonePile { tile: t1, last_round: g.round + 2 });
    unit_mut(&mut g, necro).action_ready = true;
    unit_mut(&mut g, necro).cast_this_turn = false;
    g.apply(
        P0,
        Action::CastMageSpell { unit: necro, spell: Spell::RaiseSkeleton, target: MageSpellTarget::Tile(t1) },
        &mut rng,
    )
    .unwrap();

    assert_eq!(g.necro_retinue_used(necro), 9, "Raise Skeleton may exceed the 8-minion auto-spawn cap");
    assert!(g.unit(colossus).is_some(), "Raise Skeleton must not dismiss an active Bone-Caller summon");
}
