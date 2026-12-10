//! King's Cove client: create or join a match by room code, wait in the
//! lobby, then play on the board. Every rule is checked by the server.

mod account;
mod art;
mod board;
mod fx;
mod hud;
mod nudge;
mod palette;
mod rules;
mod sheets;
mod sound;
mod state;
mod synth;
mod tournament;
mod trade;

use kings_cove_engine::{
    PlayerId, balance,
    balance::{Amount, MapShape, MapSize},
    bot::Style,
    tournament as tourney,
};
use kings_cove_protocol::MatchView;
use nsh_core::prelude::*;

use crate::{
    hud::{bold, label, pill},
    palette::{hex, hexa},
    state::AppState,
};

#[native_module("kings-cove/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Screen {
    Home,
    Connecting,
    Lobby,
    Bracket,
    /// Active board screen, keyed by tournament pod ID so switching pods or
    /// advancing rounds remounts with a fresh camera fit.
    Game(Option<u32>),
}

#[component]
pub fn App() -> impl IntoElement {
    let app = AppState::new();
    // Only a change of screen rebuilds it; new game states update in place.
    let screen = computed(move || {
        if app.session.with(Option::is_none) {
            return Screen::Home;
        }
        app.view.with(|v| {
            let Some(mv) = v.as_ref() else {
                return Screen::Connecting;
            };
            if let Some(tv) = mv.tournament.as_ref() {
                if !tv.started {
                    return Screen::Lobby;
                }
                if mv.game.is_some() {
                    return Screen::Game(tv.watching_pod);
                }
                return Screen::Bracket;
            }
            if mv.game.is_some() { Screen::Game(None) } else { Screen::Lobby }
        })
    });
    view()
        .flex_1()
        .bg(hex(palette::TABLE))
        .child(dynamic(move || {
            Some(match screen.get() {
                Screen::Home => view().flex_1().child(water_backdrop()).child(home(app)).into_element(),
                Screen::Connecting => connecting(app).into_element(),
                Screen::Lobby => lobby(app).into_element(),
                Screen::Bracket => tournament::bracket_screen(app).into_element(),
                Screen::Game(_) => hud::game_screen(app).into_element(),
            })
        }))
        .child(sheets::rulebook(app))
        .child(account::account_sheet(app))
}

/// The home screen's sea of water tiles, behind everything; drawn again
/// only when its size changes.
pub(crate) fn water_backdrop() -> impl IntoElement {
    let size = signal((0.0_f32, 0.0_f32));
    canvas(move || {
        let (w, h) = size.get();
        art::water_tiles(Painter::new(), w, h)
    })
    .absolute()
    .inset_0()
    .pointer_events(PointerEvents::None)
    .on_layout(move |f: &Bounds<Points>| size.set((f.size.width.0, f.size.height.0)))
}

