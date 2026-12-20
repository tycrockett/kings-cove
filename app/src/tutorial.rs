//! Semi-guided solo scenario HUD: compact Objective pill, Old Torsten's
//! collapsible harbor guide note, reactive rival/guide barks, and helper
//! queries feeding non-intrusive board and dock hint overlays.

use std::f32::consts::TAU;

use kings_cove_engine::{Phase, ScenarioHintTarget, ScenarioId, ScenarioSpeaker};
use nsh_core::prelude::*;

use crate::{
    art,
    hud::{bold, label},
    nudge::Anchor,
    palette::{self, hex, hexa},
    sound::{self, Cue},
    sprites,
    state::{AppState, DockSide, Menu, Mode},
};

/// Readable medieval-inspired serif stack used exclusively for NPC dialogue text.
pub(crate) const DIALOGUE_SERIF: &str = "Alegreya, Palatino, 'Palatino Linotype', 'Book Antiqua', Georgia, serif";
/// Dark charcoal background for the dedicated NPC dialogue container (`#353535`).
const DIALOGUE_BG: u32 = 0x353535;
/// Warm off-white text color for NPC dialogue (`#F5F1E7`).
pub(crate) const DIALOGUE_TEXT: u32 = 0xF5F1E7;

/// Data-driven NPC profile for tutorial and future campaign dialogue panels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NpcProfile {
    pub portrait_uri: &'static str,
    pub name: &'static str,
    pub occupation: &'static str,
}

/// Resolves the illustrated portrait and identity metadata for a scenario speaker,
/// adapting evolving roles (such as Halvar's arc) to `chapter` when provided.
pub fn npc_profile(speaker: ScenarioSpeaker) -> NpcProfile {
    npc_profile_in(speaker, None)
}

pub fn npc_profile_in(speaker: ScenarioSpeaker, chapter: Option<ScenarioId>) -> NpcProfile {
    let portrait_uri = match speaker {
        ScenarioSpeaker::Torsten => sprites::PORTRAIT_TORSTEN,
        ScenarioSpeaker::Halvar => sprites::PORTRAIT_HALVAR,
        ScenarioSpeaker::BailiffOrm => sprites::PORTRAIT_BAILIFF_ORM,
        ScenarioSpeaker::TorstenUndead => sprites::PORTRAIT_TORSTEN_UNDEAD,
        ScenarioSpeaker::Maren => sprites::PORTRAIT_MAREN,
        ScenarioSpeaker::MarenUndead => sprites::PORTRAIT_MAREN_UNDEAD,
        ScenarioSpeaker::Valen => sprites::PORTRAIT_VALEN,
        ScenarioSpeaker::Cassian => sprites::PORTRAIT_CASSIAN,
        ScenarioSpeaker::AnchorWarden => sprites::PORTRAIT_ANCHOR_WARDEN,
    };
    let occupation = chapter.map_or_else(|| speaker.role(), |c| speaker.role_in(c));
    NpcProfile { portrait_uri, name: speaker.name(), occupation }
}

/// Signature `(accent, card_bg)` color pairing for a scenario speaker.
pub(crate) fn speaker_theme(speaker: ScenarioSpeaker) -> (u32, u32) {
    match speaker {
        ScenarioSpeaker::Halvar => (0xe85d4a, 0x261513),
        ScenarioSpeaker::BailiffOrm => (0xd96b52, 0x261614),
        ScenarioSpeaker::Torsten => (palette::GOLD, 0x1f1912),
        ScenarioSpeaker::TorstenUndead => (0x67d8c6, 0x102226),
        ScenarioSpeaker::Maren => (0x6ea8e5, 0x131d29),
        ScenarioSpeaker::MarenUndead => (0x7ce0d3, 0x102124),
        ScenarioSpeaker::Valen => (0xe5a147, 0x261a11),
        ScenarioSpeaker::Cassian => (0xf2c14e, 0x281714),
        ScenarioSpeaker::AnchorWarden => (0x4ec4c9, 0x0d1b20),
    }
}

/// Renders a 56×56 illustrated medieval NPC portrait with subtly rounded corners.
fn npc_portrait(uri: &'static str) -> View {
    view()
        .size(px(56.0))
        .rounded(px(8.0))
        .overflow_hidden()
        .test_id("tutorial-npc-portrait")
        .child(
            canvas(move || {
                Painter::new().draw_image(uri, bounds(point(px(0.0), px(0.0)), size(px(56.0), px(56.0))))
            })
            .size(px(56.0)),
        )
}

