//! Integration tests for lightweight contextual feedback (no mandatory turn
//! briefing modal), on-demand Economy Breakdown, conditional Mana disclosure,
//! production ring completion, item pickup & relic banking, spell flair,
//! combat, construction, and Market 2:1 trade animations.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Item, ItemKind, MageSpellTarget, Phase, PlayerId, Resource, Resources, Rng,
    Road, Spell, Target, TileBuilding, TileBuildingKind, Unit, UnitId, UnitKind,
    balance::{self, Settings},
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn match_view(version: u64, seat: PlayerId, game: Game) -> MatchView {
    MatchView {
        code: "ABCD".into(),
        version,
        seat,
        players: vec!["Alice".into(), "Bob".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
        tournament: None,
        activity: None,
    }
}

fn has_text_containing(app: &Headless, needle: &str) -> bool {
    app.screen().texts().iter().any(|t| t.contains(needle))
}

fn building(owner: PlayerId, kind: BuildingKind) -> Building {
    Building::new(owner, kind)
}

fn base_playing_game() -> Game {
    let mut rng = Rng::new(11);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 5;
    game.current = PlayerId(0);
    game.players[0].resources = Resources { wood: 9, stone: 4, food: 3, iron: 4, mana: 0 };
    game
}

#[test]
fn no_mandatory_turn_briefing_and_economy_breakdown_opens_on_demand() {
    let mut game = base_playing_game();
    // Place an active Castle so Mana is disclosed and net income > 0.
    let tile = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().clone();
    game.buildings[tile.vertices[0].index()] = Some(building(PlayerId(0), BuildingKind::City));
    game.players[0].resources.mana = 4;

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), game)),
    )])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    app.settle();

    // No blocking turn-briefing modal or dedicated economy screen appears on turn start.
    assert!(!has_text_containing(&app, "Turn Briefing"), "blocking turn briefing modal must be removed");
    assert!(!has_text_containing(&app, "Economy Breakdown"), "dedicated economy screen must not exist");
    assert!(!has_text_containing(&app, "Recurring consumption"), "resource breakdown stays closed until requested");

    // Tapping a resource card opens its lightweight contextual breakdown popover.
    app.press("res-wood").unwrap();
    app.wait_for("Wood").unwrap();
    assert!(has_text_containing(&app, "Reserves"), "reserves should be displayed");
    assert!(has_text_containing(&app, "Production"), "production section should be displayed");
    assert!(has_text_containing(&app, "Recurring consumption"), "consumption section should be displayed");
    assert!(has_text_containing(&app, "Net income"), "net income row should be displayed");

    // Tapping the Mana card switches directly to the Mana breakdown (passive +1 Mana/turn, cap 6 with 1 Castle).
    app.press("res-mana").unwrap();
    app.wait_for("Mana").unwrap();
    assert!(has_text_containing(&app, "Turn regen (cap 6)"), "Mana production source with cap should be shown");

    app.press("Close").unwrap();
    app.settle();
    assert!(!has_text_containing(&app, "Recurring consumption"), "popover should hide after Close");
    assert!(has_text_containing(&app, "End turn"), "End turn button should remain visible");
}

