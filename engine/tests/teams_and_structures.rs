//! Tests for team alliances (team colours, friendly fire prevention, allied cooperation,
//! team conquest victory, bot team play) and persistent 1-turn structure capture
//! (shrines, mines, lumber mills kept after leaving until stolen by an enemy or bandit).

use kings_cove_engine::{
    Action, Building, BuildingKind, Enchantment, Event, Game, MageBranch, MageSpellTarget, Phase, PlayerColor,
    PlayerId, RepairTarget, Resources, Rng, Road, Robber, RobberId, RuleError, Spell, Structure, StructureKind, Target,
    TeamId, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind,
    balance::{self, Amount, MapSize, Settings},
    bot::{self, Style},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);
const P3: PlayerId = PlayerId(3);

fn two_player_game(teams: [TeamId; 2]) -> (Game, Rng) {
    let mut rng = Rng::new(77);
    let names = vec!["Alice".into(), "Bob".into()];
    let mut g = Game::new_with_teams(&names, &teams, &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    // Give each player a Town far apart so neither is eliminated.
    let v0 = g.board.tile(TileId(0)).vertices[0];
    let v1 = g.board.tile(TileId(g.board.tiles.len() as u16 - 1)).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::Town));
    for p in &mut g.players {
        p.resources = Resources::ZERO;
    }
    (g, rng)
}

fn four_player_team_game(teams: [TeamId; 4]) -> (Game, Rng) {
    let mut rng = Rng::new(88);
    let names = vec!["Alice".into(), "Bob".into(), "Carol".into(), "Dave".into()];
    let mut g = Game::new_with_teams(&names, &teams, &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    (g, rng)
}

#[test]
fn passing_through_structure_without_holding_one_turn_does_not_capture() {
    let (mut g, mut rng) = two_player_game([TeamId(1), TeamId(2)]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();

    g.structures.push(Structure::new(StructureKind::LumberMill, t1));
    let mut scout = Unit::new(UnitId(1), P0, UnitKind::Scout, t0);
    scout.ap = 4;
    scout.action_ready = true;
    g.units.push(scout);

    // Step onto Lumber Mill, then immediately move off on the same turn.
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), None);
    assert_eq!(g.structure_capturer(t1), Some(P0));

    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t2 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), None);
    assert_eq!(g.structure_capturer(t1), None);

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), None);
    assert_eq!(g.players[0].resources.wood, 0);
}

#[test]
fn structure_captures_after_one_turn_and_keeps_producing_after_unit_leaves() {
    let (mut g, mut rng) = two_player_game([TeamId(1), TeamId(2)]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();

    g.structures.push(Structure::new(StructureKind::Shrine, t1));
    let mut vil = Unit::new(UnitId(1), P0, UnitKind::Villager, t0);
    vil.ap = 2;
    vil.action_ready = true;
    g.units.push(vil);

    // Turn 1: P0 steps onto Shrine and ends turn there.
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), None, "not owned until held for 1 full turn");
    assert_eq!(g.structure_capturer(t1), Some(P0));
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();

    // Start of Turn 2: P0 captures the Shrine and receives its production immediately.
    assert_eq!(g.structure_holder(t1), Some(P0));
    assert_eq!(g.structure_capturer(t1), None);
    assert_eq!(g.players[0].resources.mana, balance::BASE_MANA_INCOME + balance::SHRINE_YIELD);

    // During Turn 2: P0 moves the Villager AWAY from the Shrine!
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t2 }, &mut rng).unwrap();
    assert!(g.unit_at(t1).is_none(), "shrine tile is now empty");
    assert_eq!(g.structure_holder(t1), Some(P0), "ownership persists after leaving");
    assert_eq!(
        g.economy_projection(P0).production.structures.len(),
        1,
        "projection still includes persistent owned shrine"
    );

    // Turn 3: even with no unit standing on the Shrine, P0 keeps getting Shrine mana!
    let mana_before = g.players[0].resources.mana;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P0));
    assert_eq!(g.players[0].resources.mana, mana_before + balance::BASE_MANA_INCOME + balance::SHRINE_YIELD);
}

