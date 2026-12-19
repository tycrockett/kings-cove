//! Integration and layout tests for the redesigned compact in-match menu:
//! header alignment & close button, single green Resume match CTA, 3-up equal
//! utility row, compact Preferences rows with toggles & 3-option Dock selector,
//! expandable exit actions with permission & confirmation checks, and height/width fit.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use kings_cove_engine::{Game, Phase, PlayerId, Rng, balance::Settings};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse, StubRoute};

const COMPACT_PHONE: Size<Points> = Size { width: Points(375.0), height: Points(667.0) };
const SHORT_PHONE: Size<Points> = Size { width: Points(400.0), height: Points(360.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn active_match(seat: PlayerId) -> MatchView {
    let mut rng = Rng::new(99);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    MatchView {
        code: "ABCD".into(),
        version: 1,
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

fn start_in_match(viewport: Size<Points>, seat: PlayerId) -> Headless {
    let session = Session { code: "ABCD".into(), token: "tok1".into(), seat };
    let mv = active_match(seat);
    let mut hold = json_ok(&mv);
    hold.delay = Duration::from_secs(30);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&session).unwrap()),
        ("name".to_owned(), if seat == PlayerId(0) { "Alice" } else { "Bob" }.to_owned()),
    ]));
    cfg.network = Some(Arc::new(
        StubNetwork::new([
            ("http://127.0.0.1:8787/poll?code=ABCD&token=tok1&since=0".to_owned(), StubRoute::from(json_ok(&mv))),
            ("http://127.0.0.1:8787/poll?code=ABCD&token=tok1&since=*".to_owned(), StubRoute::from(hold)),
        ])
        .with_clock(cfg.clock.clone()),
    ));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Menu").unwrap();
    app
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("missing test_id {id:?}"))
}

fn by_text<'a>(nodes: &'a [LayoutNode], needle: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == needle))
        .unwrap_or_else(|| panic!("missing text node {needle:?}"))
}

#[test]
fn in_match_menu_compact_layout_utility_row_and_height_reduction() {
    for (name, vp) in [("compact_phone", COMPACT_PHONE), ("desktop", WIDE)] {
        let mut app = start_in_match(vp, PlayerId(0));
        app.press("Menu").unwrap();
        app.wait_for("Resume match").unwrap();
        app.settle();

        let nodes = app.screen().layout_nodes();
        let card = by_test_id(&nodes, "match-menu-card");
        let code = by_test_id(&nodes, "match-menu-code");
        let subtitle = by_text(&nodes, "Match menu");
        let close = by_test_id(&nodes, "close-menu-button");
        let resume = by_test_id(&nodes, "resume-match-button");
        let how = by_test_id(&nodes, "menu-how-to-play");
        let switch = by_test_id(&nodes, "menu-switch-device");
        let refresh = by_test_id(&nodes, "menu-refresh");
        let prefs_heading = by_text(&nodes, "Preferences");
        let dock_bottom = by_test_id(&nodes, "dock-opt-bottom");
        let dock_left = by_test_id(&nodes, "dock-opt-left");
        let dock_right = by_test_id(&nodes, "dock-opt-right");

        // Constrained desktop max width and ~40-50% height reduction vs legacy (~796pt).
        assert!(
            card.bounds.size.width.0 <= 370.0,
            "[{name}] menu card width should be constrained <= 368pt, got {}",
            card.bounds.size.width.0
        );
        assert!(
            card.bounds.size.height.0 <= 490.0,
            "[{name}] compact menu height should achieve 40-50% reduction (<= 490pt), got {}",
            card.bounds.size.height.0
        );

        // Header: left-aligned match code + "Match menu" subtitle, close button top-right.
        assert!(
            (code.bounds.origin.x.0 - subtitle.bounds.origin.x.0).abs() <= 2.0,
            "[{name}] match code and subtitle should be left-aligned together"
        );
        assert!(
            close.bounds.origin.x.0 > code.bounds.origin.x.0 + code.bounds.size.width.0,
            "[{name}] close button should sit to the right of the header title"
        );
        assert!(
            (close.bounds.origin.y.0 - code.bounds.origin.y.0).abs() <= 10.0,
            "[{name}] close button should align with top header"
        );

        // Utility row: three equally sized buttons on a single horizontal row.
        assert!(
            (how.bounds.origin.y.0 - switch.bounds.origin.y.0).abs() <= 1.0
                && (switch.bounds.origin.y.0 - refresh.bounds.origin.y.0).abs() <= 1.0,
            "[{name}] utility buttons must sit on a single horizontal row"
        );
        assert!(
            (how.bounds.size.width.0 - switch.bounds.size.width.0).abs() <= 2.0
                && (switch.bounds.size.width.0 - refresh.bounds.size.width.0).abs() <= 2.0,
            "[{name}] utility buttons must be equally sized: how={}, switch={}, refresh={}",
            how.bounds.size.width.0,
            switch.bounds.size.width.0,
            refresh.bounds.size.width.0
        );
        assert!(
            how.bounds.size.height.0 >= 44.0,
            "[{name}] utility buttons should maintain comfortable mobile touch target height"
        );

        // Resume match sits above utility row, Preferences below it, and dock options align horizontally.
        assert!(resume.bounds.origin.y.0 < how.bounds.origin.y.0);
        assert!(how.bounds.origin.y.0 < prefs_heading.bounds.origin.y.0);
        assert!(
            (dock_bottom.bounds.origin.y.0 - dock_left.bounds.origin.y.0).abs() <= 1.0
                && (dock_left.bounds.origin.y.0 - dock_right.bounds.origin.y.0).abs() <= 1.0,
            "[{name}] dock selector options must sit horizontally"
        );

        // Preferences rows exist and version footer is visible.
        let texts = app.screen().texts();
        for expected in [
            "ABCD",
            "Match menu",
            "Resume match",
            "How to play",
            "Switch device",
            "Refresh",
            "Preferences",
            "Sound effects",
            "Music",
            "Tips",
            "Spectator mode",
            "Follow other players' turns & slow bot moves",
            "Dock position",
            "Leave or end match",
        ] {
            assert!(texts.contains(&expected), "[{name}] missing {expected:?} in menu texts: {texts:?}");
        }
        assert!(
            texts.iter().any(|t| t.starts_with(&format!("v{}", env!("CARGO_PKG_VERSION")))),
            "[{name}] version footer should be present"
        );

        // Toggle preferences and close button work cleanly.
        app.press("id:pref-sound-effects").unwrap();
        app.press("id:pref-music").unwrap();
        app.press("id:pref-tips").unwrap();
        app.press("id:pref-spectator").unwrap();
        app.press("id:dock-opt-left").unwrap();
        app.press("id:close-menu-button").unwrap();
        app.wait_for_gone("Resume match", Duration::from_secs(2)).unwrap();

        // Reopen and verify How to play opens the rulebook.
        app.press("Menu").unwrap();
        app.wait_for("How to play").unwrap();
        app.press("How to play").unwrap();
        app.wait_for("Goal & Victory").unwrap();
    }
}

