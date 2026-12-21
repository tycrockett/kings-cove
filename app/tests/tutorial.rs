//! Integration tests for Story Mode (*The Tide That Returns* — 15 chapters)
//! and Chapter 1 (*Saltwind Cove*, Tutorial I):
//! - Accessible from Home via "Story Mode" with zero sign-in or server connectivity.
//! - Displays all 5 Acts (Acts I–III Human, Acts IV–V Undead), chapter briefings, and Unlock All.
//! - Launches Chapter 1 locally with the semi-guided Objective pill, Old Torsten's collapsible
//!   note, non-intrusive board tooltip, and clean story-mode in-game menu.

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

    // Free-tier home screen exposes both "Story Mode" and "Play Tutorial" (which launches Ch. 1 directly for free).
    let home_texts = screen_texts(&app);
    assert!(home_texts.iter().any(|t| t == "Story Mode"), "expected Story Mode button: {home_texts:?}");
    assert!(home_texts.iter().any(|t| t == "Play Tutorial"), "expected Play Tutorial button: {home_texts:?}");

    // Tapping Play Tutorial launches Chapter 1 (Saltwind Cove) directly for free with zero sign-in.
    app.press("Play Tutorial").unwrap();
    app.wait_for("Chapter 1 · Saltwind Cove").unwrap();
    app.press("id:story-cutscene-skip").unwrap();
    app.wait_for("Repair the Outpost").unwrap();
    app.press("Menu").unwrap();
    app.wait_for("Exit tutorial").unwrap();
    app.press("Exit tutorial").unwrap();
    app.wait_for("Story Mode").unwrap();

    // Tapping Story Mode opens The Tide That Returns campaign chart locally with zero network calls.
    app.press("Story Mode").unwrap();
    app.wait_for("The Tide That Returns").unwrap();
    app.settle();
    let camp_texts = screen_texts(&app);
    assert!(camp_texts.iter().any(|t| t == "Act I · The Iron Debt"), "expected Act I header: {camp_texts:?}");
    assert!(camp_texts.iter().any(|t| t == "Ch. 1 · Saltwind Cove"), "expected Ch 1 card: {camp_texts:?}");

    // Tapping Act IV previews the Undead (Salt-Bound) arc, then switch back to Act I and launch Ch 1!
    app.press("id:campaign-act-4").unwrap();
    app.wait_for("Act IV · Breaking the Leash").unwrap();
    app.press("id:campaign-act-1").unwrap();
    app.wait_for("Act I · The Iron Debt").unwrap();
    let act1_texts = screen_texts(&app);
    assert!(
        act1_texts.iter().any(|t| t == "Introduces: Old Torsten & Halvar"),
        "expected Ch 1 briefing to badge introduced characters: {act1_texts:?}"
    );
    app.press("id:campaign-play-button").unwrap();

    // Launching Chapter 1 opens its pre-battle Story Cutscene introducing Old Torsten & Halvar!
    app.wait_for("Chapter 1 · Saltwind Cove").unwrap();
    app.settle();
    let scene_texts_1 = screen_texts(&app);
    assert!(
        scene_texts_1.iter().any(|t| t == "ALLY INTRODUCED"),
        "expected Old Torsten intro badge on beat 1: {scene_texts_1:?}"
    );
    assert!(
        scene_texts_1.iter().any(|t| t == "1 / 4"),
        "expected 1 / 4 beat counter: {scene_texts_1:?}"
    );

    // Step through to beat 3 where Halvar is formally introduced, test Back, then finish the cutscene.
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("2 / 4").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("3 / 4").unwrap();
    app.settle();
    let scene_texts_3 = screen_texts(&app);
    assert!(
        scene_texts_3.iter().any(|t| t == "RIVAL INTRODUCED"),
        "expected Halvar intro badge on beat 3: {scene_texts_3:?}"
    );
    assert!(
        scene_texts_3.iter().any(|t| t == "Halvar"),
        "expected Halvar nameplate on beat 3: {scene_texts_3:?}"
    );

    // Back returns cleanly to beat 2, then Next -> Next -> Begin Tutorial closes the cutscene into Turn 1.
    app.press("id:story-cutscene-back").unwrap();
    app.wait_for("2 / 4").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("3 / 4").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("Begin Tutorial →").unwrap();
    app.press("id:story-cutscene-next").unwrap();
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

    // Opening Menu shows tutorial-tailored options (Story scene + Restart + Exit tutorial, no Switch device).
    app.press("Menu").unwrap();
    app.wait_for("Exit tutorial").unwrap();
    let menu_texts = screen_texts(&app);
    assert!(menu_texts.iter().any(|t| t == "Story scene"), "expected Story scene replay button: {menu_texts:?}");
    assert!(menu_texts.iter().any(|t| t == "Ch. 1 · Act I"), "expected Ch. 1 header: {menu_texts:?}");
    assert!(menu_texts.iter().any(|t| t == "King's Cove"), "expected King's Cove subtitle: {menu_texts:?}");
    assert!(menu_texts.iter().any(|t| t == "Restart"), "expected Restart utility button: {menu_texts:?}");
    assert!(
        !menu_texts.iter().any(|t| t == "Switch device"),
        "local tutorial menu must not expose Switch device: {menu_texts:?}"
    );

    // Exiting tutorial returns cleanly to the Home screen.
    app.press("Exit tutorial").unwrap();
    app.wait_for("Story Mode").unwrap();
}