#[test]
fn enemy_or_bandit_can_steal_unguarded_structure() {
    let (mut g, mut rng) = two_player_game([TeamId(1), TeamId(2)]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();

    // P0 already owns the Lumber Mill (unguarded).
    g.structures.push(Structure {
        kind: StructureKind::LumberMill,
        tile: t1,
        owner: Some(P0),
        capturing: None,
    });
    // P1 has a Villager adjacent to the Lumber Mill.
    let mut p1_vil = Unit::new(UnitId(10), P1, UnitKind::Villager, t2);
    p1_vil.ap = 2;
    p1_vil.action_ready = true;
    g.units.push(p1_vil);

    // P0 ends turn -> P1 moves onto P0's unguarded Mill.
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::MoveUnit { unit: UnitId(10), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P0), "still P0's until P1 holds it for 1 turn");
    assert_eq!(g.structure_capturer(t1), Some(P1));
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();

    // On P0's turn, P0 does NOT harvest from the Mill while P1's enemy unit contests it.
    let wood_after_contested = g.players[0].resources.wood;
    assert_eq!(wood_after_contested, 0, "contested structure does not pay previous owner");

    // P0 fails to clear P1 and ends turn -> P1's turn starts and P1 completes the steal!
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P1));
    assert!(g.players[1].resources.wood >= balance::MILL_YIELD);

    // P1 leaves the Mill; P1 keeps owning it.
    g.apply(P1, Action::MoveUnit { unit: UnitId(10), to: t2 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P1));
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();

    // Now P0 Lures a bandit onto P1's unguarded Mill -> bandit immediately seizes it!
    let bandit_start = g.board.tile(t2).neighbors.iter().copied().find(|&t| t != t1 && !g.occupied(t)).unwrap();
    g.robbers.push(Robber { id: RobberId(50), tile: bandit_start, hp: balance::ROBBER_HP, frozen_through_round: 0 });
    g.players[0].resources.mana = 10;
    let seq = g.event_seq;
    g.apply(P0, Action::CastSpell { spell: Spell::Lure, tiles: vec![bandit_start, t1] }, &mut rng).unwrap();

    assert_eq!(g.structure_holder(t1), None, "bandit immediately stripped P1's ownership");
    assert!(
        g.events
            .iter()
            .filter(|e| e.seq > seq)
            .any(|e| matches!(e.event, Event::StructureSeized { tile, kind: StructureKind::LumberMill, .. } if tile == t1))
    );

    // P1 gets 0 Wood from the Mill next turn.
    let p1_wood_before = g.players[1].resources.wood;
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.players[1].resources.wood, p1_wood_before);
}

#[test]
fn teammate_can_guard_owned_structure_without_stealing_or_contesting() {
    let (mut g, mut rng) = four_player_team_game([TeamId(1), TeamId(1), TeamId(2), TeamId(2)]);
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    g.structures.push(Structure { kind: StructureKind::Shrine, tile: t1, owner: Some(P0), capturing: None });
    for p in &mut g.players {
        p.resources = Resources::ZERO;
    }

    // P1 (Red teammate of P0) stands on P0's Shrine.
    let mut ally_knight = Unit::new(UnitId(2), P1, UnitKind::Knight, t0);
    ally_knight.ap = 2;
    ally_knight.action_ready = true;
    g.units.push(ally_knight);

    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.apply(P1, Action::MoveUnit { unit: UnitId(2), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P0));
    assert_eq!(g.structure_capturer(t1), None, "ally must not start capturing teammate's structure");

    // Finish round: P0 still owns the Shrine and still collects its Mana!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    g.apply(P2, Action::EndTurn, &mut rng).unwrap();
    g.apply(P3, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.structure_holder(t1), Some(P0));
    assert_eq!(g.players[0].resources.mana, balance::BASE_MANA_INCOME + balance::SHRINE_YIELD);
}

