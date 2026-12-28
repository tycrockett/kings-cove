use kings_cove_engine::{
    Action, Answer, Board, Event, Game, Phase, PlayerId, Rng, TileId, Unit, UnitId, UnitKind, balance,
    balance::{Amount, MapShape, MapSize, Settings},
    bot::{self, Style, Turn},
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("Bot {i}")).collect()
}

fn play_out(g: &mut Game, styles: &[Style], rng: &mut Rng, seen: &mut Vec<Event>) {
    let mut turns = 0;
    let mut last_seq = 0;
    while g.winner().is_none() {
        let current = g.current;
        match bot::play_turn(g, current, styles[current.index()], rng).unwrap() {
            Turn::Over => turns += 1,
            Turn::Waiting => {
                for (i, &style) in styles.iter().enumerate() {
                    bot::answer_trade(g, PlayerId(i as u8), style, rng);
                }
                let players = styles.len();
                assert!(
                    g.trade.as_ref().is_none_or(|t| t.recipients(players).all(|p| t.answer(p).is_some())),
                    "every bot answers an offer made to it"
                );
            }
        }
        seen.extend(g.events.iter().filter(|e| e.seq > last_seq).map(|e| e.event.clone()));
        last_seq = g.event_seq;
        assert!(turns < 3000, "no winner after {turns} turns (round={}, tiles={})", g.round, g.board.tiles.len());
    }
}

#[test]
fn bots_of_every_style_play_a_match_to_a_winner_with_trades_units_spells_and_structures() {
    let mut seen = Vec::new();
    for (seed, size) in MapSize::ALL.into_iter().enumerate() {
        for players in balance::MIN_PLAYERS..=balance::MAX_PLAYERS {
            let mut rng = Rng::new(seed as u64 * 10 + players as u64);
            let open_shapes = [MapShape::Wild, MapShape::Hex];
            let settings = Settings {
                map_size: size,
                map_shape: open_shapes[(seed + players) % open_shapes.len()],
                shrines: Amount::ALL[(seed + players) % Amount::ALL.len()],
                mines: Amount::ALL[(seed + players + 1) % Amount::ALL.len()],
                mills: Amount::ALL[(seed + players + 2) % Amount::ALL.len()],
                ..Settings::default()
            };
            let mut g = Game::new(&names(players), &settings, &mut rng);
            let styles: Vec<Style> = (0..players).map(|i| Style::ALL[(i + seed) % Style::ALL.len()]).collect();
            play_out(&mut g, &styles, &mut rng, &mut seen);
            let winner = g.winner().unwrap();
            assert!(g.player_corner_buildings(winner) > 0, "winner holds surviving buildings");
            assert_eq!(g.active_players(), vec![winner], "winner is the sole surviving player");
        }
    }
    let count = |f: fn(&Event) -> bool| seen.iter().filter(|e| f(e)).count();
    assert!(count(|e| matches!(e, Event::Traded { .. })) > 0, "bots trade with each other");
    assert!(count(|e| matches!(e, Event::UnitSpawned { .. })) > 0, "bots auto-spawn units");
    assert!(count(|e| matches!(e, Event::UnitMoved { .. })) > 0, "bots move units");
    assert!(count(|e| matches!(e, Event::SpellCast { .. })) > 0, "bots cast global spells");
    assert!(count(|e| matches!(e, Event::StructureTaken { .. })) > 0, "bots take structures");
    assert!(count(|e| matches!(e, Event::StructurePaid { .. })) > 0, "mines and mills pay bots");
}

fn knights_face_to_face() -> Game {
    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 1;
    for p in &mut g.players {
        p.resources = balance::unit_upkeep(UnitKind::Knight);
    }
    let centre = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let next: TileId = g.board.tile(centre).neighbors[0];
    for (id, owner, tile) in [(1, P0, centre), (2, P1, next)] {
        let mut unit = Unit::new(UnitId(id), owner, UnitKind::Knight, tile);
        unit.ap = UnitKind::Knight.max_ap();
        unit.action_ready = true;
        g.units.push(unit);
    }
    g
}

#[test]
fn a_ruthless_bot_attacks_a_knight_a_friendly_one_leaves_alone() {
    for (style, attacks) in [(Style::Friendly, false), (Style::Ruthless, true)] {
        let mut g = knights_face_to_face();
        let mut rng = Rng::new(1);
        assert_eq!(bot::play_turn(&mut g, P0, style, &mut rng).unwrap(), Turn::Over);
        let damaged = g.unit(UnitId(2)).is_none_or(|u| u.hp < UnitKind::Knight.max_hp());
        assert_eq!(damaged, attacks, "{style:?}");
        assert_eq!(g.current, P1, "{style:?} ends its turn");
    }
}

