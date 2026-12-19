//! Headless UI tests for the simplified Trade composer drawer (Players, Bank /
//! Market 2:1, and Recurring tabs) and off-turn recurring access across phone
//! and desktop viewports.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Building, BuildingKind, Game, Phase, PlayerId, RecurringTrade, RecurringTradeId, Resources, Rng,
    TileBuilding, TileBuildingKind, balance::Settings,
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

const NARROW_PHONE: Size<Points> = Size { width: Points(320.0), height: Points(568.0) };
const SHORT: Size<Points> = Size { width: Points(390.0), height: Points(560.0) };
const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn match_view(game: Game) -> MatchView {
    MatchView {
        code: "ABCD".into(),
        version: 1,
        seat: PlayerId(0),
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

fn start_game_ui(game: Game, viewport: Size<Points>, dock_side: &str) -> Headless {
    let wait_label = if game.current == PlayerId(0) { "Alice (you)" } else { "Bob" };
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), dock_side.to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(game)),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for(wait_label).unwrap();
    app.settle();
    app
}

fn make_playing_game() -> Game {
    let mut rng = Rng::new(29);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 3;
    game.current = PlayerId(0);
    game.players[0].resources = Resources { wood: 4, stone: 3, food: 2, iron: 1, mana: 0 };
    game.players[1].resources = Resources { wood: 2, stone: 2, food: 2, iron: 2, mana: 0 };
    game
}

fn has_text(app: &Headless, exact: &str) -> bool {
    app.screen().texts().iter().any(|t| *t == exact)
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> Option<&'a LayoutNode> {
    nodes.iter().find(|n| n.test_id.as_deref() == Some(id))
}

fn press_test_id(app: &mut Headless, id: &str) {
    app.press(id).unwrap();
    app.settle();
}

#[test]
fn trade_composer_tabs_keep_each_mode_focused_and_clean() {
    let mut game = make_playing_game();
    // Give Alice an active Market on a productive tile so Recurring propose is unlocked (while Bank stays 4:1).
    let market_tile = game.board.tiles.iter().find(|t| t.is_productive()).expect("productive tile").id;
    let v0 = game.board.tile(market_tile).vertices[0];
    game.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    game.tile_buildings[market_tile.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Market));

    let mut app = start_game_ui(game, PHONE, "bottom");

    // Open Trade drawer from the dock.
    press_test_id(&mut app, "tray-trade");
    app.wait_for("Players").unwrap();
    app.settle();

    // Header has subtle close icon button AND footer has a bottom "Close" button.
    let nodes = app.screen().layout_nodes();
    assert!(by_test_id(&nodes, "trade-close").is_some());
    assert!(by_test_id(&nodes, "trade-close-bottom").is_some());
    assert!(has_text(&app, "Close"), "bottom Close button should be visible");

    // Default tab is Players: shows You give / You get / To / Offer without Bank clutter.
    assert!(has_text(&app, "You give"));
    assert!(has_text(&app, "You get"));
    assert!(has_text(&app, "Anyone"));
    assert!(has_text(&app, "Offer"));
    assert!(!has_text(&app, "Sell"), "Bank controls should stay inside the Bank tab");
    assert!(!has_text(&app, "−"), "decrement buttons should stay hidden until a resource is picked");
    assert!(!has_text(&app, "Clear"), "Clear stays hidden while draft is empty");

    // Modal fills the map view and keeps identical height across all 3 tabs.
    let modal_height = |a: &Headless| {
        let nodes = a.screen().layout_nodes();
        by_test_id(&nodes, "trade-modal").expect("trade-modal").bounds.size.height.0
    };
    let h_players = modal_height(&app);
    assert!(h_players >= 400.0, "trade modal should fill map view height on phone, got {h_players}");

    // Bank tab is always 4:1 even when a Market is active (Market 2:1 lives on the Market tile).
    assert!(has_text(&app, "Bank"));
    assert!(!has_text(&app, "Bank 2:1"));
    press_test_id(&mut app, "trade-tab-bank");
    app.wait_for("Sell").unwrap();
    app.settle();
    assert!(
        (modal_height(&app) - h_players).abs() <= 1.0,
        "trade modal height should stay constant on Bank tab ({} vs {h_players})",
        modal_height(&app)
    );
    assert!(!has_text(&app, "2:1"), "Bank tab must stay 4:1");
    assert!(!has_text(&app, "Market"), "Market 2:1 should not appear in the Bank tab");
    assert!(has_text(&app, "4:1"));
    assert!(!has_text(&app, "Receive 1"), "Receive 1 appears after picking a sell resource");

    // Tapping an affordable 4:1 tile (Wood has 4) reveals Receive 1 with the other 3 resources.
    app.press("4:1").unwrap();
    app.wait_for("Receive 1").unwrap();
    app.settle();
    assert!(
        (modal_height(&app) - h_players).abs() <= 1.0,
        "trade modal height should stay constant when Bank receive row expands"
    );
    assert!(!has_text(&app, "Wood"), "cannot receive the same resource being sold");
    for name in ["Stone", "Food", "Iron"] {
        assert!(has_text(&app, name), "expected {name} receive button");
    }

    // Tapping the selected 4:1 tile again cleanly deselects it.
    app.press("4:1").unwrap();
    app.wait_for_gone("Receive 1", Duration::from_secs(2)).unwrap();

    // Recurring tab skips empty-list boilerplate and goes straight to propose UI.
    press_test_id(&mut app, "trade-tab-recurring");
    app.wait_for("Give / round").unwrap();
    app.settle();
    assert!(
        (modal_height(&app) - h_players).abs() <= 1.0,
        "trade modal height should stay constant on Recurring tab"
    );
    assert!(has_text(&app, "Get / round"));
    assert!(has_text(&app, "Propose recurring"));
    assert!(!has_text(&app, "No active recurring trade agreements."));

    // Close via the bottom Close button.
    press_test_id(&mut app, "trade-close-bottom");
    app.wait_for_gone("Propose recurring", Duration::from_secs(2)).unwrap();
}

