//! UI tests for lobby team assignment (humans and bots) and team-color rendering.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kings_cove_engine::{PlayerId, Team, balance::Settings, bot::Style};
use kings_cove_protocol::{AddBotRequest, MatchView, Session, SetBotStyleRequest, SetTeamRequest};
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

fn lobby_view(version: u64, teams: Vec<Team>) -> MatchView {
    MatchView {
        code: "TEAM1".into(),
        version,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bot 1".into()],
        teams,
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, Some(Style::Balanced)],
        can_undo: false,
        tournament: None,
        activity: None,
    }
}

#[test]
fn lobby_lets_host_assign_bot_and_player_teams_and_blocks_single_team_start() {
    let sess = Session { code: "TEAM1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let state = Arc::new(Mutex::new(lobby_view(1, vec![Team::Red, Team::Blue])));
    let recorded: Arc<Mutex<Vec<SetTeamRequest>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_team = Arc::clone(&state);
    let rec_team = Arc::clone(&recorded);
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=TEAM1&token=tok0&since=0".to_owned(),
            StubRoute::from(json_ok(&*state.lock().unwrap())),
        ),
        ("http://127.0.0.1:8787/poll?code=TEAM1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/set-team".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: SetTeamRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_team.lock().unwrap().push(body.clone());
                let mut mv = st_team.lock().unwrap();
                let idx = body.seat.unwrap_or(PlayerId(0)).index();
                mv.teams[idx] = body.team;
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("TEAM1").unwrap();
    app.wait_for("Start with 2 players").unwrap();

    // Host assigns Bot 1 (seat 1) to Red (same team as Alice) -> Start warns at least 2 teams needed!
    app.press("id:team-1-red").unwrap();
    app.wait_for("Need at least 2 teams to start").unwrap();

    // Host reassigns Bot 1 to Purple -> 2 distinct teams again, Start button re-enables!
    app.press("id:team-1-purple").unwrap();
    app.wait_for("Start with 2 players").unwrap();

    let sent = recorded.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].seat, Some(PlayerId(1)));
    assert_eq!(sent[0].team, Team::Red);
    assert_eq!(sent[1].seat, Some(PlayerId(1)));
    assert_eq!(sent[1].team, Team::Purple);
}

#[test]
fn lobby_add_bot_button_and_inline_bot_difficulty_picker() {
    let sess = Session { code: "BOTS1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let initial = MatchView {
        code: "BOTS1".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into()],
        teams: vec![Team::Red],
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None],
        can_undo: false,
        tournament: None,
        activity: None,
    };
    let state = Arc::new(Mutex::new(initial));
    let style_reqs: Arc<Mutex<Vec<SetBotStyleRequest>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_add = Arc::clone(&state);
    let st_style = Arc::clone(&state);
    let rec_style = Arc::clone(&style_reqs);
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=0".to_owned(),
            StubRoute::from(json_ok(&*state.lock().unwrap())),
        ),
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/add-bot".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: AddBotRequest = serde_json::from_slice(body_bytes).unwrap();
                let mut mv = st_add.lock().unwrap();
                mv.players.push("Bot 1".into());
                mv.teams.push(Team::Blue);
                mv.bots.push(Some(body.style));
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
        (
            "POST http://127.0.0.1:8787/set-bot-style".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: SetBotStyleRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_style.lock().unwrap().push(body.clone());
                let mut mv = st_style.lock().unwrap();
                mv.bots[body.seat.index()] = Some(body.style);
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("BOTS1").unwrap();
    app.wait_for("Add bot").unwrap();

    // 1. Click single "Add bot" button -> seats Bot 1 (Balanced by default) and reveals inline difficulty chips.
    app.press("id:add-bot-button").unwrap();
    app.wait_for("Bot 1 · bot").unwrap();
    app.wait_for("Ruthless").unwrap();

    // 2. Pick Ruthless inline for Bot 1, then switch to Friendly.
    app.press("id:bot-style-1-ruthless").unwrap();
    app.settle();
    app.press("id:bot-style-1-friendly").unwrap();
    app.settle();

    let sent = style_reqs.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].seat, PlayerId(1));
    assert_eq!(sent[0].style, Style::Ruthless);
    assert_eq!(sent[1].seat, PlayerId(1));
    assert_eq!(sent[1].style, Style::Friendly);
}
