//! Story Mode intermediary dialogue cinematics & character introductions.
//!
//! Renders a focused, lightweight RPG dialogue stage over a softly dimmed board
//! between chapters, introducing each new character with a dedicated dossier
//! banner and gluing consecutive chapters into one cohesive maritime saga.

use kings_cove_engine::{CutsceneKind, Faction};
use nsh_core::prelude::*;

use crate::{
    hud::{bold, label},
    palette::{self, hex, hexa},
    sound::{self, Cue},
    state::AppState,
    tutorial,
};

const TITLE_SERIF: &str = "Alegreya, Palatino, 'Palatino Linotype', 'Book Antiqua', Georgia, serif";

/// Full-screen interactive Story Mode cutscene overlay (renders only while a
/// chapter intro or climax outro scene is active).
pub fn overlay(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let active = app.scenario_cutscene.get()?;
        let scene = active.scene;
        let total = scene.lines.len();
        if total == 0 {
            return None;
        }
        let idx = active.index.min(total - 1);
        let beat = scene.lines[idx];
        let is_last = idx + 1 >= total;
        let is_undead_act = scene.chapter.faction() == Faction::Undead;

        let profile = tutorial::npc_profile(beat.speaker);
        let (speaker_accent, speaker_bg) = tutorial::speaker_theme(beat.speaker);
        let scrim = if is_undead_act { 0x061317 } else { 0x0b0e12 };
        let header_accent = if is_undead_act { 0x67d8c6 } else { palette::GOLD };
        let dialogue_bg = if is_undead_act { 0x0d1c21 } else { 0x242220 };

        // Top scene context bar: setting tag + scene title + Skip button.
        let top_bar = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                view()
                    .flex_1()
                    .gap(px(2.0))
                    .child(
                        text(scene.setting)
                            .text_size(px(10.0))
                            .font_weight(FontWeight::BOLD)
                            .letter_spacing(px(1.2))
                            .text_color(hex(header_accent)),
                    )
                    .child(
                        text(scene.title)
                            .font_family(TITLE_SERIF)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(18.0))
                            .text_color(hex(0xfffdf6)),
                    ),
            )
            .child(
                view()
                    .px(px(11.0))
                    .py(px(6.0))
                    .rounded(px(999.0))
                    .bg(hexa(0xffffff, 0.10))
                    .border_1()
                    .border_color(hexa(0xffffff, 0.22))
                    .active(|s| s.opacity(0.75).scale(0.96))
                    .test_id("story-cutscene-skip")
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.22, 1.0);
                        app.skip_scenario_cutscene();
                    })
                    .child(bold("Skip", 11.5, 0xe8dfd0)),
            );

        // Optional Character Introduction banner shown on a character's debut beat.
        let intro_banner = beat.intro.map(|intro| {
            view()
                .w_full()
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(9.0))
                .bg(hexa(speaker_accent, 0.16))
                .border_1()
                .border_color(hexa(speaker_accent, 0.65))
                .gap(px(3.0))
                .test_id("story-cutscene-intro-banner")
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            view()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(999.0))
                                .bg(hex(speaker_accent))
                                .child(
                                    text(intro.badge)
                                        .text_size(px(9.0))
                                        .font_weight(FontWeight::BOLD)
                                        .letter_spacing(px(0.9))
                                        .text_color(hex(0x16120e)),
                                ),
                        )
                        .child(bold(intro.affiliation, 10.5, speaker_accent)),
                )
                .child(label(intro.title, 11.5, 0xf3eadc))
        });

        // Large framed character portrait + speaker identity header.
        let portrait_uri = profile.portrait_uri;
        let portrait = view()
            .size(px(92.0))
            .rounded(px(11.0))
            .overflow_hidden()
            .bg(hex(0x181512))
            .border_2()
            .border_color(hexa(speaker_accent, 0.85))
            .shadow_md()
            .test_id("story-cutscene-portrait")
            .child(
                canvas(move || {
                    Painter::new().draw_image(portrait_uri, bounds(point(px(0.0), px(0.0)), size(px(92.0), px(92.0))))
                })
                .size(px(92.0)),
            );

        let speaker_row = view()
            .w_full()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .child(portrait)
            .child(
                view()
                    .flex_1()
                    .gap(px(3.0))
                    .child(
                        text(profile.name)
                            .font_family(TITLE_SERIF)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(21.0))
                            .text_color(hex(0xfffdf6))
                            .test_id("story-cutscene-speaker"),
                    )
                    .child(bold(beat.speaker_role(), 12.0, speaker_accent))
                    .child(view().mt(px(4.0)).w(px(44.0)).h(px(2.0)).rounded(px(999.0)).bg(hexa(speaker_accent, 0.65))),
            );

        // Charcoal serif dialogue box with RPG typewriter reveal (tap card to snap-reveal / advance).
        let dialogue_panel = view()
            .w_full()
            .min_h(px(96.0))
            .p(px(14.0))
            .rounded(px(10.0))
            .bg(hex(dialogue_bg))
            .border_1()
            .border_color(hexa(0xffffff, 0.10))
            .justify_between()
            .gap(px(8.0))
            .test_id("story-cutscene-dialogue")
            .child(tutorial::dialogue_reveal_box(
                app,
                beat.line.to_owned(),
                active.started_ms,
                14.5,
                tutorial::DIALOGUE_TEXT,
                Some(tutorial::DIALOGUE_SERIF),
                false,
            ))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .justify_end()
                    .child(label(
                        if is_last { "Tap to begin" } else { "Tap to continue" },
                        10.0,
                        0x9aa3a8,
                    )),
            );

        let card = view()
            .w_full()
            .p(px(16.0))
            .rounded(px(16.0))
            .bg(hexa(speaker_bg, 0.97))
            .border_2()
            .border_color(hexa(speaker_accent, 0.85))
            .shadow_md()
            .gap(px(12.0))
            .test_id("story-cutscene-card")
            .active(|s| s.opacity(0.96))
            .on_press(move || {
                sound::play(Cue::Tap, 0.22, 1.0);
                app.advance_scenario_cutscene();
            })
            .child(intro_banner)
            .child(speaker_row)
            .child(dialogue_panel);

        // Progress dots row.
        let mut dots = view().flex_row().items_center().gap(px(6.0));
        for i in 0..total {
            let current = i == idx;
            let seen = i < idx;
            dots = dots.child(
                view()
                    .w(px(if current { 18.0 } else { 7.0 }))
                    .h(px(7.0))
                    .rounded(px(999.0))
                    .bg(if current {
                        hex(speaker_accent)
                    } else if seen {
                        hexa(speaker_accent, 0.48)
                    } else {
                        hexa(0xffffff, 0.22)
                    }),
            );
        }

        let back_enabled = idx > 0;
        let back_btn = view()
            .min_w(px(78.0))
            .px(px(12.0))
            .py(px(9.0))
            .rounded(px(10.0))
            .bg(hexa(0xffffff, if back_enabled { 0.11 } else { 0.04 }))
            .border_1()
            .border_color(hexa(0xffffff, if back_enabled { 0.22 } else { 0.08 }))
            .items_center()
            .justify_center()
            .opacity(if back_enabled { 1.0 } else { 0.45 })
            .active(|s| s.opacity(0.75).scale(0.97))
            .test_id("story-cutscene-back")
            .on_press(move || {
                if back_enabled {
                    sound::play(Cue::Tap, 0.2, 0.95);
                    app.prev_scenario_cutscene();
                }
            })
            .child(bold("← Back", 12.5, 0xf5f1e7));

        let next_label = if !is_last {
            "Next →"
        } else {
            match scene.kind {
                CutsceneKind::Intro => {
                    if scene.chapter.is_tutorial() {
                        "Begin Tutorial →"
                    } else {
                        "To Battle →"
                    }
                }
                CutsceneKind::Outro => "Continue →",
            }
        };
        let next_bg = if is_last {
            if is_undead_act { 0x2a8f85 } else { palette::GO }
        } else {
            speaker_accent
        };
        let next_fg = if is_last { 0xffffff } else { 0x16120e };

        let next_btn = view()
            .min_w(px(124.0))
            .px(px(16.0))
            .py(px(9.0))
            .rounded(px(10.0))
            .bg(hex(next_bg))
            .border_1()
            .border_color(hexa(0xffffff, 0.25))
            .items_center()
            .justify_center()
            .active(|s| s.opacity(0.84).scale(0.98))
            .test_id("story-cutscene-next")
            .on_press(move || {
                sound::play(Cue::Tap, 0.28, 1.02);
                app.step_next_scenario_cutscene();
            })
            .child(bold(next_label, 13.0, next_fg));

        let footer = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(back_btn)
            .child(
                view()
                    .items_center()
                    .gap(px(4.0))
                    .child(dots)
                    .child(label(format!("{} / {}", idx + 1, total), 10.5, 0xc7bfb2)),
            )
            .child(next_btn);

        Some(
            view()
                .absolute()
                .inset_0()
                .bg(hexa(scrim, 0.82))
                .items_center()
                .justify_center()
                .px(px(16.0))
                .pt_safe_area_plus(px(18.0))
                .pb_safe_area_plus(px(18.0))
                .test_id("story-cutscene-overlay")
                .child(
                    view()
                        .w_full()
                        .max_w(px(500.0))
                        .gap(px(14.0))
                        .bind_motion(&motion().entering(MotionPreset::PopIn))
                        .child(top_bar)
                        .child(card)
                        .child(footer),
                ),
        )
    })
}