#[test]
fn ring_completion_relic_banking_hoard_ambush_and_mana_generation_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    let ring_tile = game
        .board
        .tiles
        .iter()
        .find(|t| !t.barren && game.structure_at(t.id).is_none() && game.robber_at(t.id).is_none())
        .expect("a clear tile")
        .clone();
    // Place 5 of 6 roads so building the final road completes the production ring.
    for &e in &ring_tile.edges[..5] {
        game.roads[e.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    }
    for (i, &v) in ring_tile.vertices.iter().enumerate() {
        let kind = if i == 0 { BuildingKind::Town } else { BuildingKind::Outpost };
        game.buildings[v.index()] = Some(building(PlayerId(0), kind));
    }
    game.players[0].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10, mana: 0 };

    let knight_tile = ring_tile.id;
    let mut neighbors = ring_tile.neighbors.iter().copied().filter(|&n| game.robber_at(n).is_none());
    let hoard_tile = neighbors.next().expect("neighbor for hoard");
    let relic_tile = neighbors.next().expect("neighbor for relic");
    let u1 = UnitId(100);
    let u2 = UnitId(101);
    let mut k1 = Unit::new(u1, PlayerId(0), UnitKind::Knight, knight_tile);
    k1.ap = 1;
    let u2_start = game
        .board
        .tile(relic_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != knight_tile && t != hoard_tile && game.robber_at(t).is_none())
        .expect("start tile for u2");
    let mut k2 = Unit::new(u2, PlayerId(0), UnitKind::Villager, u2_start);
    k2.ap = 1;
    game.units.push(k1);
    game.units.push(k2);
    game.items.clear();
    game.items.push(Item { tile: hoard_tile, kind: Some(ItemKind::Hoard), revealed: false, count: 1, last_round: 9 });
    // Mana Crystal on a tile touching Alice's ring buildings grants Mana on pickup!
    game.items.push(Item { tile: relic_tile, kind: Some(ItemKind::ManaCrystal), revealed: true, count: 1, last_round: 9 });

    let before = game.clone();
    let mut after_ring = before.clone();
    let mut rng = Rng::new(42);
    after_ring.apply(PlayerId(0), Action::BuildRoad(ring_tile.edges[5]), &mut rng).unwrap();
    after_ring.apply(PlayerId(0), Action::UpgradeCity(ring_tile.vertices[0]), &mut rng).unwrap();

    let mut after_hoard = after_ring.clone();
    after_hoard.apply(PlayerId(0), Action::MoveUnit { unit: u1, to: hoard_tile }, &mut rng).unwrap();

    let mut after_crystal = after_hoard.clone();
    let mana_before = after_crystal.players[0].resources.mana;
    after_crystal.apply(PlayerId(0), Action::MoveUnit { unit: u2, to: relic_tile }, &mut rng).unwrap();
    assert_eq!(after_crystal.players[0].resources.mana, mana_before + kings_cove_engine::balance::MANA_CRYSTAL_FIND);

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));

    let mut p2 = json_ok(&match_view(2, PlayerId(0), after_ring));
    p2.delay = Duration::from_millis(200);
    let mut p3 = json_ok(&match_view(3, PlayerId(0), after_hoard));
    p3.delay = Duration::from_millis(2400);
    let mut p4 = json_ok(&match_view(4, PlayerId(0), after_crystal));
    p4.delay = Duration::from_millis(5800);

    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=2".to_owned(), p3),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=3".to_owned(), p4),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();

    for _ in 0..95 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "HUD should remain intact after all animations");
}