pub(crate) fn field(placeholder: &str, value: Signal<String>) -> impl IntoElement {
    nsh_core::element::input()
        .value(value)
        .placeholder(placeholder.to_owned())
        .on_change(move |t: &str| value.set(t.to_owned()))
        .h(px(46.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .bg(hex(0xfffdf7))
        .border_1()
        .border_color(hexa(palette::INK, 0.2))
        .text_size(px(16.0))
        .text_color(hex(palette::INK))
}

pub(crate) fn card() -> View {
    view().bg(hex(palette::PAPER)).rounded(px(18.0)).p(px(18.0)).gap(px(12.0)).shadow_lg()
}

/// A titled row of chips, one per option, `current` picked; pressing another
/// calls `pick` with it, unless the row is not `enabled`.
fn choice<T: Copy + PartialEq + 'static>(
    title: &str,
    options: &[T],
    current: T,
    enabled: bool,
    text: fn(T) -> String,
    pick: impl Fn(T) + Copy + 'static,
) -> View {
    let chips: Vec<View> = options
        .iter()
        .map(|&option| {
            let on = option == current;
            let chip = view()
                .flex_1()
                .items_center()
                .py(px(8.0))
                .rounded(px(12.0))
                .bg(hex(if on { palette::INK } else { palette::PAPER_DIM }))
                .opacity(if on || enabled { 1.0 } else { 0.5 })
                .child(bold(text(option), 14.0, if on { 0xffffff } else { palette::INK }));
            if on || !enabled { chip } else { chip.active(|s| s.opacity(0.7)).on_press(move || pick(option)) }
        })
        .collect();
    view().gap(px(6.0)).child(label(title, 12.0, palette::MUTED)).child(view().flex_row().gap(px(6.0)).child(chips))
}

fn home(app: AppState) -> impl IntoElement {
    let name = app.name;
    let code = app.join_code;
    let resume = app.resume_code;
    let show_server = signal(false);
    let can_create = move || !name.get().trim().is_empty();
    let can_join = move || can_create() && code.get().trim().len() >= 4;
    let can_resume = move || resume.get().chars().filter(|c| c.is_ascii_alphanumeric()).count() >= 6;
    scroll().flex_1().child(
        view().p_safe_area().px(px(20.0)).py(px(28.0)).items_center().child(
            view()
                .w_full()
                .max_w(px(hud::MENU_WIDTH))
                .gap(px(18.0))
                .child(
                    view()
                        .items_center()
                        .gap(px(4.0))
                        .pt(px(24.0))
                        .child(bold("King's Cove", 34.0, palette::PAPER))
                        .child(label("Build, trade and defend an island", 14.0, 0xc9d3cf))
                        .child(label(format!("v{} · {}", env!("CARGO_PKG_VERSION"), env!("KC_BUILD")), 11.0, 0x8fa39c)),
                )
                .child(
                    card()
                        .child(account::account_bar(app))
                        .child(label("Your name", 12.0, palette::MUTED))
                        .child(field("Name", name))
                        .child(dynamic(move || {
                            let ok = can_create() && !app.busy.get();
                            Some(pill("Create match", palette::GO, 0xffffff, ok, move || {
                                app.create(name.get_untracked())
                            }))
                        }))
                        .child(dynamic(move || {
                            let ok = can_create() && !app.busy.get();
                            Some(pill("Create tournament", palette::WARM, 0xffffff, ok, move || {
                                app.create_tournament(name.get_untracked())
                            }))
                        }))
                        // Development: a match alone against a rival who only passes.
                        .child(cfg!(debug_assertions).then(|| {
                            dynamic(move || {
                                let ok = can_create() && !app.busy.get();
                                Some(pill("Practice alone (dev)", palette::INK, 0xffffff, ok, move || {
                                    app.practice(name.get_untracked())
                                }))
                            })
                        }))
                        .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                        .child(label("Join with a room code", 12.0, palette::MUTED))
                        .child(view().flex_row().gap(px(8.0)).child(view().flex_1().child(field("CODE", code))).child(
                            dynamic(move || {
                                let ok = can_join() && !app.busy.get();
                                Some(pill("Join", 0x2f6db5, 0xffffff, ok, move || {
                                    app.join(code.get_untracked(), name.get_untracked())
                                }))
                            }),
                        ))
                        .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                        .child(label("Switch from another device", 12.0, palette::MUTED))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(view().flex_1().child(field("SWITCH CODE", resume)))
                                .child(dynamic(move || {
                                    let ok = can_resume() && !app.busy.get();
                                    Some(pill("Resume", palette::INK, 0xffffff, ok, move || {
                                        app.claim(resume.get_untracked())
                                    }))
                                })),
                        ),
                )
                .child(
                    view()
                        .gap(px(8.0))
                        .child(
                            label("Settings", 12.0, 0xc9d3cf)
                                .self_center()
                                .on_press(move || show_server.update(|s| *s = !*s)),
                        )
                        .child(dynamic(move || {
                            show_server.get().then(|| {
                                card()
                                    .child(label("Server", 12.0, palette::MUTED))
                                    .child(field("http://host:8787", app.server))
                                    .child(hud::sound_settings(app))
                            })
                        })),
                )
                .child(rules_card(app))
                .child(dynamic(move || app.toast.get().map(|t| bold(t, 13.0, palette::GOLD).self_center()))),
        ),
    )
}