#[test]
fn in_match_menu_exit_actions_expand_respect_permissions_and_require_confirmation() {
    // 1. Host sees Forfeit map, Leave match, and End match for everyone only after expanding.
    let mut host = start_in_match(COMPACT_PHONE, PlayerId(0));
    host.press("Menu").unwrap();
    host.wait_for("Leave or end match").unwrap();
    host.settle();

    let collapsed = host.screen().texts();
    assert!(!collapsed.contains(&"Forfeit map"), "Forfeit map should be collapsed by default");
    assert!(!collapsed.contains(&"Leave match"), "Leave match should be collapsed by default");
    assert!(!collapsed.contains(&"End match for everyone"), "End match should be collapsed by default");

    host.press("id:exit-actions-toggle").unwrap();
    host.wait_for("Forfeit map").unwrap();
    host.wait_for("Leave match").unwrap();
    host.wait_for("End match for everyone").unwrap();

    // Every destructive action requires confirmation.
    host.press("Forfeit map").unwrap();
    host.wait_for("Forfeit this map?").unwrap();
    host.press("Back").unwrap();
    host.wait_for("Leave or end match").unwrap();

    host.press("Leave match").unwrap();
    host.wait_for("Leave this match?").unwrap();
    host.press("Back").unwrap();
    host.wait_for("Leave or end match").unwrap();

    host.press("End match for everyone").unwrap();
    host.wait_for("End the match for everyone?").unwrap();
    host.press("Back").unwrap();
    host.wait_for("Resume match").unwrap();

    // Closing and reopening resets the exit drawer to collapsed.
    host.press("Resume match").unwrap();
    host.wait_for_gone("Resume match", Duration::from_secs(2)).unwrap();
    host.press("Menu").unwrap();
    host.wait_for("Leave or end match").unwrap();
    assert!(!host.screen().texts().contains(&"End match for everyone"));

    // 2. Non-host does not see "End match for everyone" even when expanded.
    let mut guest = start_in_match(COMPACT_PHONE, PlayerId(1));
    guest.press("Menu").unwrap();
    guest.wait_for("Leave or end match").unwrap();
    guest.press("id:exit-actions-toggle").unwrap();
    guest.wait_for("Forfeit map").unwrap();
    guest.wait_for("Leave match").unwrap();
    assert!(
        !guest.screen().texts().contains(&"End match for everyone"),
        "non-host must not see End match for everyone"
    );
}

#[test]
fn in_match_menu_clamps_and_scrolls_on_short_viewports() {
    let mut app = start_in_match(SHORT_PHONE, PlayerId(0));
    app.press("Menu").unwrap();
    app.wait_for("Resume match").unwrap();
    app.settle();

    let nodes = app.screen().layout_nodes();
    let card = by_test_id(&nodes, "match-menu-card");
    assert!(
        card.bounds.size.height.0 <= SHORT_PHONE.height.0 - 24.0,
        "menu card must clamp within short viewport so scrolling takes over: card={:?}",
        card.bounds
    );
}
