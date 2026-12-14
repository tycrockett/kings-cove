//! UI tests for Spectator mode setting (on by default) and live opponent follow.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Building, BuildingKind, Game, Phase, PlayerId, Rng, Team, TileId, Unit, UnitId, UnitKind,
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