fn rules_card(app: AppState) -> impl IntoElement {
    card()
        .gap(px(8.0))
        .child(bold("How to play", 14.0, palette::INK))
        .child(label(
            format!(
                "Build and upgrade settlements, command knights, cast spells, and be first to the match's goal of {} victory points.",
                rules::goals_text()
            ),
            12.0,
            palette::INK,
        ))
        .child(pill("Read the rules", palette::INK, 0xffffff, true, move || app.rules_open.set(true)))
}

fn connecting(app: AppState) -> impl IntoElement {
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(14.0))
        .child(bold("Connecting…", 18.0, palette::PAPER))
        .child(dynamic(move || app.toast.get().map(|t| label(t, 13.0, palette::GOLD))))
        .child(pill("Leave", 0x8a8070, 0xffffff, true, move || app.leave()))
}

/// What the lobby says about the match it waits to start: who may join and
/// what it is played with, or that nobody knows yet.
fn match_summary(v: &MatchView) -> String {
    if let Some(tv) = v.tournament.as_ref() {
        let cfg = tv.config;
        let style = if cfg.random {
            "random shape & structures per map".to_owned()
        } else {
            let structures: String = [
                (cfg.shrines, "shrines"),
                (cfg.mines, "mines"),
                (cfg.mills, "lumber mills"),
            ]
            .iter()
            .filter_map(|&(amount, name)| match amount {
                Amount::Off => None,
                Amount::Few => Some(format!(" · few {name}")),
                Amount::Many => Some(format!(" · many {name}")),
            })
            .collect();
            format!("{} islands{structures}", cfg.map_shape.label().to_lowercase())
        };
        return format!(
            "Tournament ({}–{} players) · Qualifiers {} VP · Final {} VP · auto-sized maps · {style}",
            tourney::MIN_PLAYERS,
            tourney::MAX_PLAYERS,
            cfg.qualifier_victory_points,
            cfg.final_victory_points,
        );
    }
    if v.random {
        return "Share it: 2–4 players · random settings, revealed when the match starts".to_owned();
    }
    let s = v.settings;
    let tiles = s.map_size.tiles();
    let structures: String =
        [(s.shrines, "shrine", "shrines"), (s.mines, "mine", "mines"), (s.mills, "lumber mill", "lumber mills")]
            .iter()
            .filter_map(|&(amount, one, many)| match amount.count(tiles) {
                0 => None,
                1 => Some(format!(" · 1 {one}")),
                n => Some(format!(" · {n} {many}")),
            })
            .collect();
    format!(
        "Share it: 2–4 players · first to {} victory points · {} {} island ({tiles} tiles){structures}",
        s.victory_points,
        s.map_size.label().to_lowercase(),
        s.map_shape.label().to_lowercase(),
    )
}

