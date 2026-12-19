//! Layout regression checks across phone, desktop, and short viewports.

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, Resources, Rng, Road, Spell, Unit, UnitId, UnitKind,
    balance::{self, Settings},
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };
const SHORT: Size<Points> = Size { width: Points(1280.0), height: Points(420.0) };
const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn by_text<'a>(nodes: &'a [LayoutNode], needle: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == needle))
        .unwrap_or_else(|| panic!("missing text node {needle:?}"))
}

fn parent_of<'a>(nodes: &'a [LayoutNode], node: &LayoutNode) -> &'a LayoutNode {
    nodes.iter().find(|n| n.id == node.parent).unwrap_or_else(|| panic!("missing parent of {}", node.id))
}

fn assert_centered(node: &LayoutNode, viewport_w: f32, expected_w: f32, label: &str) {
    let w = node.bounds.size.width.0;
    let x = node.bounds.origin.x.0;
    assert!((w - expected_w).abs() <= 2.0, "{label}: expected width ~{expected_w}, got {w} (x={x})");
    let expected_x = (viewport_w - w) / 2.0;
    assert!((x - expected_x).abs() <= 2.0, "{label}: expected centered x ~{expected_x}, got {x} (w={w})");
}

#[test]
fn home_and_rulebook_clamp_on_wide_screens() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("King's Cove").unwrap();

    app.set_viewport(WIDE).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let start_btn = parent_of(&nodes, by_text(&nodes, "Start Match"));
    let join_btn = parent_of(&nodes, by_text(&nodes, "Join Game"));
    assert_centered(start_btn, WIDE.width.0, 340.0, "start match button");
    assert_centered(join_btn, WIDE.width.0, 340.0, "join game button");

    app.press("How to Play").unwrap();
    app.wait_for("Close").unwrap();
    let nodes = app.screen().layout_nodes();
    let close = parent_of(&nodes, by_text(&nodes, "Close"));
    let header = parent_of(&nodes, close);
    let rulebook = parent_of(&nodes, header);
    assert_centered(rulebook, WIDE.width.0, 640.0, "rulebook panel");
}

#[test]
fn game_dock_sheets_and_spellbook_clamp_on_wide_and_short_screens() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.players[0].resources = Resources { wood: 3, stone: 2, food: 1, iron: 0, mana: 0 };
    game.players[0].scrolls.extend([Spell::Frost, Spell::Luck]);
    let view = MatchView {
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
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();

    // Phone width: dock fills the full 400pt viewport edge-to-edge.
    let nodes = app.screen().layout_nodes();
    let move_btn = parent_of(&nodes, by_text(&nodes, "Your move: tap the board"));
    let dock_panel = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, move_btn)));
    assert_centered(dock_panel, PHONE.width.0, PHONE.width.0, "phone dock panel");

    // Resize to desktop width: bottom dock and action strip clamp to 440pt centered.
    app.set_viewport(WIDE).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let move_btn = parent_of(&nodes, by_text(&nodes, "Your move: tap the board"));
    let primary_wrap = parent_of(&nodes, move_btn);
    let bottom_row = parent_of(&nodes, primary_wrap);
    let dock_panel = parent_of(&nodes, bottom_row);
    assert_centered(dock_panel, WIDE.width.0, 440.0, "bottom dock panel");
    assert!(move_btn.bounds.size.width.0 < 360.0, "primary button should not stretch full screen");

    // Selecting a resource card opens a lightweight contextual breakdown popover (NOT a 640pt full-screen modal).
    app.press("res-wood").unwrap();
    app.wait_for("Recurring consumption").unwrap();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Wood");
    by_text(&nodes, "Reserves");
    by_text(&nodes, "Production");
    by_text(&nodes, "Recurring trades");
    by_text(&nodes, "Net income");
    by_text(&nodes, "Deficit consequences");
    let header = parent_of(&nodes, by_text(&nodes, "Wood"));
    let body = parent_of(&nodes, header);
    let scroll_wrap = parent_of(&nodes, body);
    let popover_panel = parent_of(&nodes, scroll_wrap);
    assert_centered(popover_panel, WIDE.width.0, 424.0, "contextual resource breakdown popover");
    let tall_h = popover_panel.bounds.size.height.0;
    assert!(tall_h > 140.0 && tall_h <= WIDE.height.0, "popover should fit tall viewport, got {tall_h}");

    // Short landscape viewport: popover clamps cleanly within the viewport height.
    app.set_viewport(SHORT).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let header = parent_of(&nodes, by_text(&nodes, "Wood"));
    let popover_panel = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, header)));
    let short_h = popover_panel.bounds.size.height.0;
    assert!(short_h > 100.0 && short_h <= SHORT.height.0 - 20.0, "popover should fit short viewport, got {short_h}");

    // Tapping a different resource card switches directly to Stone, and Close dismisses it.
    app.set_viewport(WIDE).unwrap();
    app.settle();
    app.press("res-stone").unwrap();
    app.wait_for("Stone").unwrap();
    app.press("Close").unwrap();
    app.wait_for_gone("Recurring consumption", std::time::Duration::from_secs(2)).unwrap();

    // History opens centered at 440pt - 16pt margins.
    app.press("Tap a glowing spot for your starting town").unwrap();
    app.wait_for("History").unwrap();
    let nodes = app.screen().layout_nodes();
    let history_panel = parent_of(&nodes, by_text(&nodes, "History"));
    assert_centered(history_panel, WIDE.width.0, 424.0, "history panel");

    // Spellbook opens centered at 640pt (matching rulebook).
    app.press("×2 free").unwrap();
    app.wait_for("Close").unwrap();
    let nodes = app.screen().layout_nodes();
    let close_btn = parent_of(&nodes, by_text(&nodes, "Close"));
    let header = parent_of(&nodes, close_btn);
    let spellbook_panel = parent_of(&nodes, header);
    assert_centered(spellbook_panel, WIDE.width.0, 640.0, "spellbook panel");
}