/// Typewriter dialogue reveal: reveals characters at ~55 chars/sec with brief
/// natural pauses after sentence-ending punctuation, returning `(visible_slice, done)`.
pub(crate) fn revealed_dialogue(full: &str, started_ms: f64, now_ms: f64) -> (&str, bool) {
    if started_ms <= 0.0 {
        return (full, true);
    }
    let elapsed = (now_ms - started_ms).max(0.0);
    let mut cost_ms = 0.0_f64;
    for (byte_idx, ch) in full.char_indices() {
        let step_ms = match ch {
            '.' | '!' | '?' => 110.0,
            ',' | '—' | ';' | ':' => 55.0,
            ' ' => 12.0,
            _ => 18.0,
        };
        if cost_ms + step_ms > elapsed {
            return (&full[..byte_idx], false);
        }
        cost_ms += step_ms;
    }
    (full, true)
}

/// Renders dialogue text with a smooth RPG-style typewriter reveal while reserving
/// the exact final height before animation begins so nothing beneath shifts.
pub(crate) fn dialogue_reveal_box(
    app: AppState,
    full_text: String,
    started_ms: f64,
    text_size: f32,
    text_color: u32,
    font_family: Option<&'static str>,
    medium_weight: bool,
) -> View {
    let full_for_reveal = full_text.clone();
    // Memoize the displayed string so `dynamic` only updates the text node when a
    // new character or cursor blink actually changes, stopping completely once revealed.
    let visible_text = computed(move || {
        let now = app.clock.get();
        let (shown, done) = revealed_dialogue(&full_for_reveal, started_ms, now);
        if done {
            shown.to_owned()
        } else {
            let blink = ((now / 260.0) as u64).is_multiple_of(2);
            if blink { format!("{shown}▍") } else { shown.to_owned() }
        }
    });

    let make_style = move |t: nsh_core::element::Text| {
        let t = t.text_size(px(text_size)).text_color(hex(text_color));
        let t = if let Some(fam) = font_family { t.font_family(fam) } else { t };
        if medium_weight { t.font_weight(FontWeight::MEDIUM) } else { t }
    };

    // Invisible full-text spacer locks exact final height; live revealed text overlays at (0, 0).
    view()
        .w_full()
        .child(make_style(text(full_text)).opacity(0.0).pointer_events(PointerEvents::None))
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .pointer_events(PointerEvents::None)
                .child(dynamic(move || Some(make_style(text(visible_text.get()))))),
        )
}

/// Data-driven NPC header + charcoal dialogue section rendered inside the tutorial modal.
fn npc_dialogue_section(
    app: AppState,
    profile: NpcProfile,
    dialogue: String,
    started_ms: f64,
    controls: View,
) -> View {
    let header = view()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .child(npc_portrait(profile.portrait_uri))
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(bold(profile.name, 14.0, palette::INK))
                .child(label(profile.occupation, 11.0, palette::MUTED)),
        )
        .child(controls.self_start());

    let dialogue_box = view()
        .w_full()
        .p(px(12.0))
        .rounded(px(8.0))
        .bg(hex(DIALOGUE_BG))
        .test_id("tutorial-npc-dialogue")
        .child(dialogue_reveal_box(
            app,
            dialogue,
            started_ms,
            13.5,
            DIALOGUE_TEXT,
            Some(DIALOGUE_SERIF),
            false,
        ));

    view().w_full().gap(px(10.0)).child(header).child(dialogue_box)
}

/// True when a modal or sheet (other than the Build sub-tray) is covering the
/// board so non-intrusive tutorial tooltips should step out of the way.
fn modals_blocking_hints(app: AppState) -> bool {
    app.is_spectating()
        || app.dock_drag.get().is_some()
        || app.inspect.get().is_some()
        || app.units_open.get()
        || app.menu.get() != Menu::Closed
        || app.rules_open.get()
        || app.spellbook_open.get()
        || app.economy_resource.with(Option::is_some)
        || app.trade_open.get()
        || app.mage_upgrade.get().is_some()
        || app.confirm_end_turn.get()
        || app.history_open.get()
        || app.players_open.get()
        || app.reactions_open.get()
        || app.season_open.get()
}

fn is_empty_corner(app: AppState, v: kings_cove_engine::VertexId) -> bool {
    app.view.with(|view| {
        view.as_ref()
            .and_then(|mv| mv.game.as_ref())
            .is_some_and(|g| g.building(v).is_none())
    })
}

fn is_active_tutorial_turn(app: AppState) -> bool {
    if !app.is_local_scenario()
        || app.has_scenario_cutscene()
        || app.scenario_bark.with(Option::is_some)
        || app.scenario_turn_waiting.get()
        || app.scenario_beat_active.get()
    {
        return false;
    }
    app.view.with(|v| {
        let mv = v.as_ref()?;
        let g = mv.game.as_ref()?;
        Some(!mv.ended && matches!(g.phase, Phase::Playing) && g.is_active(mv.seat))
    }) == Some(true)
}