#[test]
fn allies_block_friendly_fire_allow_stacking_wards_repair_and_mend() {
    let (mut g, mut rng) = four_player_team_game([TeamId(1), TeamId(1), TeamId(2), TeamId(2)]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let v_shared = g.board.tile(t0).vertices[0];
    let e_shared = g.board.tile(t0).edges[0];

    // Give P1 (Red ally) a damaged Town, damaged Road, damaged Armory, damaged Knight, and a Ward over t1.
    let mut ally_town = Building::new(P1, BuildingKind::Town);
    ally_town.hp = 2;
    g.buildings[v_shared.index()] = Some(ally_town);
    g.roads[e_shared.index()] = Some(Road { owner: P1, hp: 1 });
    let mut ally_armory = TileBuilding::new(P1, TileBuildingKind::Armory);
    ally_armory.hp = 2;
    g.tile_buildings[t1.index()] = Some(ally_armory);
    let mut ally_knight = Unit::new(UnitId(10), P1, UnitKind::Knight, t1);
    ally_knight.hp = 2;
    g.units.push(ally_knight);
    g.enchantments.push(Enchantment { tile: t1, spell: Spell::Ward, caster: P1, last_round: 10 });

    // Give P0 (Red) a Knight, Villager, and Lv 3 Battlemage + Lv 2 Warden Mage.
    let mut k0 = Unit::new(UnitId(1), P0, UnitKind::Knight, t0);
    k0.ap = 2;
    k0.action_ready = true;
    let mut v0 = Unit::new(UnitId(2), P0, UnitKind::Villager, t0);
    v0.ap = 2;
    v0.action_ready = true;
    let mut bm = Unit::new(UnitId(3), P0, UnitKind::Mage, t0);
    bm.level = 3;
    bm.mage_branch = Some(MageBranch::Battlemage);
    bm.ap = 2;
    bm.action_ready = true;
    let mut wm = Unit::new(UnitId(4), P0, UnitKind::Mage, t2);
    wm.level = 2;
    wm.mage_branch = Some(MageBranch::Warden);
    wm.ap = 2;
    wm.action_ready = true;
    g.units.extend([k0, v0, bm, wm]);
    g.players[0].resources.mana = 20;

    // 1. Friendly fire is completely blocked (unit, building, road, tile building, Bolt, Shatter).
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Unit(UnitId(10))), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Building(v_shared)), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::Road(e_shared)), Err(RuleError::InvalidTarget));
    assert_eq!(g.can_attack(P0, UnitId(1), Target::TileBuilding(t1)), Err(RuleError::InvalidTarget));
    assert_eq!(
        g.can_cast_mage_spell(P0, UnitId(3), Spell::Bolt, MageSpellTarget::Tile(t1)),
        Err(RuleError::SpellTarget)
    );
    assert_eq!(
        g.can_cast_mage_spell(P0, UnitId(3), Spell::Shatter, MageSpellTarget::Building(v_shared)),
        Err(RuleError::SpellTarget)
    );

    // 2. Allied Ward does NOT block or harm teammate, and allied units can stack on the same tile!
    assert!(!g.warded_against(t1, P0));
    g.apply(P0, Action::MoveUnit { unit: UnitId(1), to: t1 }, &mut rng).unwrap();
    assert_eq!(g.unit(UnitId(1)).unwrap().tile, t1);
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, balance::KNIGHT_HP, "ally ward dealt 0 damage");

    // 3. Villager can Repair teammate's damaged Town.
    g.apply(P0, Action::Repair { unit: UnitId(2), target: RepairTarget::Building(v_shared) }, &mut rng).unwrap();
    assert_eq!(g.building(v_shared).unwrap().hp, 2 + balance::REPAIR_AMOUNT);

    // 4. Warden Mage can Mend teammate's wounded Knight.
    g.apply(P0, Action::CastMageSpell { unit: UnitId(4), spell: Spell::Mend, target: MageSpellTarget::Tile(t1) }, &mut rng)
        .unwrap();
    assert_eq!(g.unit(UnitId(10)).unwrap().hp, 2 + balance::MEND_HEAL);
}