#[test]
fn spell_flair_combat_blockade_construction_and_market_trade_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    game.players[0].resources = Resources { wood: 12, stone: 12, food: 12, iron: 12, mana: 10 };
    game.players[0].scrolls.extend([Spell::Windfall, Spell::Lure]);
    let tile_a = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().id;
    let neighbor = game.board.tile(tile_a).neighbors[0];
    let tile_b = game.board.tile(tile_a).neighbors[1];
    let v0 = game.board.tile(tile_a).vertices[0];
    let e0 = game.board.tile(tile_a).edges[0];
    game.buildings[v0.index()] = Some(building(PlayerId(0), BuildingKind::City));
    game.roads[e0.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    let next_edge = game.board.tile(tile_a).edges[1];
    let k1 = UnitId(201);
    let k2 = UnitId(202);
    let m1 = UnitId(203);
    let mut u1 = Unit::new(k1, PlayerId(0), UnitKind::Knight, tile_a);
    u1.ap = 1;
    u1.action_ready = true;
    let u2 = Unit::new(k2, PlayerId(1), UnitKind::Knight, neighbor);
    let mut mage = Unit::new(m1, PlayerId(0), UnitKind::Mage, tile_b);
    mage.ap = 2;
    mage.action_ready = true;
    game.units.extend([u1, u2, mage]);
    game.tile_buildings[tile_b.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Arcanum));
    // Active Market on tile_a (Wood/Food/etc.) for 2:1 exchange.
    let market_res = game.board.tile(tile_a).resource;
    game.tile_buildings[tile_a.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Market));

    let before = game.clone();
    let mut rng = Rng::new(77);
    let mut after = before.clone();
    after.apply(PlayerId(0), Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    after
        .apply(
            PlayerId(0),
            Action::CastMageSpell { unit: m1, spell: Spell::HexWard, target: MageSpellTarget::Tile(tile_b) },
            &mut rng,
        )
        .unwrap();
    let robber_tile = after.robbers[0].tile;
    let lure_to = after.board.tile_ids().find(|&t| !after.occupied(t) && t != robber_tile).expect("lure target");
    after
        .apply(PlayerId(0), Action::CastSpell { spell: Spell::Lure, tiles: vec![robber_tile, lure_to] }, &mut rng)
        .unwrap();
    after.apply(PlayerId(0), Action::BuildRoad(next_edge), &mut rng).unwrap();
    after.apply(PlayerId(0), Action::Attack { unit: k1, target: Target::Unit(k2) }, &mut rng).unwrap();
    let get_res = if market_res == Resource::Wood { Resource::Stone } else { Resource::Wood };
    after.apply(PlayerId(0), Action::TradeAtMarket { tile: tile_a, get: get_res }, &mut rng).unwrap();

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    let mut p2 = json_ok(&match_view(2, PlayerId(0), after));
    p2.delay = Duration::from_millis(200);
    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    for _ in 0..35 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "HUD should remain intact after spell/combat/build animations");
}

#[test]
fn bot_turn_replay_syncs_hud_events_and_board_state_with_animations() {
    let mut game = base_playing_game();
    game.current = PlayerId(1);
    game.players[1].name = "Bot 1".into();

    // Find a chain of three adjacent tiles (t0 -> t1 -> t2) free of robbers/structures.
    let (t0, t1, t2) = game
        .board
        .tile_ids()
        .find_map(|a| {
            if game.occupied(a) || game.structure_at(a).is_some() {
                return None;
            }
            for &b in &game.board.tile(a).neighbors {
                if game.occupied(b) || game.structure_at(b).is_some() {
                    continue;
                }
                for &c in &game.board.tile(b).neighbors {
                    if c != a && !game.occupied(c) && game.structure_at(c).is_none() {
                        return Some((a, b, c));
                    }
                }
            }
            None
        })
        .expect("three connected free tiles");

    // Anchor both players with a town so nobody is eliminated during the test.
    let va = game.board.tile(t0).vertices[0];
    let vb = game.board.tile(t2).vertices[0];
    game.buildings[va.index()] = Some(building(PlayerId(1), BuildingKind::Town));
    game.buildings[vb.index()] = Some(building(PlayerId(0), BuildingKind::Town));

    let bot_k = UnitId(301);
    let alice_k = UnitId(302);
    let mut bk = Unit::new(bot_k, PlayerId(1), UnitKind::Knight, t0);
    bk.ap = 2;
    bk.action_ready = true;
    let ak = Unit::new(alice_k, PlayerId(0), UnitKind::Knight, t2);
    game.units.extend([bk, ak]);
    game.items.push(Item { tile: t1, kind: Some(ItemKind::Supplies), revealed: false, count: 1, last_round: 8 });

    let before = game.clone();
    let mut rng = Rng::new(99);
    let mut after = before.clone();
    after.apply(PlayerId(1), Action::MoveUnit { unit: bot_k, to: t1 }, &mut rng).unwrap();
    after.apply(PlayerId(1), Action::Attack { unit: bot_k, target: Target::Unit(alice_k) }, &mut rng).unwrap();
    after.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert!(!after.items.iter().any(|it| it.tile == t1), "bot collected the item on t1");
    assert_eq!(after.current, PlayerId(0), "turn passed back to Alice");

    let mut mv1 = match_view(1, PlayerId(0), before);
    mv1.players = vec!["Alice".into(), "Bot 1".into()];
    mv1.bots = vec![None, Some(kings_cove_engine::bot::Style::Balanced)];

    let mut mv2 = match_view(2, PlayerId(0), after);
    mv2.players = vec!["Alice".into(), "Bot 1".into()];
    mv2.bots = vec![None, Some(kings_cove_engine::bot::Style::Balanced)];

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    let mut p2 = json_ok(&mv2);
    p2.delay = Duration::from_secs(10);
    let network = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(), json_ok(&mv1)),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bot 1 is playing…").unwrap();

    // Deliver the bot's completed turn at t = +10.1s.
    clock.advance_to(clock.now() + Duration::from_millis(10_100));
    app.fast_forward(Duration::ZERO).unwrap();

    // Immediately after the turn arrives, replay is still playing Bot 1's moves:
    // Alice's turn button must NOT have snapped in yet, nor should the event strip
    // have already spoiled "Alice's turn".
    assert!(has_text_containing(&app, "Bot 1 is playing"), "bot turn should still be replaying at start");
    assert!(!has_text_containing(&app, "End turn"), "End turn should wait for bot replay to finish");
    assert!(
        !has_text_containing(&app, "Alice's turn"),
        "HUD strip should not spoil end-of-turn events before animations finish"
    );

    // Step through the replay timeline until it finishes and hands the turn to Alice.
    for _ in 0..80 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "Alice's turn should activate once replay completes");
}