/// Active dock-button tutorial hint (`Build`, `Road`, `Outpost`, `EndTurn`,
/// `Trade`, or `Spells`), when the current objective points at a HUD button
/// and nothing covers the board.
///
/// For Road / Outpost construction steps:
/// 1. Before opening Build: points at **Build**.
/// 2. After opening Build (once the card collapse animation completes): points
///    directly at **Road** or **Outpost** to guide the eyes back to the dock.
/// 3. Once `Mode::Road` / `Mode::Outpost` is active: [`board_hint`] highlights
///    the glowing edge or corner directly on the board.
pub fn hud_hint(app: AppState) -> Option<(Anchor, String)> {
    if !is_active_tutorial_turn(app)
        || modals_blocking_hints(app)
        || app.scenario_hud_hint_hold.get()
        || app.mode.get() != Mode::Idle
    {
        return None;
    }
    let build_open = app.build_open.get();
    app.scenario_guidance.with(|g| {
        let hint = g.as_ref()?.hint.as_ref()?;
        if build_open {
            match hint.target {
                ScenarioHintTarget::Edge(_) => Some((Anchor::Road, "Tap Road to lay a road".to_owned())),
                ScenarioHintTarget::Vertex(v) if is_empty_corner(app, v) => {
                    Some((Anchor::Outpost, "Tap Outpost to raise an Outpost".to_owned()))
                }
                _ => None,
            }
        } else {
            match hint.target {
                ScenarioHintTarget::EndTurn => Some((Anchor::EndTurn, hint.tooltip.clone())),
                ScenarioHintTarget::Trade => Some((Anchor::Trade, hint.tooltip.clone())),
                ScenarioHintTarget::Spells => Some((Anchor::Spells, hint.tooltip.clone())),
                ScenarioHintTarget::Edge(_) => Some((Anchor::Build, "Tap Build to lay a Road".to_owned())),
                ScenarioHintTarget::Vertex(v) if is_empty_corner(app, v) => {
                    Some((Anchor::Build, "Tap Build to raise an Outpost".to_owned()))
                }
                ScenarioHintTarget::Tile(_) | ScenarioHintTarget::Vertex(_) => None,
            }
        }
    })
}

/// Active board-space tutorial hint (`Tile`, `Edge`, or `Vertex`) for glowing
/// highlight rings and floating non-intrusive tooltips.
pub fn board_hint(app: AppState) -> Option<(ScenarioHintTarget, String)> {
    if !is_active_tutorial_turn(app) || modals_blocking_hints(app) {
        return None;
    }
    let mode = app.mode.get();
    let build_open = app.build_open.get();
    app.scenario_guidance.with(|g| {
        let g = g.as_ref()?;
        let hint = g.hint.as_ref()?;
        match hint.target {
            ScenarioHintTarget::Tile(dest_tile) if !build_open => {
                // During the multi-select step ("Move Both Knights Together"), highlight the
                // stacked Knights' tile first until the player taps it to enter `Mode::TileUnits`,
                // then point straight at the destination tile to move both together!
                if g.title == "Move Both Knights Together"
                    && let Some(stack_tile) = hint.focus_tile
                    && stack_tile != dest_tile
                    && !matches!(mode, Mode::TileUnits(t, _) if t == stack_tile)
                {
                    return Some((
                        ScenarioHintTarget::Tile(stack_tile),
                        "Tap this tile to multi-select both Knights".to_owned(),
                    ));
                }
                Some((hint.target, hint.tooltip.clone()))
            }
            ScenarioHintTarget::Edge(_) if mode == Mode::Road => Some((hint.target, hint.tooltip.clone())),
            ScenarioHintTarget::Vertex(v) if is_empty_corner(app, v) => {
                (mode == Mode::Outpost).then(|| (hint.target, hint.tooltip.clone()))
            }
            ScenarioHintTarget::Vertex(v) if !build_open => {
                let is_damaged_own = app.view.with(|view| {
                    let mv = view.as_ref()?;
                    let g = mv.game.as_ref()?;
                    let b = g.building(v)?;
                    Some(b.owner == mv.seat && b.hp < g.building_max_hp(v))
                }) == Some(true);
                let tip = if is_damaged_own && matches!(mode, Mode::Unit(_)) {
                    "Tap this damaged Outpost to repair it".to_owned()
                } else {
                    hint.tooltip.clone()
                };
                Some((hint.target, tip))
            }
            _ => None,
        }
    })
}

