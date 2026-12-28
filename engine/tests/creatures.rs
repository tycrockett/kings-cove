use kings_cove_engine::{
    Action, Building, BuildingKind, EarthCrack, Event, Faction, Game, MageBranch, MageSpellTarget, Phase,
    PlayerColor, PlayerId, Road, Robber, RobberId, RobberKind, RuleError, Season, Spell, SpiderWeb, Target, TeamId,
    TileId, Unit, UnitId, UnitKind, balance, board::Board,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);

fn test_game_with_factions(f0: Faction, f1: Faction) -> Game {
    let mut g = Game::with_board_teams_colors_and_factions(
        &["Alice".into(), "Bob".into()],
        &[TeamId(1), TeamId(2)],
        &[PlayerColor::Red, PlayerColor::Blue],
        &[f0, f1],
        Board::hexagon(2),
    );
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.robbers_quiet_until = 999;
    g.fixed_items = true;
    // Place two rival settlements on opposite edges of the hex board so midfield is well-defined.
    let v0 = g.board.tile(TileId(0)).vertices[0];
    let last_tile = TileId((g.board.tiles.len() - 1) as u16);
    let v1 = g.board.tile(last_tile).vertices[3];
    g.buildings[v0.index()] = Some(Building::new(P0, BuildingKind::Town));
    g.buildings[v1.index()] = Some(Building::new(P1, BuildingKind::Town));
    g.players[P0.index()].resources = balance::res_mana(20, 20, 20, 20, 20);
    g.players[P1.index()].resources = balance::res_mana(20, 20, 20, 20, 20);
    g
}

fn place_ready_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(id, owner, kind, tile);
    u.ap = u.base_max_ap();
    u.action_ready = true;
    g.units.push(u);
    id
}

#[test]
fn spiders_only_spawn_in_autumn_and_stone_giants_only_spawn_in_summer() {
    let mut rng = kings_cove_engine::Rng::new(42);
    for season in [Season::Spring, Season::Summer, Season::Winter] {
        let mut g = test_game_with_factions(Faction::Human, Faction::Human);
        g.robbers_quiet_until = 0;
        g.set_season(season, 50);
        for _ in 0..12 {
            g.end_round(&mut rng);
            g.round += 1;
        }
        assert!(
            !g.robbers.iter().any(|r| r.kind == RobberKind::Spider),
            "Spiders must not spawn in {season:?}"
        );
    }

    let mut g_autumn = test_game_with_factions(Faction::Human, Faction::Human);
    g_autumn.robbers_quiet_until = 0;
    g_autumn.set_season(Season::Autumn, 50);
    for _ in 0..10 {
        g_autumn.end_round(&mut rng);
        g_autumn.round += 1;
    }
    assert!(
        g_autumn.robbers.iter().any(|r| r.kind == RobberKind::Spider),
        "A Spider should spawn during Autumn"
    );
    assert!(
        !g_autumn.robbers.iter().any(|r| r.kind == RobberKind::StoneGiant),
        "Stone Giants must not spawn during Autumn"
    );

    for season in [Season::Spring, Season::Autumn, Season::Winter] {
        let mut g = test_game_with_factions(Faction::Human, Faction::Human);
        g.robbers_quiet_until = 0;
        g.set_season(season, 50);
        for _ in 0..12 {
            g.end_round(&mut rng);
            g.round += 1;
        }
        assert!(
            !g.robbers.iter().any(|r| r.kind == RobberKind::StoneGiant),
            "Stone Giants must not spawn in {season:?}"
        );
    }

    let mut g_summer = test_game_with_factions(Faction::Human, Faction::Human);
    g_summer.robbers_quiet_until = 0;
    g_summer.set_season(Season::Summer, 50);
    for _ in 0..10 {
        g_summer.end_round(&mut rng);
        g_summer.round += 1;
    }
    assert!(
        g_summer.robbers.iter().any(|r| r.kind == RobberKind::StoneGiant),
        "A Stone Giant should spawn during Summer"
    );
}

#[test]
fn spider_and_stone_giant_do_not_block_tile_production() {
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    let t = TileId(0);
    assert!(!g.is_tile_harvest_blocked(t));

    g.robbers.push(Robber::new(RobberId(10), RobberKind::Spider, t, 10));
    assert!(!g.is_tile_harvest_blocked(t), "Spider must not block tile harvest production");

    g.robbers.clear();
    g.robbers.push(Robber::new(RobberId(11), RobberKind::StoneGiant, t, 10));
    assert!(!g.is_tile_harvest_blocked(t), "Stone Giant must not block tile harvest production");

    g.robbers.clear();
    g.robbers.push(Robber::bandit(RobberId(12), t));
    assert!(g.is_tile_harvest_blocked(t), "Bandit must still block tile harvest production");
}