#[test]
fn team_victory_requires_eliminating_all_opposing_teams() {
    let (mut g, mut rng) = four_player_team_game([TeamId(1), TeamId(1), TeamId(2), TeamId(2)]);
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let t2 = g.board.tile(t1).neighbors.iter().copied().find(|&t| t != t0).unwrap();
    let v_p0 = g.board.tile(t0).vertices[0];
    let v_p2 = g.board.tile(t1).vertices[0];
    let v_p3 = g.board.tile(t2).vertices[0];

    // Suppose P1 (Red) was already eliminated earlier; P0 (Red) faces P2 & P3 (Blue).
    g.players[1].eliminated = true;
    g.buildings[v_p0.index()] = Some(Building::new(P0, BuildingKind::Town));
    let mut b2 = Building::new(P2, BuildingKind::Outpost);
    b2.hp = 1;
    g.buildings[v_p2.index()] = Some(b2);
    let mut b3 = Building::new(P3, BuildingKind::Outpost);
    b3.hp = 1;
    g.buildings[v_p3.index()] = Some(b3);

    let mut ram1 = Unit::new(UnitId(1), P0, UnitKind::BatteringRam, t1);
    ram1.action_ready = true;
    let mut ram2 = Unit::new(UnitId(2), P0, UnitKind::BatteringRam, t2);
    ram2.action_ready = true;
    g.units.extend([ram1, ram2]);

    // Destroying P2's final building eliminates P2, but Blue still has P3 -> game continues!
    g.apply(P0, Action::Attack { unit: UnitId(1), target: Target::Building(v_p2) }, &mut rng).unwrap();
    assert!(g.is_eliminated(P2));
    assert!(g.winner().is_none(), "Blue team still has P3 alive");

    // Destroying P3's final building eliminates the last Blue player -> Red team wins!
    g.apply(P0, Action::Attack { unit: UnitId(2), target: Target::Building(v_p3) }, &mut rng).unwrap();
    assert!(g.is_eliminated(P3));
    assert_eq!(g.winning_team(), Some(TeamId(1)));
    assert!(g.is_winner(P0));
    assert!(g.is_winner(P1), "eliminated Team 1 teammate shares team victory");
    assert!(!g.is_winner(P2));
    assert!(!g.is_winner(P3));
}

#[test]
fn bot_2v2_team_match_runs_cleanly_without_friendly_fire() {
    let mut rng = Rng::new(1234);
    let names = vec!["Alpha".into(), "Beta".into(), "Gamma".into(), "Delta".into()];
    let teams = [TeamId(1), TeamId(1), TeamId(2), TeamId(2)];
    let colors = [PlayerColor::Red, PlayerColor::Purple, PlayerColor::Blue, PlayerColor::White];
    let settings = Settings {
        map_size: MapSize::ExtraSmall,
        shrines: Amount::Few,
        mines: Amount::Few,
        mills: Amount::Few,
        ..Settings::default()
    };
    let mut g = Game::new_with_teams_and_colors(&names, &teams, &colors, &settings, &mut rng);
    assert_eq!(g.color_of(P0), PlayerColor::Red);
    assert_eq!(g.color_of(P1), PlayerColor::Purple);
    assert_eq!(g.color_of(P2), PlayerColor::Blue);
    assert_eq!(g.color_of(P3), PlayerColor::White);

    let mut took_structure = false;
    for _ in 0..400 {
        if g.winner().is_some() {
            break;
        }
        let p = g.current;
        let seq_before = g.event_seq;
        // Let any bot answer open trades first.
        for other in [P0, P1, P2, P3] {
            if !g.is_inactive_player(other) {
                bot::answer_trade(&mut g, other, Style::Balanced, &mut rng);
            }
        }
        let _ = bot::play_turn(&mut g, p, Style::Balanced, &mut rng);
        for ev in g.events.iter().filter(|e| e.seq > seq_before) {
            match ev.event {
                Event::BuildingDestroyed { attacker, owner, .. }
                | Event::RoadDestroyed { attacker, owner, .. }
                | Event::TileBuildingDestroyed { attacker, owner, .. } => {
                    assert!(!g.are_allies(attacker, owner), "bots must never destroy allied structures");
                }
                Event::StructureTaken { .. } => took_structure = true,
                _ => {}
            }
        }
    }
    assert!(took_structure || g.winner().is_some(), "bots should capture structures or finish the game");
}