#[test]
fn side_dock_anchors_to_right_and_left_on_landscape() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    let view = MatchView {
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
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();
    app.wait_for("Menu").unwrap();

    // Right-anchored sidebar sits flush on the right edge at 240pt wide, full height.
    let nodes = app.screen().layout_nodes();
    let menu_btn = parent_of(&nodes, by_text(&nodes, "Menu"));
    let footer_row = parent_of(&nodes, menu_btn);
    let footer_wrap = parent_of(&nodes, footer_row);
    let sidebar = parent_of(&nodes, footer_wrap);
    let sb = sidebar.bounds;
    assert!((sb.size.width.0 - 240.0).abs() <= 2.0, "right sidebar width: expected ~240, got {}", sb.size.width.0);
    assert!((sb.origin.x.0 - (WIDE.width.0 - 240.0)).abs() <= 2.0, "right sidebar x: {}", sb.origin.x.0);
    assert!((sb.size.height.0 - WIDE.height.0).abs() <= 2.0, "right sidebar height: {}", sb.size.height.0);

    // Side-docked action bar sits at the bottom, centered on the remaining map screen
    // (0..1040), without a drag strip.
    let prompt_node = by_text(&nodes, "Tap a glowing spot for your starting town");
    let text_col = parent_of(&nodes, prompt_node);
    let content_row = parent_of(&nodes, text_col);
    let action_bar = parent_of(&nodes, content_row);
    let ab = action_bar.bounds;
    assert_centered(action_bar, WIDE.width.0 - 240.0, 440.0, "right-docked bottom action bar");
    assert!(
        ab.origin.y.0 + ab.size.height.0 > WIDE.height.0 - 24.0,
        "action bar should sit at the bottom of the screen, got y={} h={}",
        ab.origin.y.0,
        ab.size.height.0
    );
    let bar_children = nodes.iter().filter(|n| n.parent == action_bar.id).count();
    assert_eq!(bar_children, 1, "side-docked action bar should have no drag strip child");

    // History opens centered above the bottom action bar, not overlapping the sidebar.
    app.press("Tap a glowing spot for your starting town").unwrap();
    app.wait_for("History").unwrap();
    let nodes = app.screen().layout_nodes();
    let history_panel = parent_of(&nodes, by_text(&nodes, "History"));
    assert_centered(history_panel, WIDE.width.0 - 240.0, 440.0, "right-docked history panel");
    let hist_right = history_panel.bounds.origin.x.0 + history_panel.bounds.size.width.0;
    assert!(hist_right <= sb.origin.x.0 + 1.0, "history right ({hist_right}) overlapped sidebar ({})", sb.origin.x.0);

    // Switch to Left dock via the in-game menu.
    app.press("Menu").unwrap();
    app.wait_for("Dock position").unwrap();
    app.press("Left").unwrap();
    app.press("Resume match").unwrap();
    app.wait_for_gone("Resume match", std::time::Duration::from_secs(2)).unwrap();

    let nodes = app.screen().layout_nodes();
    let menu_btn = parent_of(&nodes, by_text(&nodes, "Menu"));
    let sidebar = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, menu_btn)));
    let sb = sidebar.bounds;
    assert!(sb.origin.x.0.abs() <= 2.0, "left sidebar x: expected ~0, got {}", sb.origin.x.0);
    assert!((sb.size.width.0 - 240.0).abs() <= 2.0, "left sidebar width: {}", sb.size.width.0);

    // Left-docked action bar centers on the remaining map screen (240..1280).
    let prompt_node = by_text(&nodes, "Tap a glowing spot for your starting town");
    let action_bar = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, prompt_node)));
    let expected_x = 240.0 + ((WIDE.width.0 - 240.0) - 440.0) / 2.0;
    assert!(
        (action_bar.bounds.origin.x.0 - expected_x).abs() <= 2.0,
        "left-docked action bar x: expected ~{expected_x}, got {}",
        action_bar.bounds.origin.x.0
    );
    assert!(
        (action_bar.bounds.size.width.0 - 440.0).abs() <= 2.0,
        "left-docked action bar width: expected ~440, got {}",
        action_bar.bounds.size.width.0
    );
}

