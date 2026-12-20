//! King's Cove client: create or join a match by room code, wait in the
//! lobby, then play on the board. Every rule is checked by the server.

mod account;
mod art;
mod board;
mod campaign;
mod cutscene;
mod fx;
mod hud;
mod iap;
mod lobby;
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
mod tutorial;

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
    Campaign,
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
        if app.is_local_scenario() {
            return Screen::Game(None);
        }
        if app.campaign_open.get() {
            return Screen::Campaign;
        }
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
                Screen::Campaign => campaign::screen(app).into_element(),
                Screen::Connecting => connecting(app).into_element(),
                Screen::Lobby => lobby::screen(app).into_element(),
                Screen::Bracket => tournament::bracket_screen(app).into_element(),
                Screen::Game(_) => hud::game_screen(app).into_element(),
            })
        }))
        .child(host_mode_sheet(app))
        .child(home_sheet(app))
        .child(sheets::rulebook(app))
        .child(account::account_sheet(app))
        .child(home_toast(app, screen))
        .child(sprite_prewarmer(app))
}

/// Tiny hidden 1×1 canvas that warms `nsh`'s decoded canvas image cache as
/// background sprite `prefetch()` batches finish on web, so entering a match
/// on a cold browser cache never triggers stuttering mid-animation fetches.
fn sprite_prewarmer(app: AppState) -> impl IntoElement {
    let active = computed(move || !app.sprite_warm_batch.with(Vec::is_empty));
    when(active, move || {
        canvas(move || {
            app.sprite_warm_batch.with(|uris| {
                let mut p = Painter::new();
                let dest = bounds(point(px(0.0), px(0.0)), size(px(1.0), px(1.0)));
                for &uri in uris {
                    p = p.draw_image(uri, dest);
                }
                p
            })
        })
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .size(px(1.0))
        .opacity(0.0)
        .pointer_events(PointerEvents::None)
    })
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
    .on_layout(move |f: &Bounds<Points>| {
        size.try_set((f.size.width.0, f.size.height.0));
    })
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
        .on_layout(move |f: &Bounds<Points>| {
            sz.try_set((f.size.width.0, f.size.height.0));
        })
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

/// Green Tiny Swords 9-slice primary button for Start Match on the home screen.
pub(crate) fn green_action(title: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .w_full()
        .min_h(px(48.0))
        .px(px(22.0))
        .py(px(10.0))
        .items_center()
        .justify_center()
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(ts_nine_slice_bg(sprites::UI_BTN_GREEN, 0.34))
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

/// Yellow Tiny Swords 9-slice button for highlighted actions like Play Tutorial.
pub(crate) fn yellow_action(title: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .w_full()
        .min_h(px(48.0))
        .px(px(22.0))
        .py(px(10.0))
        .items_center()
        .justify_center()
        .opacity(if enabled { 1.0 } else { 0.45 })
        .child(ts_nine_slice_bg(sprites::UI_BTN_YELLOW, 0.34))
        .child(bold(title, 15.0, palette::INK));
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

/// Proportional scale factor for the splash emblem so it scales smoothly across
/// narrow mobile phones and wide desktop viewports without clipping or stretching.
fn splash_scale(vw: f32, vh: f32) -> f32 {
    let vw = if vw > 0.0 { vw } else { 400.0 };
    let vh = if vh > 0.0 { vh } else { 800.0 };
    let by_w = ((vw - 48.0) / 328.0).clamp(0.82, 1.12);
    let by_h = (vh / 660.0).clamp(0.80, 1.12);
    by_w.min(by_h)
}

fn home(app: AppState) -> impl IntoElement {
    let splash_emblem = dynamic(move || {
        let win = window();
        let s = splash_scale(win.width.0, win.height.0);
        let crown_w = 42.0 * s;
        let crown_h = 26.5 * s;
        let inner_w = 228.0 * s;
        let banner_h = 46.0 * s;
        let banner_w = inner_w + banner_h * 0.85;
        let banner_draw_h = banner_h * 1.18;
        let canvas_w = banner_w + 4.0 * s;
        let canvas_h = banner_draw_h + 4.0 * s;
        // Sword is ~60% of the banner width while preserving its aspect ratio.
        let sword_w = banner_w * 0.60;
        let sword_h = sword_w * (18.0 / 184.0);
        let title_shadow = TextShadow {
            color: hexa(0x160a08, 0.58).into(),
            offset_x: px(0.0),
            offset_y: px(2.0),
            radius: px(3.0),
        };
        let tagline_shadow = TextShadow {
            color: hexa(0x0a1c24, 0.45).into(),
            offset_x: px(0.0),
            offset_y: px(1.0),
            radius: px(2.0),
        };
        Some(
            view()
                .items_center()
                .test_id("splash-emblem")
                .child(
                    canvas(move || art::crown_icon(Painter::new(), crown_w, crown_h))
                        .w(px(crown_w))
                        .h(px(crown_h))
                        .mb(px(-6.0 * s))
                        .z_index(1)
                        .test_id("splash-crown"),
                )
                .child(
                    view()
                        .w(px(canvas_w))
                        .h(px(canvas_h))
                        .items_center()
                        .justify_center()
                        .test_id("splash-banner")
                        .child(
                            canvas(move || {
                                art::splash_ribbon_banner(
                                    Painter::new(),
                                    (canvas_w * 0.5, canvas_h * 0.5),
                                    inner_w,
                                    banner_h,
                                    palette::PLAYERS[0],
                                )
                            })
                            .absolute()
                            .inset_0()
                            .pointer_events(PointerEvents::None),
                        )
                        .child(
                            text("King's Cove")
                                .font_family(TITLE_SERIF)
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(31.0 * s))
                                .letter_spacing(px(0.9 * s))
                                .text_color(hex(0xfffdf6))
                                .text_center()
                                .pb(px(6.0 * s))
                                .text_shadow([title_shadow]),
                        ),
                )
                .child(
                    canvas(move || {
                        sprites::draw_three_slice(
                            Painter::new(),
                            sprites::SWORD_YELLOW,
                            (sword_w * 0.5, sword_h * 0.5),
                            sword_w,
                            sword_h,
                        )
                    })
                    .w(px(sword_w))
                    .h(px(sword_h))
                    .mt(px(2.0 * s))
                    .test_id("splash-sword"),
                )
                .child(
                    text("Build, trade and defend an island")
                        .text_size(px(12.0 * s))
                        .text_color(hexa(0xf6e6c4, 0.94))
                        .text_center()
                        .text_shadow([tagline_shadow])
                        .mt(px(4.0 * s))
                        .test_id("splash-tagline"),
                ),
        )
    });

    view()
        .flex_1()
        .pt_safe_area_plus(px(16.0))
        .pb_safe_area_plus(px(16.0))
        .px(px(24.0))
        // Centered cohesive splash composition: emblem, gameplay actions, tertiary links.
        .child(
            view().flex_1().w_full().items_center().justify_center().child(
                view()
                    .w_full()
                    .max_w(px(HOME_MENU_WIDTH))
                    .items_center()
                    .gap(px(16.0))
                    .test_id("splash-group")
                    .child(splash_emblem)
                    .child(
                        view()
                            .w_full()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                view()
                                    .w_full()
                                    .gap(px(8.0))
                                    .child(green_action("Start Match", true, move || {
                                        app.open_start_match();
                                    }))
                                    .child(
                                        yellow_action("Story Mode", true, move || {
                                            app.open_campaign();
                                        })
                                        .test_id("story-mode-button"),
                                    )
                                    .child(
                                        secondary_action("Play Tutorial", true, true, move || {
                                            app.start_tutorial();
                                        })
                                        .test_id("play-tutorial-button"),
                                    )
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
        // Upper-right overlay controls: Profile & Settings icons.
        .child(
            view()
                .absolute()
                .top_0()
                .right_0()
                .pt_safe_area_plus(px(16.0))
                .pr(px(24.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(top_icon_button("Profile", "profile-button", art::profile_icon, move || {
                    app.open_account_modal();
                }))
                .child(top_icon_button("Settings", "settings-button", art::gear_icon, move || {
                    app.open_home_modal(HomeModal::Settings);
                })),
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
