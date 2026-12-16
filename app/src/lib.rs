//! King's Cove client: create or join a match by room code, wait in the
//! lobby, then play on the board. Every rule is checked by the server.

mod account;
mod art;
mod board;
mod fx;
mod hud;
mod iap;
mod nudge;
mod palette;
mod rules;
mod sheets;
mod sound;
mod sprites;
mod state;
mod synth;
mod tournament;
mod trade;

use kings_cove_engine::{
    PlayerId, Team, balance,
    balance::{Amount, MapShape, MapSize},
    bot::Style,
    tournament as tourney,
};
use kings_cove_protocol::MatchView;
use nsh_core::prelude::*;

use crate::{
    hud::{bold, label, pill},
    palette::{hex, hexa},
    sound::Cue,
    state::{AppState, HomeModal},
};

/// Medieval-inspired serif stack for the King's Cove title.
pub(crate) const TITLE_SERIF: &str = "Palatino, 'Palatino Linotype', 'Book Antiqua', Georgia, serif";
/// Max width of the main menu action column on desktop/tablet screens.
const HOME_MENU_WIDTH: f32 = 340.0;

#[native_module("kings-cove/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
    registry.assets(assets!());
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
    // App-wide background/foreground recovery (Home, Lobby, Bracket, Profile, Game).
    let was_background = stored(false);
    effect(move || {
        if lifecycle() == nsh_core::platform::Lifecycle::Background {
            if !was_background.replace(true) {
                untracked(move || app.on_background());
            }
        } else if was_background.replace(false) {
            untracked(move || app.on_foreground());
        }
    });
    // Android hardware/gesture Back button dismisses open modals and sheets before exiting.
    on_back_press(move || app.handle_back_press());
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
        .child(host_mode_sheet(app))
        .child(home_sheet(app))
        .child(sheets::rulebook(app))
        .child(account::account_sheet(app))
        .child(home_toast(app, screen))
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
    field_with(placeholder, value, move |t: &str| value.set(t.to_owned()))
}

fn field_with(placeholder: &str, value: Signal<String>, on_change: impl Fn(&str) + 'static) -> impl IntoElement {
    nsh_core::element::input()
        .value(value)
        .placeholder(placeholder.to_owned())
        .on_change(on_change)
        .h(px(46.0))
        .px(px(14.0))
        .rounded(px(12.0))
        .bg(hex(0xfff9ea))
        .border_2()
        .border_color(hexa(palette::WOOD, 0.45))
        .text_size(px(16.0))
        .text_color(hex(palette::INK))
}

fn name_field(app: AppState) -> impl IntoElement {
    field_with("Name", app.name, move |t: &str| app.set_name(t.to_owned()))
}

/// Renders a Pixel Frog Tiny Swords 9-slice panel or button behind a view.
pub(crate) fn ts_nine_slice_bg(ns: sprites::NineSlice, edge_scale: f32) -> View {
    let sz = signal((0.0_f32, 0.0_f32));
    view()
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .on_layout(move |f: &Bounds<Points>| sz.set((f.size.width.0, f.size.height.0)))
        .child(
            canvas(move || {
                let (w, h) = sz.get();
                if w > 1.0 && h > 1.0 {
                    sprites::draw_nine_slice(Painter::new(), ns, (0.0, 0.0, w, h), edge_scale)
                } else {
                    Painter::new()
                }
            })
            .absolute()
            .inset_0()
            .pointer_events(PointerEvents::None),
        )
}