#[test]
fn turn_queue_sits_in_a_row_to_the_right_of_active_player_and_undo_sits_right_of_side_action_bar() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game =
        Game::new(&["Alice".into(), "Bob".into(), "Cara".into(), "Dan".into()], &Settings::default(), &mut rng);
    game.phase = kings_cove_engine::Phase::Playing;
    let view = MatchView {
        code: "ABCD".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into(), "Cara".into(), "Dan".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None, None, None],
        can_undo: true,
        tournament: None,
        activity: None,
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();
    app.wait_for("Undo").unwrap();

    // Waiting player chips sit in a horizontal row to the right of the active player chip.
    let nodes = app.screen().layout_nodes();
    let active_name = by_text(&nodes, "Alice (you)");
    let active_chip = parent_of(&nodes, parent_of(&nodes, active_name));
    let b_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "B")));
    let c_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "C")));
    let d_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "D")));

    let active_right = active_chip.bounds.origin.x.0 + active_chip.bounds.size.width.0;
    assert!(b_card.bounds.origin.x.0 >= active_right, "B should sit right of active chip");
    assert!(c_card.bounds.origin.x.0 > b_card.bounds.origin.x.0, "C should sit right of B");
    assert!(d_card.bounds.origin.x.0 > c_card.bounds.origin.x.0, "D should sit right of C");
    assert!(
        (b_card.bounds.origin.y.0 - active_chip.bounds.origin.y.0).abs() <= 8.0
            && (c_card.bounds.origin.y.0 - b_card.bounds.origin.y.0).abs() <= 2.0
            && (d_card.bounds.origin.y.0 - c_card.bounds.origin.y.0).abs() <= 2.0,
        "waiting player chips should align in a horizontal row along the top: active_y={} b_y={} c_y={} d_y={}",
        active_chip.bounds.origin.y.0,
        b_card.bounds.origin.y.0,
        c_card.bounds.origin.y.0,
        d_card.bounds.origin.y.0
    );

    // Undo button sits to the right of the centered bottom action bar, left of the right sidebar.
    let undo_btn = parent_of(&nodes, by_text(&nodes, "Undo"));
    let action_bar_x_right = (WIDE.width.0 - 240.0 + 440.0) / 2.0;
    assert!(
        undo_btn.bounds.origin.x.0 >= action_bar_x_right,
        "Undo (x={}) should sit to the right of the centered action bar (right={action_bar_x_right})",
        undo_btn.bounds.origin.x.0
    );
    assert!(
        undo_btn.bounds.origin.x.0 + undo_btn.bounds.size.width.0 <= WIDE.width.0 - 240.0,
        "Undo should sit inside the remaining map screen left of the right sidebar"
    );

    // On a phone viewport (bottom-docked), all 3 waiting chips still sit in a row to the right of active.
    app.press("Menu").unwrap();
    app.wait_for("Dock position").unwrap();
    app.press("Bottom").unwrap();
    app.press("Resume match").unwrap();
    app.wait_for_gone("Resume match", std::time::Duration::from_secs(2)).unwrap();
    app.set_viewport(PHONE).unwrap();
    app.settle();

    let nodes = app.screen().layout_nodes();
    let active_chip = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "Alice (you)")));
    let b_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "B")));
    let c_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "C")));
    let d_card = parent_of(&nodes, parent_of(&nodes, by_text(&nodes, "D")));
    assert!(
        (b_card.bounds.origin.y.0 - active_chip.bounds.origin.y.0).abs() <= 8.0
            && (c_card.bounds.origin.y.0 - b_card.bounds.origin.y.0).abs() <= 2.0
            && (d_card.bounds.origin.y.0 - c_card.bounds.origin.y.0).abs() <= 2.0,
        "phone turn queue should stay on one row: active_y={} b_y={} c_y={} d_y={}",
        active_chip.bounds.origin.y.0,
        b_card.bounds.origin.y.0,
        c_card.bounds.origin.y.0,
        d_card.bounds.origin.y.0
    );
    assert!(
        d_card.bounds.origin.x.0 + d_card.bounds.size.width.0 <= PHONE.width.0 - 100.0,
        "phone turn queue should not collide with round pill corner"
    );
}

#[test]
fn side_dock_tray_scrolls_only_when_items_overflow() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.current = PlayerId(0);
    // Add 5 ready units so opening the Units drawer in the side dock has 6 items (Back + 5 units):
    // fits on tall WIDE (800pt), overflows on SHORT (420pt).
    let open_tiles: Vec<_> =
        game.board.tiles.iter().filter(|t| !t.barren && game.robber_at(t.id).is_none()).map(|t| t.id).take(5).collect();
    for (idx, &tile) in open_tiles.iter().enumerate() {
        let mut u = Unit::new(UnitId(idx as u32 + 1), PlayerId(0), UnitKind::Knight, tile);
        u.ap = UnitKind::Knight.max_ap();
        game.units.push(u);
    }
    let view = MatchView {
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
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Units").unwrap();
    app.press("Units").unwrap();
    app.wait_for("Knight").unwrap();
    app.settle();

    // Tall desktop viewport: all unit drawer items fit, so the tray is not scrollable.
    let err = app.scroll("Knight", px(60.0)).expect_err("tray should not scroll when all items fit");
    assert!(err.contains("scrollable"), "expected scrollable=false error, got: {err}");

    // Short viewport: items overflow between inventory and footer, so the tray
    // shrinks to keep the footer on-screen and becomes scrollable.
    app.set_viewport(SHORT).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let menu_btn = parent_of(&nodes, by_text(&nodes, "Menu"));
    assert!(
        menu_btn.bounds.origin.y.0 + menu_btn.bounds.size.height.0 <= SHORT.height.0 + 1.0,
        "footer should stay inside short viewport when tray overflows, got bottom={}",
        menu_btn.bounds.origin.y.0 + menu_btn.bounds.size.height.0
    );
    app.scroll("Knight", px(60.0)).expect("tray should scroll when items overflow on short viewport");

    // Growing back to tall desktop disables scrolling again.
    app.set_viewport(WIDE).unwrap();
    app.settle();
    let err = app.scroll("Knight", px(60.0)).expect_err("tray should stop scrolling once items fit again");
    assert!(err.contains("scrollable"), "expected scrollable=false error, got: {err}");
}

#[test]
fn trade_proposal_is_prominent_with_large_resource_icons() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 3;
    game.current = PlayerId(1);
    game.players[0].resources = Resources { wood: 2, stone: 2, food: 2, iron: 2, mana: 0 };
    game.players[1].resources = Resources { wood: 3, stone: 2, food: 2, iron: 2, mana: 0 };
    game.apply(
        PlayerId(1),
        Action::ProposeTrade {
            to: None,
            give: Resources { wood: 2, stone: 0, food: 0, iron: 0, mana: 0 },
            want: Resources { wood: 0, stone: 1, food: 1, iron: 0, mana: 0 },
        },
        &mut rng,
    )
    .unwrap();
    let view = MatchView {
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
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bob offers a trade").unwrap();
    app.settle();

    // Desktop: prominent centered card at 640pt wide with large (80pt) resource icons.
    let nodes = app.screen().layout_nodes();
    let header = parent_of(&nodes, by_text(&nodes, "Bob offers a trade"));
    let card_inner = parent_of(&nodes, header);
    let scroll_wrap = parent_of(&nodes, card_inner);
    let offer_card = parent_of(&nodes, scroll_wrap);
    assert_centered(offer_card, WIDE.width.0, 640.0, "trade offer card (wide)");
    assert!(
        offer_card.bounds.size.height.0 >= 220.0,
        "trade offer card should be tall and prominent, got {}",
        offer_card.bounds.size.height.0
    );
    let wood_count = by_text(&nodes, "×2");
    let wood_tile = parent_of(&nodes, wood_count);
    let wood_icon = nodes
        .iter()
        .find(|n| n.parent == wood_tile.id && n.id != wood_count.id)
        .expect("resource icon sibling of ×2");
    assert!(
        wood_icon.bounds.size.width.0 >= 80.0 && wood_icon.bounds.size.height.0 >= 80.0,
        "wide trade resource icon should be large, got {}x{}",
        wood_icon.bounds.size.width.0,
        wood_icon.bounds.size.height.0
    );

    // Phone: nearly full width centered card with large (56pt) resource icons.
    app.set_viewport(PHONE).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let header = parent_of(&nodes, by_text(&nodes, "Bob offers a trade"));
    let offer_card = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, header)));
    assert_centered(offer_card, PHONE.width.0, PHONE.width.0 - 24.0, "trade offer card (phone)");
    let wood_count = by_text(&nodes, "×2");
    let wood_tile = parent_of(&nodes, wood_count);
    let wood_icon = nodes
        .iter()
        .find(|n| n.parent == wood_tile.id && n.id != wood_count.id)
        .expect("resource icon sibling of ×2 on phone");
    assert!(
        wood_icon.bounds.size.width.0 >= 56.0 && wood_icon.bounds.size.height.0 >= 56.0,
        "phone trade resource icon should be large, got {}x{}",
        wood_icon.bounds.size.width.0,
        wood_icon.bounds.size.height.0
    );

    // Short viewport: clamps cleanly between top bar and dock without clipping outside viewport.
    app.set_viewport(SHORT).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let header = parent_of(&nodes, by_text(&nodes, "Bob offers a trade"));
    let offer_card = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, header)));
    assert!(
        offer_card.bounds.origin.y.0 >= 0.0
            && offer_card.bounds.origin.y.0 + offer_card.bounds.size.height.0 <= SHORT.height.0 + 1.0,
        "trade offer card should fit inside short viewport, got y={} h={}",
        offer_card.bounds.origin.y.0,
        offer_card.bounds.size.height.0
    );
}