fn lobby(app: AppState) -> impl IntoElement {
    view()
        .flex_1()
        .child(scroll().flex_1().child(view().p_safe_area().px(px(20.0)).py(px(28.0)).items_center().child(dynamic(
            move || {
                let busy = app.busy.get();
                app.view.with(|v| {
                    let view_ = v.as_ref()?;
                    let tv = view_.tournament.as_ref();
                    let is_tournament = tv.is_some();
                    let host = match tv {
                        Some(t) => t.my_seat == t.host,
                        None => view_.seat == PlayerId(0),
                    };
                    let min_players = if is_tournament { tourney::MIN_PLAYERS } else { balance::MIN_PLAYERS };
                    let max_players = if is_tournament { tourney::MAX_PLAYERS } else { balance::MAX_PLAYERS };
                    let count = view_.players.len();
                    let players: Vec<View> = view_
                        .players
                        .iter()
                        .enumerate()
                        .map(|(i, n)| {
                            let is_bot = view_.bots.get(i).is_some_and(Option::is_some);
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    view()
                                        .size(px(16.0))
                                        .rounded(px(8.0))
                                        .bg(hex(palette::player(PlayerId(i as u8))))
                                        .border_1()
                                        .border_color(hex(palette::INK)),
                                )
                                .child(bold(
                                    format!(
                                        "{n}{}{}{}",
                                        if i == 0 { " · host" } else { "" },
                                        if is_bot { " · bot" } else { "" },
                                        if i == view_.seat.index() { " (you)" } else { "" }
                                    ),
                                    15.0,
                                    palette::INK,
                                ))
                        })
                        .collect();
                    let can_start = host && count >= min_players && !busy;
                    let s = view_.settings;
                    let bracket_line = tv.map(|_| {
                        view()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(hex(palette::PAPER_DIM))
                            .child(bold(tourney::bracket_preview(count), 12.0, palette::INK).text_center())
                    });
                    let settings_controls = host.then(|| {
                        let idle = !busy;
                        if let Some(t) = tv {
                            let cfg = t.config;
                            let mut box_ = view()
                                .gap(px(10.0))
                                .child(choice(
                                    "Qualifier victory points",
                                    &balance::VICTORY_POINT_GOALS,
                                    cfg.qualifier_victory_points,
                                    idle,
                                    |goal| goal.to_string(),
                                    move |goal| app.configure(|c| c.qualifier_victory_points = Some(goal)),
                                ))
                                .child(choice(
                                    "Final victory points",
                                    &balance::VICTORY_POINT_GOALS,
                                    cfg.final_victory_points,
                                    idle,
                                    |goal| goal.to_string(),
                                    move |goal| app.configure(|c| c.final_victory_points = Some(goal)),
                                ))
                                .child(choice(
                                    "Map shape & structures",
                                    &[false, true],
                                    cfg.random,
                                    idle,
                                    |random| (if random { "Random" } else { "Custom" }).to_owned(),
                                    move |random| app.configure(|c| c.random = Some(random)),
                                ));
                            if !cfg.random {
                                box_ = box_
                                    .child(choice(
                                        "Island shape",
                                        &MapShape::ALL,
                                        cfg.map_shape,
                                        idle,
                                        |shape| shape.label().to_owned(),
                                        move |shape| app.configure(|c| c.map_shape = Some(shape)),
                                    ))
                                    .child(choice(
                                        "Shrines",
                                        &Amount::ALL,
                                        cfg.shrines,
                                        idle,
                                        |amount| amount.label().to_owned(),
                                        move |amount| app.configure(|c| c.shrines = Some(amount)),
                                    ))
                                    .child(choice(
                                        "Mines",
                                        &Amount::ALL,
                                        cfg.mines,
                                        idle,
                                        |amount| amount.label().to_owned(),
                                        move |amount| app.configure(|c| c.mines = Some(amount)),
                                    ))
                                    .child(choice(
                                        "Lumber mills",
                                        &Amount::ALL,
                                        cfg.mills,
                                        idle,
                                        |amount| amount.label().to_owned(),
                                        move |amount| app.configure(|c| c.mills = Some(amount)),
                                    ));
                            }
                            return box_.child(label(
                                "Island size scales automatically by player count & round.",
                                11.5,
                                palette::MUTED,
                            ));
                        }
                        let settings = view().gap(px(10.0)).child(choice(
                            "Settings",
                            &[false, true],
                            view_.random,
                            idle,
                            |random| (if random { "Random" } else { "Custom" }).to_owned(),
                            move |random| app.configure(|c| c.random = Some(random)),
                        ));
                        // Random settings stay hidden from everyone, the host too.
                        if view_.random {
                            return settings;
                        }
                        settings
                            .child(choice(
                                "Victory points",
                                &balance::VICTORY_POINT_GOALS,
                                s.victory_points,
                                idle,
                                |goal| goal.to_string(),
                                move |goal| app.configure(|c| c.victory_points = Some(goal)),
                            ))
                            .child(choice(
                                "Island size",
                                &MapSize::ALL,
                                s.map_size,
                                idle,
                                |size| size.short_label().to_owned(),
                                move |size| app.configure(|c| c.map_size = Some(size)),
                            ))
                            .child(choice(
                                "Island shape",
                                &MapShape::ALL,
                                s.map_shape,
                                idle,
                                |shape| shape.label().to_owned(),
                                move |shape| app.configure(|c| c.map_shape = Some(shape)),
                            ))
                            .child(choice(
                                "Shrines",
                                &Amount::ALL,
                                s.shrines,
                                idle,
                                |amount| amount.label().to_owned(),
                                move |amount| app.configure(|c| c.shrines = Some(amount)),
                            ))
                            .child(choice(
                                "Mines",
                                &Amount::ALL,
                                s.mines,
                                idle,
                                |amount| amount.label().to_owned(),
                                move |amount| app.configure(|c| c.mines = Some(amount)),
                            ))
                            .child(choice(
                                "Lumber mills",
                                &Amount::ALL,
                                s.mills,
                                idle,
                                |amount| amount.label().to_owned(),
                                move |amount| app.configure(|c| c.mills = Some(amount)),
                            ))
                    });
                    Some(
                        card()
                            .w_full()
                            .max_w(px(hud::MENU_WIDTH))
                            .items_stretch()
                            .child(
                                label(if is_tournament { "Tournament room" } else { "Room code" }, 12.0, palette::MUTED)
                                    .self_center(),
                            )
                            .child({
                                let code = view_.code.clone();
                                view()
                                    .self_center()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .active(|s| s.opacity(0.7))
                                    .on_press(move || app.copy_code(code.clone()))
                                    .child(bold(view_.code.clone(), 40.0, palette::INK))
                                    .child(dynamic(move || {
                                        let copied = app.code_copied.get();
                                        Some(
                                            view()
                                                .px(px(10.0))
                                                .py(px(5.0))
                                                .rounded(px(12.0))
                                                .bg(hex(if copied { palette::GO } else { palette::INK }))
                                                .child(bold(if copied { "Copied ✓" } else { "Copy" }, 12.0, 0xffffff)),
                                        )
                                    }))
                            })
                            .child({
                                let code = view_.code.clone();
                                dynamic(move || {
                                    let (copied, code) = (app.link_copied.get(), code.clone());
                                    let text = if copied { "Link copied ✓" } else { "Share room link" };
                                    Some(pill(
                                        text,
                                        if copied { palette::GO } else { 0x2f6db5 },
                                        0xffffff,
                                        true,
                                        move || app.share_room(code.clone()),
                                    ))
                                })
                            })
                            .child(label(match_summary(view_), 12.0, palette::MUTED).self_center())
                            .child(bracket_line)
                            .child(settings_controls)
                            .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                            .child(label(format!("Players ({count}/{max_players})"), 12.0, palette::MUTED))
                            .child(players)
                            .child((host && count < max_players).then(|| {
                                // A press adds one: no chip stays picked.
                                let styles = Style::ALL.map(Some);
                                choice(
                                    "Add a bot",
                                    &styles,
                                    None,
                                    !busy,
                                    |style| style.map_or_else(String::new, |s| s.label().to_owned()),
                                    move |style| app.add_bot(style.unwrap_or_default()),
                                )
                            }))
                            .child(if host {
                                pill(
                                    if count < min_players {
                                        format!("Need {} more player{}…", min_players - count, if min_players - count == 1 { "" } else { "s" })
                                    } else if is_tournament {
                                        format!("Start tournament ({count} players)")
                                    } else {
                                        format!("Start with {count} players")
                                    },
                                    palette::GO,
                                    0xffffff,
                                    can_start,
                                    move || app.start_match(),
                                )
                            } else {
                                pill("Waiting for the host to start", 0x8a8070, 0xffffff, false, || {})
                            })
                            .child(if host {
                                // Leaving would strand the guests: the host cancels for everyone.
                                pill(
                                    if is_tournament { "Cancel tournament" } else { "Cancel match" },
                                    palette::DANGER,
                                    0xffffff,
                                    !busy,
                                    move || app.end_match(),
                                )
                            } else {
                                pill("Leave", 0x8a8070, 0xffffff, true, move || app.leave_room())
                            })
                            .child(dynamic(move || app.toast.get().map(|t| label(t, 12.0, palette::DANGER)))),
                    )
                })
            },
        ))))
        .child(sheets::ended(app))
}
