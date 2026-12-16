//! Integration tests for the free-tier Tutorial flow (internally Episode 1: Saltwind Cove):
//! - Accessible from Home with zero sign-in or server connectivity.
//! - Surfaces only as "Tutorial" (no "Story Mode" / "Episode" framing yet).
//! - Renders the semi-guided Objective pill, Old Torsten's collapsible note,
//!   non-intrusive board tooltip, and clean tutorial-only in-game menu.

use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn screen_texts(app: &Headless) -> Vec<String> {
    app.screen()
        .layout_nodes()
        .into_iter()
        .filter_map(|n| n.text.map(|t| t.text.text.to_string()))
        .collect()
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("missing test_id {id:?}"))
}

#[test]
fn free_tier_tutorial_launches_locally_with_semi_guided_hud_and_clean_exit() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("King's Cove").unwrap();

    // Free-tier home screen exposes "Play Tutorial" without surfacing story/campaign framing.
    let home_texts = screen_texts(&app);
    assert!(home_texts.iter().any(|t| t == "Play Tutorial"), "expected Play Tutorial button: {home_texts:?}");
    assert!(
        !home_texts.iter().any(|t| {
            let low = t.to_ascii_lowercase();
            low.contains("story") || low.contains("campaign") || low.contains("episode")
        }),
        "should not surface story/campaign framing yet: {home_texts:?}"
    );

    // Tapping Play Tutorial enters King's Cove locally with zero network calls.
    app.press("Play Tutorial").unwrap();
    app.wait_for("Repair the Outpost").unwrap();
    app.settle();

    let nodes = app.screen().layout_nodes();
    let texts = screen_texts(&app);

    // Objective pill, Old Torsten's guide card, 56×56 portrait, charcoal dialogue box, and checklist are visible at start.
    let pill = by_test_id(&nodes, "tutorial-objective-pill");
    let card = by_test_id(&nodes, "tutorial-guide-card");
    let portrait = by_test_id(&nodes, "tutorial-npc-portrait");
    let dialogue = by_test_id(&nodes, "tutorial-npc-dialogue");
    assert!(pill.bounds.size.width.0 > 60.0);
    assert!(card.bounds.size.height.0 > 40.0);
    assert!((portrait.bounds.size.width.0 - 56.0).abs() <= 0.5, "portrait should be 56px wide");
    assert!((portrait.bounds.size.height.0 - 56.0).abs() <= 0.5, "portrait should be 56px tall");
    assert!(dialogue.bounds.size.height.0 >= 40.0, "dialogue box should reserve full height before reveal");
    assert!(
        nodes.iter().any(|n| n.test_id.as_deref() == Some("tutorial-checklist-panel")),
        "expected checklist panel to start open"
    );
    let name_node = nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == "Old Torsten"))
        .expect("expected Old Torsten name node");
    let role_node = nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == "Harbor Quartermaster"))
        .expect("expected Harbor Quartermaster occupation node");
    assert!(name_node.bounds.origin.x.0 >= portrait.bounds.origin.x.0 + 56.0, "name should sit right of portrait");
    assert!(role_node.bounds.origin.y.0 > name_node.bounds.origin.y.0, "occupation should stack below name");
    assert!(
        !texts.iter().any(|t| t.contains('“') || t.contains('”')),
        "dialogue should omit surrounding quotation marks: {texts:?}"
    );
    assert!(texts.iter().any(|t| t == "0 of 10 complete"), "expected progress counter: {texts:?}");
    let checklist_items = nodes.iter().filter(|n| n.test_id.as_deref() == Some("tutorial-checklist-item")).count();
    assert_eq!(checklist_items, 1, "expected only 1 checklist item visible at a time");
    assert!(
        !texts.iter().any(|t| t == "Build an Armory"),
        "future checklist tasks should stay hidden until active: {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| t == "Take Halvar's Outposts"),
        "final checklist task should stay hidden until active: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "Tap your Villager, then tap this Outpost to repair it"),
        "expected Repair board tooltip on Step 1: {texts:?}"
    );

    // Tapping Build animates Torsten's card collapsing into the top pill and closes the checklist!
    app.press("id:tray-build").unwrap();
    app.wait_for_gone("0 of 10 complete", std::time::Duration::from_secs(2)).unwrap();
    app.settle();
    let after_build = app.screen().layout_nodes();
    assert!(
        !after_build.iter().any(|n| n.test_id.as_deref() == Some("tutorial-guide-card")),
        "tapping Build should collapse Torsten's card so the map is unobstructed"
    );
    assert!(
        !after_build.iter().any(|n| n.test_id.as_deref() == Some("tutorial-checklist-panel")),
        "tapping Build should auto-close the checklist"
    );

    // The player can re-open the checklist anytime via the checklist badge.
    app.press("id:tutorial-checklist-toggle").unwrap();
    app.wait_for("0 of 10 complete").unwrap();
    app.settle();
    let reopened = app.screen().layout_nodes();
    assert!(
        reopened.iter().any(|n| n.test_id.as_deref() == Some("tutorial-checklist-panel")),
        "expected checklist panel to re-open on demand"
    );

    // Tapping the objective title animates collapsing Old Torsten's card & checklist cleanly without blocking freeplay.
    app.press("id:tutorial-objective-pill >> Repair the Outpost").unwrap();
    app.wait_for_gone("0 of 10 complete", std::time::Duration::from_secs(2)).unwrap();
    app.settle();
    let after_collapse = app.screen().layout_nodes();
    assert!(
        !after_collapse.iter().any(|n| n.test_id.as_deref() == Some("tutorial-guide-card")),
        "tapping objective title should collapse Torsten's guide card"
    );

    // Opening Menu shows tutorial-tailored options (Restart + Exit tutorial, no Switch device).
    app.press("Menu").unwrap();
    app.wait_for("Exit tutorial").unwrap();
    let menu_texts = screen_texts(&app);
    assert!(menu_texts.iter().any(|t| t == "Tutorial"), "expected Tutorial header: {menu_texts:?}");
    assert!(menu_texts.iter().any(|t| t == "King's Cove"), "expected King's Cove subtitle: {menu_texts:?}");
    assert!(menu_texts.iter().any(|t| t == "Restart"), "expected Restart utility button: {menu_texts:?}");
    assert!(
        !menu_texts.iter().any(|t| t == "Switch device"),
        "local tutorial menu must not expose Switch device: {menu_texts:?}"
    );

    // Exiting tutorial returns cleanly to the Home screen.
    app.press("Exit tutorial").unwrap();
    app.wait_for("Play Tutorial").unwrap();
}