#[test]
fn board_first_quick_bar_and_unit_selection_replace_legacy_menus() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.current = PlayerId(0);
    // Give Alice a ready Mage on tile 0 and Mana to cast spells.
    let tile = game.board.tiles[0].id;
    let mut mage = Unit::new(UnitId(1), PlayerId(0), UnitKind::Mage, tile);
    mage.ap = UnitKind::Mage.max_ap();
    mage.action_ready = true;
    game.units.push(mage);
    game.players[0].resources.mana = 3;
    let view = MatchView {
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
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Units").unwrap();
    app.settle();

    // Root idle bar shows exactly 3 category cards: Build, Spells, and Units; Trade sits in the top-right resource row.
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Build");
    by_text(&nodes, "Spells");
    by_text(&nodes, "Units");
    by_text(&nodes, "1 ready");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Road")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Outpost")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Basic")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Special")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Mage")));
    let trade_node = nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("tray-trade"))
        .expect("tray-trade chip");
    let spells_node = nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some("hud-spells"))
        .expect("hud-spells card");
    assert!(
        trade_node.bounds.origin.y.0 + trade_node.bounds.size.height.0 <= spells_node.bounds.origin.y.0 + 1.0,
        "Trade chip should stay above the action tray in the resource row"
    );

    // Tapping Build opens the Build drawer with Back + Road + Outpost, and Back returns to the 3-card root.
    app.press("Build").unwrap();
    app.wait_for("Road").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Road");
    by_text(&nodes, "Outpost");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Spells")));
    app.press("Back").unwrap();
    app.wait_for("Spells").unwrap();
    app.settle();

    // Tapping Units opens the Units drawer with Back + the ready Mage chip.
    app.press("Units").unwrap();
    app.wait_for("Mage").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Mage");
    by_text(&nodes, "Lv 1 · 2 MP · 2 HP");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Build")));

    // Tapping the Mage chip selects it inline and shows contextual Mage actions (no cooldowns, Mana costs).
    app.press("Mage").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Frost");
    by_text(&nodes, "Bounty");
    by_text(&nodes, "Upgrade");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Build")));

    // Deselecting a unit opened from Units via Back returns to the Units drawer;
    // pressing Back again returns to the 3-card root bar.
    app.press("Back").unwrap();
    app.wait_for("Lv 1 · 2 MP · 2 HP").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Mage");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Frost")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Build")));

    app.press("Back").unwrap();
    app.wait_for("Build").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Build");
    by_text(&nodes, "Spells");
    by_text(&nodes, "Units");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Mage")));
}