#[test]
fn chapter_3_introduces_bailiff_orm_supports_skip_and_replays_from_menu() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Story Mode").unwrap();

    app.press("Story Mode").unwrap();
    app.wait_for("The Tide That Returns").unwrap();

    // Unlock all chapters and jump into Chapter 3 (Frostfall Keep).
    app.press("id:campaign-unlock-all").unwrap();
    app.wait_for("All Unlocked").unwrap();
    app.press("id:campaign-chapter-3").unwrap();
    app.wait_for("Introduces: Bailiff Orm").unwrap();
    app.press("id:campaign-play-button").unwrap();

    // Beat 1 bridges from Halvar's Smuggler's Strait warning; beat 3 introduces Bailiff Orm!
    app.wait_for("Chapter 3 · Frostfall Keep").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("2 / 4").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("3 / 4").unwrap();
    app.settle();
    let orm_texts = screen_texts(&app);
    assert!(
        orm_texts.iter().any(|t| t == "ENEMY INTRODUCED"),
        "expected Bailiff Orm intro badge: {orm_texts:?}"
    );
    assert!(
        orm_texts.iter().any(|t| t == "Bailiff Orm"),
        "expected Bailiff Orm speaker title: {orm_texts:?}"
    );
    assert!(
        orm_texts.iter().any(|t| t == "The Gilded Charter · Enemy"),
        "expected Gilded Charter affiliation: {orm_texts:?}"
    );

    // Final beat in Chapter 3 must say "To Battle →" (never "Begin Tutorial →").
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("To Battle →").unwrap();

    // Skip immediately dismisses the cutscene into gameplay.
    app.press("id:story-cutscene-skip").unwrap();
    app.wait_for("Upgrade to a Castle").unwrap();

    // Replaying the scene from the in-game Menu re-opens Chapter 3's intro from beat 1,
    // and the menu avoids the word "tutorial" outside Chapter 1.
    app.press("Menu").unwrap();
    app.wait_for("Story scene").unwrap();
    let ch3_menu = screen_texts(&app);
    assert!(ch3_menu.iter().any(|t| t == "Resume chapter"), "expected Resume chapter in Ch 3 menu: {ch3_menu:?}");
    assert!(
        !ch3_menu.iter().any(|t| t.to_ascii_lowercase().contains("tutorial")),
        "Chapter 3 menu must not mention tutorial: {ch3_menu:?}"
    );
    app.press("id:menu-replay-story-scene").unwrap();
    app.wait_for("Chapter 3 · Frostfall Keep").unwrap();
    app.wait_for("1 / 4").unwrap();
}