#[test]
fn spider_roams_and_spins_web_between_players() {
    let mut rng = kings_cove_engine::Rng::new(7);
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    g.set_season(Season::Autumn, 50);
    let center = TileId(9); // center of radius-2 hexagon
    g.robbers.push(Robber::new(RobberId(100), RobberKind::Spider, center, 2));

    for _ in 0..6 {
        g.end_round(&mut rng);
        g.round += 1;
        if !g.spider_webs.is_empty() {
            break;
        }
    }
    assert!(!g.spider_webs.is_empty(), "Spider should spin a web after roaming");
    let web = g.spider_webs[0];
    assert_eq!(web.hp, balance::SPIDER_WEB_HP);
    assert!(g.robber_at(web.tile).is_none(), "Spider should step off the webbed tile after spinning");
}

#[test]
fn spider_web_stops_movement_cocoons_for_two_turns_and_grants_stasis() {
    let mut rng = kings_cove_engine::Rng::new(99);
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    let center = TileId(9);
    let nbs = g.board.tile(center).neighbors.clone();
    let start = nbs[0];
    let beyond = g
        .board
        .tile(center)
        .neighbors
        .iter()
        .copied()
        .find(|&t| {
            t != start
                && !g.board.are_adjacent(start, t)
                && g.board
                    .tile(start)
                    .neighbors
                    .iter()
                    .filter(|&&nb| g.board.are_adjacent(nb, t))
                    .count()
                    == 1
        })
        .unwrap();

    // Place a 10 HP spider web on center.
    g.spider_webs.push(SpiderWeb { tile: center, hp: balance::SPIDER_WEB_HP, last_round: 10 });

    // Scout with 2 AP: moving onto center must stop immediately, and cannot pass through center to `beyond` in 2 steps.
    let scout = place_ready_unit(&mut g, P0, UnitKind::Scout, start);
    if let Some(u) = g.units.iter_mut().find(|u| u.id == scout) {
        u.ap = 2;
    }
    let reachable = g.move_targets(P0, scout);
    assert!(reachable.contains(&center), "Scout can step onto a webbed tile");
    assert!(!reachable.contains(&beyond), "Unit cannot pass through a webbed tile without stopping");

    g.apply(P0, Action::MoveUnit { unit: scout, to: center }, &mut rng).unwrap();
    assert!(g.spider_web_at(center).is_none(), "Ambient web should be consumed into cocoon");
    let u = g.unit(scout).unwrap();
    assert_eq!(u.webbed_turns, balance::SPIDER_WEB_STUCK_TURNS);
    assert_eq!(u.ap, 0);
    assert!(!u.action_ready);

    // Stuck unit cannot move.
    assert_eq!(g.can_move(P0, scout, start), Err(RuleError::UnitWebbed));

    // Enemy Knight adjacent to the cocooned Scout CANNOT attack it!
    let enemy_knight = place_ready_unit(&mut g, P1, UnitKind::Knight, nbs[1]);
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P1);
    assert_eq!(g.can_attack(P1, enemy_knight, Target::Unit(scout)), Err(RuleError::UnitWebbed));

    // Turn 1 after capture (P0's next turn): still cocooned (webbed_turns drops 2 -> 1, AP = 0, cannot act).
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P0);
    let u = g.unit(scout).unwrap();
    assert_eq!(u.webbed_turns, 1);
    assert_eq!(u.ap, 0);
    assert!(!u.action_ready);
    assert_eq!(g.can_move(P0, scout, start), Err(RuleError::UnitWebbed));

    // Still untargetable on P1's turn while webbed_turns == 1.
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.can_attack(P1, enemy_knight, Target::Unit(scout)), Err(RuleError::UnitWebbed));

    // Turn 2 after capture (P0's turn): freed!
    g.apply(P1, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P0);
    let u = g.unit(scout).unwrap();
    assert_eq!(u.webbed_turns, 0);
    assert!(u.ap > 0 && u.action_ready);
    assert!(g.can_move(P0, scout, start).is_ok());
}

