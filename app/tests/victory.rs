//! UI & stats tests for the full-screen Victory screen and returning to view the map.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, PlayerStats, Rng, Target, TeamId, TileId, Unit, UnitId,
    UnitKind, VictoryReason,
    balance::Settings,
};
use kings_cove_protocol::{MatchView, Session};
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
fn engine_tracks_per_player_combat_and_elimination_stats() {
    let mut rng = Rng::new(51);
    let mut g = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    g.phase = Phase::Playing;
    g.round = 4;
    g.current = PlayerId(0);
    g.robbers.clear();
    let t0 = TileId(0);
    let t1 = g.board.tile(t0).neighbors[0];
    let v0 = g.board.tile(t0).vertices[0];
    let v1 = g.board.tile(t1).vertices[0];

    g.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    let mut bob_outpost = Building::new(PlayerId(1), BuildingKind::Outpost);
    bob_outpost.hp = 1;
    g.buildings[v1.index()] = Some(bob_outpost);

    let mut ram = Unit::new(UnitId(1), PlayerId(0), UnitKind::BatteringRam, t1);
    ram.action_ready = true;
    g.units.push(ram);

    g.apply(PlayerId(0), Action::Attack { unit: UnitId(1), target: Target::Building(v1) }, &mut rng).unwrap();
    assert_eq!(g.winner(), Some(PlayerId(0)));
    assert!(g.players[0].stats.damage_dealt >= 1);
    assert_eq!(g.players[0].stats.buildings_razed, 1);
    assert_eq!(g.players[1].stats.eliminated_round, Some(4));
}

#[test]
fn victory_screen_shows_full_stats_allows_viewing_map_and_reopening_stats() {
    let mut rng = Rng::new(52);
    let mut g = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    g.round = 12;
    g.phase = Phase::Finished { winner: PlayerId(0), reason: VictoryReason::LastSurvivor };
    let v0 = g.board.tile(TileId(0)).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    g.players[0].stats = PlayerStats {
        resources_gained: 64,
        damage_dealt: 28,
        units_killed: 5,
        units_lost: 2,
        bandits_killed: 3,
        buildings_built: 7,
        roads_built: 9,
        buildings_razed: 4,
        units_recruited: 6,
        spells_cast: 3,
        structures_captured: 2,
        trades_completed: 4,
        eliminated_round: None,
    };
    g.players[1].eliminated = true;
    g.players[1].stats = PlayerStats {
        resources_gained: 41,
        damage_dealt: 14,
        units_killed: 2,
        units_lost: 5,
        bandits_killed: 1,
        buildings_built: 5,
        roads_built: 6,
        buildings_razed: 1,
        units_recruited: 5,
        spells_cast: 1,
        structures_captured: 1,
        trades_completed: 2,
        eliminated_round: Some(12),
    };

    let mv = MatchView {
        code: "WIN01".into(),
        version: 10,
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
    };

    let sess = Session { code: "WIN01".into(), token: "tok0".into(), seat: PlayerId(0) };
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
        ("http://127.0.0.1:8787/poll?code=WIN01&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv))),
        ("http://127.0.0.1:8787/poll?code=WIN01&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();

    // 1. Full-screen Victory screen opens automatically with match stats for every player.
    app.wait_for("You win!").unwrap();
    app.wait_for("Match Statistics").unwrap();
    app.wait_for("64 ★").unwrap();
    app.wait_for("28 ★").unwrap();
    app.wait_for("Eliminated · R12").unwrap();
    app.wait_for("View map").unwrap();

    // 2. Pressing "View map" dismisses the victory screen so the player can inspect the board.
    app.press("View map").unwrap();
    app.wait_for("Victory stats").unwrap();
    assert!(!app.screen().texts().iter().any(|t| *t == "Match Statistics"));

    // 3. Pressing "Victory stats" re-opens the full-screen Victory summary cleanly.
    app.press("Victory stats").unwrap();
    app.wait_for("Match Statistics").unwrap();
}