#[test]
fn tiny_swords_arrow_volley_siege_melee_mage_casts_and_repair_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 700;
    game.players[0].resources = Resources { wood: 12, stone: 12, food: 12, iron: 12, mana: 20 };

    // Pick a cluster of non-barren, robber-free tiles.
    let tiles: Vec<_> = game
        .board
        .tiles
        .iter()
        .filter(|t| !t.barren && game.robber_at(t.id).is_none())
        .map(|t| t.id)
        .collect();
    let t_center = tiles[0];
    let n0 = game.board.tile(t_center).neighbors[0];
    let n1 = game.board.tile(t_center).neighbors[1];
    let n2 = game.board.tile(t_center).neighbors[2];
    let far_tile = game
        .board
        .tile(n0)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != t_center && t != n1 && t != n2 && game.robber_at(t).is_none())
        .expect("range-2 tile for archer");
    let enemy_v = game.board.tile(n1).vertices[0];
    let enemy_anchor_v = game.board.tile(far_tile).vertices[0];
    let ally_v = game.board.tile(n2).vertices[0];

    // Enemy outpost to besiege, a second enemy town so player 1 isn't eliminated, and a damaged friendly town to repair.
    game.buildings[enemy_v.index()] = Some(building(PlayerId(1), BuildingKind::Outpost));
    if enemy_anchor_v != enemy_v && enemy_anchor_v != ally_v {
        game.buildings[enemy_anchor_v.index()] = Some(building(PlayerId(1), BuildingKind::Town));
    }
    let mut ally_b = building(PlayerId(0), BuildingKind::Town);
    ally_b.hp = 1;
    game.buildings[ally_v.index()] = Some(ally_b);

    // Promoted Lv2 Archer (twin arrow volley), Battering Ram, Wolf, Giant, Lv3 Battlemage, Lv3 Warden, Lv2 Summoner, Villager.
    let archer_id = UnitId(701);
    let mut archer = Unit::new(archer_id, PlayerId(0), UnitKind::Archer, t_center);
    archer.level = 2;
    archer.action_ready = true;

    let ram_id = UnitId(702);
    let mut ram = Unit::new(ram_id, PlayerId(0), UnitKind::BatteringRam, n1);
    ram.action_ready = true;

    let wolf_id = UnitId(703);
    let mut wolf = Unit::new(wolf_id, PlayerId(0), UnitKind::Wolf, n0);
    wolf.action_ready = true;

    let mage_battle_id = UnitId(704);
    let mut mage_battle = Unit::new(mage_battle_id, PlayerId(0), UnitKind::Mage, n0);
    mage_battle.level = 3;
    mage_battle.mage_branch = Some(kings_cove_engine::MageBranch::Battlemage);
    mage_battle.action_ready = true;

    let mage_ward_id = UnitId(705);
    let mut mage_ward = Unit::new(mage_ward_id, PlayerId(0), UnitKind::Mage, t_center);
    mage_ward.level = 3;
    mage_ward.mage_branch = Some(kings_cove_engine::MageBranch::Warden);
    mage_ward.action_ready = true;

    let mage_sum_id = UnitId(706);
    let mut mage_sum = Unit::new(mage_sum_id, PlayerId(0), UnitKind::Mage, n2);
    mage_sum.level = 2;
    mage_sum.mage_branch = Some(kings_cove_engine::MageBranch::Summoner);
    mage_sum.action_ready = true;

    let villager_id = UnitId(707);
    let mut villager = Unit::new(villager_id, PlayerId(0), UnitKind::Villager, n2);
    villager.action_ready = true;

    let enemy_k_id = UnitId(708);
    let mut enemy_k = Unit::new(enemy_k_id, PlayerId(1), UnitKind::Giant, far_tile);
    enemy_k.hp = 10;

    // Make wounded friendly knight on n0 for Mend.
    let wounded_id = UnitId(709);
    let mut wounded = Unit::new(wounded_id, PlayerId(0), UnitKind::Knight, n0);
    wounded.hp = 1;

    game.units.extend([archer, ram, wolf, mage_battle, mage_ward, mage_sum, villager, enemy_k, wounded]);

    let before = game.clone();
    let mut after = before.clone();
    let mut rng = Rng::new(123);
    // 1. Promoted Lv2 Archer fires twin parabolic arrows at range 2!
    after.apply(PlayerId(0), Action::Attack { unit: archer_id, target: Target::Unit(enemy_k_id) }, &mut rng).unwrap();
    // 2. Battering Ram smashes enemy corner outpost!
    after.apply(PlayerId(0), Action::Attack { unit: ram_id, target: Target::Building(enemy_v) }, &mut rng).unwrap();
    // 3. Wolf pounces & claw-slashes enemy Giant!
    after.apply(PlayerId(0), Action::Attack { unit: wolf_id, target: Target::Unit(enemy_k_id) }, &mut rng).unwrap();
    // 4. Battlemage casts Bolt from staff to enemy Giant!
    after
        .apply(
            PlayerId(0),
            Action::CastMageSpell { unit: mage_battle_id, spell: Spell::Bolt, target: MageSpellTarget::Tile(far_tile) },
            &mut rng,
        )
        .unwrap();
    // 5. Warden Mage casts Mend on wounded ally!
    after
        .apply(
            PlayerId(0),
            Action::CastMageSpell { unit: mage_ward_id, spell: Spell::Mend, target: MageSpellTarget::Tile(n0) },
            &mut rng,
        )
        .unwrap();
    // 6. Summoner Mage conjures a Wolf on an empty neighbor!
    if let Some(empty_n) = after
        .board
        .tile(n2)
        .neighbors
        .iter()
        .copied()
        .find(|&t| !after.occupied(t) && after.robber_at(t).is_none())
    {
        after
            .apply(
                PlayerId(0),
                Action::CastMageSpell {
                    unit: mage_sum_id,
                    spell: Spell::SummonWolf,
                    target: MageSpellTarget::Tile(empty_n),
                },
                &mut rng,
            )
            .unwrap();
    }
    // 7. Villager repairs the damaged Town!
    after
        .apply(
            PlayerId(0),
            Action::Repair { unit: villager_id, target: kings_cove_engine::RepairTarget::Building(ally_v) },
            &mut rng,
        )
        .unwrap();

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    let mut p2 = json_ok(&match_view(2, PlayerId(0), after));
    p2.delay = Duration::from_millis(150);
    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    // Step finely across every phase (windup, flight, slash, impact, wobble, fade).
    for _ in 0..45 {
        clock.advance_to(clock.now() + Duration::from_millis(50));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(
        has_text_containing(&app, "End turn"),
        "HUD and board should remain intact after all combat, arrow, magic, and repair animations"
    );
}