#[test]
fn empty_spider_web_can_be_damaged_by_attacks_and_spells() {
    let mut rng = kings_cove_engine::Rng::new(11);
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    let center = TileId(9);
    let nbs = g.board.tile(center).neighbors.clone();
    g.spider_webs.push(SpiderWeb { tile: center, hp: balance::SPIDER_WEB_HP, last_round: 10 });

    let knight = place_ready_unit(&mut g, P0, UnitKind::Knight, nbs[0]);
    let mage = place_ready_unit(&mut g, P0, UnitKind::Mage, nbs[1]);
    if let Some(m) = g.units.iter_mut().find(|u| u.id == mage) {
        m.mage_branch = Some(MageBranch::Battlemage);
        m.level = 3;
    }

    assert!(g.attack_targets(P0, knight).contains(&Target::SpiderWeb(center)));
    g.apply(P0, Action::Attack { unit: knight, target: Target::SpiderWeb(center) }, &mut rng).unwrap();
    assert_eq!(g.spider_web_at(center).unwrap().hp, balance::SPIDER_WEB_HP - 2);

    // Mage Shatter damages the web as well.
    g.apply(
        P0,
        Action::CastMageSpell { unit: mage, spell: Spell::Shatter, target: MageSpellTarget::Tile(center) },
        &mut rng,
    )
    .unwrap();
    assert_eq!(
        g.spider_web_at(center).unwrap().hp,
        balance::SPIDER_WEB_HP - 2 - balance::SHATTER_DAMAGE
    );
}