#[test]
fn units_drawer_orders_ready_before_dimmed_zero_ap_units_and_fits_narrow_phone() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.current = PlayerId(0);
    let open_tiles: Vec<_> =
        game.board.tiles.iter().filter(|t| !t.barren && game.robber_at(t.id).is_none()).map(|t| t.id).take(4).collect();
    // Insert in scrambled order: 0-AP Knight first, ready Villager second, 0-AP Villager third, ready Knight fourth.
    let mut tired_knight = Unit::new(UnitId(1), PlayerId(0), UnitKind::Knight, open_tiles[0]);
    tired_knight.ap = 0;
    let mut ready_villager = Unit::new(UnitId(2), PlayerId(0), UnitKind::Villager, open_tiles[1]);
    ready_villager.ap = 1;
    let mut tired_villager = Unit::new(UnitId(3), PlayerId(0), UnitKind::Villager, open_tiles[2]);
    tired_villager.ap = 0;
    let mut ready_knight = Unit::new(UnitId(4), PlayerId(0), UnitKind::Knight, open_tiles[3]);
    ready_knight.ap = 1;
    game.units.extend([tired_knight, ready_villager, tired_villager, ready_knight]);

    let view = MatchView {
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
    };

    let narrow = Size { width: Points(360.0), height: Points(760.0) };
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = narrow;
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("2 ready").unwrap();
    app.settle();

    // All 3 root cards stay inside the 360px narrow viewport with zero horizontal clipping.
    let nodes = app.screen().layout_nodes();
    for title in ["Build", "Spells", "Units"] {
        let card = parent_of(&nodes, by_text(&nodes, title));
        assert!(
            card.bounds.origin.x.0 >= 0.0 && card.bounds.origin.x.0 + card.bounds.size.width.0 <= narrow.width.0 + 0.5,
            "{title} card overflowed narrow viewport: {:?}",
            card.bounds
        );
    }

    // Open Units drawer and check ordering: ready Knight (1 MP) -> ready Villager (1 MP) -> 0-MP Knight -> 0-MP Villager.
    app.press("Units").unwrap();
    app.wait_for("Lv 1 · 0 MP · 5 HP").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let ready_k = by_text(&nodes, "Lv 1 · 1 MP · 5 HP");
    let ready_v = by_text(&nodes, "1 MP · 2 HP");
    let tired_k = by_text(&nodes, "Lv 1 · 0 MP · 5 HP");
    let tired_v = by_text(&nodes, "0 MP · 2 HP");
    assert!(
        ready_k.bounds.origin.x.0 < ready_v.bounds.origin.x.0
            && ready_v.bounds.origin.x.0 < tired_k.bounds.origin.x.0
            && tired_k.bounds.origin.x.0 < tired_v.bounds.origin.x.0,
        "units must be ordered ready-first then kind: ready_k={} ready_v={} tired_k={} tired_v={}",
        ready_k.bounds.origin.x.0,
        ready_v.bounds.origin.x.0,
        tired_k.bounds.origin.x.0,
        tired_v.bounds.origin.x.0
    );

    // 0-MP unit cards are dimmed and disabled (non-pressable), while ready units remain bright and pressable.
    assert!(
        app.press("Lv 1 · 0 MP · 5 HP").is_err(),
        "dimmed 0-MP unit card should not be pressable"
    );

    // Pressing Back from the Units drawer returns directly to the 3-card root.
    app.press("Back").unwrap();
    app.wait_for("Build").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Build");
    by_text(&nodes, "Spells");
    by_text(&nodes, "Units");

    // Holding a ready unit decrements the ready count, moves it after ready units (before 0-MP),
    // keeps it selectable, and lets the player Resume it.
    app.press("Units").unwrap();
    app.wait_for("Lv 1 · 1 MP · 5 HP").unwrap();
    app.press("Lv 1 · 1 MP · 5 HP").unwrap();
    app.wait_for("Hold").unwrap();
    app.press("Hold").unwrap();
    app.wait_for("1 ready").unwrap();
    app.settle();

    app.press("Units").unwrap();
    app.wait_for("Holding · 1 MP").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let ready_v = by_text(&nodes, "1 MP · 2 HP");
    let held_k = by_text(&nodes, "Holding · 1 MP");
    let tired_k = by_text(&nodes, "Lv 1 · 0 MP · 5 HP");
    assert!(
        ready_v.bounds.origin.x.0 < held_k.bounds.origin.x.0
            && held_k.bounds.origin.x.0 < tired_k.bounds.origin.x.0,
        "held unit must sit between ready and 0-MP units: ready_v={} held_k={} tired_k={}",
        ready_v.bounds.origin.x.0,
        held_k.bounds.origin.x.0,
        tired_k.bounds.origin.x.0
    );

    // Selecting the held unit shows Resume, which restores it to the ready count.
    app.press("Holding · 1 MP").unwrap();
    app.wait_for("Resume").unwrap();
    app.press("Resume").unwrap();
    app.wait_for("Hold").unwrap();
    app.press("Back").unwrap();
    app.wait_for("Lv 1 · 1 MP · 5 HP").unwrap();
    app.press("Back").unwrap();
    app.wait_for("2 ready").unwrap();
}

