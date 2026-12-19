//! Tests for configurable match win conditions:
//! - Conquest (default; also always active as a fallback)
//! - Dominion (weighted settlement lead: Outpost = 1, Town = 2, Castle = 3)
//! - King of the Hill (hold all Shrines uncontested until the start of your next turn)

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, Rng, Structure, StructureKind, Unit, UnitId, UnitKind,
    VertexId, VictoryReason, WinCondition,
    balance::{self, Amount, Settings},
    board::Board,
};

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn playing_game(players: &[&str], win_condition: WinCondition) -> Game {
    let mut g = Game::with_board(&names(players), Board::hexagon(2));
    g.win_condition = win_condition;
    g.phase = Phase::Playing;
    g.current = PlayerId(0);
    g.round = 1;
    g.robbers_quiet_until = 999;
    g
}

fn non_adjacent_vertices(g: &Game, count: usize) -> Vec<VertexId> {
    let mut chosen = Vec::new();
    for v in &g.board.vertices {
        if chosen.iter().all(|&c: &VertexId| c != v.id && !g.board.vertex_neighbors(c).any(|n| n == v.id)) {
            chosen.push(v.id);
            if chosen.len() == count {
                break;
            }
        }
    }
    assert_eq!(chosen.len(), count);
    chosen
}

