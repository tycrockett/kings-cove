//! UI tests for the End Turn confirmation modal when actions remain.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, Resources, Rng, TeamId, TileId, Unit, UnitId, UnitKind,
    balance::Settings,
};
use kings_cove_protocol::{ActionRequest, MatchView, Session};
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

fn setup_match(with_unit_ap: bool, resources: Resources) -> MatchView {
    let mut rng = Rng::new(71);
    let mut g = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 3;
    g.current = PlayerId(0);
    g.robbers.clear();
    g.items.clear();
    let t0 = TileId(0);
    let v0 = g.board.tile(t0).vertices[0];
    let v1 = g.board.tile(TileId(g.board.tiles.len() as u16 - 1)).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[v1.index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.players[0].resources = resources;
    g.players[1].resources = Resources::ZERO;
    if with_unit_ap {
        let mut knight = Unit::new(UnitId(10), PlayerId(0), UnitKind::Knight, t0);
        knight.ap = 2;
        knight.action_ready = true;
        g.units.push(knight);
    }
    MatchView {
        code: "ENDT1".into(),
        version: 1,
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
        activity: None,
    }
}

#[test]
fn end_turn_prompts_confirmation_when_actions_remain_and_submits_on_confirm() {
    let mv = setup_match(true, Resources { wood: 2, stone: 2, food: 0, iron: 0, mana: 0 });
    let state = Arc::new(Mutex::new(mv));
    let sent_actions: Arc<Mutex<Vec<Action>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_act = Arc::clone(&state);
    let rec_act = Arc::clone(&sent_actions);
    let sess = Session { code: "ENDT1".into(), token: "tok0".into(), seat: PlayerId(0) };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&*state.lock().unwrap()))),
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/action".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: ActionRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_act.lock().unwrap().push(body.action.clone());
                let mut mv = st_act.lock().unwrap();
                let mut rng = Rng::new(71);
                mv.game.as_mut().unwrap().apply(PlayerId(0), body.action, &mut rng).unwrap();
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();

    // 1. Pressing End turn while a Knight can act & move and Road is buildable opens the confirmation modal.
    app.press("End turn").unwrap();
    app.wait_for("End your turn?").unwrap();
    app.wait_for("1 Knight can act").unwrap();
    app.wait_for("1 Knight has movement points").unwrap();
    app.wait_for("Can build: Road").unwrap();
    app.wait_for("Keep playing").unwrap();
    app.wait_for("End turn anyway").unwrap();
    assert!(sent_actions.lock().unwrap().is_empty(), "must not send EndTurn before confirming");

    // 2. Pressing "Keep playing" closes the modal without ending the turn.
    app.press("Keep playing").unwrap();
    app.settle();
    assert!(sent_actions.lock().unwrap().is_empty());
    assert!(!app.screen().texts().iter().any(|t| *t == "End your turn?"));

    // 3. Pressing End turn again and choosing "End turn anyway" sends Action::EndTurn.
    app.press("End turn").unwrap();
    app.wait_for("End turn anyway").unwrap();
    app.press("End turn anyway").unwrap();
    app.wait_for("Bob is playing…").unwrap();
    assert_eq!(sent_actions.lock().unwrap().as_slice(), &[Action::EndTurn]);
}

#[test]
fn end_turn_skips_confirmation_when_no_actions_remain() {
    let mv = setup_match(false, Resources::ZERO);
    let state = Arc::new(Mutex::new(mv));
    let sent_actions: Arc<Mutex<Vec<Action>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_act = Arc::clone(&state);
    let rec_act = Arc::clone(&sent_actions);
    let sess = Session { code: "ENDT1".into(), token: "tok0".into(), seat: PlayerId(0) };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&*state.lock().unwrap()))),
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/action".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: ActionRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_act.lock().unwrap().push(body.action.clone());
                let mut mv = st_act.lock().unwrap();
                let mut rng = Rng::new(71);
                mv.game.as_mut().unwrap().apply(PlayerId(0), body.action, &mut rng).unwrap();
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();

    // No units with AP, no affordable builds, no spells -> ends turn immediately with no modal.
    app.press("End turn").unwrap();
    app.wait_for("Bob is playing…").unwrap();
    assert_eq!(sent_actions.lock().unwrap().as_slice(), &[Action::EndTurn]);
}

#[test]
fn end_turn_modal_separates_unit_actions_and_movement_points_without_acronyms() {
    let mut mv = setup_match(false, Resources::ZERO);
    let g = mv.game.as_mut().unwrap();
    let t0 = TileId(0);
    for i in 0..3u32 {
        let mut knight = Unit::new(UnitId(10 + i), PlayerId(0), UnitKind::Knight, t0);
        knight.ap = 0;
        knight.action_ready = true;
        g.units.push(knight);
    }
    for i in 0..2u32 {
        let mut villager = Unit::new(UnitId(20 + i), PlayerId(0), UnitKind::Villager, t0);
        villager.ap = 2;
        villager.action_ready = true;
        g.units.push(villager);
    }

    let state = Arc::new(Mutex::new(mv));
    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);
    let sess = Session { code: "ENDT1".into(), token: "tok0".into(), seat: PlayerId(0) };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&*state.lock().unwrap()))),
        ("http://127.0.0.1:8787/poll?code=ENDT1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    app.press("End turn").unwrap();
    app.wait_for("End your turn?").unwrap();
    app.wait_for("3 Knights can act").unwrap();
    app.wait_for("2 Villagers have movement points").unwrap();
    let texts = app.screen().texts();
    assert!(!texts.iter().any(|t| t.contains("AP")), "modal must not contain AP acronym: {texts:?}");
}