#[test]
fn stone_giant_stomps_crack_blocking_movement_melee_and_roads_then_heals_gradually() {
    let mut rng = kings_cove_engine::Rng::new(23);
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    g.set_season(Season::Summer, 50);
    let center = TileId(9);

    // Put a Stone Giant near center with stomp ready.
    g.robbers.push(Robber::new(RobberId(200), RobberKind::StoneGiant, center, 1));
    for _ in 0..4 {
        g.end_round(&mut rng);
        g.round += 1;
        if !g.earth_cracks.is_empty() {
            break;
        }
    }
    assert!(!g.earth_cracks.is_empty(), "Stone Giant should stomp and create an EarthCrack");
    let crack = g.earth_cracks[0].clone();
    assert!(
        (balance::EARTH_CRACK_MIN_EDGES..=balance::EARTH_CRACK_MAX_EDGES).contains(&crack.edges.len()),
        "Crack must span {}..={} edges, got {}",
        balance::EARTH_CRACK_MIN_EDGES,
        balance::EARTH_CRACK_MAX_EDGES,
        crack.edges.len()
    );
    // Verify no cracked edge holds a road or touches a building.
    for &e in &crack.edges {
        assert!(g.road(e).is_none());
        assert!(g.board.edge(e).vertices.iter().all(|&v| g.building(v).is_none()));
    }

    // Remove the Stone Giant so tiles on both sides of the first cracked edge are clean to test.
    g.robbers.clear();
    let e0 = crack.edges[0];
    let tiles = g.board.edge(e0).tiles.clone();
    assert_eq!(tiles.len(), 2);
    let (ta, tb) = (tiles[0], tiles[1]);

    // Movement across cracked edge cannot happen in 1 step (must detour or be blocked at 1 AP).
    let knight = place_ready_unit(&mut g, P0, UnitKind::Knight, ta);
    if let Some(u) = g.units.iter_mut().find(|u| u.id == knight) {
        u.ap = 1;
    }
    assert_eq!(g.can_move(P0, knight, tb), Err(RuleError::NotAdjacent));

    // Melee attacks across a crack are blocked, while ranged attacks (Archer) shoot over it!
    let enemy = place_ready_unit(&mut g, P1, UnitKind::Knight, tb);
    assert_eq!(g.can_attack(P0, knight, Target::Unit(enemy)), Err(RuleError::NotAdjacent));
    let archer = place_ready_unit(&mut g, P0, UnitKind::Archer, ta);
    assert!(g.can_attack(P0, archer, Target::Unit(enemy)).is_ok());

    // Building a road on a cracked edge is blocked (even if connected).
    let v_conn = g.board.edge(e0).vertices[0];
    let other_edge = g.board.vertex(v_conn).edges.iter().copied().find(|&e| e != e0).unwrap();
    g.roads[other_edge.index()] = Some(Road { owner: P0, hp: balance::ROAD_HP });
    let other_v = {
        let [a, b] = g.board.edge(other_edge).vertices;
        if a == v_conn { b } else { a }
    };
    g.buildings[other_v.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    assert_eq!(g.can_build_road(P0, e0), Err(RuleError::EdgeCracked));

    // Gradual auto-repair: each round decrements rounds_remaining until sealed.
    let initial_rem = g.earth_cracks[0].rounds_remaining;
    assert_eq!(initial_rem, balance::EARTH_CRACK_DURATION_ROUNDS);
    for step in 1..initial_rem {
        g.end_round(&mut rng);
        g.round += 1;
        assert_eq!(g.earth_cracks[0].rounds_remaining, initial_rem - step);
        assert!(g.edge_crack_openness(e0) < 1.0 && g.edge_crack_openness(e0) > 0.0);
    }
    // Final round seals the crack completely.
    g.end_round(&mut rng);
    g.round += 1;
    assert!(g.earth_cracks.is_empty());
    assert_eq!(g.edge_crack_openness(e0), 0.0);
    assert!(g.can_attack(P0, knight, Target::Unit(enemy)).is_ok());
}

#[test]
fn lure_and_press_gang_work_on_spiders_but_not_stone_giants() {
    let mut rng = kings_cove_engine::Rng::new(55);
    let mut g = test_game_with_factions(Faction::Human, Faction::Undead);
    let t_spider = TileId(8);
    let t_giant = TileId(9);
    let t_dest = TileId(10);

    g.robbers.push(Robber::new(RobberId(301), RobberKind::Spider, t_spider, 10));
    g.robbers.push(Robber::new(RobberId(302), RobberKind::StoneGiant, t_giant, 10));

    // Human Lure: fails on Stone Giant, succeeds on Spider.
    assert_eq!(g.can_cast(P0, Spell::Lure, &[t_giant, t_dest]), Err(RuleError::SpellTarget));
    assert!(g.can_cast(P0, Spell::Lure, &[t_spider, t_dest]).is_ok());
    g.apply(P0, Action::CastSpell { spell: Spell::Lure, tiles: vec![t_spider, t_dest] }, &mut rng).unwrap();
    assert_eq!(g.robber(RobberId(301)).unwrap().tile, t_dest);

    // Undead Press-Gang: fails on Stone Giant, succeeds on Spider.
    g.apply(P0, Action::EndTurn, &mut rng).unwrap();
    assert_eq!(g.current, P1);
    assert_eq!(g.can_cast(P1, Spell::PressGang, &[t_giant]), Err(RuleError::SpellTarget));
    assert!(g.can_cast(P1, Spell::PressGang, &[t_dest]).is_ok());
    g.apply(P1, Action::CastSpell { spell: Spell::PressGang, tiles: vec![t_dest] }, &mut rng).unwrap();
    assert!(g.robber(RobberId(301)).is_none());
    assert!(g.units_at(t_dest).any(|u| u.owner == P1 && u.kind == UnitKind::Skeleton));
}

#[test]
fn spider_and_stone_giant_kill_bounties_and_serde_roundtrip() {
    let mut rng = kings_cove_engine::Rng::new(77);
    let mut g = test_game_with_factions(Faction::Human, Faction::Human);
    let center = TileId(9);
    let nbs = g.board.tile(center).neighbors.clone();

    let spider_id = RobberId(401);
    let giant_id = RobberId(402);
    let mut sp = Robber::new(spider_id, RobberKind::Spider, nbs[0], 10);
    sp.hp = 2;
    let mut sg = Robber::new(giant_id, RobberKind::StoneGiant, nbs[1], 10);
    sg.hp = 2;
    g.robbers.push(sp);
    g.robbers.push(sg);
    g.spider_webs.push(SpiderWeb { tile: nbs[2], hp: 10, last_round: 5 });
    g.earth_cracks.push(EarthCrack {
        id: 900,
        edges: vec![g.shared_edge(center, nbs[3]).unwrap()],
        created_round: 1,
        total_rounds: 5,
        rounds_remaining: 4,
    });

    // Serde roundtrip.
    let json = serde_json::to_string(&g).unwrap();
    let decoded: Game = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.robbers, g.robbers);
    assert_eq!(decoded.spider_webs, g.spider_webs);
    assert_eq!(decoded.earth_cracks, g.earth_cracks);

    // Kill Spider -> SPIDER_BOUNTY; Kill Stone Giant -> STONE_GIANT_BOUNTY (no BonePile for Stone Giant).
    let k1 = place_ready_unit(&mut g, P0, UnitKind::Knight, center);
    let k2 = place_ready_unit(&mut g, P0, UnitKind::Knight, center);
    let before = g.players[P0.index()].resources;
    g.apply(P0, Action::Attack { unit: k1, target: Target::Robber(spider_id) }, &mut rng).unwrap();
    let after_spider = g.players[P0.index()].resources;
    let mut expected = before;
    expected.add(&balance::SPIDER_BOUNTY);
    assert_eq!(after_spider, expected);

    g.apply(P0, Action::Attack { unit: k2, target: Target::Robber(giant_id) }, &mut rng).unwrap();
    let after_giant = g.players[P0.index()].resources;
    expected.add(&balance::STONE_GIANT_BOUNTY);
    assert_eq!(after_giant, expected);
    assert!(g.bone_pile_at(nbs[1]).is_none(), "Stone Giant should not drop a Bone Pile");
    assert!(g.events.iter().any(|e| matches!(e.event, Event::RobberKilled { robber, .. } if robber == giant_id)));
}