/// Floating board-space tooltip text for the active tutorial hint.
/// Hidden while the player is actively commanding units/combat or has collapsed
/// the guide card so the floating pill never covers active gameplay!
pub fn board_tooltip(app: AppState) -> Option<(ScenarioHintTarget, String)> {
    let mode = app.mode.get();
    let guide_open = app.scenario_guide_expanded.get();
    // Never cover units/battlefield while commanding units, targeting spells, or confirming combat.
    if matches!(
        mode,
        Mode::Unit(_)
            | Mode::TileUnits(..)
            | Mode::ConfirmAttack(..)
            | Mode::ConfirmGroupAttack(..)
            | Mode::ConfirmWardMove(..)
            | Mode::ConfirmGroupWardMove(..)
            | Mode::MageSpell(..)
            | Mode::Cast(..)
    ) {
        return None;
    }
    // Only show the floating pill when the guide card is open, or while placing a Road/Outpost in guided chapters.
    let placing_guided = matches!(mode, Mode::Road | Mode::Outpost)
        && app.active_scenario.get().is_some_and(|id| id.is_guided());
    if !guide_open && !placing_guided {
        return None;
    }
    board_hint(app)
}

/// Compact Objective pill + collapsible Old Torsten harbor guide card pinned
/// cleanly below the top bar. Animates smoothly folding up into the pill on
/// collapse and never blocks board panning outside its bounds.
pub fn objective_overlay(app: AppState) -> impl IntoElement {
    let owner = Owner::current();
    let card_mounted = signal(app.scenario_guide_expanded.get_untracked());
    let anim_task = stored(None::<Spawned<()>>);
    let was_expanded = stored(app.scenario_guide_expanded.get_untracked());
    let (card_y, card_scale, card_opacity) = (animated_value(0.0), animated_value(1.0), animated_value(1.0));
    let pill_scale = animated_value(1.0);

    effect(move || {
        let active = app.is_local_scenario() && !app.has_scenario_cutscene() && !app.scenario_turn_waiting.get();
        let expanded = app.scenario_guide_expanded.get();
        if !active {
            if let Some(t) = anim_task.replace(None) {
                t.cancel();
            }
            was_expanded.replace(false);
            card_mounted.set(false);
            card_y.set(0.0);
            card_scale.set(1.0);
            card_opacity.set(1.0);
            pill_scale.set(1.0);
            return;
        }
        let prev = was_expanded.replace(expanded);
        if prev == expanded {
            if expanded && !card_mounted.get_untracked() {
                card_mounted.set(true);
                card_y.set(0.0);
                card_scale.set(1.0);
                card_opacity.set(1.0);
            }
            return;
        }
        if let Some(t) = anim_task.replace(None) {
            t.cancel();
        }
        let start = nsh_core::time::now();
        if expanded {
            card_mounted.set(true);
            card_y.set(-28.0);
            card_scale.set(0.76);
            card_opacity.set(0.0);
            let task = owner.run(|| {
                spawn(async move {
                    const DUR_MS: f64 = 200.0;
                    loop {
                        next_frame().await;
                        let elapsed = nsh_core::time::now().saturating_duration_since(start).as_secs_f64() * 1000.0;
                        let t = (elapsed / DUR_MS).clamp(0.0, 1.0) as f32;
                        let ease = 1.0 - (1.0 - t).powi(3);
                        card_y.set(-28.0 * (1.0 - ease));
                        card_scale.set(0.76 + 0.24 * ease);
                        card_opacity.set(ease);
                        if t >= 1.0 {
                            break;
                        }
                    }
                })
            });
            anim_task.replace(Some(task));
        } else if card_mounted.get_untracked() {
            // Smoothly shrink and glide the card straight up into the Objective Pill,
            // with a subtle catch-pulse on the pill as it tucks away.
            let task = owner.run(|| {
                spawn(async move {
                    const DUR_MS: f64 = 240.0;
                    loop {
                        next_frame().await;
                        let elapsed = nsh_core::time::now().saturating_duration_since(start).as_secs_f64() * 1000.0;
                        let t = (elapsed / DUR_MS).clamp(0.0, 1.0) as f32;
                        let ease = t * t * (3.0 - 2.0 * t);
                        card_y.set(-54.0 * ease);
                        card_scale.set(1.0 - 0.58 * ease);
                        card_opacity.set((1.0 - t * 1.15).clamp(0.0, 1.0));
                        // Catch-pulse on the pill during the second half of the tuck.
                        let pulse = if t >= 0.55 {
                            let pt = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
                            (pt * std::f32::consts::PI).sin() * 0.08
                        } else {
                            0.0
                        };
                        pill_scale.set(1.0 + pulse);
                        if t >= 1.0 {
                            pill_scale.set(1.0);
                            card_mounted.set(false);
                            card_y.set(0.0);
                            card_scale.set(1.0);
                            card_opacity.set(1.0);
                            break;
                        }
                    }
                })
            });
            anim_task.replace(Some(task));
        }
    });

    dynamic(move || {
        if !app.is_local_scenario() || app.has_scenario_cutscene() || app.scenario_turn_waiting.get() {
            return None;
        }
        // Hide while full-screen victory or blocking sheets are open.
        let finished = app.view.with(|v| {
            v.as_ref()
                .and_then(|mv| mv.game.as_ref())
                .is_some_and(|g| matches!(g.phase, Phase::Finished { .. }))
        });
        if finished && !app.victory_dismissed.get() {
            return None;
        }
        if app.menu.get() != Menu::Closed
            || app.rules_open.get()
            || app.spellbook_open.get()
            || app.trade_open.get()
            || app.history_open.get()
        {
            return None;
        }
        let guidance = app.scenario_guidance.get()?;
        let active_achievement = app.scenario_achievement.get();
        let expanded = app.scenario_guide_expanded.get();
        let show_card = card_mounted.get();
        let checklist_open = app.scenario_checklist_open.get();
        let hud = app.hud.get();
        let side = app.dock_side.get();
        let top_offset = if hud.top > 0.0 { hud.top + 8.0 } else { 64.0 };
        let left_pad = if side == DockSide::Left { hud.side_w + 12.0 } else { 12.0 };
        let right_pad = if side == DockSide::Right { hud.side_w + 12.0 } else { 12.0 };

        let done_count = guidance.objectives.iter().filter(|o| o.done).count();
        let total_count = guidance.objectives.len().max(1);
        let pct = (done_count as f32 / total_count as f32).clamp(0.0, 1.0);

        let checklist_badge = view()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(3.0))
            .rounded(px(999.0))
            .bg(hex(if guidance.completed || checklist_open { palette::GO } else { palette::GOLD }))
            .test_id("tutorial-checklist-toggle")
            .active(|s| s.opacity(0.78).scale(0.96))
            .on_press(move || {
                sound::play(Cue::Tap, 0.25, 1.0);
                app.toggle_scenario_checklist();
            })
            .child(
                canvas(move || {
                    let fg = if guidance.completed || checklist_open { 0xffffff } else { palette::INK };
                    art::check_icon(Painter::new(), 10.5, fg)
                })
                .size(px(10.5)),
            )
            .child(bold(
                format!("{done_count}/{total_count}"),
                11.0,
                if guidance.completed || checklist_open { 0xffffff } else { palette::INK },
            ));

        let chevron = if expanded { "▾" } else { "▸" };
        let pill = view()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .pl(px(6.0))
            .pr(px(11.0))
            .py(px(5.5))
            .rounded(px(999.0))
            .bg(hexa(0x1f1811, 0.90))
            .border_1()
            .border_color(hexa(palette::GOLD, 0.72))
            .shadow_md()
            .bind_scale(&pill_scale)
            .test_id("tutorial-objective-pill")
            .child(checklist_badge)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .active(|s| s.opacity(0.80))
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.25, 1.0);
                        app.focus_scenario_hint();
                    })
                    .child(bold(guidance.title.clone(), 12.5, 0xfffdf6))
                    .child(label(chevron, 12.0, palette::GOLD)),
            );

        let checklist_section = checklist_open.then(|| {
            let active_idx = guidance.step.saturating_sub(1);
            let current_item = if guidance.completed {
                guidance.objectives.last()
            } else {
                guidance
                    .objectives
                    .get(active_idx)
                    .filter(|obj| !obj.done)
                    .or_else(|| guidance.objectives.iter().find(|obj| !obj.done))
                    .or_else(|| guidance.objectives.last())
            };
            let current_row = current_item.map(|obj| {
                let is_current = !guidance.completed && !obj.done;
                let icon = if obj.done {
                    view()
                        .size(px(16.0))
                        .rounded(px(999.0))
                        .bg(hex(palette::GO))
                        .items_center()
                        .justify_center()
                        .child(canvas(move || art::check_icon(Painter::new(), 9.5, 0xffffff)).size(px(9.5)))
                } else {
                    view()
                        .size(px(16.0))
                        .rounded(px(999.0))
                        .bg(hexa(palette::GOLD, 0.28))
                        .border_1()
                        .border_color(hex(palette::GOLD))
                        .items_center()
                        .justify_center()
                        .child(view().size(px(6.5)).rounded(px(999.0)).bg(hex(palette::GOLD)))
                };
                let row = view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(7.0))
                    .py(px(4.5))
                    .rounded(px(8.0))
                    .bg(if is_current { hexa(palette::GOLD, 0.16) } else { hexa(0x000000, 0.0) })
                    .test_id("tutorial-checklist-item")
                    .child(icon)
                    .child(
                        text(obj.title.clone())
                            .flex_1()
                            .text_size(px(12.0))
                            .font_weight(if is_current { FontWeight::BOLD } else { FontWeight::MEDIUM })
                            .text_color(if obj.done {
                                hexa(palette::MUTED, 0.85)
                            } else {
                                hex(palette::INK)
                            }),
                    );
                if obj.done {
                    row.child(bold("Done", 10.0, palette::GO))
                } else {
                    row.child(
                        view()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(999.0))
                            .bg(hex(palette::GOLD))
                            .child(bold("Now", 9.5, palette::INK)),
                    )
                }
            });

            let bar_w = 290.0_f32;
            view()
                .w_full()
                .pt(px(6.0))
                .mt(px(4.0))
                .border_t(px(1.0))
                .border_color(hexa(palette::WOOD, 0.25))
                .gap(px(5.0))
                .test_id("tutorial-checklist-panel")
                .child(
                    view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(bold("Checklist", 11.5, palette::INK))
                        .child(label(format!("{done_count} of {total_count} complete"), 10.5, palette::MUTED)),
                )
                .child(
                    view()
                        .w_full()
                        .h(px(5.0))
                        .rounded(px(999.0))
                        .bg(hexa(palette::WOOD, 0.20))
                        .overflow_hidden()
                        .child(
                            view()
                                .h_full()
                                .w(px((bar_w * pct).max(if done_count > 0 { 10.0 } else { 0.0 })))
                                .rounded(px(999.0))
                                .bg(hex(palette::GO)),
                        ),
                )
                .child(current_row)
        });

        let guide_started_ms = app.scenario_guide_started_ms.get();
        let active_id = app.active_scenario.get();
        let next_chapter = active_id.and_then(|id| id.next());
        let guide_card = show_card.then(|| {
            let profile = npc_profile_in(guidance.guide_speaker, active_id);
            let controls = view()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(
                    view()
                        .px(px(7.0))
                        .py(px(2.5))
                        .rounded(px(999.0))
                        .bg(if checklist_open {
                            hexa(palette::GO, 0.16)
                        } else {
                            hexa(palette::WOOD, 0.12)
                        })
                        .active(|s| s.opacity(0.65))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.2, 1.0);
                            app.toggle_scenario_checklist();
                        })
                        .child(bold(
                            if checklist_open { "Hide list" } else { "Checklist" },
                            10.5,
                            if checklist_open { palette::GO } else { palette::INK },
                        )),
                )
                .child(
                    view()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .active(|s| s.opacity(0.55))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.2, 1.0);
                            app.scenario_guide_expanded.set(false);
                            app.scenario_checklist_open.set(false);
                        })
                        .child(bold("✕", 11.5, palette::MUTED)),
                );

            let from_tutorial = app.scenario_from_tutorial.get();
            let paid = app.auth_token.with(Option::is_some)
                && app.account.with(|a| a.as_ref().is_some_and(|a| a.owns_game));
            let finale_actions = guidance.completed.then(|| {
                let mut row = view().w_full().flex_row().gap(px(8.0)).pt(px(4.0));
                if from_tutorial {
                    row = row.child(
                        view()
                            .flex_1()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(hex(palette::GO))
                            .items_center()
                            .justify_center()
                            .active(|s| s.opacity(0.8).scale(0.98))
                            .test_id("tutorial-finish-button")
                            .on_press(move || {
                                sound::play(Cue::Tap, 0.3, 1.0);
                                app.finish_tutorial();
                            })
                            .child(bold(if paid { "Story Map →" } else { "Continue →" }, 12.0, 0xffffff)),
                    );
                    return row;
                }
                if let Some(next_id) = next_chapter {
                    row = row.child(
                        view()
                            .flex_1()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(hex(palette::GO))
                            .items_center()
                            .justify_center()
                            .active(|s| s.opacity(0.8).scale(0.98))
                            .test_id("story-next-chapter-button")
                            .on_press(move || {
                                sound::play(Cue::Tap, 0.3, 1.0);
                                app.start_scenario(next_id);
                            })
                            .child(bold(format!("Ch. {} · {} →", next_id.chapter_number(), next_id.title()), 12.0, 0xffffff)),
                    );
                }
                row.child(
                    view()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .bg(hexa(palette::WOOD, 0.16))
                        .border_1()
                        .border_color(hexa(palette::WOOD, 0.45))
                        .items_center()
                        .justify_center()
                        .active(|s| s.opacity(0.8).scale(0.98))
                        .test_id("story-back-to-map-button")
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.25, 1.0);
                            app.exit_to_campaign();
                        })
                        .child(bold("Story Map", 12.0, palette::INK)),
                )
            });

            let card = view()
                .w_full()
                .max_w(px(340.0))
                .px(px(12.0))
                .py(px(10.0))
                .rounded(px(12.0))
                .bg(hexa(palette::PAPER, 0.96))
                .border_1()
                .border_color(hexa(palette::WOOD, 0.55))
                .shadow_md()
                .gap(px(6.0))
                .bind_translate_y(&card_y)
                .bind_scale(&card_scale)
                .bind_opacity(&card_opacity)
                .test_id("tutorial-guide-card")
                .on_press(move || {
                    if app.scenario_guide_started_ms.get_untracked() > 0.0 {
                        app.reveal_scenario_guide_now();
                    }
                })
                .child(npc_dialogue_section(
                    app,
                    profile,
                    guidance.guide_line.clone(),
                    guide_started_ms,
                    controls,
                ))
                .child(checklist_section)
                .child(finale_actions);
            if expanded { card } else { card.pointer_events(PointerEvents::None) }
        });

        let header_slot = match active_achievement {
            Some(ach) => achievement_toast(app, ach),
            None => pill,
        };

        Some(
            view()
                .absolute()
                .top(px(top_offset))
                .left(px(left_pad))
                .right(px(right_pad))
                .items_center()
                .gap(px(8.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(header_slot)
                .child(guide_card),
        )
    })
}

