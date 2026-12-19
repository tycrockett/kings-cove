//! Integration tests for switching devices via the in-game menu and home screen.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{Game, PlayerId, Rng, balance::Settings};
use kings_cove_protocol::{ErrorBody, Handoff, MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn json_err(status: u16, error: &str) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = status;
    r.body = serde_json::to_vec(&ErrorBody { error: error.to_owned() }).unwrap();
    r
}

fn match_view(version: u64, seat: PlayerId) -> MatchView {
    let mut rng = Rng::new(42);
    let game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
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

#[test]
fn in_game_menu_switch_device_shows_code_and_signs_out_when_moved() {
    let session = Session { code: "ABCD".into(), token: "tok1".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    let mut moved_poll = json_err(404, "Moved to another device");
    moved_poll.delay = Duration::from_secs(5);
    let network = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok1&since=0".to_owned(), json_ok(&match_view(1, PlayerId(0)))),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok1&since=1".to_owned(), moved_poll),
        ("POST http://127.0.0.1:8787/handoff".to_owned(), json_ok(&Handoff { code: "K7M9P2".into(), expires_in: 300 })),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();

    // Open the in-game menu and request a switch code.
    app.press("Menu").unwrap();
    app.wait_for("Switch device").unwrap();
    app.press("Switch device").unwrap();
    app.wait_for("K7M9P2").unwrap();
    app.wait_for("Share switch link").unwrap();
    app.wait_for("Works once · expires in 5 minutes").unwrap();

    // Once the new device claims the seat, the old device signs out back to home.
    app.fast_forward(Duration::from_secs(5)).unwrap();
    app.wait_for("Join Game").unwrap();
    app.wait_for("Moved to another device").unwrap();
}

#[test]
fn home_screen_resumes_match_with_switch_code() {
    let claimed = Session { code: "ABCD".into(), token: "tok2".into(), seat: PlayerId(1) };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/claim".to_owned(), json_ok(&claimed)),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok2&since=0".to_owned(), json_ok(&match_view(2, PlayerId(1)))),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Resume Game").unwrap();

    app.press("Resume Game").unwrap();
    app.wait_for("Enter the switch code from your other device.").unwrap();
    app.type_text("SWITCH CODE", "K7M9P2").unwrap();
    app.press("Resume").unwrap();
    app.wait_for("Alice is playing…").unwrap();
}

#[test]
fn opening_a_switch_link_automatically_claims_the_seat() {
    let claimed = Session { code: "ABCD".into(), token: "tok2".into(), seat: PlayerId(1) };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/claim".to_owned(), json_ok(&claimed)),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok2&since=0".to_owned(), json_ok(&match_view(2, PlayerId(1)))),
    ])));

    let mut app = Headless::start_at_page(cfg, "https://tycrockett.github.io/kings-cove/?resume=K7M9P2").unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice is playing…").unwrap();
}

#[test]
fn in_game_menu_refresh_closes_menu_and_resyncs() {
    let session = Session { code: "ABCD".into(), token: "tok1".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok1&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0))),
    )])));

    let mut app = Headless::start_at_page(cfg, "https://tycrockett.github.io/kings-cove/?_r=12345").unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();

    // Open menu, verify Refresh button is present, and press it.
    app.press("Menu").unwrap();
    app.wait_for("Refresh").unwrap();
    app.press("Refresh").unwrap();
    app.wait_for_gone("Refresh", Duration::from_secs(2)).unwrap();
    app.wait_for("Alice (you)").unwrap();
}
