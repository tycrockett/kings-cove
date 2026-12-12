//! Layout regression checks across phone, desktop, and short viewports.

use kings_cove_engine::{Action, Game, Phase, PlayerId, Resources, Rng, Spell, Unit, UnitId, UnitKind, balance::Settings};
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
        tournament: None,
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
    app.press("Basic").unwrap();
    app.wait_for("Road").unwrap();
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
        tournament: None,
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
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None, None, None],
        can_undo: true,
        tournament: None,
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
    app.wait_for("Dock").unwrap();
    app.press("Bottom").unwrap();
    app.press("Resume").unwrap();
    app.wait_for_gone("Resume", std::time::Duration::from_secs(2)).unwrap();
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
        "phone turn queue should not collide with dice corner"
    );
}

#[test]
fn side_dock_tray_scrolls_only_when_items_overflow() {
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
        tournament: None,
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
    app.wait_for("Basic").unwrap();
    app.press("Basic").unwrap();
    app.wait_for("Road").unwrap();
    app.settle();

    // Tall desktop viewport: all build items fit, so the tray is not scrollable.
    let err = app.scroll("Road", px(60.0)).expect_err("tray should not scroll when all items fit");
    assert!(err.contains("scrollable"), "expected scrollable=false error, got: {err}");

    // Short viewport: build items overflow between inventory and footer, so the tray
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
    app.scroll("Road", px(60.0)).expect("tray should scroll when items overflow on short viewport");

    // Growing back to tall desktop disables scrolling again.
    app.set_viewport(WIDE).unwrap();
    app.settle();
    let err = app.scroll("Road", px(60.0)).expect_err("tray should stop scrolling once items fit again");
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
    game.players[0].resources = Resources { wood: 2, stone: 2, food: 2, iron: 2 };
    game.players[1].resources = Resources { wood: 3, stone: 2, food: 2, iron: 2 };
    game.apply(
        PlayerId(1),
        Action::ProposeTrade {
            to: None,
            give: Resources { wood: 2, stone: 0, food: 0, iron: 0 },
            want: Resources { wood: 0, stone: 1, food: 1, iron: 0 },
        },
        &mut rng,
    )
    .unwrap();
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
        tournament: None,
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

    // Desktop: prominent centered card at 640pt wide with large (68pt) resource icons.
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
fn tray_buttons_drill_down_inline_with_back_and_quick_select_units() {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut rng = Rng::new(42);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.current = PlayerId(0);
    // Give Alice a ready Mage on tile 0 (no castle yet, so Special is locked).
    let tile = game.board.tiles[0].id;
    let mut mage = Unit::new(UnitId(1), PlayerId(0), UnitKind::Mage, tile, game.round);
    mage.ap = UnitKind::Mage.max_ap();
    game.units.push(mage);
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
        tournament: None,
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
    app.wait_for("Basic").unwrap();
    app.settle();

    // Top level shows the 3 category buttons only — no Road/Armory/Villager/Back yet.
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Basic");
    by_text(&nodes, "Special");
    by_text(&nodes, "Units");
    by_text(&nodes, "1 ready");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Road")));
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Back")));

    // Tap Basic -> replaced inline by Back + Road/Outpost/Town/Castle.
    app.press("Basic").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Road");
    by_text(&nodes, "Outpost");
    by_text(&nodes, "Town");
    by_text(&nodes, "Castle");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Special")));

    // Tap Back -> returns to the 3 category buttons.
    app.press("Back").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Basic");
    by_text(&nodes, "Special");
    by_text(&nodes, "Units");

    // Tap Special -> shows Castle-lock banner, Back, and all 4 Special building cards.
    app.press("Special").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Build a Castle to unlock");
    by_text(&nodes, "Armory");
    by_text(&nodes, "Arcanum");
    by_text(&nodes, "Siegeworks");
    by_text(&nodes, "Tower");

    // Tapping a locked Special card opens its info sheet explaining the Castle requirement.
    app.press("Armory").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Build a castle first to unlock");
    app.press("Close").unwrap();
    app.settle();

    // Tap Back -> then Units -> shows Back, Villager buy card, and ready Mage chip.
    app.press("Back").unwrap();
    app.settle();
    app.press("Units").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Villager");
    by_text(&nodes, "Mage");
    by_text(&nodes, "Lv 1 · 2 AP");

    // Tapping the Mage chip selects it and replaces the tray inline with its actions.
    app.press("Mage").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Back");
    by_text(&nodes, "Frost");
    by_text(&nodes, "Bounty");
    by_text(&nodes, "Upgrade");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Villager")));

    // Deselecting via Back hides unit actions and restores the normal tray.
    app.press("Back").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Villager");
    assert!(!nodes.iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Frost")));
    app.press("Back").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    by_text(&nodes, "Basic");
    by_text(&nodes, "Special");
    by_text(&nodes, "Units");
}