/// Celebratory achievement toast popped in the top header slot whenever a tutorial
/// objective is completed, complete with a painted golden trophy medallion,
/// radiating sparkle burst, and progress bar.
fn achievement_toast(app: AppState, ach: crate::state::ScenarioAchievement) -> View {
    let pct = (ach.completed as f32 / ach.total.max(1) as f32).clamp(0.0, 1.0);
    let started_ms = ach.started_ms;

    // Animated golden sparkle burst radiating from the trophy medallion for 900ms.
    // Quantize & halt at `None` once complete so the canvas stops repainting after 900ms.
    let sparkle_step = computed(move || {
        let elapsed = (app.clock.get() - started_ms).max(0.0);
        if elapsed >= 900.0 { None } else { Some((elapsed / 16.0).floor() as u16) }
    });
    let sparkle_burst = canvas(move || {
        let Some(step) = sparkle_step.get() else {
            return Painter::new();
        };
        let t = ((step as f32 * 16.0) / 900.0).clamp(0.0, 1.0);
        let mut p = Painter::new();
        let (cx, cy) = (26.0_f32, 26.0_f32);
        if t < 1.0 {
            let ease = 1.0 - (1.0 - t).powi(3);
            let fade = (1.0 - t).powf(1.4);
            // Expanding golden halo ring.
            p = p.stroke_color(hexa(palette::GOLD, 0.65 * fade)).line_width(2.2 * (1.0 - 0.5 * t));
            p = art::circle(p, (cx, cy), 14.0 + 18.0 * ease).stroke();
            // 10 radiating golden star-sparks.
            for i in 0..10 {
                let angle = (i as f32 / 10.0) * TAU + 0.18;
                let reach = if i % 2 == 0 { 24.0 } else { 17.0 };
                let r = 11.0 + reach * ease;
                let sx = cx + angle.cos() * r;
                let sy = cy + angle.sin() * r;
                let dot_r = if i % 2 == 0 { 2.8 } else { 1.9 } * (1.0 - 0.55 * t);
                let col = if i % 2 == 0 { 0xffe484 } else { palette::GOLD };
                p = p.fill_color(hexa(col, 0.95 * fade));
                p = art::circle(p, (sx, sy), dot_r).fill();
            }
        }
        p
    })
    .size(px(52.0))
    .absolute()
    .left(px(-6.0))
    .top(px(-6.0))
    .pointer_events(PointerEvents::None);

    let medallion = view()
        .size(px(40.0))
        .items_center()
        .justify_center()
        .child(sparkle_burst)
        .child(
            view()
                .size(px(36.0))
                .rounded(px(999.0))
                .bg(hexa(palette::GOLD, 0.22))
                .border_2()
                .border_color(hex(palette::GOLD))
                .items_center()
                .justify_center()
                .child(canvas(move || art::trophy_icon(Painter::new(), 18.0)).size(px(18.0))),
        );

    let bar_w = 336.0_f32;
    view()
        .w_full()
        .max_w(px(340.0))
        .rounded(px(14.0))
        .bg(hexa(0x1b150e, 0.96))
        .border_2()
        .border_color(hex(palette::GOLD))
        .shadow_md()
        .overflow_hidden()
        .test_id("tutorial-achievement-toast")
        .bind_motion(&motion().entering(MotionPreset::PopIn))
        .on_press(move || {
            sound::play(Cue::Tap, 0.2, 1.0);
            app.dismiss_scenario_achievement();
        })
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .px(px(12.0))
                .py(px(9.0))
                .child(medallion)
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(
                            text("OBJECTIVE COMPLETE")
                                .text_size(px(9.5))
                                .font_weight(FontWeight::BOLD)
                                .letter_spacing(px(1.1))
                                .text_color(hex(palette::GOLD)),
                        )
                        .child(bold(ach.title.clone(), 13.5, 0xfffdf6)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .px(px(8.0))
                        .py(px(4.0))
                        .rounded(px(999.0))
                        .bg(hex(palette::GO))
                        .child(canvas(move || art::check_icon(Painter::new(), 10.0, 0xffffff)).size(px(10.0)))
                        .child(bold(format!("{}/{}", ach.completed, ach.total), 11.0, 0xffffff)),
                ),
        )
        .child(
            view()
                .w_full()
                .h(px(4.0))
                .bg(hexa(palette::GOLD, 0.18))
                .child(
                    view()
                        .h_full()
                        .w(px((bar_w * pct).max(12.0)))
                        .bg(hex(palette::GOLD)),
                ),
        )
}

