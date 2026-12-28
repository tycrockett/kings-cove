//! Tests for the `MapShape::Isles` archipelago generator, causeway invariants,
//! randomized team placement, and locked home-island setup rules.

use std::collections::{BTreeSet, VecDeque};

use kings_cove_engine::{
    Action, Board, Game, Phase, PlayerId, Rng, RuleError, TeamId, TileId, WinCondition, bot,
    balance::{Amount, MapShape, MapSize, Settings},
};

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

fn bfs_distances(board: &Board, starts: &[TileId]) -> Vec<usize> {
    let mut dist = vec![usize::MAX; board.tiles.len()];
    let mut q = VecDeque::new();
    for &t in starts {
        dist[t.index()] = 0;
        q.push_back(t);
    }
    while let Some(cur) = q.pop_front() {
        let d = dist[cur.index()] + 1;
        for &nb in &board.tile(cur).neighbors {
            if dist[nb.index()] == usize::MAX {
                dist[nb.index()] = d;
                q.push_back(nb);
            }
        }
    }
    dist
}

#[test]
fn isles_generates_separated_home_islands_with_two_hex_causeways_across_all_sizes_and_player_counts() {
    for players in 2..=4 {
        for &size in &MapSize::ALL {
            for seed in [1u64, 7, 19, 42, 99] {
                let mut rng = Rng::new(seed);
                let (board, islands) = Board::layout_for_players(size, MapShape::Isles, players, &mut rng);

                // Exactly one non-empty home island per player, all pairwise disjoint.
                assert_eq!(islands.len(), players, "players={players} size={size:?} seed={seed}");
                let mut seen_home = BTreeSet::new();
                for (i, isl) in islands.iter().enumerate() {
                    assert!(
                        isl.len() >= 5,
                        "home island {i} too small ({}) for players={players} size={size:?} seed={seed}",
                        isl.len()
                    );
                    for &t in isl {
                        assert!(
                            seen_home.insert(t),
                            "tile {t:?} in multiple home islands (players={players} size={size:?} seed={seed})"
                        );
                    }
                    // Each home island is internally connected.
                    let isl_set: BTreeSet<TileId> = isl.iter().copied().collect();
                    let mut visited = BTreeSet::from([isl[0]]);
                    let mut q = VecDeque::from([isl[0]]);
                    while let Some(cur) = q.pop_front() {
                        for &nb in &board.tile(cur).neighbors {
                            if isl_set.contains(&nb) && visited.insert(nb) {
                                q.push_back(nb);
                            }
                        }
                    }
                    assert_eq!(
                        visited.len(),
                        isl.len(),
                        "home island {i} disconnected (players={players} size={size:?} seed={seed})"
                    );
                }

                // Entire archipelago is one connected component.
                let from_zero = bfs_distances(&board, &[TileId(0)]);
                assert!(
                    from_zero.iter().all(|&d| d < usize::MAX),
                    "board disconnected for players={players} size={size:?} seed={seed}"
                );

                // Every pair of home islands is separated by at least 6 hex hops
                // (islA -> b2A -> b1A -> hub... -> b1B -> b2B -> islB), never touching!
                for a in 0..players {
                    let dists = bfs_distances(&board, &islands[a]);
                    for b in (a + 1)..players {
                        let min_d = islands[b].iter().map(|t| dists[t.index()]).min().unwrap();
                        assert!(
                            min_d >= 6,
                            "islands {a} and {b} only {min_d} hops apart (players={players} size={size:?} seed={seed})"
                        );
                    }
                }

                // Every home island connects to the central hub through a clean 2-wide, 2-hex-long causeway.
                for (i, isl) in islands.iter().enumerate() {
                    let dists = bfs_distances(&board, isl);
                    let ring1: Vec<TileId> =
                        board.tile_ids().filter(|t| dists[t.index()] == 1).collect();
                    let ring2: Vec<TileId> =
                        board.tile_ids().filter(|t| dists[t.index()] == 2).collect();
                    assert_eq!(
                        ring1.len(),
                        2,
                        "island {i} outer causeway width {} != 2 (players={players} size={size:?} seed={seed})",
                        ring1.len()
                    );
                    assert_eq!(
                        ring2.len(),
                        2,
                        "island {i} inner causeway width {} != 2 (players={players} size={size:?} seed={seed})",
                        ring2.len()
                    );
                }
            }
        }
    }
}