#[test]
fn building_outpost_and_map_interactions_preserve_open_tray_menu() {
    const S: f32 = 50.0;
    const PERSP_Y: f32 = 1.0;
    const HALF_SQRT3: f32 = 0.8660254;
    let lattice = |x: i32, y: i32| (x as f32 * HALF_SQRT3 * S, y as f32 * 0.5 * S * PERSP_Y);
    let world_to_screen = |app: &Headless, g: &Game, world: (f32, f32), cam_mode: u8| -> Point<Points> {
        let nodes = app.screen().layout_nodes();
        let (mut top_h, mut bottom_top) = (0.0_f32, WIDE.height.0);
        for n in &nodes {
            if n.text.as_ref().is_some_and(|t| t.text.text == "Alice (you)") {
                top_h = top_h.max(n.bounds.origin.y.0 + n.bounds.size.height.0 + 18.0);
            }
            if n.text.as_ref().is_some_and(|t| t.text.text == "End turn") {
                bottom_top = bottom_top.min(n.bounds.origin.y.0);
            }
            if n.test_id.as_deref() == Some("res-wood") {
                bottom_top = bottom_top.min(n.bounds.origin.y.0 - 44.0);
            }
        }
        let top = top_h + 8.0;
        let usable_h = (bottom_top - top - 8.0).max(80.0);
        let usable_w = WIDE.width.0;
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for v in &g.board.vertices {
            let (x, y) = lattice(v.x, v.y);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        min_x -= S * 0.4;
        max_x += S * 0.4;
        min_y -= S * 0.4;
        max_y += S * 0.4;
        let fit = ((usable_w - 16.0).max(40.0) / (max_x - min_x)).min(usable_h / (max_y - min_y)).max(18.0 / S);
        let max_scale = (fit * 4.5).max(3.2);
        if cam_mode == 1 {
            // `Camera::fit`
            let cx = usable_w / 2.0 - (min_x + max_x) / 2.0 * fit;
            let cy = top + usable_h / 2.0 - (min_y + max_y) / 2.0 * fit;
            return Point { x: Points(world.0 * fit + cx), y: Points(world.1 * fit + cy) };
        }
        if cam_mode == 2 {
            // `Camera::focus` on origin tile `(0, 0)`
            let (half_w, half_h) = (3.8 * HALF_SQRT3 * S, 3.2 * S * PERSP_Y);
            let scale = ((usable_w - 16.0).max(40.0) / (2.0 * half_w)).min(usable_h / (2.0 * half_h)).clamp(fit, max_scale);
            let cx = usable_w / 2.0;
            let cy = top + usable_h / 2.0;
            return Point { x: Points(world.0 * scale + cx), y: Points(world.1 * scale + cy) };
        }
        let scale = fit.max(58.0 / S).min(max_scale);
        let (mut sx, mut sy, mut count) = (0.0_f32, 0.0_f32, 0u32);
        for (i, b) in g.buildings.iter().enumerate() {
            if let Some(b) = b.as_ref().filter(|b| b.owner == PlayerId(0)) {
                let v = &g.board.vertices[i];
                let (vx, vy) = lattice(v.x, v.y);
                let w = match b.kind {
                    BuildingKind::City => 3,
                    BuildingKind::Town => 2,
                    BuildingKind::Outpost => 1,
                };
                sx += vx * w as f32;
                sy += vy * w as f32;
                count += w;
            }
        }
        let (wx, wy) = if count > 0 { (sx / count as f32, sy / count as f32) } else { ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0) };
        let cx = usable_w / 2.0 - wx * scale;
        let cy = top + usable_h / 2.0 - wy * scale;
        Point { x: Points(world.0 * scale + cx), y: Points(world.1 * scale + cy) }
    };

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 2;
    game.current = PlayerId(0);
    game.set_season(kings_cove_engine::Season::Summer, 100);
    game.start_seasonal_event(kings_cove_engine::SeasonalEvent::Heatwave, 100);
    game.buildings.fill(None);
    game.tile_buildings.fill(None);
    game.roads.fill(None);
    game.robbers.clear();
    game.items.clear();
    game.structures.clear();
    game.units.clear();

    let center = game.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let verts = game.board.tile(center).vertices;
    let edges = game.board.tile(center).edges;
    // Start with an Outpost + two Roads so two outpost spots are legal and there is no tile-zone shimmer.
    game.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Outpost));
    game.roads[edges[0].index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    game.roads[edges[5].index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    // Enough resources for 2 Outposts so after building the first, another outpost spot still remains.
    let outpost_cost = game.outpost_cost();
    game.players[0].resources = Resources {
        wood: outpost_cost.wood * 2,
        stone: outpost_cost.stone * 2,
        food: outpost_cost.food * 2,
        iron: outpost_cost.iron * 2,
        mana: outpost_cost.mana * 2,
    };
    let outpost_v1 = verts[1];
    let outpost_v2 = verts[5];
    assert!(game.can_build_outpost(PlayerId(0), outpost_v1).is_ok());
    assert!(game.can_build_outpost(PlayerId(0), outpost_v2).is_ok());

    let nbs = game.board.tile(center).neighbors.clone();
    let mut villager = Unit::new(UnitId(1), PlayerId(0), UnitKind::Villager, center);
    villager.ap = 1;
    game.units.push(villager);
    let move_target = nbs[0];

    let mut after_outpost1 = game.clone();
    after_outpost1.apply(PlayerId(0), Action::BuildOutpost(outpost_v1), &mut rng).unwrap();
    let mut after_outpost2 = after_outpost1.clone();
    after_outpost2.apply(PlayerId(0), Action::BuildOutpost(outpost_v2), &mut rng).unwrap();
    let mut after_move = after_outpost2.clone();
    after_move.apply(PlayerId(0), Action::MoveUnit { unit: UnitId(1), to: move_target }, &mut rng).unwrap();

    let make_view = |ver: u64, g: Game| MatchView {
        code: "ABCD".into(),
        version: ver,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(g),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: ver > 1,
        tournament: None,
        activity: None,
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json.clone()),
        ("dock-side".to_owned(), "bottom".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(), json_ok(&make_view(1, game.clone()))),
        ("POST http://127.0.0.1:8787/action".to_owned(), json_ok(&make_view(2, after_outpost1.clone()))),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Build").unwrap();
    app.settle();

    // 1. Open Build -> Outpost and build the first outpost (while a second outpost is still affordable).
    app.press("Build").unwrap();
    app.wait_for("Outpost").unwrap();
    app.press("Outpost").unwrap();
    app.wait_for("Tap a glowing spot on your roads for an outpost").unwrap();
    app.settle();

    let vtx1 = game.board.vertex(outpost_v1);
    let outpost_pt1 = world_to_screen(&app, &game, lattice(vtx1.x, vtx1.y), 0);
    app.press_at("board", outpost_pt1).unwrap();
    app.settle();

    // Build menu AND Outpost placement mode both stay active while another outpost can be built.
    let texts = app.screen().texts();
    assert!(texts.contains(&"Road"), "Build menu must stay open after building an outpost: {texts:?}");
    assert!(texts.contains(&"Outpost"), "Build menu must stay open after building an outpost: {texts:?}");
    assert!(!texts.contains(&"Spells"), "must not revert to root menu after building an outpost: {texts:?}");
    assert!(
        texts.contains(&"Tap a glowing spot on your roads for an outpost"),
        "outpost targeting should remain active while another outpost is buildable: {texts:?}"
    );

    // 2. Build the second outpost, spending the remaining resources:
    //    Build menu MUST STILL stay open (not revert to root), while the stale targeting prompt clears.
    let mut cfg2 = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg2.viewport = WIDE;
    cfg2.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json.clone()),
        ("dock-side".to_owned(), "bottom".to_owned()),
    ]));
    cfg2.network = Some(std::sync::Arc::new(StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&make_view(2, after_outpost1.clone())),
        ),
        ("POST http://127.0.0.1:8787/action".to_owned(), json_ok(&make_view(3, after_outpost2.clone()))),
    ])));
    let mut app2 = Headless::start(cfg2).unwrap();
    app2.first_render().unwrap();
    app2.wait_for("Build").unwrap();
    app2.settle();

    app2.press("Build").unwrap();
    app2.wait_for("Outpost").unwrap();
    app2.press("Outpost").unwrap();
    app2.wait_for("Tap a glowing spot on your roads for an outpost").unwrap();
    app2.settle();

    let vtx2 = after_outpost1.board.vertex(outpost_v2);
    let outpost_pt2 = world_to_screen(&app2, &after_outpost1, lattice(vtx2.x, vtx2.y), 0);
    app2.press_at("board", outpost_pt2).unwrap();
    app2.settle();

    let texts = app2.screen().texts();
    assert!(texts.contains(&"Road"), "Build menu must stay open after spending last outpost resources: {texts:?}");
    assert!(texts.contains(&"Outpost"), "Build menu must stay open after spending last outpost resources: {texts:?}");
    assert!(!texts.contains(&"Spells"), "must not revert to root menu after building an outpost: {texts:?}");
    assert!(
        !texts.contains(&"Tap a glowing spot on your roads for an outpost"),
        "stale outpost prompt should clear when no outpost spots remain: {texts:?}"
    );

    // 3. Tapping empty water while in Build must keep the Build menu open.
    app2.press_at("board", Point { x: Points(20.0), y: Points(200.0) }).unwrap();
    app2.settle();
    let texts = app2.screen().texts();
    assert!(texts.contains(&"Road"), "tapping water must not close Build menu: {texts:?}");
    assert!(!texts.contains(&"Spells"), "tapping water must not revert to root: {texts:?}");

    // 4. Open Units, tap empty water -> Units stays open;
    //    select the 1-AP Villager and spend its last AP moving on the map -> returns to Units (not root).
    let mut cfg3 = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg3.viewport = WIDE;
    cfg3.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), "bottom".to_owned()),
    ]));
    cfg3.network = Some(std::sync::Arc::new(StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&make_view(3, after_outpost2.clone())),
        ),
        ("POST http://127.0.0.1:8787/action".to_owned(), json_ok(&make_view(4, after_move.clone()))),
    ])));
    let mut app3 = Headless::start(cfg3).unwrap();
    app3.first_render().unwrap();
    app3.wait_for("Units").unwrap();
    app3.settle();

    app3.press("Units").unwrap();
    app3.wait_for("1 MP · 2 HP").unwrap();
    app3.settle();

    app3.press_at("board", Point { x: Points(20.0), y: Points(200.0) }).unwrap();
    app3.settle();
    assert!(
        app3.screen().texts().contains(&"1 MP · 2 HP"),
        "tapping water must not close Units menu: {:?}",
        app3.screen().texts()
    );

    // Select the Villager on the board while Units is open, then move it to spend its last MP.
    // (Tapping water above triggered `look_at(None)`, zooming out to full-island `Camera::fit`.)
    let (cx, cy) = after_outpost2.board.tile_center(center);
    let (ux, uy) = lattice(cx, cy);
    let unit_pt = world_to_screen(&app3, &after_outpost2, (ux, uy + 0.34 * S), 1);
    app3.press_at("board", unit_pt).unwrap();
    app3.wait_for("Hold").unwrap();
    app3.settle();

    let (tx, ty) = after_outpost2.board.tile_center(move_target);
    let move_pt = world_to_screen(&app3, &after_outpost2, lattice(tx, ty), 2);
    app3.press_at("board", move_pt).unwrap();
    app3.wait_for("0 MP · 2 HP").unwrap();
    app3.settle();

    let texts = app3.screen().texts();
    assert!(texts.contains(&"Villager"), "Units menu must stay open after moving unit on map: {texts:?}");
    assert!(texts.contains(&"0 MP · 2 HP"), "Villager must have spent its MP and returned to Units drawer: {texts:?}");
    assert!(!texts.contains(&"Spells"), "moving unit must not revert Units menu to root: {texts:?}");
}