#[test]
fn dominion_uses_weighted_settlement_scores_and_compares_against_highest_rival() {
    let mut g = playing_game(&["Ada", "Bob", "Cleo"], WinCondition::Dominion { lead: 4 });
    let verts = non_adjacent_vertices(&g, 8);
    let mut rng = Rng::new(7);

    // Ada: Town (2) + Outpost (1) = 3 pts.
    // Bob: Town (2) = 2 pts.
    // Cleo: Castle (3) = 3 pts.
    g.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[verts[1].index()] = Some(Building::new(PlayerId(0), BuildingKind::Outpost));
    g.buildings[verts[2].index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.buildings[verts[3].index()] = Some(Building::new(PlayerId(2), BuildingKind::City));

    assert_eq!(g.player_dominion_points(PlayerId(0)), 3);
    assert_eq!(g.player_dominion_points(PlayerId(1)), 2);
    assert_eq!(g.player_dominion_points(PlayerId(2)), 3);
    assert_eq!(g.dominion_status(PlayerId(0)), Some((3, 3, 4)));

    // Give Ada two more Towns (+4 => 7 pts). Lead over Cleo (3) is 4 >= 4 -> wins on next upgrade!
    g.buildings[verts[4].index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[verts[5].index()] = Some(Building::new(PlayerId(0), BuildingKind::Outpost));
    // Now Ada = 6 pts (lead 3 over Cleo, lead 4 over Bob) -> NOT a win yet because Cleo has 3!
    g.players[0].resources = balance::res_mana(20, 20, 20, 20, 10);
    // Upgrade Ada's Outpost at verts[5] to Town (+1 => 7 pts, lead 4 over Cleo!) -> immediate Dominion win!
    g.apply(PlayerId(0), Action::UpgradeTown(verts[5]), &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Finished { winner: PlayerId(0), reason: VictoryReason::Dominion { lead: 4 } });
}

#[test]
fn dominion_can_trigger_by_razing_opponent_settlement_and_conquest_remains_fallback() {
    let mut g = playing_game(&["Ada", "Bob"], WinCondition::Dominion { lead: 5 });
    let verts = non_adjacent_vertices(&g, 6);
    let mut rng = Rng::new(11);

    // Ada: 2 Castles (6 pts). Bob: Town (2) + Outpost (1) = 3 pts (lead is 3 < 5).
    g.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    g.buildings[verts[1].index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    let mut bob_town = Building::new(PlayerId(1), BuildingKind::Town);
    bob_town.hp = 1;
    g.buildings[verts[2].index()] = Some(bob_town);
    g.buildings[verts[3].index()] = Some(Building::new(PlayerId(1), BuildingKind::Outpost));

    let adj = g.board.vertex(verts[2]).tiles[0];
    let mut k = Unit::new(UnitId(50), PlayerId(0), UnitKind::Knight, adj);
    k.ap = 2;
    k.action_ready = true;
    g.units.push(k);

    // Destroying Bob's Town (-2 pts) leaves Bob at 1 pt vs Ada's 6 pts (lead = 5) -> Dominion win!
    g.apply(PlayerId(0), Action::Attack { unit: UnitId(50), target: kings_cove_engine::Target::Building(verts[2]) }, &mut rng)
        .unwrap();
    assert_eq!(g.phase, Phase::Finished { winner: PlayerId(0), reason: VictoryReason::Dominion { lead: 5 } });

    // Conquest fallback: even with lead = 20, eliminating Bob's last building wins by LastSurvivor.
    let mut g2 = playing_game(&["Ada", "Bob"], WinCondition::Dominion { lead: 20 });
    g2.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Outpost));
    let mut bob_last = Building::new(PlayerId(1), BuildingKind::Outpost);
    bob_last.hp = 1;
    g2.buildings[verts[2].index()] = Some(bob_last);
    let mut k2 = Unit::new(UnitId(51), PlayerId(0), UnitKind::Knight, adj);
    k2.ap = 2;
    k2.action_ready = true;
    g2.units.push(k2);
    g2.apply(PlayerId(0), Action::Attack { unit: UnitId(51), target: kings_cove_engine::Target::Building(verts[2]) }, &mut rng)
        .unwrap();
    assert_eq!(g2.phase, Phase::Finished { winner: PlayerId(0), reason: VictoryReason::LastSurvivor });
}

#[test]
fn king_of_the_hill_auto_enables_shrines_and_requires_uncontested_hold_until_next_turn() {
    let mut rng = Rng::new(42);
    let settings = Settings { shrines: Amount::Off, win_condition: WinCondition::KingOfTheHill, ..Settings::default() };
    let spawned = Game::new(&names(&["Ada", "Bob"]), &settings, &mut rng);
    assert!(spawned.shrine_count() >= 1, "King of the Hill must always spawn at least 1 Shrine");

    // Set up a 2-Shrine King of the Hill board.
    let mut g = playing_game(&["Ada", "Bob"], WinCondition::KingOfTheHill);
    let verts = non_adjacent_vertices(&g, 4);
    g.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[verts[1].index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.players[0].resources = balance::res_mana(20, 20, 20, 20, 10);
    g.players[1].resources = balance::res_mana(20, 20, 20, 20, 10);

    let s1 = kings_cove_engine::TileId(4);
    let s2 = kings_cove_engine::TileId(9);
    let mut st1 = Structure::new(StructureKind::Shrine, s1);
    st1.owner = Some(PlayerId(0));
    let st2 = Structure::new(StructureKind::Shrine, s2);
    g.structures.push(st1);
    g.structures.push(st2);

    // Ada parks a Villager on s2 and ends Turn 1 -> begins capturing s2.
    let mut v0 = Unit::new(UnitId(10), PlayerId(0), UnitKind::Villager, s2);
    v0.ap = 2;
    v0.action_ready = true;
    g.units.push(v0);

    // Bob has a Knight adjacent to s1 (and not on s2) to contest later.
    let bob_start = g.board.tile(s1).neighbors.iter().copied().find(|&t| t != s2).unwrap();
    let mut b_knight = Unit::new(UnitId(20), PlayerId(1), UnitKind::Knight, bob_start);
    b_knight.ap = 2;
    b_knight.action_ready = true;
    g.units.push(b_knight);

    g.apply(PlayerId(0), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Playing);

    // Bob skips Turn 1 -> Start of Ada's Turn 2 completes capture of s2!
    // Ada now owns both Shrines, starting the 1-turn hold (does NOT win immediately).
    g.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Playing, "must hold all shrines until start of next turn");
    assert_eq!(g.koth_holder, Some(PlayerId(0)));

    // Ada ends Turn 2. Bob contests s1 by stepping his Knight onto s1!
    g.apply(PlayerId(0), Action::EndTurn, &mut rng).unwrap();
    g.apply(PlayerId(1), Action::MoveUnit { unit: UnitId(20), to: s1 }, &mut rng).unwrap();
    assert_eq!(g.koth_holder, None, "contesting a Shrine must break the KotH hold immediately");

    // Bob ends Turn 2 -> Start of Ada's Turn 3: Ada does NOT win because s1 is contested!
    g.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Playing, "contested Shrine must block King of the Hill victory");

    // Remove Bob's contesting Knight (e.g., defeated) -> Ada regains uncontested hold on Turn 3.
    g.units.retain(|u| u.id != UnitId(20));
    g.structures[0].capturing = None;
    g.apply(PlayerId(0), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.koth_holder, Some(PlayerId(0)));

    // Bob ends Turn 3 without contesting -> Start of Ada's Turn 4 -> King of the Hill victory!
    g.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.phase, Phase::Finished { winner: PlayerId(0), reason: VictoryReason::KingOfTheHill });
}
