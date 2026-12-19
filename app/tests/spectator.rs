//! UI tests for Spectator mode setting (on by default) and live opponent follow.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, Rng, TeamId, TileId, Unit, UnitId, UnitKind,
    balance::Settings,
};
use kings_cove_protocol::{ActivityKind, MatchView, Session, TurnActivity};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse, StubRoute};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

#[test]
fn spectator_setting_defaults_on_and_renders_remote_activity_cleanly() {
    let mut rng = Rng::new(55);
    let mut g = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = PlayerId(1);
    let tile = TileId(0);
    let v0 = g.board.tile(tile).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    let v1 = g.board.tile(TileId(g.board.tiles.len() as u16 - 1)).vertices[0];
    g.buildings[v1.index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    let uid = UnitId(42);
    let mut knight = Unit::new(uid, PlayerId(1), UnitKind::Knight, tile);
    knight.ap = 2;
    knight.action_ready = true;
    g.units.push(knight);

    let mv = MatchView {
        code: "SPEC1".into(),
        version: 2,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into()],
        teams: vec![TeamId(1), TeamId(2)],
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(g),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
        tournament: None,
        activity: Some(TurnActivity {
            seat: PlayerId(1),
            seq: 1,
            focus: Some(tile),
            kind: ActivityKind::Unit(uid),
        }),
    };

    let sess = Session { code: "SPEC1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let mut hold_poll = json_ok(&mv);
    hold_poll.delay = Duration::from_secs(30);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=SPEC1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv))),
        ("http://127.0.0.1:8787/poll?code=SPEC1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bob is playing…").unwrap();
    // Spectator mode defaults to On and automatically pans camera focus to Bob's selected unit tile.
    app.wait_for("Recenter").unwrap();
    app.settle();

    // Open the in-game menu and verify the Spectator setting is present.
    app.press("Menu").unwrap();
    app.wait_for("Spectator mode").unwrap();
    app.wait_for("Follow other players' turns & slow bot moves").unwrap();
}

fn has_text(app: &Headless, needle: &str) -> bool {
    app.screen().texts().contains(&needle)
}