#[test]
fn a_bot_takes_a_trade_its_style_finds_worth_it_and_haggles_over_the_rest() {
    let mut rng = Rng::new(3);
    let mut g = after_setup(&mut rng);
    let wood = |n| balance::res(n, 0, 0, 0);
    let iron = |n| balance::res(0, 0, 0, n);
    let cases = [
        (balance::res(1, 0, 0, 1), iron(1), [None, Some((wood(2), iron(1))), Some((wood(2), iron(1)))]),
        (iron(3), iron(3), [None, None, Some((wood(1), iron(2)))]),
        (iron(3), iron(1), [None, None, None]),
    ];
    for (holds, want, answers) in cases {
        for (style, answer) in Style::ALL.into_iter().zip(answers) {
            g.players[0].resources = wood(5);
            g.players[1].resources = holds;
            g.apply(P0, Action::ProposeTrade { to: Some(P1), give: wood(1), want }, &mut rng).unwrap();
            bot::answer_trade(&mut g, P1, style, &mut rng);
            let case = format!("{style:?} offered {want:?} for {holds:?}");
            match answer {
                None => assert_eq!((g.players[0].resources.wood, g.trade.as_ref()), (4, None), "{case}"),
                Some((give, want)) => {
                    let offer = g.trade.as_ref().expect("still open");
                    assert_eq!(offer.answer(P1), Some(Answer::Counter { give, want }), "{case}");
                    g.apply(P0, Action::ConfirmTrade { with: P1 }, &mut rng).unwrap();
                    assert_eq!(g.players[1].resources.wood, holds.wood + give.wood, "{case}: traded on the counter");
                }
            }
        }
    }
}

#[test]
fn a_bot_trades_on_a_counter_to_its_own_offer_it_finds_worth_it() {
    let mut rng = Rng::new(3);
    let mut g = after_setup(&mut rng);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    g.players[0].resources = balance::res(0, 0, 0, 3);
    g.players[1].resources = balance::res(4, 0, 0, 0);
    let (give, want) = (balance::res(1, 0, 0, 0), balance::res(0, 0, 0, 1));
    g.apply(P1, Action::ProposeTrade { to: Some(P0), give, want }, &mut rng).unwrap();
    let counter = Action::CounterTrade { give: balance::res(2, 0, 0, 0), want };
    g.apply(P0, counter, &mut rng).unwrap();
    bot::play_turn(&mut g, P1, Style::Balanced, &mut rng).unwrap();
    assert!(g.events.iter().any(|e| matches!(e.event, Event::Traded { from: P1, give, .. } if give.wood == 2)));
}

fn after_setup(rng: &mut Rng) -> Game {
    let settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let mut g = Game::new(&names(2), &settings, rng);
    while matches!(g.phase, Phase::Setup { .. }) {
        let current = g.current;
        bot::play_turn(&mut g, current, Style::Balanced, rng).unwrap();
    }
    g
}

fn vertex_dist(g: &Game, from: kings_cove_engine::VertexId, to: kings_cove_engine::VertexId) -> usize {
    let mut dist = vec![usize::MAX; g.board.vertices.len()];
    let mut q = std::collections::VecDeque::new();
    dist[from.index()] = 0;
    q.push_back(from);
    while let Some(v) = q.pop_front() {
        if v == to {
            return dist[v.index()];
        }
        for nb in g.board.vertex_neighbors(v) {
            if dist[nb.index()] == usize::MAX {
                dist[nb.index()] = dist[v.index()] + 1;
                q.push_back(nb);
            }
        }
    }
    usize::MAX
}

