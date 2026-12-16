//! UI tests for Spectator mode setting (on by default) and live opponent follow.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, Rng, Team, TileId, Unit, UnitId, UnitKind,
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
        teams: vec![Team::Red, Team::Blue],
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
    app.wait_for("Spectator").unwrap();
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
        teams: vec![Team::Red, Team::Blue, Team::White],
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