#[test]
fn tapping_when_already_zoomed_in_does_not_center_or_zoom() {
    use kings_cove_engine::balance::{MapShape, MapSize};

    const S: f32 = 50.0;
    const HALF_SQRT3: f32 = 0.866_025_4;
    let lattice = |x: i32, y: i32| -> (f32, f32) { (x as f32 * HALF_SQRT3 * S, y as f32 * 0.5 * S) };
    let clear_rect = |app: &Headless| -> (f32, f32, f32, f32) {
        let nodes = app.screen().layout_nodes();
        let (mut top_h, mut bottom_top) = (0.0_f32, WIDE.height.0);
        for n in &nodes {
            if n.text.as_ref().is_some_and(|t| t.text.text == "Alice (you)") {
                top_h = top_h.max(n.bounds.origin.y.0 + n.bounds.size.height.0 + 18.0);
            }
            if n.text.as_ref().is_some_and(|t| t.text.text == "End turn") {
                bottom_top = bottom_top.min(n.bounds.origin.y.0);
            }
            if n.test_id.as_deref() == Some("res-wood") {
                bottom_top = bottom_top.min(n.bounds.origin.y.0 - 44.0);
            }
        }
        let top = top_h + 8.0;
        let usable_h = (bottom_top - top - 8.0).max(80.0);
        (0.0, top, WIDE.width.0, usable_h)
    };
    let cam_fit = |g: &Game, (left, top, usable_w, usable_h): (f32, f32, f32, f32)| -> (f32, f32, f32, f32) {
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for v in &g.board.vertices {
            let (x, y) = lattice(v.x, v.y);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        min_x -= S * 0.4;
        max_x += S * 0.4;
        min_y -= S * 0.4;
        max_y += S * 0.4;
        let fit = ((usable_w - 16.0).max(40.0) / (max_x - min_x)).min(usable_h / (max_y - min_y)).max(18.0 / S);
        let cx = left + usable_w / 2.0 - (min_x + max_x) / 2.0 * fit;
        let cy = top + usable_h / 2.0 - (min_y + max_y) / 2.0 * fit;
        (cx, cy, fit, fit)
    };
    let cam_home = |g: &Game, rect: (f32, f32, f32, f32)| -> (f32, f32, f32, f32) {
        let (_, _, _, fit) = cam_fit(g, rect);
        let (left, top, usable_w, usable_h) = rect;
        let max_scale = (fit * 4.5).max(3.2);
        let scale = fit.max(58.0 / S).min(max_scale);
        let (mut sx, mut sy, mut count) = (0.0_f32, 0.0_f32, 0u32);
        for (i, b) in g.buildings.iter().enumerate() {
            if let Some(b) = b.as_ref().filter(|b| b.owner == PlayerId(0)) {
                let v = &g.board.vertices[i];
                let (vx, vy) = lattice(v.x, v.y);
                let w = match b.kind {
                    BuildingKind::City => 3,
                    BuildingKind::Town => 2,
                    BuildingKind::Outpost => 1,
                };
                sx += vx * w as f32;
                sy += vy * w as f32;
                count += w;
            }
        }
        let (wx, wy) = (sx / count as f32, sy / count as f32);
        (left + usable_w / 2.0 - wx * scale, top + usable_h / 2.0 - wy * scale, scale, fit)
    };
    let cam_focus = |g: &Game, tile: kings_cove_engine::TileId, rect: (f32, f32, f32, f32)| -> (f32, f32, f32, f32) {
        let (_, _, _, fit) = cam_fit(g, rect);
        let (left, top, usable_w, usable_h) = rect;
        let max_scale = (fit * 4.5).max(3.2);
        let (half_w, half_h) = (3.8 * HALF_SQRT3 * S, 3.2 * S);
        let scale = ((usable_w - 16.0).max(40.0) / (2.0 * half_w)).min(usable_h / (2.0 * half_h)).clamp(fit, max_scale);
        let (tx, ty) = g.board.tile_center(tile);
        let (wx, wy) = lattice(tx, ty);
        (left + usable_w / 2.0 - wx * scale, top + usable_h / 2.0 - wy * scale, scale, fit)
    };
    let to_screen = |cam: (f32, f32, f32, f32), world: (f32, f32)| -> Point<Points> {
        Point { x: Points(world.0 * cam.2 + cam.0), y: Points(world.1 * cam.2 + cam.1) }
    };

    let settings = Settings { map_size: MapSize::Medium, map_shape: MapShape::Hex, ..Settings::default() };
    let mut g = Game::new(&["Alice".into(), "Bob".into()], &settings, &mut Rng::new(77));
    g.phase = Phase::Playing;
    g.current = PlayerId(0);
    g.round = 2;
    g.set_season(kings_cove_engine::Season::Summer, 100);
    g.start_seasonal_event(kings_cove_engine::SeasonalEvent::Heatwave, 100);
    g.buildings.fill(None);
    g.roads.fill(None);
    g.units.clear();
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    g.tile_buildings.fill(None);

    let center = g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id;
    let nbs = g.board.tile(center).neighbors.clone();
    // Opposite neighbors of `center` (distance 2) with 1 MP each so selecting one never
    // treats the other unit's tile as a move target.
    let tile_a = nbs[0];
    let tile_b = nbs[3];
    let v0 = g.board.tile(center).vertices[0];
    g.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    let mut vil = Unit::new(UnitId(10), PlayerId(0), UnitKind::Villager, tile_a);
    vil.ap = 1;
    let mut knt = Unit::new(UnitId(11), PlayerId(0), UnitKind::Knight, tile_b);
    knt.ap = 1;
    let vil_label = format!("Villager · {}/{} HP", vil.hp, vil.max_hp());
    let knt_label = format!("Knight · {}/{} HP", knt.hp, knt.max_hp());
    g.units.push(vil);
    g.units.push(knt);

    let view = MatchView {
        code: "ZOOM".into(),
        seat: PlayerId(0),
        version: 1,
        players: vec!["Alice".into(), "Bob".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        bots: vec![None, None],
        settings,
        ended: false,
        random: false,
        can_undo: false,
        game: Some(g.clone()),
        reactions: Vec::new(),
        activity: None,
        tournament: None,
    };

    let session_json =
        serde_json::to_string(&Session { code: "ZOOM".into(), token: "tok".into(), seat: PlayerId(0) }).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), "bottom".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ZOOM&token=tok&since=0".to_owned(),
        json_ok(&view),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Units").unwrap();
    app.settle();

    // 1. Initial load starts at `Camera::home`. The VERY FIRST tap at the start of
    // a turn zooms in and centers on the tapped unit/tile (`Recenter` appears).
    let rect = clear_rect(&app);
    let home = cam_home(&g, rect);
    assert!(home.2 > home.3 * 1.0001, "Medium map home camera must start zoomed in");

    let (ax, ay) = g.board.tile_center(tile_a);
    let (awx, awy) = lattice(ax, ay);
    app.press_at("board", to_screen(home, (awx, awy + 0.24 * S))).unwrap();
    app.wait_for("Recenter").unwrap();
    app.wait_for(&vil_label).unwrap();
    app.settle();

    // 2. Subsequent taps after that initial focus select the Knight on `tile_b`
    // WITHOUT recentering or zooming again (verified by tapping `tile_a` back at `focus_a` coords!).
    let focus_a = cam_focus(&g, tile_a, rect);
    let (bx, by) = g.board.tile_center(tile_b);
    let (bwx, bwy) = lattice(bx, by);
    app.press_at("board", to_screen(focus_a, (bwx, bwy + 0.24 * S))).unwrap();
    app.wait_for(&knt_label).unwrap();
    app.settle();

    app.press_at("board", to_screen(focus_a, (awx, awy + 0.24 * S))).unwrap();
    app.wait_for(&vil_label).unwrap();
    app.settle();

    // 3. Clicking Recenter returns to `Camera::fit` and re-arms tap-to-focus once.
    app.press("Recenter").unwrap();
    app.settle();
    assert!(
        !app.screen().texts().contains(&"Recenter"),
        "Recenter button should hide once back in recentered overview"
    );
    let fit = cam_fit(&g, rect);

    // 4. Now in the recentered position, tapping `tile_b`'s Knight zooms in and centers on `tile_b`,
    // and tapping `tile_a`'s Villager afterwards stays put at `focus_b`!
    app.press_at("board", to_screen(fit, (bwx, bwy + 0.24 * S))).unwrap();
    app.wait_for("Recenter").unwrap();
    app.wait_for(&knt_label).unwrap();
    app.settle();

    let focus_b = cam_focus(&g, tile_b, rect);
    app.press_at("board", to_screen(focus_b, (awx, awy + 0.24 * S))).unwrap();
    app.wait_for(&vil_label).unwrap();
    app.settle();

    app.press_at("board", to_screen(focus_b, (bwx, bwy + 0.24 * S))).unwrap();
    app.wait_for(&knt_label).unwrap();
}