#[test]
fn allies_keep_unique_colors_and_independent_ownership_economies_and_inventories() {
    let mut rng = Rng::new(91);
    let names = vec!["Alice".into(), "Bob".into(), "Carol".into(), "Dave".into()];
    let teams = [TeamId(1), TeamId(1), TeamId(2), TeamId(2)];
    let colors = [PlayerColor::Purple, PlayerColor::Red, PlayerColor::White, PlayerColor::Blue];
    let mut g = Game::new_with_teams_and_colors(&names, &teams, &colors, &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();

    // Unique visual identities completely decoupled from TeamId.
    let all_colors: std::collections::BTreeSet<PlayerColor> =
        [P0, P1, P2, P3].into_iter().map(|p| g.color_of(p)).collect();
    assert_eq!(all_colors.len(), 4);
    assert_eq!(g.color_of(P0), PlayerColor::Purple);
    assert_eq!(g.color_of(P1), PlayerColor::Red);
    assert!(g.are_allies(P0, P1));
    assert!(!g.are_hostile(P0, P1));
    assert!(g.are_hostile(P0, P2));
    assert!(g.are_enemies(P1, P3));

    // Allied players cannot upgrade, command, or spend each other's buildings, units, or resources.
    let t0 = TileId(0);
    let v0 = g.board.tile(t0).vertices[0];
    let v1 = g.board.tile(t0).vertices[2];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::Outpost));
    let mut u1 = Unit::new(UnitId(20), P1, UnitKind::Knight, t0);
    u1.ap = 2;
    u1.action_ready = true;
    g.units.push(u1);

    g.players[0].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10, mana: 5 };
    g.players[1].resources = Resources { wood: 1, stone: 0, food: 0, iron: 0, mana: 0 };

    // P0 cannot command P1's unit or upgrade P1's outpost even though they are allies on Team 1.
    let neighbor = g.board.tile(t0).neighbors[0];
    assert_eq!(
        g.apply(P0, Action::MoveUnit { unit: UnitId(20), to: neighbor }, &mut rng),
        Err(RuleError::NotYourUnit)
    );
    assert!(
        g.apply(P0, Action::UpgradeTown(v1), &mut rng).is_err(),
        "player cannot upgrade an ally's outpost"
    );
    // P0's upgrade deducts strictly from P0's inventory and leaves P1's inventory untouched.
    g.apply(P0, Action::UpgradeTown(v0), &mut rng).unwrap();
    assert_eq!(g.building(v0).unwrap().owner, P0);
    assert_eq!(g.building(v0).unwrap().kind, BuildingKind::Town);
    assert_eq!(g.players[1].resources, Resources { wood: 1, stone: 0, food: 0, iron: 0, mana: 0 });
}

#[test]
fn legacy_color_based_team_json_deserializes_safely_with_unique_player_colors() {
    let mut rng = Rng::new(42);
    let names = vec!["Alice".into(), "Bob".into(), "Carol".into(), "Dave".into()];
    let g = Game::new(&names, &Settings::default(), &mut rng);

    // Mutate serialized JSON into the legacy format: `"team": "red" | "blue"`, no `"team_id"`, no `"color"`.
    let mut val = serde_json::to_value(&g).unwrap();
    let players = val.get_mut("players").unwrap().as_array_mut().unwrap();
    let legacy_teams = ["red", "red", "blue", "blue"];
    for (p, &lt) in players.iter_mut().zip(&legacy_teams) {
        let obj = p.as_object_mut().unwrap();
        obj.remove("team_id");
        obj.remove("color");
        obj.insert("team".into(), serde_json::Value::String(lt.into()));
    }
    let legacy_json = serde_json::to_string(&val).unwrap();

    let loaded: Game = serde_json::from_str(&legacy_json).expect("legacy game JSON should deserialize");
    assert_eq!(loaded.team_of(P0), TeamId(1));
    assert_eq!(loaded.team_of(P1), TeamId(1));
    assert_eq!(loaded.team_of(P2), TeamId(2));
    assert_eq!(loaded.team_of(P3), TeamId(2));
    assert!(loaded.are_allies(P0, P1));
    assert!(loaded.are_allies(P2, P3));
    assert!(loaded.are_hostile(P0, P2));

    // Every player must receive a distinct color even though legacy teams shared colors.
    let distinct_colors: std::collections::BTreeSet<PlayerColor> =
        [P0, P1, P2, P3].into_iter().map(|p| loaded.color_of(p)).collect();
    assert_eq!(distinct_colors.len(), 4, "migrated legacy players must never share a color");
}
