//! Compact medieval game-start lobby UI (separated cleanly from domain models).
//!
//! Layout hierarchy:
//! 1. Room header (muted "Match lobby", compact code + copy icon, neutral Share link button, concise summary)
//! 2. Players section ("Players (X/4)" + Add bot action, inline aligned columns, helper text)
//! 3. Collapsible Island settings (collapsed by default, dynamic summary, horizontal compact controls)
//! 4. Pinned Match actions (full-width green Start match + concise disabled reason + restrained red Cancel match)

use std::collections::BTreeSet;

use kings_cove_engine::{
    PlayerId, TeamId, balance,
    balance::{Amount, MapShape, MapSize},
    bot::Style,
    tournament as tourney,
};
use kings_cove_protocol::MatchView;
use nsh_core::prelude::*;

use crate::{
    art,
    hud::{bold, label},
    palette::{self, hex, hexa},
    sound::{self, Cue},
    sprites,
    state::AppState,
    ts_nine_slice_bg, water_backdrop,
};

/// Max width of the lobby parchment card on desktop/tablet screens.
const LOBBY_MAX_WIDTH: f32 = 456.0;
const COL_COLOR_W: f32 = 18.0;
const COL_TEAM_W: f32 = 44.0;
const COL_DIFF_W: f32 = 86.0;
const COL_REMOVE_W: f32 = 22.0;
const SETTINGS_LABEL_W: f32 = 82.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DropdownKind {
    Team(usize),
    Difficulty(usize),
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct AnchorRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct OpenDropdown {
    kind: DropdownKind,
    anchor: AnchorRect,
}

/// Concise muted match summary reflecting the actual match configuration.
fn match_summary(v: &MatchView, seat_teams: &[TeamId]) -> String {
    if let Some(tv) = v.tournament.as_ref() {
        let mode = if tv.config.random { "Random maps" } else { "Auto-sized maps" };
        return format!("Tournament · {}–{} players · {mode}", tourney::MIN_PLAYERS, tourney::MAX_PLAYERS);
    }
    let has_shared_team =
        TeamId::ALL.into_iter().any(|t| seat_teams.iter().filter(|&&st| st == t).count() > 1);
    let mode = if has_shared_team { "Team match" } else { "Free-for-all" };
    if v.random {
        return format!("{mode} · Conquest · Random island");
    }
    let s = v.settings;
    format!(
        "{mode} · Conquest · {} {} island",
        s.map_size.label().to_lowercase(),
        s.map_shape.label().to_lowercase()
    )
}

/// Dynamic single-line configuration summary shown beneath "Island settings".
fn island_summary(v: &MatchView) -> String {
    if let Some(tv) = v.tournament.as_ref() {
        let cfg = tv.config;
        if cfg.random {
            return "Random · Revealed per map".to_owned();
        }
        let sites = sites_summary(cfg.shrines, cfg.mines, cfg.mills);
        return format!("Auto-sized · {} · {sites}", cfg.map_shape.label());
    }
    if v.random {
        return "Random · Revealed at match start".to_owned();
    }
    let s = v.settings;
    let sites = sites_summary(s.shrines, s.mines, s.mills);
    format!("{} · {} · {sites}", s.map_size.label(), s.map_shape.label())
}

fn sites_summary(shrines: Amount, mines: Amount, mills: Amount) -> String {
    let entries = [(shrines, "shrines"), (mines, "mines"), (mills, "mills")];
    let active: Vec<(Amount, &str)> = entries.into_iter().filter(|&(amt, _)| amt != Amount::Off).collect();
    if active.is_empty() {
        return "No special sites".to_owned();
    }
    // Group cleanly when all active sites share the same amount (e.g. "Few shrines, mines, mills").
    let first_amt = active[0].0;
    if active.len() > 1 && active.iter().all(|&(amt, _)| amt == first_amt) {
        let names: Vec<&str> = active.iter().map(|&(_, name)| name).collect();
        return format!("{} {}", first_amt.label(), names.join(", "));
    }
    active
        .into_iter()
        .enumerate()
        .map(|(i, (amt, name))| {
            let word = if i == 0 { amt.label().to_owned() } else { amt.label().to_ascii_lowercase() };
            format!("{word} {name}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn divider() -> View {
    view().w_full().h(px(1.0)).bg(hexa(palette::WOOD_DARK, 0.16))
}

fn row_divider() -> View {
    view().w_full().h(px(1.0)).bg(hexa(palette::WOOD_DARK, 0.08))
}

/// Compact inline segmented control placed on the same horizontal row as its label.
fn setting_row<T: Copy + PartialEq + 'static>(
    title: &str,
    row_id: &str,
    options: &[T],
    current: T,
    enabled: bool,
    text_fn: fn(T) -> String,
    pick: impl Fn(T) + Copy + 'static,
) -> View {
    let segments: Vec<View> = options
        .iter()
        .map(|&option| {
            let on = option == current;
            let opt_text = text_fn(option);
            let seg_id = format!("{row_id}-{}", opt_text.to_ascii_lowercase().replace(' ', "-"));
            let seg = view()
                .flex_1()
                .min_h(px(28.0))
                .px(px(4.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .items_center()
                .justify_center()
                .bg(if on { hex(palette::INK) } else { hexa(0x000000, 0.0) })
                .opacity(if on || enabled { 1.0 } else { 0.55 })
                .test_id(&seg_id)
                .child(bold(opt_text, 11.5, if on { 0xfffdf6 } else { palette::INK }));
            if on || !enabled {
                seg
            } else {
                seg.active(|s| s.opacity(0.72)).on_press(move || {
                    sound::play(Cue::Tap, 0.3, 1.0);
                    pick(option);
                })
            }
        })
        .collect();

    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .test_id(row_id)
        .child(view().w(px(SETTINGS_LABEL_W)).flex_shrink_0().child(label(title, 12.0, palette::MUTED)))
        .child(
            view()
                .flex_1()
                .flex_row()
                .gap(px(2.0))
                .p(px(2.0))
                .rounded(px(7.0))
                .bg(hexa(palette::WOOD_DARK, 0.10))
                .border_1()
                .border_color(hexa(palette::WOOD_DARK, 0.16))
                .child(segments),
        )
}

/// Compact dropdown trigger button that measures its exact screen-space bounds
/// via [`ElementRef::measure`] so its popover opens directly beneath the trigger.
fn dropdown_trigger(
    app: AppState,
    display: String,
    width: f32,
    is_open: bool,
    enabled: bool,
    a11y_label: String,
    id: String,
    kind: DropdownKind,
    open_dropdown: Signal<Option<OpenDropdown>>,
) -> View {
    let handle = element_ref();
    let trigger = view()
        .element_ref(&handle)
        .w(px(width))
        .min_h(px(30.0))
        .px(px(6.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .bg(hex(0xfff9ea))
        .border_1()
        .border_color(hexa(palette::WOOD_DARK, if is_open { 0.65 } else { 0.28 }))
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(2.0))
        .opacity(if enabled { 1.0 } else { 0.55 })
        .label(a11y_label)
        .test_id(&id)
        .child(
            text(display)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(hex(palette::INK))
                .truncate()
                .min_w(px(0.0))
                .flex_shrink(1.0),
        )
        .child(
            canvas(move || art::chevron_down_icon(Painter::new(), 10.0, palette::MUTED))
                .size(px(10.0))
                .flex_shrink_0(),
        );
    if enabled {
        trigger.active(|s| s.opacity(0.78)).on_press(move || {
            sound::play(Cue::Tap, 0.28, 1.0);
            let cur = open_dropdown.get_untracked();
            if cur.is_some_and(|d| d.kind == kind) {
                open_dropdown.set(None);
                return;
            }
            let h = handle.clone();
            app.root.run(move || {
                spawn(async move {
                    let anchor = h
                        .measure()
                        .await
                        .map(|m| AnchorRect {
                            x: m.page.x.0,
                            y: m.page.y.0,
                            w: m.frame.size.width.0,
                            h: m.frame.size.height.0,
                        })
                        .unwrap_or(AnchorRect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 });
                    open_dropdown.set(Some(OpenDropdown { kind, anchor }));
                });
            });
        })
    } else {
        trigger
    }
}

/// Anchored parchment dropdown menu rendered above the lobby so it is never clipped by scroll containers.
fn dropdown_overlay(app: AppState, open_dropdown: Signal<Option<OpenDropdown>>) -> impl IntoElement {
    dynamic(move || {
        let dd = open_dropdown.get()?;
        let win = window();
        let vw = if win.width.0 > 0.0 { win.width.0 } else { 400.0 };
        let vh = if win.height.0 > 0.0 { win.height.0 } else { 800.0 };

        let (menu_w, est_h, items): (f32, f32, Vec<View>) = app.view.with(|v| {
            let Some(view_) = v.as_ref() else {
                return (0.0, 0.0, Vec::new());
            };
            match dd.kind {
                DropdownKind::Team(seat_idx) => {
                    if seat_idx >= view_.players.len() {
                        return (0.0, 0.0, Vec::new());
                    }
                    let current =
                        view_.teams.get(seat_idx).copied().unwrap_or_else(|| TeamId::from_index(seat_idx));
                    let seat_id = PlayerId(seat_idx as u8);
                    let rows = TeamId::ALL
                        .into_iter()
                        .map(|t| {
                            let selected = t == current;
                            view()
                                .w_full()
                                .min_h(px(34.0))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(6.0))
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .bg(if selected { hexa(palette::WOOD_DARK, 0.12) } else { hexa(0x000000, 0.0) })
                                .test_id(&format!("team-option-{seat_idx}-{}", t.number()))
                                .label(format!("Set to {}", t.label()))
                                .active(|s| s.bg(hexa(palette::WOOD_DARK, 0.16)))
                                .on_press(move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    open_dropdown.set(None);
                                    if !selected {
                                        app.set_team(Some(seat_id), t);
                                    }
                                })
                                .child(bold(t.label(), 12.5, palette::INK))
                                .child(selected.then(|| {
                                    canvas(move || art::check_icon(Painter::new(), 12.0, palette::GO)).size(px(12.0))
                                }))
                        })
                        .collect();
                    (104.0, 152.0, rows)
                }
                DropdownKind::Difficulty(seat_idx) => {
                    let Some(current) = view_.bots.get(seat_idx).copied().flatten() else {
                        return (0.0, 0.0, Vec::new());
                    };
                    let seat_id = PlayerId(seat_idx as u8);
                    let rows = Style::ALL
                        .into_iter()
                        .map(|st| {
                            let selected = st == current;
                            view()
                                .w_full()
                                .min_h(px(34.0))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(6.0))
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .bg(if selected { hexa(palette::WOOD_DARK, 0.12) } else { hexa(0x000000, 0.0) })
                                .test_id(&format!("bot-style-option-{seat_idx}-{}", st.label().to_ascii_lowercase()))
                                .label(format!("Set difficulty to {}", st.label()))
                                .active(|s| s.bg(hexa(palette::WOOD_DARK, 0.16)))
                                .on_press(move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    open_dropdown.set(None);
                                    if !selected {
                                        app.set_bot_style(seat_id, st);
                                    }
                                })
                                .child(bold(st.label(), 12.5, palette::INK))
                                .child(selected.then(|| {
                                    canvas(move || art::check_icon(Painter::new(), 12.0, palette::GO)).size(px(12.0))
                                }))
                        })
                        .collect();
                    (118.0, 118.0, rows)
                }
            }
        });

        if items.is_empty() {
            return None;
        }

        let a = dd.anchor;
        let has_anchor = a.w > 1.0 && a.h > 1.0;
        let left = if has_anchor {
            (a.x + a.w - menu_w).clamp(10.0, (vw - menu_w - 10.0).max(10.0))
        } else {
            ((vw - menu_w) * 0.5).max(10.0)
        };
        let top = if has_anchor {
            let below = a.y + a.h + 4.0;
            if below + est_h <= vh - 12.0 {
                below
            } else {
                (a.y - est_h - 4.0).max(12.0)
            }
        } else {
            (vh * 0.35).max(20.0)
        };

        Some(
            view()
                .absolute()
                .inset_0()
                .z_index(80)
                .child(
                    view()
                        .absolute()
                        .inset_0()
                        .bg(hexa(0x000000, 0.01))
                        .on_press(move || open_dropdown.set(None)),
                )
                .child(
                    view()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(menu_w))
                        .p(px(4.0))
                        .gap(px(2.0))
                        .rounded(px(8.0))
                        .bg(hex(palette::PAPER))
                        .border(px(1.5))
                        .border_color(hexa(palette::WOOD_DARK, 0.45))
                        .shadow_lg()
                        .test_id("lobby-dropdown-menu")
                        .on_press(|| {})
                        .child(items),
                ),
        )
    })
}