/// Primary action: Pixel Frog Tiny Swords 9-slice crimson-and-gold button.
pub(crate) fn primary_action(title: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .w_full()
        .min_h(px(48.0))
        .px(px(22.0))
        .py(px(10.0))
        .items_center()
        .justify_center()
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(ts_nine_slice_bg(sprites::UI_BTN_RED, 0.34))
        .child(bold(title, 15.5, 0xfffdf6));
    if enabled {
        v.active(|s| s.opacity(0.84).scale(0.98)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

/// Secondary action: Tiny Swords blue button on dark ocean hero, or crisp
/// outlined button inside modals and cards.
pub(crate) fn secondary_action(title: impl Into<String>, on_dark: bool, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = if on_dark {
        view()
            .w_full()
            .min_h(px(48.0))
            .px(px(22.0))
            .py(px(10.0))
            .items_center()
            .justify_center()
            .opacity(if enabled { 1.0 } else { 0.45 })
            .child(ts_nine_slice_bg(sprites::UI_BTN_BLUE, 0.34))
            .child(bold(title, 15.0, 0xfffdf6))
    } else {
        view()
            .w_full()
            .min_h(px(48.0))
            .px(px(20.0))
            .py(px(12.0))
            .rounded(px(12.0))
            .items_center()
            .justify_center()
            .border(px(1.5))
            .border_color(hexa(palette::INK, 0.28))
            .opacity(if enabled { 1.0 } else { 0.45 })
            .child(bold(title, 15.0, palette::INK))
    };
    if enabled {
        v.active(|s| s.opacity(0.80).scale(0.98)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

/// Destructive outlined button for secondary account actions like sign-out.
pub(crate) fn secondary_danger_action(title: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .w_full()
        .min_h(px(48.0))
        .px(px(20.0))
        .py(px(12.0))
        .rounded(px(12.0))
        .items_center()
        .justify_center()
        .border(px(1.5))
        .border_color(hexa(palette::DANGER, 0.45))
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(bold(title, 15.0, palette::DANGER));
    if enabled {
        v.active(|s| s.opacity(0.72).scale(0.98)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

/// Tertiary action: subtle text link without container chrome.
pub(crate) fn tertiary_action(title: impl Into<String>, on_dark: bool, on: impl Fn() + 'static) -> View {
    let fg = if on_dark { hexa(palette::PAPER, 0.8) } else { hex(palette::MUTED) };
    let size = if on_dark { 14.0 } else { 13.5 };
    view()
        .px(px(16.0))
        .py(px(8.0))
        .items_center()
        .justify_center()
        .active(|s| s.opacity(0.55))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
        .child(text(title.into()).text_size(px(size)).font_weight(FontWeight::MEDIUM).text_color(fg))
}

fn top_icon_button(
    a11y_label: &'static str,
    id: &'static str,
    draw: fn(Painter, f32, u32) -> Painter,
    on_press: impl Fn() + 'static,
) -> View {
    view()
        .size(px(40.0))
        .rounded(px(20.0))
        .items_center()
        .justify_center()
        .bg(hexa(0x0b1f27, 0.32))
        .border_1()
        .border_color(hexa(palette::PAPER, 0.18))
        .label(a11y_label)
        .test_id(id)
        .active(|s| s.opacity(0.65).scale(0.95))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on_press();
        })
        .child(canvas(move || draw(Painter::new(), 20.0, palette::PAPER)).size(px(20.0)))
}

pub(crate) fn card() -> View {
    view()
        .p(px(20.0))
        .gap(px(12.0))
        .shadow_lg()
        .child(ts_nine_slice_bg(sprites::UI_PAPER, 0.38))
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
    view()
        .flex_1()
        .pt_safe_area_plus(px(16.0))
        .pb_safe_area_plus(px(16.0))
        .px(px(24.0))
        // Upper-right controls: Profile & Settings icons.
        .child(
            view()
                .w_full()
                .flex_row()
                .justify_end()
                .items_center()
                .gap(px(10.0))
                .child(top_icon_button("Profile", "profile-button", art::profile_icon, move || {
                    app.open_account_modal();
                }))
                .child(top_icon_button("Settings", "settings-button", art::gear_icon, move || {
                    app.open_home_modal(HomeModal::Settings);
                })),
        )
        // Centered main menu: title, gameplay actions, tertiary links.
        .child(
            view().flex_1().items_center().justify_center().pb(px(6.0)).child(
                view()
                    .w_full()
                    .max_w(px(HOME_MENU_WIDTH))
                    .items_center()
                    .gap(px(18.0))
                    .child(
                        view()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                canvas(move || art::crown_icon(Painter::new(), 44.0, 28.0))
                                    .w(px(44.0))
                                    .h(px(28.0)),
                            )
                            .child(
                                view()
                                    .px(px(30.0))
                                    .py(px(5.0))
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        canvas(move || {
                                            art::ribbon_banner(
                                                Painter::new(),
                                                (148.0, 30.0),
                                                226.0,
                                                48.0,
                                                palette::PLAYERS[0],
                                                2.0,
                                            )
                                        })
                                        .absolute()
                                        .w(px(296.0))
                                        .h(px(60.0))
                                        .pointer_events(PointerEvents::None),
                                    )
                                    .child(
                                        text("King's Cove")
                                            .font_family(TITLE_SERIF)
                                            .font_weight(FontWeight::BOLD)
                                            .text_size(px(32.0))
                                            .letter_spacing(px(1.0))
                                            .text_color(hex(0xfffdf6))
                                            .text_center()
                                            .text_shadow_md(),
                                    ),
                            )
                            .child(
                                canvas(move || {
                                    sprites::draw_three_slice(
                                        Painter::new(),
                                        sprites::SWORD_YELLOW,
                                        (96.0, 9.0),
                                        184.0,
                                        18.0,
                                    )
                                })
                                .w(px(192.0))
                                .h(px(18.0)),
                            )
                            .child(
                                text("Build, trade and defend an island")
                                    .text_size(px(14.5))
                                    .text_color(hexa(palette::PAPER, 0.92))
                                    .text_center(),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                view()
                                    .w_full()
                                    .gap(px(8.0))
                                    .child(primary_action("Start Match", true, move || {
                                        app.open_start_match();
                                    }))
                                    .child(secondary_action("Join Game", true, true, move || {
                                        app.open_home_modal(HomeModal::Join);
                                    })),
                            )
                            .child(
                                view()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(tertiary_action("Resume Game", true, move || {
                                        app.open_home_modal(HomeModal::Resume);
                                    }))
                                    .child(tertiary_action("How to Play", true, move || {
                                        app.close_home_modal();
                                        app.close_account_modal();
                                        app.rules_open.set(true);
                                    })),
                            ),
                    ),
            ),
        )
}

fn home_toast(app: AppState, screen: Memo<Screen>) -> impl IntoElement {
    dynamic(move || {
        if screen.get() != Screen::Home {
            return None;
        }
        let message = app.toast.get()?;
        Some(
            view()
                .absolute()
                .left(px(24.0))
                .right(px(24.0))
                .bottom(px(0.0))
                .pb_safe_area_plus(px(20.0))
                .items_center()
                .pointer_events(PointerEvents::None)
                .child(
                    view()
                        .px(px(20.0))
                        .py(px(12.0))
                        .shadow_md()
                        .child(ts_nine_slice_bg(sprites::UI_WOOD_TABLE, 0.34))
                        .child(bold(message, 13.0, 0xfffdf6).text_center()),
                ),
        )
    })
}

/// Dedicated borderless game mode selection dialog matching the hosting unlock dialog.
fn host_mode_sheet(app: AppState) -> impl IntoElement {
    let open = computed(move || app.home_modal.get() == HomeModal::Host);
    sheets::sheet_plain(open, sheets::COMPACT_SHEET_WIDTH, move || app.close_home_modal(), move || {
        (app.home_modal.get() == HomeModal::Host).then(|| host_sheet_view(app))
    })
}

/// Progressive-disclosure modal sheets for Join, Resume, and Settings.
/// Only remounts when `home_modal` changes so text inputs keep focus while typing.
fn home_sheet(app: AppState) -> impl IntoElement {
    let open = computed(move || !matches!(app.home_modal.get(), HomeModal::Closed | HomeModal::Host));
    sheets::sheet(open, move || app.close_home_modal(), move || match app.home_modal.get() {
        HomeModal::Closed | HomeModal::Host => None,
        HomeModal::Join => Some(join_sheet_view(app)),
        HomeModal::Resume => Some(resume_sheet_view(app)),
        HomeModal::Settings => Some(settings_sheet_view(app)),
    })
}

/// Shows the name input only when no name is saved yet or the player opts to change it.
fn name_prompt(app: AppState, verb: &'static str) -> impl IntoElement {
    let ask_name = signal(app.name.get_untracked().trim().is_empty());
    let show_saved = computed(move || !ask_name.get());
    view()
        .gap(px(6.0))
        .child(when(ask_name, move || {
            view().gap(px(6.0)).child(label("Your name", 12.0, palette::MUTED)).child(name_field(app))
        }))
        .child(when(show_saved, move || {
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(2.0))
                .child(dynamic(move || Some(label(format!("{verb} as {}", app.name.get()), 13.0, palette::MUTED))))
                .child(
                    text("Change")
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hex(palette::INK))
                        .px(px(6.0))
                        .py(px(4.0))
                        .active(|s| s.opacity(0.55))
                        .on_press(move || ask_name.set(true)),
                )
        }))
}

fn mode_card(
    title: &'static str,
    description: &'static str,
    test_id: &'static str,
    icon: fn(Painter, f32) -> Painter,
    enabled: bool,
    on: impl Fn() + 'static,
) -> View {
    let card = view()
        .w_full()
        .min_h(px(80.0))
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .px(px(14.0))
        .py(px(14.0))
        .rounded(px(14.0))
        .bg(hex(0xfdfaf0))
        .border_1()
        .border_color(hexa(palette::INK, 0.14))
        .opacity(if enabled { 1.0 } else { 0.5 })
        .test_id(test_id)
        .child(
            view()
                .size(px(38.0))
                .rounded(px(10.0))
                .bg(hexa(palette::GOLD, 0.16))
                .items_center()
                .justify_center()
                .child(canvas(move || icon(Painter::new(), 22.0)).size(px(22.0))),
        )
        .child(
            view()
                .flex_1()
                .gap(px(2.0))
                .child(bold(title, 15.5, palette::INK))
                .child(label(description, 12.0, palette::MUTED)),
        )
        .child(canvas(move || art::chevron_right_icon(Painter::new(), 14.0, palette::MUTED)).size(px(14.0)));
    if enabled {
        card.hover(|s| s.bg(hex(0xfffdf6)).border_color(hexa(palette::GOLD, 0.72)))
            .active(|s| s.bg(hex(palette::PAPER_DIM)).scale(0.985))
            .on_press(move || {
                sound::play(Cue::Tap, 0.3, 1.0);
                on();
            })
    } else {
        card
    }
}

fn host_sheet_view(app: AppState) -> View {
    view()
        .gap(px(18.0))
        .items_center()
        .pt(px(8.0))
        .pb(px(4.0))
        // Subtle close icon in the upper-right corner.
        .child(
            view()
                .absolute()
                .top(px(-6.0))
                .right(px(-6.0))
                .child(sheets::close_icon_btn("close-host-button", move || app.close_home_modal())),
        )
        // Heading and subtitle matching the hosting unlock dialog.
        .child(
            view()
                .items_center()
                .gap(px(4.0))
                .px(px(24.0))
                .child(
                    text("Choose Game Mode")
                        .font_family(TITLE_SERIF)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(24.0))
                        .text_color(hex(palette::INK))
                        .text_center(),
                )
                .child(label("How will you play?", 14.0, palette::MUTED).text_center()),
        )
        // Two equally weighted, selectable game mode cards.
        .child(dynamic(move || {
            let ok = !app.busy.get();
            Some(
                view()
                    .w_full()
                    .gap(px(10.0))
                    .child(mode_card(
                        "Match",
                        "2–4 players · Single island",
                        "mode-card-match",
                        art::swords_icon,
                        ok,
                        move || app.create(app.name.get_untracked()),
                    ))
                    .child(mode_card(
                        "Tournament",
                        "5–16 players · Multi-round bracket",
                        "mode-card-tournament",
                        art::trophy_icon,
                        ok,
                        move || app.create_tournament(app.name.get_untracked()),
                    )),
            )
        }))
}

fn join_sheet_view(app: AppState) -> View {
    let name = app.name;
    let code = app.join_code;
    view()
        .gap(px(14.0))
        .child(bold("Join Game", 22.0, palette::INK))
        .child(view().gap(px(6.0)).child(label("Room code", 12.0, palette::MUTED)).child(field("CODE", code)))
        .child(name_prompt(app, "Joining"))
        .child(dynamic(move || {
            let ok = !name.get().trim().is_empty() && code.get().trim().len() >= 4 && !app.busy.get();
            Some(primary_action("Join", ok, move || {
                app.join(code.get_untracked(), name.get_untracked())
            }))
        }))
        .child(tertiary_action("Cancel", false, move || app.close_home_modal()).self_center())
}

fn resume_sheet_view(app: AppState) -> View {
    let resume = app.resume_code;
    view()
        .gap(px(14.0))
        .child(bold("Resume Game", 22.0, palette::INK))
        .child(label("Enter the switch code from your other device.", 13.0, palette::MUTED))
        .child(field("SWITCH CODE", resume))
        .child(dynamic(move || {
            let digits = resume.get().chars().filter(|c| c.is_ascii_alphanumeric()).count();
            let ok = digits >= 6 && !app.busy.get();
            Some(primary_action("Resume", ok, move || app.claim(resume.get_untracked())))
        }))
        .child(tertiary_action("Cancel", false, move || app.close_home_modal()).self_center())
}

fn settings_sheet_view(app: AppState) -> View {
    view()
        .gap(px(14.0))
        .child(bold("Settings", 22.0, palette::INK))
        .child(view().gap(px(6.0)).child(label("Player name", 12.0, palette::MUTED)).child(name_field(app)))
        .child(hud::sound_settings(app))
        // Development: point the client at a local or custom backend.
        .child(cfg!(debug_assertions).then(|| {
            view()
                .gap(px(6.0))
                .child(label("Server", 12.0, palette::MUTED))
                .child(field_with("http://host:8787", app.server, move |t: &str| app.set_server(t.to_owned())))
        }))
        // Development: a match alone against a rival who only passes.
        .child(cfg!(debug_assertions).then(|| {
            dynamic(move || {
                let ok = !app.busy.get();
                Some(secondary_action("Practice alone (dev)", false, ok, move || {
                    let saved = app.name.get_untracked();
                    let player_name = if saved.trim().is_empty() { "Player".to_owned() } else { saved };
                    app.close_home_modal();
                    app.practice(player_name);
                }))
            })
        }))
        .child(
            view()
                .flex_row()
                .justify_center()
                .gap(px(16.0))
                .child(tertiary_action("Privacy Policy", false, move || {
                    let _ = open_url("https://kingscove.app/privacy");
                }))
                .child(tertiary_action("Support", false, move || {
                    let _ = open_url("mailto:support@kingscove.app");
                })),
        )
        .child(
            label(format!("v{} · {}", env!("CARGO_PKG_VERSION"), env!("KC_BUILD")), 12.0, palette::MUTED).self_center(),
        )
        .child(tertiary_action("Close", false, move || app.close_home_modal()).self_center())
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
            "Tournament ({}–{} players) · Conquest · auto-sized maps · {style}",
            tourney::MIN_PLAYERS,
            tourney::MAX_PLAYERS,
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
        "Share it: 2–4 players · destroy all enemy buildings to win · {} {} island ({tiles} tiles){structures}",
        s.map_size.label().to_lowercase(),
        s.map_shape.label().to_lowercase(),
    )
}

fn lobby(app: AppState) -> impl IntoElement {
    let editing_name = signal(app.name.get_untracked().trim().is_empty());
    let draft_name = signal(app.name.get_untracked());
    view()
        .flex_1()
        .min_h(px(0.0))
        .child(scroll().flex_1().min_h(px(0.0)).child(view().p_safe_area().px(px(20.0)).py(px(28.0)).items_center().child(dynamic(
            move || {
                let busy = app.busy.get();
                let is_editing_name = editing_name.get();
                app.view.with(|v| {
                    let view_ = v.as_ref()?;
                    let tv = view_.tournament.as_ref();
                    let is_tournament = tv.is_some();
                    let host = match tv {
                        Some(t) => t.my_seat == t.host,
                        None => view_.seat == PlayerId(0),
                    };
                    let host_identity = host.then(|| {
                        let current_name = view_
                            .players
                            .get(view_.seat.index())
                            .cloned()
                            .unwrap_or_else(|| app.name.get_untracked());
                        if is_editing_name {
                            view()
                                .gap(px(6.0))
                                .child(label("Your name", 12.0, palette::MUTED))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(view().flex_1().child(field("Name", draft_name)))
                                        .child(dynamic(move || {
                                            let can_save = !draft_name.get().trim().is_empty() && !app.busy.get();
                                            let btn = view()
                                                .h(px(46.0))
                                                .px(px(16.0))
                                                .rounded(px(12.0))
                                                .items_center()
                                                .justify_center()
                                                .bg(hex(palette::GOLD))
                                                .opacity(if can_save { 1.0 } else { 0.45 })
                                                .child(bold("Save", 14.0, palette::INK));
                                            Some(if can_save {
                                                btn.active(|s| s.opacity(0.82).scale(0.98)).on_press(move || {
                                                    sound::play(Cue::Tap, 0.3, 1.0);
                                                    let next = draft_name.get_untracked().trim().to_owned();
                                                    if !next.is_empty() {
                                                        app.set_host_name(next);
                                                        editing_name.set(false);
                                                    }
                                                })
                                            } else {
                                                btn
                                            })
                                        })),
                                )
                        } else {
                            let name_for_edit = current_name.clone();
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .px(px(2.0))
                                .child(label(format!("Hosting as {current_name}"), 13.0, palette::MUTED))
                                .child(
                                    text("Change")
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hex(palette::INK))
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .active(|s| s.opacity(0.55))
                                        .on_press(move || {
                                            draft_name.set(name_for_edit.clone());
                                            editing_name.set(true);
                                        }),
                                )
                        }
                    });
                    let min_players = if is_tournament { tourney::MIN_PLAYERS } else { balance::MIN_PLAYERS };
                    let max_players = if is_tournament { tourney::MAX_PLAYERS } else { balance::MAX_PLAYERS };
                    let count = view_.players.len();
                    let seat_teams: Vec<Team> = (0..count)
                        .map(|i| view_.teams.get(i).copied().unwrap_or_else(|| Team::from_index(i)))
                        .collect();
                    let distinct_teams = seat_teams
                        .iter()
                        .copied()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len();
                    let players: Vec<View> = view_
                        .players
                        .iter()
                        .enumerate()
                        .map(|(i, n)| {
                            let seat_id = PlayerId(i as u8);
                            let bot_style = view_.bots.get(i).copied().flatten();
                            let is_bot = bot_style.is_some();
                            let seat_team = seat_teams[i];
                            let can_pick_team = !is_tournament && (host || i == view_.seat.index());
                            let team_control: Option<View> = if is_tournament {
                                None
                            } else if can_pick_team {
                                let dots: Vec<View> = Team::ALL
                                    .into_iter()
                                    .map(|team| {
                                        let selected = team == seat_team;
                                        let col = palette::team(team);
                                        let dot = view()
                                            .size(px(24.0))
                                            .rounded(px(12.0))
                                            .items_center()
                                            .justify_center()
                                            .bg(hex(col))
                                            .border(px(if selected { 2.5 } else { 1.0 }))
                                            .border_color(if selected {
                                                hex(palette::INK)
                                            } else {
                                                hexa(palette::INK, 0.35)
                                            })
                                            .opacity(if selected { 1.0 } else { 0.55 })
                                            .label(format!("Set {} to {} team", n, team.name()))
                                            .test_id(&format!("team-{i}-{}", team.name().to_ascii_lowercase()))
                                            .child(selected.then(|| bold("✓", 11.0, palette::ink_on(col))));
                                        if selected || busy {
                                            dot
                                        } else {
                                            dot.active(|s| s.opacity(0.8).scale(0.92)).on_press(move || {
                                                sound::play(Cue::Tap, 0.3, 1.0);
                                                app.set_team(Some(seat_id), team);
                                            })
                                        }
                                    })
                                    .collect();
                                Some(view().flex_row().items_center().gap(px(5.0)).child(dots))
                            } else {
                                let col = palette::team(seat_team);
                                Some(
                                    view()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(10.0))
                                        .bg(hex(col))
                                        .border_1()
                                        .border_color(hexa(palette::INK, 0.35))
                                        .child(bold(seat_team.name(), 11.0, palette::ink_on(col))),
                                )
                            };
                            let difficulty_row: Option<View> = bot_style.map(|cur_style| {
                                if host {
                                    let chips: Vec<View> = Style::ALL
                                        .into_iter()
                                        .map(|st| {
                                            let on = st == cur_style;
                                            let chip = view()
                                                .flex_1()
                                                .items_center()
                                                .py(px(5.0))
                                                .rounded(px(9.0))
                                                .bg(hex(if on { palette::INK } else { palette::PAPER_DIM }))
                                                .opacity(if on || !busy { 1.0 } else { 0.5 })
                                                .test_id(&format!("bot-style-{i}-{}", st.label().to_ascii_lowercase()))
                                                .child(bold(
                                                    st.label(),
                                                    11.5,
                                                    if on { 0xffffff } else { palette::INK },
                                                ));
                                            if on || busy {
                                                chip
                                            } else {
                                                chip.active(|s| s.opacity(0.75).scale(0.97)).on_press(move || {
                                                    sound::play(Cue::Tap, 0.3, 1.0);
                                                    app.set_bot_style(seat_id, st);
                                                })
                                            }
                                        })
                                        .collect();
                                    view().pl(px(26.0)).flex_row().gap(px(5.0)).child(chips)
                                } else {
                                    view()
                                        .pl(px(26.0))
                                        .flex_row()
                                        .child(
                                            view()
                                                .px(px(8.0))
                                                .py(px(2.5))
                                                .rounded(px(8.0))
                                                .bg(hex(palette::PAPER_DIM))
                                                .child(bold(cur_style.label(), 11.0, palette::MUTED)),
                                        )
                                }
                            });
                            view()
                                .gap(px(5.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            view()
                                                .flex_1()
                                                .flex_row()
                                                .items_center()
                                                .gap(px(10.0))
                                                .child(
                                                    view()
                                                        .size(px(16.0))
                                                        .rounded(px(8.0))
                                                        .bg(hex(palette::seat_in(view_, seat_id)))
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
                                                )),
                                        )
                                        .child(team_control),
                                )
                                .child(difficulty_row)
                        })
                        .collect();
                    let teams_ok = is_tournament || distinct_teams >= 2;
                    let can_start = host && count >= min_players && teams_ok && !busy;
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
                            .child(host_identity)
                            .child(settings_controls)
                            .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                            .child(label(format!("Players ({count}/{max_players})"), 12.0, palette::MUTED))
                            .child((!is_tournament).then(|| {
                                label(
                                    "Pick a team color — matching colors play on the same team",
                                    11.5,
                                    palette::MUTED,
                                )
                            }))
                            .child(players)
                            .child((host && count < max_players).then(|| {
                                secondary_action("Add bot", false, !busy, move || app.add_bot(Style::Balanced))
                                    .test_id("add-bot-button")
                            }))
                            .child(if host {
                                pill(
                                    if count < min_players {
                                        format!("Need {} more player{}…", min_players - count, if min_players - count == 1 { "" } else { "s" })
                                    } else if !teams_ok {
                                        "Need at least 2 teams to start".to_owned()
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