#[test]
fn end_turn_spawns_then_recenters_after_beat_and_resumes_spectator_follow() {
    let mut rng = Rng::new(77);
    let mut before = Game::new(&["Alice".into(), "Bob".into(), "Charlie".into()], &Settings::default(), &mut rng);
    before.phase = Phase::Playing;
    before.round = 3;
    before.current = PlayerId(1); // Bob's turn
    // Place one Town per player so nobody is eliminated and Bob spawns a Villager on EndTurn.
    let n_tiles = before.board.tiles.len() as u16;
    let t_alice = TileId(0);
    let t_bob = TileId(n_tiles / 2);
    let t_charlie = TileId(n_tiles - 1);
    before.buildings[before.board.tile(t_alice).vertices[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    before.buildings[before.board.tile(t_bob).vertices[0].index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    before.buildings[before.board.tile(t_charlie).vertices[0].index()] =
        Some(Building::new(PlayerId(2), BuildingKind::Town));
    // Give Charlie a unit so Charlie can broadcast live activity once his turn starts.
    let charlie_uid = UnitId(88);
    let mut cu = Unit::new(charlie_uid, PlayerId(2), UnitKind::Knight, t_charlie);
    cu.ap = 2;
    cu.action_ready = true;
    before.units.push(cu);

    let mut after = before.clone();
    after.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(after.current, PlayerId(2), "turn should pass from Bob to Charlie");
    assert!(
        after.events.iter().any(|e| matches!(e.event, kings_cove_engine::Event::UnitSpawned { owner, .. } if owner == PlayerId(1))),
        "Bob's Town should spawn a unit at end of turn"
    );

    let mv1 = MatchView {
        code: "SPEC2".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into(), "Charlie".into()],
        teams: vec![TeamId(1), TeamId(2), TeamId(3)],
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(before),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None, None],
        can_undo: false,
        tournament: None,
        activity: None,
    };
    let mv2 = MatchView {
        version: 2,
        game: Some(after),
        // Charlie taps his Knight immediately as his turn starts; Spectator mode
        // must hold off until Bob's end-turn spawn + beat + recenter + banner finish,
        // then automatically resume and pan to Charlie's Knight.
        activity: Some(TurnActivity {
            seat: PlayerId(2),
            seq: 1,
            focus: Some(t_charlie),
            kind: ActivityKind::Unit(charlie_uid),
        }),
        ..mv1.clone()
    };

    let sess = Session { code: "SPEC2".into(), token: "tok0".into(), seat: PlayerId(0) };
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut poll2 = json_ok(&mv2);
    poll2.delay = Duration::from_secs(2);
    let mut hold = json_ok(&mv2);
    hold.delay = Duration::from_secs(60);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=SPEC2&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv1))),
        ("http://127.0.0.1:8787/poll?code=SPEC2&token=tok0&since=1".to_owned(), StubRoute::from(poll2)),
        ("http://127.0.0.1:8787/poll?code=SPEC2&token=tok0&since=*".to_owned(), StubRoute::from(hold)),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bob is playing…").unwrap();

    // 1. When Bob's EndTurn (UnitSpawned + TurnStarted(Charlie)) arrives, Spectator
    //    first pans to Bob's end-turn spawned unit.
    app.wait_for("Recenter").unwrap();
    assert!(has_text(&app, "Bob is playing…"), "Bob's end-turn spawn should still be playing before recenter");

    // 2. After the end-turn spawn finishes + a beat, the map recenters ("Recenter" disappears)
    //    even though Charlie (not Alice) is up next and already has live remote activity.
    app.wait_for_gone("Recenter", Duration::from_secs(5)).unwrap();

    // 3. Once Charlie's turn banner clears, deferred Spectator mode automatically resumes
    //    and focuses on Charlie's Knight ("Recenter" reappears).
    app.wait_for("Recenter").unwrap();
    assert!(has_text(&app, "Charlie is playing…"), "Charlie's turn should be active once Spectator resumes");
}