#[test]
fn desktop_square_cutscene_layout_fits_within_viewport_for_undead_act() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = Size { width: Points(820.0), height: Points(820.0) };
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Story Mode").unwrap();

    app.press("Story Mode").unwrap();
    app.wait_for("The Tide That Returns").unwrap();
    app.press("id:campaign-unlock-all").unwrap();
    app.wait_for("All Unlocked").unwrap();
    app.press("id:campaign-act-4").unwrap();
    app.wait_for("Act IV · Breaking the Leash").unwrap();
    app.press("id:campaign-chapter-11").unwrap();
    app.wait_for("Introduces: Maren").unwrap();
    app.press("id:campaign-play-button").unwrap();

    // Advance to beat 2 where Undead Maren (Bone-Seer) is introduced with her portrait & dossier banner.
    app.wait_for("Chapter 11 · The Bone-Caller's Shoal").unwrap();
    app.press("id:story-cutscene-next").unwrap();
    app.wait_for("REBORN IN THE CURSE").unwrap();
    app.settle();

    let nodes = app.screen().layout_nodes();
    let card = by_test_id(&nodes, "story-cutscene-card");
    let portrait = by_test_id(&nodes, "story-cutscene-portrait");
    let intro = by_test_id(&nodes, "story-cutscene-intro-banner");
    let dialogue = by_test_id(&nodes, "story-cutscene-dialogue");

    assert!(card.bounds.origin.x.0 >= 16.0 && card.bounds.origin.x.0 + card.bounds.size.width.0 <= 804.0);
    assert!(card.bounds.origin.y.0 >= 40.0 && card.bounds.origin.y.0 + card.bounds.size.height.0 <= 780.0);
    assert!((portrait.bounds.size.width.0 - 92.0).abs() <= 0.5);
    assert!(intro.bounds.size.height.0 >= 32.0);
    assert!(dialogue.bounds.size.height.0 >= 90.0);
}

#[test]
fn story_mode_autosaves_progress_and_resumes_mid_chapter() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = Size { width: Points(820.0), height: Points(820.0) };
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Story Mode").unwrap();

    // Start Chapter 1 from Story Mode, skip intro, and end Turn 1 so we reach Round 2.
    app.press("Story Mode").unwrap();
    app.wait_for("The Tide That Returns").unwrap();
    app.press("id:campaign-play-button").unwrap();
    app.wait_for("Chapter 1 · Saltwind Cove").unwrap();
    app.press("id:story-cutscene-skip").unwrap();
    app.wait_for("Repair the Outpost").unwrap();
    app.press("End turn").unwrap();
    // Confirm End Turn modal if meaningful actions remain on Turn 1.
    if app.screen().layout_nodes().iter().any(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == "End turn anyway")) {
        app.press("End turn anyway").unwrap();
    }
    app.wait_for("ROUND 2").unwrap();

    // Exit to Story Map: Chapter 1 should now advertise the autosaved Round 2 resume button.
    app.press("Menu").unwrap();
    app.wait_for("Story Map").unwrap();
    app.press("Story Map").unwrap();
    app.wait_for("Resume Ch. 1 · Saltwind Cove (Round 2)").unwrap();

    // Resuming restores Round 2 directly on the board without replaying the intro cutscene.
    app.press("id:campaign-resume-button").unwrap();
    app.wait_for("ROUND 2").unwrap();
    let resumed_texts = screen_texts(&app);
    assert!(
        !resumed_texts.iter().any(|t| t == "ALLY INTRODUCED"),
        "resuming mid-chapter must skip intro cutscene: {resumed_texts:?}"
    );
}