#[test]
fn off_turn_recurring_trade_opens_directly_to_active_agreements_without_disabled_tabs() {
    let mut game = make_playing_game();
    game.current = PlayerId(1); // Bob's turn, not Alice's.
    game.recurring_trades.push(RecurringTrade {
        id: RecurringTradeId(1),
        party_a: PlayerId(0),
        party_b: PlayerId(1),
        a_gives: Resources { wood: 1, ..Resources::ZERO },
        b_gives: Resources { food: 1, ..Resources::ZERO },
        created_round: 2,
    });

    let mut app = start_game_ui(game, PHONE, "bottom");

    press_test_id(&mut app, "tray-trade");
    app.wait_for("Active (per round)").unwrap();
    app.settle();

    // Off-turn view omits Players/Bank tabs and propose form; shows only active agreement + Cancel.
    assert!(by_test_id(&app.screen().layout_nodes(), "trade-tab-players").is_none());
    assert!(by_test_id(&app.screen().layout_nodes(), "trade-tab-bank").is_none());
    assert!(has_text(&app, "Cancel"));
    assert!(!has_text(&app, "Propose recurring"));
    assert!(!has_text(&app, "Offer"));
}

#[test]
fn trade_composer_fits_cleanly_on_narrow_short_and_wide_viewports() {
    let game = make_playing_game();
    let mut app = start_game_ui(game, NARROW_PHONE, "bottom");

    press_test_id(&mut app, "tray-trade");
    app.wait_for("Players").unwrap();
    app.settle();

    for (vp, label) in [(NARROW_PHONE, "narrow"), (SHORT, "short"), (WIDE, "wide")] {
        app.set_viewport(vp).unwrap();
        app.settle();
        let nodes = app.screen().layout_nodes();
        let close = by_test_id(&nodes, "trade-close").expect("trade-close button");
        let close_bottom = by_test_id(&nodes, "trade-close-bottom").expect("trade-close-bottom button");
        let p_tab = by_test_id(&nodes, "trade-tab-players").expect("players tab");
        let b_tab = by_test_id(&nodes, "trade-tab-bank").expect("bank tab");
        let r_tab = by_test_id(&nodes, "trade-tab-recurring").expect("recurring tab");

        for (n, name) in [
            (close, "close"),
            (close_bottom, "close-bottom"),
            (p_tab, "players"),
            (b_tab, "bank"),
            (r_tab, "recurring"),
        ] {
            assert!(
                n.bounds.origin.x.0 >= 0.0
                    && n.bounds.origin.x.0 + n.bounds.size.width.0 <= vp.width.0 + 1.0
                    && n.bounds.origin.y.0 >= 0.0
                    && n.bounds.origin.y.0 + n.bounds.size.height.0 <= vp.height.0 + 1.0,
                "{label}/{name} clipped outside viewport {vp:?}: {:?}",
                n.bounds
            );
        }
        // All three tabs stay on one clean horizontal row right above the bottom Close button.
        assert!(
            (p_tab.bounds.origin.y.0 - r_tab.bounds.origin.y.0).abs() <= 2.0,
            "{label}: tabs should sit on a single row"
        );
        let modal = by_test_id(&nodes, "trade-modal").expect("trade-modal");
        let modal_bottom = modal.bounds.origin.y.0 + modal.bounds.size.height.0;
        let close_btn_bottom = close_bottom.bounds.origin.y.0 + close_bottom.bounds.size.height.0;
        let tab_bottom = p_tab.bounds.origin.y.0 + p_tab.bounds.size.height.0;
        assert!(
            (modal_bottom - close_btn_bottom).abs() <= 24.0,
            "{label}: bottom Close button should be anchored at the bottom of the modal (modal_bottom={modal_bottom}, close_btn_bottom={close_btn_bottom})"
        );
        assert!(
            tab_bottom <= close_bottom.bounds.origin.y.0 + 1.0,
            "{label}: tabs should sit cleanly above the bottom Close button"
        );
    }
}