#[test]
fn last_player_end_turn_recenters_shows_end_of_round_ui_without_spectator_follow() {
    use kings_cove_engine::{Robber, RobberId, bot::Style};

    let mut rng = Rng::new(91);
    let mut before = Game::new(&["Alice".into(), "Bot 1".into()], &Settings::default(), &mut rng);
    before.phase = Phase::Playing;
    before.round = 3;
    before.current = PlayerId(1); // Bot 1 is the last player in the round.
    before.items.clear();
    before.robbers.clear();
    let n_tiles = before.board.tiles.len() as u16;
    let t_alice = TileId(0);
    let t_bot = TileId(n_tiles - 1);
    let bot_nb = before.board.tile(t_bot).neighbors[0];
    let t_robber = TileId(n_tiles / 2);
    before.buildings[before.board.tile(t_alice).vertices[0].index()] =
        Some(Building::new(PlayerId(0), BuildingKind::Town));
    before.buildings[before.board.tile(t_bot).vertices[0].index()] =
        Some(Building::new(PlayerId(1), BuildingKind::Town));
    let bot_uid = UnitId(61);
    let mut bk = Unit::new(bot_uid, PlayerId(1), UnitKind::Knight, t_bot);
    bk.ap = 2;
    bk.action_ready = true;
    before.units.push(bk);
    before.robbers.push(Robber { id: RobberId(70), tile: t_robber, hp: 3, frozen_through_round: 0 });

    let mut after = before.clone();
    after.apply(PlayerId(1), Action::MoveUnit { unit: bot_uid, to: bot_nb }, &mut rng).unwrap();
    after.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(after.current, PlayerId(0), "round should wrap back to Alice");
    assert_eq!(after.round, 4);
    assert!(
        after.events.iter().any(|e| matches!(e.event, kings_cove_engine::Event::ItemAppeared { .. })),
        "end of round should spawn at least one item"
    );
    assert!(
        after.events.iter().any(|e| matches!(e.event, kings_cove_engine::Event::RoundEnded { round: 3 })),
        "end of round should log RoundEnded"
    );

    let mv1 = MatchView {
        code: "EOR1".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bot 1".into()],
        teams: vec![TeamId(1), TeamId(2)],
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(before),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, Some(Style::Balanced)],
        can_undo: false,
        tournament: None,
        activity: None,
    };
    let mv2 = MatchView { version: 2, game: Some(after), ..mv1.clone() };

    let sess = Session { code: "EOR1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut poll2 = json_ok(&mv2);
    poll2.delay = Duration::from_secs(1);
    let mut hold = json_ok(&mv2);
    hold.delay = Duration::from_secs(60);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=EOR1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv1))),
        ("http://127.0.0.1:8787/poll?code=EOR1&token=tok0&since=1".to_owned(), StubRoute::from(poll2)),
        ("http://127.0.0.1:8787/poll?code=EOR1&token=tok0&since=*".to_owned(), StubRoute::from(hold)),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bot 1 is playing…").unwrap();

    // 1. Bot 1's move & end-turn spawn arrive: Spectator follows Bot 1 ("Recenter" appears).
    app.wait_for("Recenter").unwrap();
    assert!(has_text(&app, "Bot 1 is playing…"));

    // 2. After Bot 1's end-turn spawn + beat, camera recenters AND HUD transitions to "End of round…".
    app.wait_for("End of round…").unwrap();
    assert!(has_text(&app, "End of round"), "top active chip should indicate End of round");
    assert!(!has_text(&app, "Bot 1 is playing…"), "last bot should no longer appear active during end of round");
    assert!(
        !has_text(&app, "Recenter"),
        "camera should be recentered as End of round begins"
    );

    // 3. Step through the entire End-of-Round phase: Spectator must NOT pan ("Recenter" stays gone).
    let mut saw_eor_steps = 0;
    while has_text(&app, "End of round…") {
        saw_eor_steps += 1;
        assert!(
            !has_text(&app, "Recenter"),
            "end-of-round actions must not trigger Spectator camera follow (step {saw_eor_steps})"
        );
        clock.advance_to(clock.now() + Duration::from_millis(120));
        app.fast_forward(Duration::ZERO).unwrap();
        assert!(saw_eor_steps < 120, "End of round should finish cleanly");
    }
    assert!(saw_eor_steps >= 2, "End of round should remain visible across end-of-round animations");

    // 4. After End of round + Alice's Round 4 banner/harvest, Alice's turn activates.
    app.wait_for("End turn").unwrap();
}