pub(crate) fn screen(app: AppState) -> impl IntoElement {
    let editing_name = signal(app.name.get_untracked().trim().is_empty());
    let draft_name = signal(app.name.get_untracked());
    let settings_expanded = signal(false);
    let open_dropdown: Signal<Option<OpenDropdown>> = signal(None);

    view()
        .flex_1()
        .min_h(px(0.0))
        .child(water_backdrop())
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .p_safe_area()
                .px(px(10.0))
                .py(px(10.0))
                .items_center()
                .justify_center()
                .child(dynamic(move || {
                    let busy = app.busy.get();
                    let is_editing_name = editing_name.get();
                    let is_expanded = settings_expanded.get();
                    let current_dropdown = open_dropdown.get().map(|d| d.kind);

                    app.view.with(|v| {
                        let view_ = v.as_ref()?;
                        let tv = view_.tournament.as_ref();
                        let is_tournament = tv.is_some();
                        let host_seat = match tv {
                            Some(t) => t.host,
                            None => PlayerId(0),
                        };
                        let host = view_.seat == host_seat;
                        let min_players = if is_tournament { tourney::MIN_PLAYERS } else { balance::MIN_PLAYERS };
                        let max_players = if is_tournament { tourney::MAX_PLAYERS } else { balance::MAX_PLAYERS };
                        let count = view_.players.len();
                        let seat_teams: Vec<TeamId> = (0..count)
                            .map(|i| view_.teams.get(i).copied().unwrap_or_else(|| TeamId::from_index(i)))
                            .collect();
                        let distinct_teams = seat_teams.iter().copied().collect::<BTreeSet<_>>().len();
                        let teams_ok = is_tournament || distinct_teams >= 2;
                        let can_start = host && count >= min_players && teams_ok && !busy;

                        // ----- 1. Room header -----
                        let code_for_copy = view_.code.clone();
                        let code_for_share = view_.code.clone();
                        let room_header = view()
                            .gap(px(5.0))
                            .test_id("lobby-header")
                            .child(
                                text(if is_tournament { "Tournament lobby" } else { "Match lobby" })
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hex(palette::MUTED))
                                    .letter_spacing(px(0.4)),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .active(|s| s.opacity(0.75))
                                            .on_press(move || {
                                                sound::play(Cue::Tap, 0.3, 1.0);
                                                app.copy_code(code_for_copy.clone());
                                            })
                                            .test_id("copy-code-button")
                                            .label("Copy room code")
                                            .child(
                                                bold(view_.code.clone(), 22.0, palette::INK)
                                                    .letter_spacing(px(2.0))
                                                    .test_id("room-code"),
                                            )
                                            .child(dynamic(move || {
                                                let copied = app.code_copied.get();
                                                Some(
                                                    view()
                                                        .size(px(28.0))
                                                        .rounded(px(7.0))
                                                        .items_center()
                                                        .justify_center()
                                                        .bg(if copied {
                                                            hexa(palette::GO, 0.16)
                                                        } else {
                                                            hexa(palette::WOOD_DARK, 0.08)
                                                        })
                                                        .border_1()
                                                        .border_color(if copied {
                                                            hexa(palette::GO, 0.50)
                                                        } else {
                                                            hexa(palette::WOOD_DARK, 0.22)
                                                        })
                                                        .child(
                                                            canvas(move || {
                                                                if copied {
                                                                    art::check_icon(Painter::new(), 14.0, palette::GO)
                                                                } else {
                                                                    art::copy_icon(Painter::new(), 15.0, palette::INK)
                                                                }
                                                            })
                                                            .size(px(15.0)),
                                                        ),
                                                )
                                            })),
                                    )
                                    .child(dynamic(move || {
                                        let copied = app.link_copied.get();
                                        let code = code_for_share.clone();
                                        Some(
                                            view()
                                                .min_h(px(32.0))
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .rounded(px(8.0))
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(5.0))
                                                .bg(if copied {
                                                    hexa(palette::GO, 0.14)
                                                } else {
                                                    hexa(palette::PAPER_DIM, 0.65)
                                                })
                                                .border_1()
                                                .border_color(if copied {
                                                    hexa(palette::GO, 0.50)
                                                } else {
                                                    hexa(palette::WOOD_DARK, 0.30)
                                                })
                                                .test_id("share-link-button")
                                                .active(|s| s.opacity(0.75).scale(0.98))
                                                .on_press(move || {
                                                    sound::play(Cue::Tap, 0.3, 1.0);
                                                    app.share_room(code.clone());
                                                })
                                                .child(copied.then(|| {
                                                    canvas(move || art::check_icon(Painter::new(), 12.0, palette::GO))
                                                        .size(px(12.0))
                                                }))
                                                .child(
                                                    text(if copied { "Link copied" } else { "Share room link" })
                                                        .text_size(px(12.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(hex(if copied { palette::GO } else { palette::INK })),
                                                ),
                                        )
                                    })),
                            )
                            .child(
                                label(match_summary(view_, &seat_teams), 11.5, palette::MUTED)
                                    .test_id("lobby-summary"),
                            )
                            .child(tv.map(|_| {
                                view()
                                    .mt(px(2.0))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(8.0))
                                    .bg(hexa(palette::WOOD_DARK, 0.08))
                                    .child(bold(tourney::bracket_preview(count), 11.5, palette::INK).text_center())
                            }));

                        // ----- 2. Players section -----
                        let players_header = view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                bold(format!("Players ({count}/{max_players})"), 13.5, palette::INK)
                                    .test_id("players-heading"),
                            )
                            .child((host && count < max_players).then(|| {
                                let btn = view()
                                    .min_h(px(28.0))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(7.0))
                                    .items_center()
                                    .justify_center()
                                    .bg(hexa(palette::PAPER_DIM, 0.7))
                                    .border_1()
                                    .border_color(hexa(palette::WOOD_DARK, 0.30))
                                    .opacity(if busy { 0.45 } else { 1.0 })
                                    .test_id("add-bot-button")
                                    .child(bold("Add bot", 12.0, palette::INK));
                                if busy {
                                    btn
                                } else {
                                    btn.active(|s| s.opacity(0.75).scale(0.97)).on_press(move || {
                                        sound::play(Cue::Tap, 0.3, 1.0);
                                        open_dropdown.set(None);
                                        app.add_bot(Style::Balanced);
                                    })
                                }
                            }));

                        let col_headers = view()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .pb(px(2.0))
                            .test_id("players-column-headers")
                            .child(view().w(px(COL_COLOR_W)).flex_shrink_0())
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(label("Player", 10.5, palette::MUTED)),
                            )
                            .child((!is_tournament).then(|| {
                                view()
                                    .w(px(COL_TEAM_W))
                                    .flex_shrink_0()
                                    .items_center()
                                    .child(label("Team", 10.5, palette::MUTED))
                            }))
                            .child(
                                view()
                                    .w(px(COL_DIFF_W))
                                    .flex_shrink_0()
                                    .items_center()
                                    .child(label("Difficulty", 10.5, palette::MUTED)),
                            )
                            .child(host.then(|| view().w(px(COL_REMOVE_W)).flex_shrink_0()));

                        let mut player_rows: Vec<View> = Vec::with_capacity(count * 2);
                        for (i, n) in view_.players.iter().enumerate() {
                            if i > 0 {
                                player_rows.push(row_divider());
                            }
                            let seat_id = PlayerId(i as u8);
                            let is_me = seat_id == view_.seat;
                            let is_host_seat = seat_id == host_seat;
                            let bot_style = view_.bots.get(i).copied().flatten();
                            let is_bot = bot_style.is_some();
                            let seat_team = seat_teams[i];
                            let seat_color = palette::seat_in(view_, seat_id);
                            let can_pick_team = !is_tournament && (host || is_me);

                            // Column 1: Single unique player color circle.
                            let color_cell = view()
                                .w(px(COL_COLOR_W))
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .child(
                                    view()
                                        .size(px(14.0))
                                        .rounded(px(7.0))
                                        .bg(hex(seat_color))
                                        .border(px(1.5))
                                        .border_color(hex(palette::INK))
                                        .test_id(&format!("player-color-{i}")),
                                );

                            // Local host inline name editing spans smoothly inside the local player's row.
                            if is_me && host && is_editing_name {
                                let can_cancel = !n.trim().is_empty();
                                let inline_editor = view()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        nsh_core::element::input()
                                            .value(draft_name)
                                            .placeholder("Your name".to_owned())
                                            .on_change(move |t: &str| draft_name.set(t.to_owned()))
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .h(px(30.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(hex(0xfff9ea))
                                            .border_1()
                                            .border_color(hexa(palette::WOOD, 0.55))
                                            .text_size(px(13.0))
                                            .text_color(hex(palette::INK))
                                            .test_id("inline-name-input"),
                                    )
                                    .child(dynamic(move || {
                                        let can_save = !draft_name.get().trim().is_empty() && !app.busy.get();
                                        let save_btn = view()
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .items_center()
                                            .justify_center()
                                            .bg(hex(palette::GO))
                                            .opacity(if can_save { 1.0 } else { 0.45 })
                                            .label("Save name")
                                            .test_id("save-name-button")
                                            .child(
                                                canvas(move || art::check_icon(Painter::new(), 13.0, 0xffffff))
                                                    .size(px(13.0)),
                                            );
                                        Some(if can_save {
                                            save_btn.active(|s| s.opacity(0.8)).on_press(move || {
                                                sound::play(Cue::Tap, 0.3, 1.0);
                                                let next = draft_name.get_untracked().trim().to_owned();
                                                if !next.is_empty() {
                                                    app.set_host_name(next);
                                                    editing_name.set(false);
                                                }
                                            })
                                        } else {
                                            save_btn
                                        })
                                    }))
                                    .child(can_cancel.then(|| {
                                        view()
                                            .size(px(28.0))
                                            .rounded(px(6.0))
                                            .items_center()
                                            .justify_center()
                                            .bg(hexa(palette::WOOD_DARK, 0.10))
                                            .label("Cancel editing")
                                            .test_id("cancel-name-button")
                                            .active(|s| s.opacity(0.65))
                                            .on_press(move || {
                                                sound::play(Cue::Tap, 0.25, 1.0);
                                                editing_name.set(false);
                                            })
                                            .child(
                                                canvas(move || art::close_icon(Painter::new(), 12.0, palette::MUTED))
                                                    .size(px(12.0)),
                                            )
                                    }));

                                player_rows.push(
                                    view()
                                        .min_h(px(38.0))
                                        .py(px(4.0))
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .test_id(&format!("player-row-{i}"))
                                        .child(color_cell)
                                        .child(inline_editor),
                                );
                                continue;
                            }

                            // Column 2: Player name + (You) + unobtrusive host crown + inline edit icon.
                            let name_for_edit = n.clone();
                            let player_cell = view()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .overflow_hidden()
                                .child(
                                    bold(n.clone(), 13.0, palette::INK)
                                        .truncate()
                                        .min_w(px(0.0))
                                        .flex_shrink(1.0)
                                        .test_id(&format!("player-name-{i}")),
                                )
                                .child(is_me.then(|| {
                                    label("(You)", 11.0, palette::MUTED).flex_shrink_0()
                                }))
                                .child(is_host_seat.then(|| {
                                    view()
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .label("Host")
                                        .test_id("host-badge")
                                        .child(
                                            canvas(move || art::crown_icon(Painter::new(), 12.5, 8.5))
                                                .w(px(12.5))
                                                .h(px(8.5)),
                                        )
                                }))
                                .child((is_me && host).then(|| {
                                    view()
                                        .size(px(20.0))
                                        .rounded(px(5.0))
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .label("Edit name")
                                        .test_id("edit-name-button")
                                        .active(|s| s.bg(hexa(palette::WOOD_DARK, 0.12)))
                                        .on_press(move || {
                                            sound::play(Cue::Tap, 0.25, 1.0);
                                            open_dropdown.set(None);
                                            draft_name.set(name_for_edit.clone());
                                            editing_name.set(true);
                                        })
                                        .child(
                                            canvas(move || art::edit_icon(Painter::new(), 12.5, palette::MUTED))
                                                .size(px(12.5)),
                                        )
                                }));

                            // Column 3: Compact numerical team dropdown (1–4).
                            let team_cell: Option<View> = (!is_tournament).then(|| {
                                if can_pick_team {
                                    dropdown_trigger(
                                        app,
                                        seat_team.short_label().to_owned(),
                                        COL_TEAM_W,
                                        current_dropdown == Some(DropdownKind::Team(i)),
                                        !busy,
                                        format!("Team for {n}"),
                                        format!("team-select-{i}"),
                                        DropdownKind::Team(i),
                                        open_dropdown,
                                    )
                                } else {
                                    view()
                                        .w(px(COL_TEAM_W))
                                        .min_h(px(30.0))
                                        .rounded(px(6.0))
                                        .items_center()
                                        .justify_center()
                                        .bg(hexa(palette::WOOD_DARK, 0.06))
                                        .test_id(&format!("team-value-{i}"))
                                        .child(bold(seat_team.short_label(), 12.0, palette::MUTED))
                                }
                            });

                            // Column 4: Compact inline difficulty dropdown for bots; empty for humans.
                            let diff_cell = if let Some(cur_style) = bot_style {
                                if host {
                                    dropdown_trigger(
                                        app,
                                        cur_style.label().to_owned(),
                                        COL_DIFF_W,
                                        current_dropdown == Some(DropdownKind::Difficulty(i)),
                                        !busy,
                                        format!("Difficulty for {n}"),
                                        format!("bot-style-select-{i}"),
                                        DropdownKind::Difficulty(i),
                                        open_dropdown,
                                    )
                                } else {
                                    view()
                                        .w(px(COL_DIFF_W))
                                        .min_h(px(30.0))
                                        .px(px(6.0))
                                        .items_center()
                                        .justify_center()
                                        .test_id(&format!("bot-style-value-{i}"))
                                        .child(label(cur_style.label(), 11.5, palette::MUTED))
                                }
                            } else {
                                view().w(px(COL_DIFF_W)).h(px(30.0)).flex_shrink_0()
                            };

                            // Column 5: Compact remove action for bots (host-only).
                            let remove_cell = host.then(|| {
                                if is_bot {
                                    let btn = view()
                                        .size(px(COL_REMOVE_W))
                                        .rounded(px(6.0))
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .opacity(if busy { 0.4 } else { 0.85 })
                                        .label(format!("Remove {n}"))
                                        .test_id(&format!("remove-bot-{i}"))
                                        .child(
                                            canvas(move || art::close_icon(Painter::new(), 12.0, palette::MUTED))
                                                .size(px(12.0)),
                                        );
                                    if busy {
                                        btn
                                    } else {
                                        btn.active(|s| s.bg(hexa(palette::DANGER, 0.14))).on_press(move || {
                                            sound::play(Cue::Tap, 0.28, 1.0);
                                            open_dropdown.set(None);
                                            app.remove_bot(seat_id);
                                        })
                                    }
                                } else {
                                    view().size(px(COL_REMOVE_W)).flex_shrink_0()
                                }
                            });

                            player_rows.push(
                                view()
                                    .min_h(px(38.0))
                                    .py(px(4.0))
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .test_id(&format!("player-row-{i}"))
                                    .child(color_cell)
                                    .child(player_cell)
                                    .child(team_cell.map(|c| c.flex_shrink_0()))
                                    .child(diff_cell.flex_shrink_0())
                                    .child(remove_cell),
                            );
                        }

                        let players_section = view()
                            .gap(px(5.0))
                            .test_id("players-section")
                            .child(players_header)
                            .child(col_headers)
                            .child(view().child(player_rows))
                            .child((!is_tournament).then(|| {
                                label("Players with the same team number are allies", 11.0, palette::MUTED)
                                    .pt(px(2.0))
                                    .test_id("team-helper-text")
                            }));

                        // ----- 3. Collapsible Island settings -----
                        let s = view_.settings;
                        let settings_header = view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .py(px(2.0))
                            .test_id("island-settings-toggle")
                            .label(if is_expanded { "Collapse island settings" } else { "Expand island settings" })
                            .active(|st| st.opacity(0.7))
                            .on_press(move || {
                                sound::play(Cue::Tap, 0.25, 1.0);
                                open_dropdown.set(None);
                                settings_expanded.set(!is_expanded);
                            })
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .gap(px(2.0))
                                    .child(bold("Island settings", 13.5, palette::INK))
                                    .child(
                                        label(island_summary(view_), 11.5, palette::MUTED)
                                            .truncate()
                                            .test_id("island-settings-summary"),
                                    ),
                            )
                            .child(
                                canvas(move || {
                                    if is_expanded {
                                        art::chevron_down_icon(Painter::new(), 14.0, palette::MUTED)
                                    } else {
                                        art::chevron_right_icon(Painter::new(), 14.0, palette::MUTED)
                                    }
                                })
                                .size(px(14.0))
                                .flex_shrink_0(),
                            );

                        let settings_body = is_expanded.then(|| {
                            let editable = host && !busy;
                            if let Some(t) = tv {
                                let cfg = t.config;
                                let mut rows = view().gap(px(6.0)).pt(px(4.0)).child(setting_row(
                                    "Mode",
                                    "setting-mode",
                                    &[false, true],
                                    cfg.random,
                                    editable,
                                    |r| (if r { "Random" } else { "Custom" }).to_owned(),
                                    move |r| app.configure(|c| c.random = Some(r)),
                                ));
                                if !cfg.random {
                                    rows = rows
                                        .child(setting_row(
                                            "Shape",
                                            "setting-shape",
                                            &MapShape::ALL,
                                            cfg.map_shape,
                                            editable,
                                            |sh| sh.label().to_owned(),
                                            move |sh| app.configure(|c| c.map_shape = Some(sh)),
                                        ))
                                        .child(setting_row(
                                            "Shrines",
                                            "setting-shrines",
                                            &Amount::ALL,
                                            cfg.shrines,
                                            editable,
                                            |a| a.label().to_owned(),
                                            move |a| app.configure(|c| c.shrines = Some(a)),
                                        ))
                                        .child(setting_row(
                                            "Mines",
                                            "setting-mines",
                                            &Amount::ALL,
                                            cfg.mines,
                                            editable,
                                            |a| a.label().to_owned(),
                                            move |a| app.configure(|c| c.mines = Some(a)),
                                        ))
                                        .child(setting_row(
                                            "Lumber mills",
                                            "setting-mills",
                                            &Amount::ALL,
                                            cfg.mills,
                                            editable,
                                            |a| a.label().to_owned(),
                                            move |a| app.configure(|c| c.mills = Some(a)),
                                        ));
                                }
                                return rows.child(label(
                                    "Island size scales automatically by player count & round.",
                                    11.0,
                                    palette::MUTED,
                                ));
                            }

                            let mut rows = view().gap(px(6.0)).pt(px(4.0)).child(setting_row(
                                "Mode",
                                "setting-mode",
                                &[false, true],
                                view_.random,
                                editable,
                                |r| (if r { "Random" } else { "Custom" }).to_owned(),
                                move |r| app.configure(|c| c.random = Some(r)),
                            ));
                            if !view_.random {
                                rows = rows
                                    .child(setting_row(
                                        "Size",
                                        "setting-size",
                                        &MapSize::ALL,
                                        s.map_size,
                                        editable,
                                        |sz| sz.short_label().to_owned(),
                                        move |sz| app.configure(|c| c.map_size = Some(sz)),
                                    ))
                                    .child(setting_row(
                                        "Shape",
                                        "setting-shape",
                                        &MapShape::ALL,
                                        s.map_shape,
                                        editable,
                                        |sh| sh.label().to_owned(),
                                        move |sh| app.configure(|c| c.map_shape = Some(sh)),
                                    ))
                                    .child(setting_row(
                                        "Shrines",
                                        "setting-shrines",
                                        &Amount::ALL,
                                        s.shrines,
                                        editable,
                                        |a| a.label().to_owned(),
                                        move |a| app.configure(|c| c.shrines = Some(a)),
                                    ))
                                    .child(setting_row(
                                        "Mines",
                                        "setting-mines",
                                        &Amount::ALL,
                                        s.mines,
                                        editable,
                                        |a| a.label().to_owned(),
                                        move |a| app.configure(|c| c.mines = Some(a)),
                                    ))
                                    .child(setting_row(
                                        "Lumber mills",
                                        "setting-mills",
                                        &Amount::ALL,
                                        s.mills,
                                        editable,
                                        |a| a.label().to_owned(),
                                        move |a| app.configure(|c| c.mills = Some(a)),
                                    ));
                            }
                            rows
                        });

                        let settings_section = view()
                            .gap(px(4.0))
                            .test_id("island-settings-section")
                            .child(settings_header)
                            .child(settings_body);

                        // ----- 4. Match actions (pinned footer inside card) -----
                        let disabled_reason: Option<String> = if !host {
                            None
                        } else if count < min_players {
                            let need = min_players - count;
                            Some(format!(
                                "Need {need} more player{} to start",
                                if need == 1 { "" } else { "s" }
                            ))
                        } else if !teams_ok {
                            Some("Need at least 2 opposing teams to start".to_owned())
                        } else {
                            None
                        };

                        let actions_footer = view()
                            .pt(px(10.0))
                            .gap(px(6.0))
                            .test_id("match-actions")
                            .child(if host {
                                let start_label = if is_tournament { "Start tournament" } else { "Start match" };
                                let btn = view()
                                    .w_full()
                                    .min_h(px(44.0))
                                    .px(px(18.0))
                                    .py(px(10.0))
                                    .rounded(px(10.0))
                                    .items_center()
                                    .justify_center()
                                    .bg(hex(palette::GO))
                                    .border_b(px(2.0))
                                    .border_color(hex(palette::shade(palette::GO, 0.72)))
                                    .opacity(if can_start { 1.0 } else { 0.45 })
                                    .test_id("start-match-button")
                                    .child(bold(start_label, 15.0, 0xffffff));
                                if can_start {
                                    btn.active(|st| st.opacity(0.84).scale(0.985)).on_press(move || {
                                        sound::play(Cue::Tap, 0.3, 1.0);
                                        open_dropdown.set(None);
                                        app.start_match();
                                    })
                                } else {
                                    btn
                                }
                            } else {
                                view()
                                    .w_full()
                                    .py(px(8.0))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(8.0))
                                    .bg(hexa(palette::WOOD_DARK, 0.08))
                                    .child(label("Waiting for the host to start…", 13.0, palette::MUTED))
                            })
                            .child(disabled_reason.map(|msg| {
                                label(msg, 11.5, palette::MUTED)
                                    .text_center()
                                    .self_center()
                                    .test_id("start-disabled-reason")
                            }))
                            .child(if host {
                                let cancel_label =
                                    if is_tournament { "Cancel tournament" } else { "Cancel match" };
                                let btn = view()
                                    .self_center()
                                    .min_h(px(32.0))
                                    .px(px(14.0))
                                    .py(px(4.0))
                                    .items_center()
                                    .justify_center()
                                    .opacity(if busy { 0.45 } else { 1.0 })
                                    .test_id("cancel-match-button")
                                    .child(
                                        text(cancel_label)
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hex(palette::DANGER)),
                                    );
                                if busy {
                                    btn
                                } else {
                                    btn.active(|st| st.opacity(0.6)).on_press(move || {
                                        sound::play(Cue::Tap, 0.3, 1.0);
                                        open_dropdown.set(None);
                                        app.end_match();
                                    })
                                }
                            } else {
                                view()
                                    .self_center()
                                    .min_h(px(32.0))
                                    .px(px(14.0))
                                    .py(px(4.0))
                                    .items_center()
                                    .justify_center()
                                    .test_id("leave-room-button")
                                    .active(|st| st.opacity(0.6))
                                    .on_press(move || {
                                        sound::play(Cue::Tap, 0.3, 1.0);
                                        open_dropdown.set(None);
                                        app.leave_room();
                                    })
                                    .child(
                                        text("Leave match")
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hex(palette::MUTED)),
                                    )
                            })
                            .child(dynamic(move || {
                                app.toast.get().map(|t| label(t, 12.0, palette::DANGER).text_center().self_center())
                            }));

                        // Parchment lobby card: scrollable top/middle sections + pinned actions footer.
                        Some(
                            view()
                                .w_full()
                                .max_w(px(LOBBY_MAX_WIDTH))
                                .max_h(relative(1.0))
                                .px(px(18.0))
                                .py(px(16.0))
                                .shadow_lg()
                                .test_id("lobby-card")
                                .child(ts_nine_slice_bg(sprites::UI_PAPER, 0.28))
                                .child(
                                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                                        view()
                                            .gap(px(10.0))
                                            .pr(px(3.0))
                                            .pb(px(10.0))
                                            .child(room_header)
                                            .child(divider())
                                            .child(players_section)
                                            .child(divider())
                                            .child(settings_section),
                                    ),
                                )
                                .child(divider())
                                .child(actions_footer),
                        )
                    })
                })),
        )
        .child(dropdown_overlay(app, open_dropdown))
        .child(crate::sheets::ended(app))
}