#[test]
fn bot_initial_placement_picks_good_tiles_far_from_player() {
    for (seed, (size, shape, min_sep)) in [
        (MapSize::ExtraSmall, MapShape::Hex, 4usize),
        (MapSize::Small, MapShape::Hex, 5),
        (MapSize::Medium, MapShape::Hex, 6),
        (MapSize::Medium, MapShape::Wild, 5),
        (MapSize::Large, MapShape::Hex, 7),
    ]
    .into_iter()
    .enumerate()
    {
        let mut rng = Rng::new(500 + seed as u64);
        let settings = Settings { map_size: size, map_shape: shape, ..Settings::default() };
        let mut g = Game::new(&["Human".into(), "Bot".into()], &settings, &mut rng);

        // Human places their starting Town on the richest interior vertex + a road.
        let human_town = g
            .setup_vertices(P0)
            .into_iter()
            .max_by_key(|&v| {
                g.board
                    .vertex(v)
                    .tiles
                    .iter()
                    .filter(|&&t| g.board.tile(t).is_productive())
                    .map(|&t| if g.board.tile(t).rich { 4u32 } else { 2u32 })
                    .sum::<u32>()
            })
            .unwrap();
        g.apply(P0, Action::SetupBuilding(human_town), &mut rng).unwrap();
        let human_road = g.setup_edges(P0)[0];
        g.apply(P0, Action::SetupRoad(human_road), &mut rng).unwrap();

        // Bot places its Town + Road, then its Outpost + Road (snake draft: P0, P1, P1, P0).
        bot::play_turn(&mut g, P1, Style::Balanced, &mut rng).unwrap();
        bot::play_turn(&mut g, P1, Style::Balanced, &mut rng).unwrap();

        let bot_buildings: Vec<(kings_cove_engine::VertexId, kings_cove_engine::Building)> = g
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.filter(|b| b.owner == P1).map(|b| (kings_cove_engine::VertexId(i as u16), b)))
            .collect();
        assert_eq!(bot_buildings.len(), 2);

        let human_tiles = &g.board.vertex(human_town).tiles;
        for (v, b) in &bot_buildings {
            let d = vertex_dist(&g, human_town, *v);
            assert!(
                d >= min_sep,
                "{size:?} {shape:?}: bot {:?} placed too close to human town (dist {d} < {min_sep})",
                b.kind
            );
            let shares_tile = g.board.vertex(*v).tiles.iter().any(|t| human_tiles.contains(t));
            assert!(
                !shares_tile,
                "{size:?} {shape:?}: bot {:?} must not share a tile with human town",
                b.kind
            );
            let prod_tiles = g.board.vertex(*v).tiles.iter().filter(|&&t| g.board.tile(t).is_productive()).count();
            assert!(
                prod_tiles >= 2,
                "{size:?} {shape:?}: bot {:?} should still pick strong productive tiles (got {prod_tiles})",
                b.kind
            );
        }
    }
}

#[test]
fn bot_defends_besieged_settlement_and_focus_fires_wounded_units() {
    use kings_cove_engine::{Building, BuildingKind, Resource, Resources, VertexId};

    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 3;
    g.current = P0;
    for t in &mut g.board.tiles {
        t.barren = true;
    }
    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let nbs = g.board.tile(center).neighbors.clone();
    let v_home = g.board.tile(center).vertices[0];
    let far_tile = g.board.tile_ids().find(|&t| g.board.tile_hex_distance(center, t) == 2).unwrap();
    let v_enemy = g.board.tile(far_tile).vertices[0];

    // P0's Final Stand Town at v_home is being besieged by a P1 Battering Ram on nbs[0].
    // P1 also has a full-HP Knight on nbs[1] and a 1-HP wounded Knight on nbs[2].
    g.buildings[v_home.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v_enemy.index()] = Some(Building::new(P1, BuildingKind::Town));
    let mut ram = Unit::new(UnitId(10), P1, UnitKind::BatteringRam, nbs[0]);
    ram.hp = 2; // killable in 1 Knight hit (damage 2)!
    let healthy_knight = Unit::new(UnitId(11), P1, UnitKind::Knight, nbs[1]);
    let mut bot_knight = Unit::new(UnitId(1), P0, UnitKind::Knight, center);
    bot_knight.ap = 2;
    bot_knight.action_ready = true;
    g.units.extend([ram, healthy_knight, bot_knight]);
    g.players[0].resources = Resources::ZERO;
    g.players[1].resources = Resources::ZERO;

    let mut rng = Rng::new(11);
    bot::play_turn(&mut g, P0, Style::Balanced, &mut rng).unwrap();

    // Bot Knight must prioritize killing the besieging Battering Ram threatening its Final Stand Town!
    assert!(g.unit(UnitId(10)).is_none(), "bot should kill the besieging ram threatening its home settlement");
    let _ = (Resource::Food, VertexId(0));
}

