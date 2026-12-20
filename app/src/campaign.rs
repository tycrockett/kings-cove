//! Story Mode Campaign Sea-Chart ("The Tide That Returns" — 15 chapters across 5 Acts).
//!
//! Acts I–III (Chapters 1–9) follow the Human *Free Coves* defense (with Chapters 1–3 as the
//! guided Tutorial Trilogy). Acts IV–V (Chapters 10–15) flip to playable **Undead (*The Salt-Bound*)**
//! after the fall of King's Cove in Chapter 9.

use kings_cove_engine::{Faction, ScenarioId};
use nsh_core::prelude::*;

use crate::{
    hud::{bold, label},
    palette::{self, hex, hexa},
    sound::{self, Cue},
    state::AppState,
    tutorial,
};

const TITLE_SERIF: &str = "Alegreya, Palatino, 'Palatino Linotype', 'Book Antiqua', Georgia, serif";

pub fn screen(app: AppState) -> View {
    let body = dynamic(move || {
        let selected = app.campaign_selected.get();
        let active_act = selected.act_number();
        let is_undead_act = active_act >= 4;
        let completed_count = app.campaign_completed.with(|v| v.len());
        let unlock_all = app.campaign_unlock_all.get();

        // Subtle atmospheric shift when browsing the Drowned Reach / Rising Tide (Acts IV–V).
        let panel_bg = if is_undead_act { 0x102126 } else { 0x1b1712 };
        let panel_border = if is_undead_act { 0x56c7ba } else { palette::GOLD };
        let accent = if is_undead_act { 0x67d8c6 } else { palette::GOLD };

        // Top header bar: Back button, Campaign title + count, Unlock All toggle.
        let header = view()
            .w_full()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                view()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(hexa(0x0f161b, 0.78))
                    .border_1()
                    .border_color(hexa(0xffffff, 0.18))
                    .active(|s| s.opacity(0.75).scale(0.97))
                    .test_id("campaign-back-button")
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.25, 1.0);
                        app.close_campaign();
                    })
                    .child(bold("← Home", 12.5, 0xf5f1e7)),
            )
            .child(
                view()
                    .flex_1()
                    .items_center()
                    .gap(px(1.0))
                    .child(
                        text("The Tide That Returns")
                            .font_family(TITLE_SERIF)
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(18.0))
                            .text_color(hex(0xfffdf6))
                            .text_center(),
                    )
                    .child(label(format!("Story Mode · {completed_count} / 15 Chapters"), 11.0, accent)),
            )
            .child(
                view()
                    .px(px(9.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if unlock_all { hexa(accent, 0.24) } else { hexa(0x0f161b, 0.78) })
                    .border_1()
                    .border_color(if unlock_all { hexa(accent, 0.85) } else { hexa(0xffffff, 0.18) })
                    .active(|s| s.opacity(0.75).scale(0.97))
                    .test_id("campaign-unlock-all")
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.25, 1.0);
                        app.toggle_campaign_unlock_all();
                    })
                    .child(bold(
                        if unlock_all { "All Unlocked" } else { "Unlock All" },
                        11.0,
                        if unlock_all { accent } else { 0xd8cab2 },
                    )),
            );

        // 5 Act Tabs (Act I..V), clearly marking the Act IV Undead shift.
        let mut act_tabs = view().w_full().flex_row().gap(px(6.0)).test_id("campaign-act-tabs");
        for act in 1u8..=5 {
            let act_first = ScenarioId::ALL[(act as usize - 1) * 3];
            let is_cur = act == active_act;
            let act_undead = act >= 4;
            let tab_accent = if act_undead { 0x67d8c6 } else { palette::GOLD };
            let roman = match act {
                1 => "I",
                2 => "II",
                3 => "III",
                4 => "IV",
                _ => "V",
            };
            let act_done = ScenarioId::ALL
                .into_iter()
                .filter(|c| c.act_number() == act && app.is_chapter_completed(*c))
                .count();
            act_tabs = act_tabs.child(
                view()
                    .flex_1()
                    .py(px(6.0))
                    .px(px(4.0))
                    .rounded(px(9.0))
                    .bg(if is_cur { hexa(tab_accent, 0.22) } else { hexa(0x0f161b, 0.72) })
                    .border_1()
                    .border_color(if is_cur { hexa(tab_accent, 0.9) } else { hexa(0xffffff, 0.14) })
                    .items_center()
                    .gap(px(1.0))
                    .active(|s| s.opacity(0.8).scale(0.98))
                    .test_id(&format!("campaign-act-{act}"))
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.2, 1.0);
                        app.select_campaign_chapter(act_first);
                    })
                    .child(bold(format!("Act {roman}"), 11.5, if is_cur { 0xfffdf6 } else { 0xd8cab2 }))
                    .child(label(
                        if act_done == 3 { "3/3 ✓".to_owned() } else if act_undead { "Undead".to_owned() } else { "Human".to_owned() },
                        9.5,
                        if is_cur { tab_accent } else { 0x9fb0b8 },
                    )),
            );
        }

        // Act banner + 3 Chapter Cards for the selected Act.
        let act_banner = view()
            .w_full()
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(10.0))
            .bg(hexa(panel_bg, 0.88))
            .border_1()
            .border_color(hexa(panel_border, 0.42))
            .gap(px(2.0))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(bold(selected.act_title(), 13.5, accent))
                    .child(label(
                        if is_undead_act { "Faction: The Salt-Bound (Undead)" } else { "Faction: Free Coves (Human)" },
                        10.5,
                        0xd8cab2,
                    )),
            )
            .child(label(selected.act_summary(), 11.5, 0xe8dfd0));

        let autosave = app.scenario_autosave_info.get();
        let mut chapter_list = view().w_full().gap(px(7.0)).test_id("campaign-chapter-list");
        for ch in ScenarioId::ALL.into_iter().filter(|c| c.act_number() == active_act) {
            let is_sel = ch == selected;
            let is_done = app.is_chapter_completed(ch);
            let is_open = app.is_chapter_unlocked(ch);
            let saved_round = autosave.and_then(|(sid, rd)| (sid == ch).then_some(rd));
            let ch_undead = ch.faction() == Faction::Undead;
            let ch_accent = if ch_undead { 0x67d8c6 } else { palette::GOLD };

            let badge_bg = if is_done {
                hexa(palette::GO, 0.25)
            } else if is_sel {
                hexa(ch_accent, 0.25)
            } else {
                hexa(0xffffff, 0.08)
            };
            let badge_fg = if is_done {
                0x8ef29e
            } else if !is_open {
                0x8a959c
            } else {
                ch_accent
            };
            let status_tag = if let Some(rd) = saved_round {
                format!("Rd {rd} · Saved")
            } else if is_done {
                "Cleared ✓".to_owned()
            } else if !is_open {
                "Locked".to_owned()
            } else {
                "Ready".to_owned()
            };

            chapter_list = chapter_list.child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(11.0))
                    .py(px(9.0))
                    .rounded(px(11.0))
                    .bg(if is_sel { hexa(panel_bg, 0.96) } else { hexa(0x0f161b, 0.78) })
                    .border_2()
                    .border_color(if is_sel { hexa(ch_accent, 0.95) } else { hexa(0xffffff, 0.12) })
                    .opacity(if is_open { 1.0 } else { 0.68 })
                    .active(|s| s.opacity(0.82).scale(0.99))
                    .test_id(&format!("campaign-chapter-{}", ch.chapter_number()))
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.2, 1.0);
                        app.select_campaign_chapter(ch);
                    })
                    .child(
                        view()
                            .size(px(34.0))
                            .rounded(px(9.0))
                            .bg(badge_bg)
                            .border_1()
                            .border_color(hexa(badge_fg, 0.6))
                            .items_center()
                            .justify_center()
                            .child(bold(
                                if is_done { "✓".to_owned() } else { format!("{:02}", ch.chapter_number()) },
                                13.5,
                                badge_fg,
                            )),
                    )
                    .child(
                        view()
                            .flex_1()
                            .gap(px(1.5))
                            .child(bold(format!("Ch. {} · {}", ch.chapter_number(), ch.title()), 13.5, 0xfffdf6))
                            .child(label(ch.subtitle(), 11.0, 0xc7bfb2)),
                    )
                    .child(
                        view()
                            .px(px(7.0))
                            .py(px(3.0))
                            .rounded(px(999.0))
                            .bg(hexa(badge_fg, 0.16))
                            .child(bold(status_tag, 10.0, badge_fg)),
                    ),
            );
        }

        // Pinned Pre-Battle Briefing Panel for the currently selected chapter.
        let sel_open = app.is_chapter_unlocked(selected);
        let sel_done = app.is_chapter_completed(selected);
        let intro_scene = selected.intro_cutscene();
        let introduced_names: Vec<&'static str> = intro_scene
            .lines
            .iter()
            .filter_map(|l| l.intro.map(|i| i.name))
            .collect();
        let intro_tag = (!introduced_names.is_empty()).then(|| {
            let names = introduced_names.join(" & ");
            view()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(999.0))
                .bg(hexa(accent, 0.16))
                .border_1()
                .border_color(hexa(accent, 0.45))
                .child(bold(format!("Introduces: {names}"), 10.0, accent))
        });
        let profile = tutorial::npc_profile_in(selected.guide_speaker(), Some(selected));
        let portrait_uri = profile.portrait_uri;
        let portrait = view()
            .size(px(56.0))
            .rounded(px(8.0))
            .overflow_hidden()
            .border_1()
            .border_color(hexa(accent, 0.55))
            .child(
                canvas(move || {
                    Painter::new().draw_image(portrait_uri, bounds(point(px(0.0), px(0.0)), size(px(56.0), px(56.0))))
                })
                .size(px(56.0)),
            );

        let saved_selected_round = autosave.and_then(|(sid, rd)| (sid == selected).then_some(rd));
        let resume_button = saved_selected_round.map(|rd| {
            view()
                .w_full()
                .min_h(px(42.0))
                .px(px(14.0))
                .py(px(10.0))
                .rounded(px(10.0))
                .bg(hex(if is_undead_act { 0x2a8f85 } else { palette::GO }))
                .border_1()
                .border_color(hexa(0xffffff, 0.34))
                .items_center()
                .justify_center()
                .active(|s| s.opacity(0.82).scale(0.985))
                .test_id("campaign-resume-button")
                .on_press(move || {
                    sound::play(Cue::Tap, 0.3, 1.0);
                    app.resume_scenario();
                })
                .child(bold(
                    format!("Resume Ch. {} · {} (Round {rd})", selected.chapter_number(), selected.title()),
                    14.0,
                    0xffffff,
                ))
        });

        let play_btn_label = if !sel_open {
            format!("Complete Ch. {} First (or tap Unlock All)", selected.chapter_number().saturating_sub(1))
        } else if saved_selected_round.is_some() {
            format!("Restart Ch. {} from Turn 1", selected.chapter_number())
        } else if sel_done {
            format!("Replay Ch. {} · {}", selected.chapter_number(), selected.title())
        } else {
            format!("Play Ch. {} · {}", selected.chapter_number(), selected.title())
        };

        let secondary_restart = saved_selected_round.is_some();
        let play_button = view()
            .w_full()
            .min_h(px(if secondary_restart { 36.0 } else { 42.0 }))
            .px(px(14.0))
            .py(px(if secondary_restart { 7.0 } else { 10.0 }))
            .rounded(px(10.0))
            .bg(if !sel_open {
                hexa(0x4a5258, 0.75)
            } else if secondary_restart {
                hexa(0x232629, 0.9)
            } else {
                hex(if is_undead_act { 0x2a8f85 } else { palette::GO })
            })
            .border_1()
            .border_color(if sel_open {
                hexa(0xffffff, if secondary_restart { 0.22 } else { 0.28 })
            } else {
                hexa(0xffffff, 0.12)
            })
            .items_center()
            .justify_center()
            .active(|s| s.opacity(0.82).scale(0.985))
            .test_id("campaign-play-button")
            .on_press(move || {
                if sel_open {
                    sound::play(Cue::Tap, 0.3, 1.0);
                    if secondary_restart {
                        app.clear_scenario_autosave();
                    }
                    app.start_scenario(selected);
                } else {
                    sound::play(Cue::Tap, 0.15, 0.8);
                }
            })
            .child(bold(
                play_btn_label,
                if secondary_restart { 12.5 } else { 14.0 },
                if sel_open { 0xffffff } else { 0xd0d5d9 },
            ));

        let briefing_card = view()
            .w_full()
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(hexa(panel_bg, 0.96))
            .border_2()
            .border_color(hexa(panel_border, 0.75))
            .shadow_md()
            .gap(px(9.0))
            .test_id("campaign-briefing-card")
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(portrait)
                    .child(
                        view()
                            .flex_1()
                            .gap(px(2.0))
                            .child(bold(format!("Chapter {}: {}", selected.chapter_number(), selected.title()), 14.5, 0xfffdf6))
                            .child(label(format!("{} · {}", profile.name, profile.occupation), 11.0, accent))
                            .child(intro_tag),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(hex(0x232629))
                    .child(
                        text(selected.briefing())
                            .font_family(TITLE_SERIF)
                            .text_size(px(13.0))
                            .text_color(hex(0xf5f1e7)),
                    ),
            )
            .child(resume_button)
            .child(play_button);

        Some(
            view()
                .flex_1()
                .w_full()
                .items_center()
                .pt_safe_area_plus(px(12.0))
                .pb_safe_area_plus(px(14.0))
                .px(px(14.0))
                .child(
                    view()
                        .flex_1()
                        .w_full()
                        .max_w(px(520.0))
                        .gap(px(10.0))
                        .child(header)
                        .child(act_tabs)
                        .child(act_banner)
                        .child(scroll().flex_1().min_h(px(0.0)).w_full().child(chapter_list))
                        .child(briefing_card),
                ),
        )
    });

    view().flex_1().child(crate::water_backdrop()).child(body)
}