/// Reactive speech banner for Halvar's low-stakes taunts and Old Torsten's
/// milestone celebrations. Stays visible until the player taps anywhere on the bubble.
pub fn bark_overlay(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if !app.is_local_scenario() || app.has_scenario_cutscene() || app.scenario_turn_waiting.get() {
            return None;
        }
        let finished = app.view.with(|v| {
            v.as_ref()
                .and_then(|mv| mv.game.as_ref())
                .is_some_and(|g| matches!(g.phase, Phase::Finished { .. }))
        });
        if finished && !app.victory_dismissed.get() {
            return None;
        }
        let bark = app.scenario_bark.get()?;
        let hud = app.hud.get();
        let side = app.dock_side.get();
        let bottom_offset = if side == DockSide::Bottom {
            (hud.dock + hud.strip + 18.0).max(118.0)
        } else {
            24.0
        };
        let left_pad = if side == DockSide::Left { hud.side_w + 16.0 } else { 16.0 };
        let right_pad = if side == DockSide::Right { hud.side_w + 16.0 } else { 16.0 };

        let profile = npc_profile_in(bark.speaker, app.active_scenario.get_untracked());
        let (accent, bg) = speaker_theme(bark.speaker);

        let continue_arrow = view()
            .size(px(24.0))
            .rounded(px(999.0))
            .bg(hexa(0xffffff, 0.12))
            .items_center()
            .justify_center()
            .self_start()
            .pointer_events(PointerEvents::None)
            .test_id("tutorial-bark-arrow")
            .child(bold("→", 13.0, 0xf5f1e7));

        let portrait_uri = profile.portrait_uri;
        let portrait = view()
            .size(px(44.0))
            .rounded(px(8.0))
            .overflow_hidden()
            .bg(hex(0x2a241e))
            .child(
                canvas(move || {
                    Painter::new().draw_image(portrait_uri, bounds(point(px(0.0), px(0.0)), size(px(44.0), px(44.0))))
                })
                .size(px(44.0)),
            );

        Some(
            view()
                .absolute()
                .bottom(px(bottom_offset))
                .left(px(left_pad))
                .right(px(right_pad))
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    view()
                        .w_full()
                        .max_w(px(348.0))
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(12.0))
                        .bg(hexa(bg, 0.96))
                        .border_2()
                        .border_color(hexa(accent, 0.85))
                        .shadow_md()
                        .gap(px(8.0))
                        .test_id("tutorial-bark-banner")
                        .bind_motion(&motion().entering(MotionPreset::PopIn))
                        .active(|s| s.opacity(0.88).scale(0.985))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.2, 1.0);
                            app.dismiss_scenario_bark();
                        })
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
                                        .gap(px(1.5))
                                        .child(bold(profile.name, 13.0, accent))
                                        .child(label(profile.occupation, 10.5, 0xd8cab2)),
                                )
                                .child(continue_arrow),
                        )
                        .child(dialogue_reveal_box(
                            app,
                            bark.line.clone(),
                            bark.started_ms,
                            13.0,
                            DIALOGUE_TEXT,
                            Some(DIALOGUE_SERIF),
                            false,
                        )),
                ),
        )
    })
}
