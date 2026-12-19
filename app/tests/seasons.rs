//! Headless UI tests for the global seasonal HUD indicator, tappable season
//! popover (active modifiers, seasonal events + duration, approaching season
//! without leaking hidden duration), and pre-attrition starvation warning chip.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Board, Building, BuildingKind, Game, Phase, PlayerId, Resource, Resources, Season, SeasonalEvent, Unit, UnitId,
    UnitKind,
    balance::{self, Settings},
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };
const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn match_view(game: Game) -> MatchView {
    let mut redacted = game;
    redacted.redact_for_client();
    MatchView {
        code: "ABCD".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(redacted),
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

fn start_ui(game: Game, viewport: Size<Points>) -> Headless {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), "bottom".to_owned()),
        ("tips".to_owned(), "off".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(game)),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();
    app.settle();
    app
}

fn has_text(app: &Headless, needle: &str) -> bool {
    app.screen().layout_nodes().iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text.contains(needle)))
}

fn press_test_id(app: &mut Headless, id: &str) {
    app.press(&format!("id:{id}")).unwrap();
    app.settle();
}

#[test]
fn season_indicator_reveals_active_modifiers_events_and_approaching_transition_on_tap() {
    let mut board = Board::hexagon(2);
    for t in &mut board.tiles {
        t.barren = false;
        t.resource = Resource::Food;
    }
    let mut g = Game::with_board(&["Alice".into(), "Bob".into()], board);
    g.phase = Phase::Playing;
    g.round = 6;
    g.current = PlayerId(0);
    g.set_season(Season::Autumn, 5);
    g.season.approaching = true;
    g.start_seasonal_event(SeasonalEvent::BountifulHarvest, 2);
    g.buildings[0] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[10] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.players[0].resources = balance::res(10, 10, 10, 10);

    let mut app = start_ui(g, PHONE);

    // Compact indicator shows current season & event badge, popover stays closed until tapped.
    assert!(has_text(&app, "Autumn"), "HUD must show compact season indicator");
    assert!(has_text(&app, "Bountiful Harvest"), "HUD indicator shows active seasonal event");
    assert!(!has_text(&app, "Active Modifiers"), "season popover must stay closed until tapped");

    // Tap the compact season indicator -> reveals active modifiers, active event + duration, and approaching Winter.
    press_test_id(&mut app, "season-indicator");
    app.wait_for("Active Modifiers").unwrap();
    assert!(has_text(&app, "Autumn — Harvest"));
    assert!(has_text(&app, "Event: Bountiful Harvest"));
    assert!(has_text(&app, "2 rounds left"));
    assert!(has_text(&app, "Food production +50%"));
    assert!(has_text(&app, "Wood production +50%"));
    assert!(has_text(&app, "Winter is approaching soon"));
    // Hidden exact season duration must never be shown.
    assert!(!has_text(&app, "5 rounds"));

    // Popover fits cleanly inside phone viewport width.
    let pop = app
        .screen()
        .layout_nodes()
        .into_iter()
        .find(|n| n.test_id.as_deref() == Some("season-popover"))
        .expect("season-popover present");
    assert!(pop.bounds.origin.x.0 >= 0.0);
    assert!(pop.bounds.origin.x.0 + pop.bounds.size.width.0 <= PHONE.width.0 + 1.0);

    // Dismissing cleanly closes the popover.
    app.press("Close").unwrap();
    app.wait_for_gone("Active Modifiers", Duration::from_secs(2)).unwrap();
}

#[test]
fn winter_hud_shows_starvation_warning_only_when_food_is_short_and_opens_food_breakdown() {
    let mut board = Board::hexagon(2);
    for t in &mut board.tiles {
        t.barren = true;
    }
    let mut g = Game::with_board(&["Alice".into(), "Bob".into()], board);
    g.phase = Phase::Playing;
    g.round = 10;
    g.current = PlayerId(0);
    g.set_season(Season::Winter, 6);
    g.buildings[0] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[10] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.units.push(Unit::new(UnitId(1), PlayerId(0), UnitKind::Knight, kings_cove_engine::TileId(0)));

    // 1. Well-fed Knight in Winter -> NO starvation warning!
    let mut fed_game = g.clone();
    fed_game.players[0].resources = balance::res(0, 0, 20, 10);
    let app_fed = start_ui(fed_game, WIDE);
    assert!(has_text(&app_fed, "Winter"));
    assert!(
        !app_fed.screen().layout_nodes().iter().any(|n| n.test_id.as_deref() == Some("starvation-warning")),
        "well-fed army in Winter must not show starvation warning"
    );

    // 2. Unfunded Knight in Winter -> clear starvation warning chip appears and opens Food breakdown!
    let mut starving_game = g;
    starving_game.players[0].resources = Resources { wood: 0, stone: 0, food: 0, iron: 5, mana: 0 };
    let mut app_starving = start_ui(starving_game, WIDE);
    assert!(has_text(&app_starving, "Starvation next turn: 1 unit"));

    press_test_id(&mut app_starving, "starvation-warning");
    app_starving.wait_for("Recurring consumption").unwrap();
    assert!(has_text(&app_starving, "Food"));
}

#[test]
fn turn_briefing_modal_announces_season_changes_and_events_at_turn_start_and_dismisses() {
    let mut board = Board::hexagon(2);
    for t in &mut board.tiles {
        t.barren = false;
        t.resource = Resource::Food;
    }
    let mut g = Game::with_board(&["Alice".into(), "Bob".into()], board);
    g.phase = Phase::Playing;
    g.round = 6;
    g.current = PlayerId(0);
    g.set_season(Season::Winter, 5);
    g.events.push(kings_cove_engine::LoggedEvent {
        seq: 1,
        event: kings_cove_engine::Event::SeasonChanged {
            from: Season::Autumn,
            to: Season::Winter,
            round: 6,
        },
    });
    g.start_seasonal_event(SeasonalEvent::Blizzard, 2);
    g.events.push(kings_cove_engine::LoggedEvent {
        seq: g.event_seq + 1,
        event: kings_cove_engine::Event::RoundEnded { round: 5 },
    });
    g.buildings[0] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.buildings[10] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    g.players[0].resources = balance::res(10, 10, 10, 10);

    let mut app = start_ui(g, PHONE);

    // Turn Briefing modal shows cleanly at turn start with season transition and active event.
    app.wait_for("Round 6 · Turn Briefing").unwrap();
    assert!(has_text(&app, "Winter — Survival has begun"));
    assert!(has_text(&app, "Blizzard (2 rounds)"));
    assert!(has_text(&app, "Dismiss"));

    // Pressing Dismiss hides the briefing modal cleanly.
    app.press("Dismiss").unwrap();
    app.wait_for_gone("Round 6 · Turn Briefing", Duration::from_secs(2)).unwrap();
}