#[test]
fn isles_locks_setup_to_each_players_home_island_and_roundtrips_serde() {
    let mut rng = Rng::new(123);
    let settings = Settings { map_size: MapSize::Medium, map_shape: MapShape::Isles, ..Settings::default() };
    let mut g = Game::new(&names(4), &settings, &mut rng);

    assert_eq!(g.home_islands.len(), 4);

    // Serde roundtrip preserves home_islands.
    let json = serde_json::to_string(&g).unwrap();
    let decoded: Game = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.home_islands, g.home_islands);

    // Every player's setup vertices lie strictly on their own home island, and
    // placing a starting building on another island or the central hub is rejected.
    while matches!(g.phase, Phase::Setup { .. }) {
        let p = g.current;
        let home = g.home_island(p).to_vec();
        let allowed = g.setup_vertices(p);
        assert!(!allowed.is_empty(), "player {p:?} must have valid setup spots on their home island");
        for &v in &allowed {
            assert!(
                g.board.vertex(v).tiles.iter().any(|t| home.contains(t)),
                "setup vertex {v:?} is not on player {p:?}'s home island"
            );
        }

        // Find a vertex on another player's home island and verify it is rejected.
        let rival = PlayerId((p.index() as u8 + 1) % 4);
        let rival_home = g.home_island(rival);
        let forbidden_v = g
            .board
            .vertices
            .iter()
            .map(|v| v.id)
            .find(|&v| {
                g.building(v).is_none()
                    && g.board.vertex(v).tiles.iter().any(|t| rival_home.contains(t))
                    && !g.board.vertex(v).tiles.iter().any(|t| home.contains(t))
            })
            .expect("rival home vertex");
        assert_eq!(g.apply(p, Action::SetupBuilding(forbidden_v), &mut rng), Err(RuleError::InvalidTarget));

        // Place valid building and road on own home island.
        let v = allowed[0];
        g.apply(p, Action::SetupBuilding(v), &mut rng).unwrap();
        let edges = g.setup_edges(p);
        assert!(!edges.is_empty());
        assert!(edges.iter().all(|&e| g.board.edge(e).tiles.iter().any(|t| home.contains(t))));
        g.apply(p, Action::SetupRoad(edges[0]), &mut rng).unwrap();
    }

    assert_eq!(g.phase, Phase::Playing);
    // Every player's placed buildings should sit on their own home island.
    for (v_idx, b) in g.buildings.iter().enumerate() {
        if let Some(b) = b {
            let home = g.home_island(b.owner);
            assert!(
                g.board.vertex(kings_cove_engine::VertexId(v_idx as u16)).tiles.iter().any(|t| home.contains(t)),
                "building for {:?} ended up off its home island",
                b.owner
            );
        }
    }
}

#[test]
fn isles_bots_complete_setup_and_play_turns_with_random_team_placement() {
    let settings = Settings { map_size: MapSize::Small, map_shape: MapShape::Isles, ..Settings::default() };
    let teams = [TeamId(0), TeamId(0), TeamId(1), TeamId(1)];
    let mut teammate_dists = BTreeSet::new();

    for seed in 1u64..=12 {
        let mut rng = Rng::new(seed);
        let mut g = Game::new_with_teams(&names(4), &teams, &settings, &mut rng);

        // Track Euclidean distance between Team 0's two home islands across seeds
        // to confirm teammates are assigned randomly (not fixed adjacent or opposite).
        let centroid = |isl: &[TileId]| -> (f64, f64) {
            let (sx, sy) = isl.iter().fold((0.0, 0.0), |(sx, sy), &t| {
                let (cx, cy) = g.board.tile_center(t);
                (sx + cx as f64, sy + cy as f64)
            });
            (sx / isl.len() as f64, sy / isl.len() as f64)
        };
        let (x0, y0) = centroid(g.home_island(PlayerId(0)));
        let (x1, y1) = centroid(g.home_island(PlayerId(1)));
        let dist_bucket = (((x0 - x1).hypot(y0 - y1)) / 6.0).round() as i32;
        teammate_dists.insert(dist_bucket);

        // Bots cleanly finish Setup and play through 2 full rounds without error.
        for _ in 0..20 {
            if matches!(g.phase, Phase::Finished { .. }) || g.round > 2 {
                break;
            }
            let cur = g.current;
            bot::play_turn(&mut g, cur, bot::Style::Balanced, &mut rng).expect("bot turn succeeds on Isles");
        }
        assert!(g.round >= 1, "match should progress past setup on seed {seed}");
    }

    assert!(
        teammate_dists.len() >= 2,
        "teammate island placement should vary randomly across seeds, got buckets {teammate_dists:?}"
    );
}

#[test]
fn isles_bots_play_matches_to_victory_across_player_counts() {
    for (seed, players, size, win_condition) in [
        (101u64, 2usize, MapSize::ExtraSmall, WinCondition::KingOfTheHill),
        (202, 3, MapSize::Small, WinCondition::KingOfTheHill),
        (303, 4, MapSize::Small, WinCondition::KingOfTheHill),
    ] {
        let mut rng = Rng::new(seed);
        let settings = Settings {
            map_size: size,
            map_shape: MapShape::Isles,
            shrines: Amount::Few,
            mines: Amount::Few,
            mills: Amount::Few,
            win_condition,
            ..Settings::default()
        };
        let mut g = Game::new(&names(players), &settings, &mut rng);
        let styles: Vec<bot::Style> =
            (0..players).map(|i| bot::Style::ALL[(i + players) % bot::Style::ALL.len()]).collect();
        let mut turns = 0;
        while g.winner().is_none() {
            let cur = g.current;
            match bot::play_turn(&mut g, cur, styles[cur.index()], &mut rng).unwrap() {
                bot::Turn::Over => turns += 1,
                bot::Turn::Waiting => {
                    for (i, &st) in styles.iter().enumerate() {
                        bot::answer_trade(&mut g, PlayerId(i as u8), st, &mut rng);
                    }
                }
            }
            assert!(turns < 1500, "Isles match (players={players} size={size:?}) stalled after {turns} turns");
        }
        assert!(g.winner().is_some());
    }
}