#[test]
fn spectator_follows_multiple_bots_despite_noop_poll_when_turn_wraps_back_to_local_player() {
    use kings_cove_engine::bot::Style;
    use kings_cove_protocol::{Reaction, SentReaction};

    let mut rng = Rng::new(105);
    let mut before = Game::new(&["Alice".into(), "Bot 1".into(), "Bot 2".into()], &Settings::default(), &mut rng);
    before.phase = Phase::Playing;
    before.round = 3;
    before.current = PlayerId(0); // Alice's turn
    before.items.clear();
    let n_tiles = before.board.tiles.len() as u16;
    let t_alice = TileId(0);
    let t_bot1 = TileId(n_tiles / 2);
    let t_bot2 = TileId(n_tiles - 1);
    let bot1_nb = before.board.tile(t_bot1).neighbors[0];
    let bot2_nb = before.board.tile(t_bot2).neighbors[0];
    before.buildings[before.board.tile(t_alice).vertices[0].index()] =
        Some(Building::new(PlayerId(0), BuildingKind::Town));
    before.buildings[before.board.tile(t_bot1).vertices[0].index()] =
        Some(Building::new(PlayerId(1), BuildingKind::Town));
    before.buildings[before.board.tile(t_bot2).vertices[0].index()] =
        Some(Building::new(PlayerId(2), BuildingKind::Town));
    let u1 = UnitId(71);
    let u2 = UnitId(72);
    let mut k1 = Unit::new(u1, PlayerId(1), UnitKind::Knight, t_bot1);
    k1.ap = 2;
    k1.action_ready = true;
    let mut k2 = Unit::new(u2, PlayerId(2), UnitKind::Knight, t_bot2);
    k2.ap = 2;
    k2.action_ready = true;
    before.units.push(k1);
    before.units.push(k2);

    // Server resolves Alice EndTurn -> Bot 1 move + EndTurn -> Bot 2 move + EndTurn -> End of Round -> Alice Round 4.
    let mut after = before.clone();
    after.apply(PlayerId(0), Action::EndTurn, &mut rng).unwrap();
    after.apply(PlayerId(1), Action::MoveUnit { unit: u1, to: bot1_nb }, &mut rng).unwrap();
    after.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    after.apply(PlayerId(2), Action::MoveUnit { unit: u2, to: bot2_nb }, &mut rng).unwrap();
    after.apply(PlayerId(2), Action::EndTurn, &mut rng).unwrap();
    assert_eq!(after.current, PlayerId(0), "turn should wrap back to Alice");
    assert_eq!(after.round, 4);

    let mv1 = MatchView {
        code: "BOTS1".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bot 1".into(), "Bot 2".into()],
        teams: vec![TeamId(1), TeamId(2), TeamId(3)],
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(before),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, Some(Style::Balanced), Some(Style::Balanced)],
        can_undo: false,
        tournament: None,
        activity: None,
    };
    let mv2 = MatchView { version: 2, game: Some(after.clone()), ..mv1.clone() };
    // A no-op poll (e.g. a reaction or activity bump) arrives while Bot 1 is still replaying
    // and `mv.game.current == Alice`. This must NOT wipe the replay or cancel Spectator pans!
    let mv3 = MatchView {
        version: 3,
        reactions: vec![SentReaction { seq: 1, seat: PlayerId(1), reaction: Reaction::Wave }],
        ..mv2.clone()
    };

    let sess = Session { code: "BOTS1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    let mut poll2 = json_ok(&mv2);
    poll2.delay = Duration::from_millis(500);
    let mut poll3 = json_ok(&mv3);
    poll3.delay = Duration::from_millis(1200);
    let mut hold = json_ok(&mv3);
    hold.delay = Duration::from_secs(60);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv1))),
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=1".to_owned(), StubRoute::from(poll2)),
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=2".to_owned(), StubRoute::from(poll3)),
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=*".to_owned(), StubRoute::from(hold)),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();

    // 1. Bot 1's turn replays after Alice's end-turn spawn + recenter + banner,
    //    and Spectator zooms in to follow Bot 1's actions even after the no-op poll (v3) arrives!
    let mut saw_bot1_follow = false;
    let mut saw_recenter_between_bots = false;
    let mut saw_bot2_follow = false;
    let mut saw_eor_recentered = false;
    for _ in 0..320 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
        let bot1 = has_text(&app, "Bot 1 is playing…");
        let bot2 = has_text(&app, "Bot 2 is playing…");
        let eor = has_text(&app, "End of round…");
        let zoomed = has_text(&app, "Recenter");
        if bot1 && zoomed {
            saw_bot1_follow = true;
        }
        if saw_bot1_follow && !zoomed && !saw_bot2_follow && !eor {
            saw_recenter_between_bots = true;
        }
        if saw_recenter_between_bots && bot2 && zoomed {
            saw_bot2_follow = true;
        }
        if saw_bot2_follow && eor {
            assert!(!zoomed, "End of round must stay recentered without Spectator camera follow");
            saw_eor_recentered = true;
        }
        if saw_eor_recentered && has_text(&app, "End turn") {
            break;
        }
    }
    assert!(saw_bot1_follow, "Spectator should follow Bot 1's actions");
    assert!(saw_recenter_between_bots, "Camera should recenter between Bot 1 and Bot 2");
    assert!(saw_bot2_follow, "Spectator should resume and follow Bot 2 even after a mid-replay no-op poll");
    assert!(saw_eor_recentered, "End of round should appear recentered after Bot 2 finishes");
    assert!(has_text(&app, "End turn"), "Alice's turn should activate once replay finishes");
}