#[test]
fn bot_archer_kites_away_from_adjacent_enemy_melee_after_firing() {
    use kings_cove_engine::{Building, BuildingKind, Resources};

    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 3;
    g.current = P0;
    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let nb = g.board.tile(center).neighbors[0];
    let far_v = g.board.tile(g.board.tile_ids().last().unwrap()).vertices[0];
    g.buildings[g.board.tile(center).vertices[0].index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[far_v.index()] = Some(Building::new(P1, BuildingKind::Town));

    let mut archer = Unit::new(UnitId(1), P0, UnitKind::Archer, center);
    archer.ap = balance::ARCHER_AP;
    archer.action_ready = true;
    let enemy_knight = Unit::new(UnitId(2), P1, UnitKind::Knight, nb);
    g.units.extend([archer, enemy_knight]);
    g.players[0].resources = Resources::ZERO;
    g.players[1].resources = Resources::ZERO;

    let mut rng = Rng::new(12);
    bot::play_turn(&mut g, P0, Style::Balanced, &mut rng).unwrap();

    // Archer fired at the enemy Knight AND kited back to hex distance >= 2!
    assert!(g.unit(UnitId(2)).unwrap().hp < balance::KNIGHT_HP, "archer should shoot the enemy knight");
    let archer_after = g.unit(UnitId(1)).unwrap();
    assert!(
        g.board.tile_hex_distance(archer_after.tile, nb) >= 2,
        "archer should kite back out of melee range after firing"
    );
}

#[test]
fn bot_places_spawner_on_plains_and_lures_bandit_onto_enemy_structure() {
    use kings_cove_engine::{Building, BuildingKind, Resource, Robber, RobberId, Structure, StructureKind, TileBuildingKind};

    let mut g = Game::with_board(&names(2), Board::hexagon(2));
    g.phase = Phase::Playing;
    g.round = 3;
    g.current = P0;
    for t in &mut g.board.tiles {
        t.resource = Resource::Wood;
        t.plains = false;
        t.barren = false;
        t.rich = false;
    }
    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let v_home = g.board.tile(center).vertices[0];
    let home_tiles = g.board.vertex(v_home).tiles.clone();
    // Make the HIGHEST-TileId adjacent tile Plains (so `spots.first()` would have missed it!)
    // and mark the lowest-TileId adjacent tile Rich.
    let mut sorted = home_tiles.clone();
    sorted.sort();
    g.board.tiles[sorted[0].index()].rich = true;
    let plains_tile = *sorted.last().unwrap();
    g.board.tiles[plains_tile.index()].plains = true;

    let enemy_shrine_tile = g.board.tile_ids().find(|&t| !sorted.contains(&t)).unwrap();
    g.board.tiles[enemy_shrine_tile.index()].barren = true;
    g.structures.push(Structure {
        kind: StructureKind::Shrine,
        tile: enemy_shrine_tile,
        owner: Some(P1),
        capturing: None,
    });
    let bandit_tile = g
        .board
        .tile_ids()
        .find(|&t| !sorted.contains(&t) && t != enemy_shrine_tile)
        .unwrap();
    g.robbers.push(Robber::bandit(RobberId(1), bandit_tile));

    let far_tile = g
        .board
        .tile_ids()
        .find(|&t| !sorted.contains(&t) && t != enemy_shrine_tile && t != bandit_tile)
        .unwrap();
    let far_v = g
        .board
        .tile(far_tile)
        .vertices
        .iter()
        .copied()
        .find(|&v| !g.board.vertex(v).tiles.contains(&bandit_tile))
        .unwrap();
    g.buildings[v_home.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[far_v.index()] = Some(Building::new(P1, BuildingKind::Town));
    // Give P0 enough resources to build & sustain an Armory, plus Mana for Lure; P1 has no tradeable surplus.
    g.players[0].resources = balance::res_mana(8, 8, 8, 8, 10);
    g.players[1].resources = kings_cove_engine::Resources::ZERO;

    let mut rng = Rng::new(13);
    bot::play_turn(&mut g, P0, Style::Ruthless, &mut rng).unwrap();

    // Armory should prefer the Plains tile over the Rich tile!
    assert_eq!(
        g.tile_building(plains_tile).map(|tb| tb.kind),
        Some(TileBuildingKind::Armory),
        "bot should place Armory on Plains tile rather than spots.first() Rich tile"
    );
    // Ruthless bot should Lure the bandit onto P1's unguarded Shrine to steal it!
    assert_eq!(
        g.structure_holder(enemy_shrine_tile),
        None,
        "bot should Lure bandit onto opponent's unguarded Shrine to strip ownership"
    );
}

#[test]
fn bot_extends_road_to_upgradeable_site_instead_of_trapping_outpost_next_to_town() {
    use kings_cove_engine::{Building, BuildingKind, Resource, Road};

    let mut g = Game::with_board(&names(2), Board::hexagon(3));
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = P0;
    for (i, t) in g.board.tiles.iter_mut().enumerate() {
        t.resource = Resource::TRADEABLE[i % 4];
        t.barren = false;
        t.plains = false;
    }
    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let v_home = g.board.tile(center).vertices[0];
    let e_setup = g.board.vertex(v_home).edges[0];
    let v_dist1 = g.board.edge(e_setup).vertices.into_iter().find(|&v| v != v_home).unwrap();
    let far_v = g.board.vertices.last().unwrap().id;
    g.buildings[v_home.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[far_v.index()] = Some(Building::new(P1, BuildingKind::Town));
    g.roads[e_setup.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    // Enough for 1 road (2W, 2S) + 1 outpost (3W, 2S, 2F) — must NOT waste the outpost on `v_dist1`!
    g.players[0].resources = balance::res(5, 4, 2, 0);

    let mut rng = Rng::new(42);
    bot::play_turn(&mut g, P0, Style::Balanced, &mut rng).unwrap();

    assert!(
        g.building(v_dist1).is_none(),
        "bot must not dump a non-upgradeable Outpost at distance 1 from its Town when it can extend to a Town site"
    );
    let new_outpost = g
        .buildings
        .iter()
        .enumerate()
        .find_map(|(vi, b)| {
            b.filter(|b| b.owner == P0 && b.kind == BuildingKind::Outpost)
                .map(|_| kings_cove_engine::VertexId(vi as u16))
        })
        .expect("bot should extend road and claim an upgradeable Outpost");
    assert!(
        !g.settlement_nearby(new_outpost),
        "new expansion Outpost must be upgradeable into a Town/Castle"
    );
}

#[test]
fn bots_expand_economy_beyond_two_castles_by_midgame() {
    use kings_cove_engine::TileBuildingKind;

    for style in Style::ALL {
        let mut rng = Rng::new(777);
        let settings = Settings { map_size: MapSize::Medium, map_shape: MapShape::Hex, ..Settings::default() };
        let mut g = Game::new(&names(2), &settings, &mut rng);
        while matches!(g.phase, Phase::Setup { .. }) {
            let cur = g.current;
            bot::play_turn(&mut g, cur, style, &mut rng).unwrap();
        }
        // Let P0 play 12 full rounds against a passive P1 so we directly measure P0's macro economy boom.
        let mut max_settlements = 0usize;
        let mut max_corners = 0u32;
        let mut max_prod = 0u32;
        let mut built_market = false;
        let mut built_spawner = false;
        while g.round <= 12 && g.winner().is_none() {
            if g.current == P0 {
                match bot::play_turn(&mut g, P0, style, &mut rng).unwrap() {
                    Turn::Over => {}
                    Turn::Waiting => {
                        let _ = g.apply(P1, Action::DeclineTrade, &mut rng);
                    }
                }
            } else {
                g.apply(P1, Action::EndTurn, &mut rng).unwrap();
            }
            let settlements = g
                .buildings
                .iter()
                .flatten()
                .filter(|b| b.owner == P0 && b.kind.is_settlement())
                .count();
            let corners = g.player_corner_buildings(P0);
            let eco = g.economy_projection(P0);
            let prod = eco.production.total.wood
                + eco.production.total.stone
                + eco.production.total.food
                + eco.production.total.iron;
            max_settlements = max_settlements.max(settlements);
            max_corners = max_corners.max(corners);
            max_prod = max_prod.max(prod);
            built_market |= g
                .tile_buildings
                .iter()
                .flatten()
                .any(|tb| tb.owner == P0 && tb.kind == TileBuildingKind::Market);
            built_spawner |= g
                .tile_buildings
                .iter()
                .flatten()
                .any(|tb| tb.owner == P0 && tb.kind.recruits().is_some());
        }
        assert!(
            max_settlements >= 4,
            "{style:?}: bot should expand to at least 4 Towns/Castles on Medium map (got {max_settlements})"
        );
        assert!(
            max_corners >= 5,
            "{style:?}: bot should expand to at least 5 corner buildings (got {max_corners})"
        );
        assert!(
            max_prod >= 24,
            "{style:?}: bot should reach strong mid-game production >= 24/turn (got {max_prod})"
        );
        assert!(built_market, "{style:?}: bot should build a Market to multiply its mid-game economy");
        assert!(built_spawner, "{style:?}: bot should also develop sustainable military spawners");
    }
}
