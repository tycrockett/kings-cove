//! Layout regression checks across phone, desktop, and short viewports.

use kings_cove_engine::{Game, PlayerId, Rng, Spell, balance::Settings};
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
    let create = parent_of(&nodes, by_text(&nodes, "Create match"));
    let card = parent_of(&nodes, create);
    assert_centered(card, WIDE.width.0, 440.0, "home card");

    app.press("Read the rules").unwrap();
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
    game.players[0].scrolls.extend([Spell::Frost, Spell::Luck]);
    let view = MatchView {
        code: "ABCD".into(),
        version: 1,
        seat: PlayerId(0),
        players: vec!["Alice".into(), "Bob".into()],
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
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

    // Item card sheet: centered 440pt, non-zero height, shrink-wraps on tall screen.
    app.press("Road").unwrap();
    app.wait_for("Close").unwrap();
    let nodes = app.screen().layout_nodes();
    let close_btn = parent_of(&nodes, by_text(&nodes, "Close"));
    let card_inner = parent_of(&nodes, close_btn);
    let pad_wrap = parent_of(&nodes, card_inner);
    let scroll_wrap = parent_of(&nodes, pad_wrap);
    let sheet_panel = parent_of(&nodes, scroll_wrap);
    assert_centered(sheet_panel, WIDE.width.0, 440.0, "item card sheet");
    let tall_h = sheet_panel.bounds.size.height.0;
    assert!(tall_h > 250.0 && tall_h < 600.0, "sheet should shrink-wrap content height, got {tall_h}");

    // Short landscape viewport: sheet clamps within the viewport height.
    app.set_viewport(SHORT).unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let close_btn = parent_of(&nodes, by_text(&nodes, "Close"));
    let sheet_panel = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, close_btn))));
    let short_h = sheet_panel.bounds.size.height.0;
    assert!(short_h > 100.0 && short_h <= SHORT.height.0 - 30.0, "sheet should fit short viewport, got {short_h}");

    // Dismiss item card and open History.
    app.set_viewport(WIDE).unwrap();
    app.settle();
    app.press("Close").unwrap();
    app.wait_for_gone("Build a road", std::time::Duration::from_secs(2)).unwrap();

    // History opens centered at 440pt - 16pt margins.
    app.press("Tap a glowing spot for your starting town").unwrap();
    app.wait_for("History").unwrap();
    let nodes = app.screen().layout_nodes();
    let history_panel = parent_of(&nodes, by_text(&nodes, "History"));
    assert_centered(history_panel, WIDE.width.0, 424.0, "history panel");

    // Spellbook opens centered at 640pt (matching rulebook).
    app.press("×2").unwrap();
    app.wait_for("Spells").unwrap();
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
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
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

    // History opens beside the right sidebar, not overlapping it.
    app.press("Tap a glowing spot for your starting town").unwrap();
    app.wait_for("History").unwrap();
    let nodes = app.screen().layout_nodes();
    let history_panel = parent_of(&nodes, by_text(&nodes, "History"));
    let hist_right = history_panel.bounds.origin.x.0 + history_panel.bounds.size.width.0;
    assert!(hist_right <= sb.origin.x.0 + 1.0, "history right ({hist_right}) overlapped sidebar ({})", sb.origin.x.0);

    // Switch to Left dock via the in-game menu.
    app.press("Menu").unwrap();
    app.wait_for("Dock").unwrap();
    app.press("Left").unwrap();
    app.press("Resume").unwrap();
    app.wait_for_gone("Resume", std::time::Duration::from_secs(2)).unwrap();

    let nodes = app.screen().layout_nodes();
    let menu_btn = parent_of(&nodes, by_text(&nodes, "Menu"));
    let sidebar = parent_of(&nodes, parent_of(&nodes, parent_of(&nodes, menu_btn)));
    let sb = sidebar.bounds;
    assert!(sb.origin.x.0.abs() <= 2.0, "left sidebar x: expected ~0, got {}", sb.origin.x.0);
    assert!((sb.size.width.0 - 240.0).abs() <= 2.0, "left sidebar width: {}", sb.size.width.0);
}
