//! Trading & Commerce UI: immediate player-to-player offers, Market 2:1 /
//! Bank 4:1 exchanges, and recurring trade agreements. All rates and unlock
//! gates come strictly from engine queries.

use kings_cove_engine::{Action, Answer, Event, Phase, PlayerId, Resource, Resources, bot::Style};
use nsh_core::prelude::*;

use crate::{
    art::Glyph,
    hud::{bold, cost_row, economy_impact_table, glyph_icon, label, panel, pill, resource_icon},
    palette::{self, hex, hexa},
    rules, sheets,
    sound::{self, Cue},
    state::{AppState, DockSide, TradeTab},
};

/// What either side of a trade may hold at most: nine of each tradeable resource.
const SIDE_MAX: Resources = Resources { wood: 9, stone: 9, food: 9, iron: 9, mana: 0 };
/// Maximum width of the prominent trade proposal card on wide screens.
const TRADE_OFFER_WIDTH: f32 = 640.0;
/// Maximum content width inside the map-filling trade composer.
const TRADE_CONTENT_WIDTH: f32 = 560.0;

fn my_resources(app: AppState) -> Resources {
    app.view.with(|v| {
        v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.players[v.seat.index()].resources)).unwrap_or_default()
    })
}

fn banter(style: Style, countered: bool, seed: u64) -> &'static str {
    let lines: [&str; 3] = match (style, countered) {
        (Style::Friendly, true) => {
            ["How about this instead?", "Close! Let's meet in the middle.", "Happy to, with a small tweak."]
        }
        (Style::Friendly, false) => ["Sorry, I can't spare that.", "Not this time, friend.", "I wish I could."],
        (Style::Balanced, true) => {
            ["Not quite fair. Try these terms.", "I can do it on these terms.", "Closer to even and we have a deal."]
        }
        (Style::Balanced, false) => ["No, that doesn't work for me.", "I'll pass.", "That doesn't help me."],
        (Style::Ruthless, true) => {
            ["Two of those. Take it or leave it.", "My price. Final.", "You ask too much. Pay up."]
        }
        (Style::Ruthless, false) => ["No.", "Not a chance.", "Find someone weaker."],
    };
    lines[(seed % 3) as usize]
}

fn player_dot(app: AppState, p: PlayerId, size: f32) -> View {
    let color = untracked(move || {
        app.view.with(|v| v.as_ref().map_or_else(|| palette::player(p), |mv| palette::seat_in(mv, p)))
    });
    view()
        .size(px(size))
        .rounded(px(size / 2.0))
        .bg(hex(color))
        .border_1()
        .border_color(hexa(palette::INK, 0.4))
}

/// Subtle neutral secondary button (Clear, Decline, Back, Withdraw).
fn quiet_pill(text_: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .px(px(14.0))
        .py(px(9.0))
        .rounded(px(18.0))
        .items_center()
        .justify_center()
        .bg(hex(palette::PAPER_DIM))
        .border_1()
        .border_color(hexa(palette::INK, 0.1))
        .opacity(if enabled { 1.0 } else { 0.4 })
        .child(bold(text_, 14.0, palette::INK));
    if enabled {
        v.active(|s| s.opacity(0.7).scale(0.97)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

/// Warm secondary button for edit / counter actions.
fn warm_pill(text_: impl Into<String>, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .px(px(14.0))
        .py(px(9.0))
        .rounded(px(18.0))
        .items_center()
        .justify_center()
        .bg(hex(0xfff4d6))
        .border_1()
        .border_color(hexa(palette::GOLD, 0.9))
        .opacity(if enabled { 1.0 } else { 0.4 })
        .child(bold(text_, 14.0, palette::INK));
    if enabled {
        v.active(|s| s.opacity(0.7).scale(0.97)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

fn target_chip(app: AppState, title: String, player: Option<PlayerId>, selected: bool, on: impl Fn() + 'static) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(5.0))
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(12.0))
        .bg(hex(if selected { palette::INK } else { 0xfffdf6 }))
        .border_1()
        .border_color(if selected { hex(palette::INK) } else { hexa(palette::INK, 0.12) })
        .active(|s| s.opacity(0.75).scale(0.97))
        .on_press(move || {
            sound::play(Cue::Tap, 0.25, 1.0);
            on();
        })
        .child(player.map(|p| player_dot(app, p, 8.0)))
        .child(bold(title, 12.0, if selected { 0xffffff } else { palette::INK }))
}

/// Fallback inner vertical height before `scroll().on_layout` reports the
/// exact measured height of the Trade modal body.
fn trade_body_fallback() -> f32 {
    let win = window();
    let chrome = if win.width.0 >= 700.0 { 365.0 } else { 515.0 };
    (win.height.0 - chrome).max(160.0)
}

/// One side of an offer as four tradeable resource cells (never Mana).
/// Dynamically sizes cards & icons to fill the measured `body_h` cleanly without scrolling.
fn trade_cells(
    title: &'static str,
    side: Signal<Resources>,
    other: Signal<Resources>,
    cap: impl Fn() -> Resources + Copy + 'static,
    body_h: Option<Signal<f32>>,
) -> View {
    let row = dynamic(move || {
        let cur = side.get();
        let limits = cap();
        let measured = body_h.map(|s| {
            let h = s.get();
            if h > 40.0 { h } else { trade_body_fallback() }
        });
        let large = measured.is_some();
        let card_h = measured.map_or(0.0, |h| ((h - 154.0) * 0.5).clamp(46.0, 140.0));
        let stacked = large && card_h >= 64.0;
        let icon = if stacked {
            (card_h - 36.0).clamp(28.0, 56.0)
        } else if large {
            (card_h - 16.0).clamp(24.0, 34.0)
        } else {
            24.0
        };
        let active_font = if stacked && card_h >= 96.0 { 19.0 } else if large { 16.0 } else { 15.0 };
        let zero_font = if stacked && card_h >= 96.0 { 16.0 } else if large { 14.0 } else { 13.0 };
        let dec_h = if stacked && card_h >= 96.0 { 20.0 } else { 18.0 };
        let cells: Vec<View> = Resource::TRADEABLE
            .iter()
            .map(|&r| {
                let n = cur.get(r);
                let can_add = n < limits.get(r);
                let count = if n > 0 {
                    bold(n.to_string(), active_font, palette::INK)
                } else {
                    label("0", zero_font, palette::MUTED).opacity(0.45)
                }
                .min_w(px(14.0))
                .text_center();
                let tile = if stacked {
                    view()
                        .w_full()
                        .h(px(card_h))
                        .items_center()
                        .justify_center()
                        .gap(px(if card_h >= 96.0 { 6.0 } else { 3.0 }))
                        .px(px(6.0))
                        .py(px(4.0))
                } else if large {
                    view()
                        .w_full()
                        .h(px(card_h))
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(6.0))
                        .px(px(6.0))
                } else {
                    view().w_full().flex_row().items_center().justify_center().gap(px(5.0)).px(px(6.0)).py(px(7.0))
                }
                .rounded(px(if large { 14.0 } else { 10.0 }))
                .bg(hex(if n > 0 { 0xfff4d6 } else { 0xfffdf6 }))
                .border_1()
                .border_color(if n > 0 { hex(palette::GOLD) } else { hexa(palette::INK, 0.12) })
                .opacity(if can_add || n > 0 { 1.0 } else { 0.36 })
                .child(resource_icon(r, icon))
                .child(count);
                let tile = if can_add {
                    tile.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                        sound::play(Cue::Tap, 0.25, 1.05);
                        side.update(|s| *s.get_mut(r) += 1);
                        other.update(|o| *o.get_mut(r) = 0);
                    })
                } else {
                    tile
                };
                let dec = if n > 0 {
                    view()
                        .w_full()
                        .h(px(dec_h))
                        .rounded(px(7.0))
                        .items_center()
                        .justify_center()
                        .bg(hexa(palette::INK, 0.08))
                        .active(|s| s.opacity(0.6).scale(0.96))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.25, 0.9);
                            side.update(|s| {
                                let cur = s.get(r);
                                *s.get_mut(r) = cur.saturating_sub(1);
                            });
                        })
                        .child(bold("−", 14.0, palette::INK))
                } else {
                    view().w_full().h(px(dec_h))
                };
                view().flex_1().items_stretch().gap(px(3.0)).child(tile).child(dec)
            })
            .collect();
        Some(view().flex_row().gap(px(if stacked && card_h >= 96.0 { 8.0 } else { 6.0 })).child(cells))
    });
    view()
        .gap(px(4.0))
        .child(bold(title, if body_h.is_some() { 13.0 } else { 11.5 }, palette::MUTED))
        .child(row)
}

fn offer_icon_size(max_types: usize) -> f32 {
    if window().width.0 >= 560.0 {
        if max_types <= 2 { 84.0 } else { 68.0 }
    } else if max_types <= 1 {
        72.0
    } else {
        58.0
    }
}

fn trade_side(title: &'static str, res: &Resources, have: Option<&Resources>, highlight: bool, icon: f32) -> View {
    let count_font = if icon >= 72.0 { 24.0 } else { 20.0 };
    let items: Vec<View> = Resource::TRADEABLE
        .iter()
        .filter(|&&r| res.get(r) > 0)
        .map(|&r| {
            let count = res.get(r);
            let short = have.is_some_and(|h| h.get(r) < count);
            view()
                .items_center()
                .gap(px(5.0))
                .child(resource_icon(r, icon))
                .child(bold(format!("×{count}"), count_font, if short { palette::DANGER } else { palette::INK }))
        })
        .collect();
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .px(px(10.0))
        .py(px(16.0))
        .rounded(px(14.0))
        .bg(hex(if highlight { 0xfff8e6 } else { 0xfffdf6 }))
        .border_1()
        .border_color(if highlight { hexa(palette::GOLD, 0.7) } else { hexa(palette::INK, 0.1) })
        .child(bold(title, 13.0, palette::MUTED))
        .child(view().flex_row().flex_wrap().items_center().justify_center().gap(px(8.0)).child(items))
}

#[allow(clippy::too_many_arguments)]
fn trade_exchange(
    left_title: &'static str,
    left_res: &Resources,
    left_have: Option<&Resources>,
    left_highlight: bool,
    right_title: &'static str,
    right_res: &Resources,
    right_have: Option<&Resources>,
    right_highlight: bool,
) -> View {
    let count_types = |r: &Resources| Resource::TRADEABLE.iter().filter(|&&res| r.get(res) > 0).count();
    let icon = offer_icon_size(count_types(left_res).max(count_types(right_res)));
    let (gw, gh) = if window().width.0 >= 560.0 { (46.0, 34.0) } else { (36.0, 26.0) };
    view()
        .flex_row()
        .items_stretch()
        .gap(px(8.0))
        .child(trade_side(left_title, left_res, left_have, left_highlight, icon))
        .child(view().items_center().justify_center().child(glyph_icon(Glyph::Trade, 0, gw, gh)))
        .child(trade_side(right_title, right_res, right_have, right_highlight, icon))
}

fn map_view_overlay(app: AppState, fill: bool, card: View) -> View {
    let top_inset = move || {
        let top = app.hud.get().top;
        px((if top > 0.0 { top } else { 72.0 }) + 10.0)
    };
    let bottom_inset = move || {
        let hud = app.hud.get();
        px(match app.dock_side.get() {
            DockSide::Bottom => (if hud.dock > 0.0 { hud.dock + hud.strip } else { 218.0 }) + 12.0,
            DockSide::Left | DockSide::Right => (if hud.strip > 0.0 { hud.strip } else { 58.0 }) + 14.0,
        })
    };
    let left_inset = move || {
        let hud = app.hud.get();
        px(if app.dock_side.get() == DockSide::Left {
            if hud.side_w > 0.0 { hud.side_w + 10.0 } else { 244.0 }
        } else {
            12.0
        })
    };
    let right_inset = move || {
        let hud = app.hud.get();
        px(if app.dock_side.get() == DockSide::Right {
            if hud.side_w > 0.0 { hud.side_w + 10.0 } else { 244.0 }
        } else {
            12.0
        })
    };
    let container = view().absolute().top(top_inset).bottom(bottom_inset).left(left_inset).right(right_inset);
    if fill {
        container.items_stretch().child(card)
    } else {
        container.items_center().justify_center().pointer_events(PointerEvents::BoxNone).child(card)
    }
}

fn offer_overlay(app: AppState, card: View) -> View {
    map_view_overlay(app, false, card)
}

fn offer_card(preset: MotionPreset) -> View {
    view()
        .w_full()
        .max_w(px(TRADE_OFFER_WIDTH))
        .max_h(relative(1.0))
        .min_h(px(0.0))
        .bg(hex(palette::PAPER))
        .rounded(px(18.0))
        .border_2()
        .border_color(hexa(palette::GOLD, 0.85))
        .shadow_lg()
        .bind_motion(&motion().entering(preset))
}

fn answer_view(app: AppState, give: Resources, want: Resources) -> View {
    view().child(dynamic(move || {
        let (mine, have, from) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let o = g.trade.as_ref()?;
            Some((o.answer(v.seat), g.players[v.seat.index()].resources, rules::player_name(&v.players, o.from)))
        })?;
        let busy = app.busy.get();
        let accepted = matches!(mine, Some(Answer::Accept));
        let status = match &mine {
            Some(Answer::Accept) => Some(view().items_center().child(bold(
                format!("You accepted · waiting for {from} to pick"),
                14.0,
                palette::GO,
            ))),
            Some(Answer::Counter { give: cg, want: cw }) => Some(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(6.0))
                    .child(label("You countered: you get", 13.0, palette::MUTED))
                    .child(cost_row(cg, None, 28.0, 15.0))
                    .child(label("for", 13.0, palette::MUTED))
                    .child(cost_row(cw, None, 28.0, 15.0))
                    .child(label("· waiting", 13.0, palette::MUTED)),
            ),
            _ => None,
        };
        Some(
            view()
                .gap(px(14.0))
                .child(trade_exchange("You get", &give, None, true, "You give", &want, Some(&have), false))
                .child(status)
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .justify_center()
                        .gap(px(8.0))
                        .child((!accepted).then(|| {
                            pill("Accept", palette::GO, 0xffffff, have.covers(&want) && !busy, move || {
                                app.send(Action::AcceptTrade)
                            })
                        }))
                        .child(warm_pill("Counter", true, move || app.counter.set(Some((give, want)))))
                        .child(quiet_pill("Decline", true, move || app.send(Action::DeclineTrade))),
                ),
        )
    }))
}

fn counter_editor(app: AppState, give: Resources, want: Resources) -> View {
    let (start_get, start_give) = app.counter.get_untracked().unwrap_or((give, want));
    let my_get = signal(start_get);
    let my_give = signal(start_give);
    let have = move || my_resources(app);
    let body_h = signal(trade_body_fallback());
    view()
        .gap(px(10.0))
        .child(trade_cells("You give", my_give, my_get, have, Some(body_h)))
        .child(trade_cells("You get", my_get, my_give, move || SIDE_MAX, Some(body_h)))
        .child(
            view()
                .flex_row()
                .justify_center()
                .gap(px(8.0))
                .child(dynamic(move || {
                    let (get, pay) = (my_get.get(), my_give.get());
                    let ready = !get.is_empty()
                        && !pay.is_empty()
                        && (get, pay) != (give, want)
                        && have().covers(&pay)
                        && !app.busy.get();
                    Some(pill("Send counter", palette::GO, 0xffffff, ready, move || {
                        app.send(Action::CounterTrade { give: get, want: pay });
                        app.counter.set(None);
                    }))
                }))
                .child(quiet_pill("Back", true, move || app.counter.set(None))),
        )
}

/// Prominent open immediate trade offer or pending recurring trade proposal.
pub fn trade_offer(app: AppState) -> impl IntoElement {
    let shown = computed(move || {
        if app.is_spectating() {
            return None;
        }
        let settled = app.settled.get();
        app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            if let Some(o) = g.trade.as_ref() {
                let for_me = g.trade_recipients(o).contains(&v.seat)
                    && !matches!(o.answer(v.seat), Some(Answer::Decline));
                if o.from == v.seat || (for_me && settled) {
                    return Some((false, o.from == v.seat, o.from, o.to, o.give, o.want));
                }
            }
            if let Some(p) = g.pending_recurring_trade.as_ref()
                && (p.from == v.seat || (p.to == v.seat && settled))
            {
                return Some((true, p.from == v.seat, p.from, Some(p.to), p.give, p.want));
            }
            None
        })
    });
    let editing = computed(move || app.counter.with(Option::is_some));
    dynamic(move || {
        let (is_recurring, mine, from, to, give, want) = shown.get()?;
        if is_recurring {
            if mine {
                let to_name = untracked(move || {
                    app.view.with(|v| v.as_ref().map(|v| rules::player_name(&v.players, to.unwrap_or(PlayerId(0)))))
                })
                .unwrap_or_default();
                return Some(offer_overlay(
                    app,
                    offer_card(MotionPreset::PopIn).child(
                        scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                            view()
                                .px(px(20.0))
                                .py(px(18.0))
                                .gap(px(14.0))
                                .child(bold("Recurring trade proposed (every round)", 18.0, palette::INK))
                                .child(trade_exchange("You give / rd", &give, None, false, "You get / rd", &want, None, true))
                                .child(label(format!("Waiting for {to_name} to respond…"), 13.5, palette::MUTED).self_center())
                                .child(
                                    quiet_pill("Withdraw proposal", !app.busy.get(), move || {
                                        app.send(Action::DeclineRecurringTrade)
                                    })
                                    .self_center(),
                                ),
                        ),
                    ),
                ));
            }
            let from_name = untracked(move || app.view.with(|v| v.as_ref().map(|v| rules::player_name(&v.players, from))))
                .unwrap_or_default();
            let impact_box = app
                .view
                .with(|v| {
                    let mv = v.as_ref()?;
                    let g = mv.game.as_ref()?;
                    Some(g.action_economy_impact(mv.seat, &Action::AcceptRecurringTrade))
                })
                .and_then(|imp| {
                    economy_impact_table(&imp, None, false, false, false).map(|rows| {
                        view()
                            .items_stretch()
                            .gap(px(6.0))
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(10.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hexa(palette::INK, 0.1))
                            .child(bold("Projected net income (if accepted)", 11.5, palette::MUTED))
                            .child(rows)
                    })
                });
            let busy = app.busy.get();
            let header = view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(player_dot(app, from, 14.0))
                .child(bold(format!("{from_name} proposes a recurring trade"), 18.0, palette::INK));
            return Some(offer_overlay(
                app,
                offer_card(MotionPreset::BounceIn).child(
                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                        view()
                            .px(px(20.0))
                            .py(px(18.0))
                            .gap(px(14.0))
                            .child(header)
                            .child(label("Settles automatically at the end of every round (all-or-nothing).", 13.0, palette::MUTED))
                            .child(trade_exchange("You get / rd", &give, None, true, "You give / rd", &want, None, false))
                            .child(impact_box)
                            .child(
                                view()
                                    .flex_row()
                                    .justify_center()
                                    .gap(px(8.0))
                                    .child(pill("Accept recurring", palette::GO, 0xffffff, !busy, move || {
                                        app.send(Action::AcceptRecurringTrade)
                                    }))
                                    .child(quiet_pill("Decline", !busy, move || {
                                        app.send(Action::DeclineRecurringTrade)
                                    })),
                            ),
                    ),
                ),
            ));
        }

        if mine {
            let body = dynamic(move || {
                let (o, have, rows) = app.view.with(|v| {
                    let v = v.as_ref()?;
                    let g = v.game.as_ref()?;
                    let o = g.trade.as_ref()?.clone();
                    let rows: Vec<_> = g
                        .trade_recipients(&o)
                        .into_iter()
                        .map(|p| {
                            let seed = g
                                .events
                                .iter()
                                .rev()
                                .find(|e| {
                                    matches!(&e.event,
                                        Event::TradeCountered { player, .. } | Event::TradeDeclined { player }
                                            if *player == p)
                                })
                                .map_or(0, |e| e.seq);
                            (
                                rules::player_name(&v.players, p),
                                p,
                                o.answer(p),
                                v.bots.get(p.index()).copied().flatten(),
                                seed,
                                g.players[p.index()].resources,
                            )
                        })
                        .collect();
                    Some((o, g.players[v.seat.index()].resources, rows))
                })?;
                let busy = app.busy.get();
                let rows: Vec<View> = rows
                    .into_iter()
                    .map(|(who, p, answer, style, seed, theirs)| {
                        let line = style.zip(answer.as_ref()).and_then(|(style, a)| match a {
                            Answer::Counter { .. } => Some(banter(style, true, seed)),
                            Answer::Decline => Some(banter(style, false, seed)),
                            Answer::Accept => None,
                        });
                        let (content, action) = match answer {
                            None => (view().child(label("thinking…", 13.0, palette::MUTED)), None),
                            Some(Answer::Accept) => (
                                view().child(bold("accepts", 14.0, palette::GO)),
                                Some(pill(
                                    "Trade",
                                    palette::GO,
                                    0xffffff,
                                    have.covers(&o.give) && theirs.covers(&o.want) && !busy,
                                    move || app.send(Action::ConfirmTrade { with: p }),
                                )),
                            ),
                            Some(Answer::Counter { give: cg, want: cw }) => (
                                view()
                                    .flex_row()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(label("you give", 13.0, palette::MUTED))
                                    .child(cost_row(&cg, None, 28.0, 15.0))
                                    .child(label("for", 13.0, palette::MUTED))
                                    .child(cost_row(&cw, None, 28.0, 15.0)),
                                Some(pill(
                                    "Take it",
                                    palette::GO,
                                    0xffffff,
                                    have.covers(&cg) && theirs.covers(&cw) && !busy,
                                    move || app.send(Action::ConfirmTrade { with: p }),
                                )),
                            ),
                            Some(Answer::Decline) => {
                                (view().opacity(0.5).child(label("declined", 13.0, palette::MUTED)), None)
                            }
                        };
                        view()
                            .gap(px(3.0))
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hexa(palette::INK, 0.1))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(player_dot(app, p, 10.0))
                                    .child(bold(who, 14.0, palette::INK).min_w(px(54.0)))
                                    .child(content.flex_1())
                                    .child(action),
                            )
                            .child(line.map(|l| label(format!("\"{l}\""), 12.0, palette::MUTED)))
                    })
                    .collect();
                let (give, want, to) = (o.give, o.want, o.to);
                Some(
                    view()
                        .gap(px(14.0))
                        .child(bold("Your offer", 18.0, palette::INK))
                        .child(trade_exchange("You give", &give, None, false, "You get", &want, None, true))
                        .child(view().gap(px(6.0)).child(rows))
                        .child(
                            view()
                                .flex_row()
                                .justify_center()
                                .gap(px(8.0))
                                .child(warm_pill("Edit", true, move || {
                                    app.trade_give.set(give);
                                    app.trade_want.set(want);
                                    app.trade_to.set(to);
                                    app.trade_tab.set(TradeTab::Players);
                                    app.trade_open.set(true);
                                    app.send(Action::CancelTrade)
                                }))
                                .child(quiet_pill("Withdraw", true, move || app.send(Action::CancelTrade))),
                        ),
                )
            });
            return Some(offer_overlay(
                app,
                offer_card(MotionPreset::PopIn).child(
                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(view().px(px(20.0)).py(px(18.0)).child(body)),
                ),
            ));
        }

        let from_name = untracked(move || app.view.with(|v| v.as_ref().map(|v| rules::player_name(&v.players, from))))
            .unwrap_or_default();
        let answer = dynamic(move || {
            Some(if editing.get() { counter_editor(app, give, want) } else { answer_view(app, give, want) })
        });
        let header = view()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(player_dot(app, from, 14.0))
            .child(bold(format!("{from_name} offers a trade"), 19.0, palette::INK));
        Some(offer_overlay(
            app,
            offer_card(MotionPreset::BounceIn).child(
                scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                    view().px(px(20.0)).py(px(18.0)).gap(px(14.0)).child(header).child(answer),
                ),
            ),
        ))
    })
}

/// Commerce & Trading drawer: focused tabs for player offers, Bank/Market
/// exchanges, and Recurring Trade Agreements.
pub fn trade_composer(app: AppState) -> impl IntoElement {
    let (give, want, to) = (app.trade_give, app.trade_want, app.trade_to);
    let (rec_give, rec_want, rec_to) = (app.recurring_give, app.recurring_want, app.recurring_to);
    let bank_pick = app.trade_bank_pick;
    let tab = app.trade_tab;
    let body_h = signal(0.0_f32);
    let open = computed(move || {
        app.trade_open.get()
            && app.view.with(|v| {
                v.as_ref().and_then(|v| v.game.as_ref().map(|g| (g, v.seat))).is_some_and(|(g, seat)| {
                    if !matches!(g.phase, Phase::Playing) || g.is_inactive_player(seat) {
                        return false;
                    }
                    let has_rec = g.recurring_trades.iter().any(|r| r.party_a == seat || r.party_b == seat);
                    (g.is_active(seat) && g.trade.is_none()) || has_rec
                })
            })
    });
    let mine = move || my_resources(app);

    let players_section = move || {
        let targets = dynamic(move || {
            let (names, active_opps) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let opps: Vec<PlayerId> = g.active_players().into_iter().filter(|&p| p != v.seat).collect();
                Some((v.players.clone(), opps))
            })?;
            let chips: Vec<View> = std::iter::once(None)
                .chain(active_opps.into_iter().map(Some))
                .map(|target| {
                    let title = target.map_or("Anyone".to_owned(), |p| rules::player_name(&names, p));
                    let selected = to.get() == target;
                    target_chip(app, title, target, selected, move || to.set(target))
                })
                .collect();
            Some(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(5.0))
                    .child(label("To", 11.5, palette::MUTED).mr(px(2.0)))
                    .child(chips),
            )
        });
        view()
            .gap(px(8.0))
            .child(trade_cells("You give", give, want, mine, Some(body_h)))
            .child(trade_cells("You get", want, give, move || SIDE_MAX, Some(body_h)))
            .child(targets)
    };

    let players_footer = move || {
        dynamic(move || {
            let (g_res, w_res) = (give.get(), want.get());
            let my_turn = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                Some(g.is_active(v.seat) && g.trade.is_none())
            })?;
            let ready = my_turn && !g_res.is_empty() && !w_res.is_empty() && mine().covers(&g_res) && !app.busy.get();
            let dirty = !g_res.is_empty() || !w_res.is_empty();
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        pill("Offer", palette::GO, 0xffffff, ready, move || {
                            app.send(Action::ProposeTrade { to: to.get_untracked(), give: g_res, want: w_res });
                            app.trade_open.set(false);
                        })
                        .flex_1(),
                    )
                    .child(dirty.then(|| {
                        quiet_pill("Clear", true, move || {
                            give.set(Resources::ZERO);
                            want.set(Resources::ZERO);
                        })
                    })),
            )
        })
    };

    let bank_section = move || {
        dynamic(move || {
            let (my_turn, have, mods, season) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                Some((
                    g.is_active(v.seat) && g.trade.is_none(),
                    g.players[v.seat.index()].resources,
                    g.seasonal_modifiers(),
                    g.season.current,
                ))
            })?;
            if !my_turn {
                return None;
            }
            let min_rate_for = |give: Resource| {
                Resource::TRADEABLE
                    .into_iter()
                    .filter(|&get| get != give)
                    .map(|get| mods.bank_exchange_rate(give, get))
                    .min()
                    .unwrap_or(kings_cove_engine::balance::BANK_TRADE_RATE)
            };
            let any_affordable = Resource::TRADEABLE.iter().any(|&r| have.get(r) >= min_rate_for(r));
            let pick = bank_pick.get().filter(|&p| have.get(p) >= min_rate_for(p));
            let sell_tiles: Vec<View> = Resource::TRADEABLE
                .iter()
                .map(|&r| {
                    let min_r = min_rate_for(r);
                    let max_r = Resource::TRADEABLE
                        .into_iter()
                        .filter(|&get| get != r)
                        .map(|get| mods.bank_exchange_rate(r, get))
                        .max()
                        .unwrap_or(min_r);
                    let affordable = have.get(r) >= min_r;
                    let selected = pick == Some(r);
                    let rate_label = if min_r == max_r {
                        format!("{min_r}:1")
                    } else {
                        format!("{min_r}-{max_r}:1")
                    };
                    let avail = {
                        let h = body_h.get();
                        if h > 40.0 { h } else { trade_body_fallback() }
                    };
                    let sell_h = ((avail - 76.0) * 0.5).clamp(52.0, 136.0);
                    let sell_icon = (sell_h - 34.0).clamp(26.0, 56.0);
                    let tile = view()
                        .flex_1()
                        .h(px(sell_h))
                        .items_center()
                        .justify_center()
                        .gap(px(if sell_h >= 90.0 { 6.0 } else { 3.0 }))
                        .py(px(4.0))
                        .rounded(px(14.0))
                        .bg(hex(if selected { palette::GOLD } else { 0xfffdf6 }))
                        .border_1()
                        .border_color(if selected { hex(0xb8860b) } else { hexa(palette::INK, 0.12) })
                        .opacity(if affordable { 1.0 } else { 0.36 })
                        .child(resource_icon(r, sell_icon))
                        .child(bold(rate_label, if sell_h >= 90.0 { 15.0 } else { 13.0 }, palette::INK));
                    if affordable {
                        tile.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                            sound::play(Cue::Tap, 0.25, 1.0);
                            bank_pick.set(if selected { None } else { Some(r) });
                        })
                    } else {
                        tile
                    }
                })
                .collect();

            let receive = match pick {
                Some(p) => {
                    let min_p = min_rate_for(p);
                    let max_p = Resource::TRADEABLE
                        .into_iter()
                        .filter(|&get| get != p)
                        .map(|get| mods.bank_exchange_rate(p, get))
                        .max()
                        .unwrap_or(min_p);
                    let show_per_target_rate = min_p != max_p;
                    let gets: Vec<View> = Resource::TRADEABLE
                        .iter()
                        .filter(|&&r| r != p)
                        .map(|&r| {
                            let rate = mods.bank_exchange_rate(p, r);
                            let can_buy = have.get(p) >= rate;
                            let avail = {
                                let h = body_h.get();
                                if h > 40.0 { h } else { trade_body_fallback() }
                            };
                            let recv_h = ((avail - 86.0) * 0.5).clamp(50.0, 130.0);
                            let recv_icon = (recv_h - 36.0).clamp(24.0, 52.0);
                            let base = view()
                                .flex_1()
                                .h(px(recv_h))
                                .items_center()
                                .justify_center()
                                .gap(px(if recv_h >= 86.0 { 5.0 } else { 2.0 }))
                                .py(px(4.0))
                                .rounded(px(14.0))
                                .bg(hex(0xfffdf6))
                                .border_1()
                                .border_color(hexa(palette::INK, 0.14))
                                .opacity(if can_buy { 1.0 } else { 0.36 })
                                .child(resource_icon(r, recv_icon))
                                .child(bold(r.name(), if recv_h >= 86.0 { 14.0 } else { 12.0 }, palette::INK))
                                .child(show_per_target_rate.then(|| {
                                    label(
                                        format!("{rate}:1"),
                                        10.5,
                                        if rate < kings_cove_engine::balance::BANK_TRADE_RATE {
                                            palette::GO
                                        } else if rate > kings_cove_engine::balance::BANK_TRADE_RATE {
                                            palette::WARM
                                        } else {
                                            palette::MUTED
                                        },
                                    )
                                }));
                            if can_buy {
                                base.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                                    if !app.busy.get_untracked() {
                                        sound::play(Cue::Tap, 0.3, 1.0);
                                        app.send(Action::TradeWithBank { give: p, get: r });
                                    }
                                })
                            } else {
                                base
                            }
                        })
                        .collect();
                    view()
                        .gap(px(5.0))
                        .child(bold("Receive 1", 11.5, palette::MUTED))
                        .child(view().flex_row().gap(px(6.0)).child(gets))
                }
                None => {
                    let note = if mods.food_scarcity_shift < 0 {
                        format!(
                            "{} market: Food is cheaper ({}:1 to buy, {}:1 to sell).",
                            season.name(),
                            mods.bank_exchange_rate(Resource::Wood, Resource::Food),
                            mods.bank_exchange_rate(Resource::Food, Resource::Wood),
                        )
                    } else if mods.food_scarcity_shift > 0 {
                        format!(
                            "{} market: Food is scarce ({}:1 to buy, {}:1 to sell).",
                            season.name(),
                            mods.bank_exchange_rate(Resource::Wood, Resource::Food),
                            mods.bank_exchange_rate(Resource::Food, Resource::Wood),
                        )
                    } else if any_affordable {
                        "Tap a resource above to trade with the bank.".to_owned()
                    } else {
                        "Not enough resources to trade with the bank.".to_owned()
                    };
                    view().py(px(2.0)).child(label(note, 12.0, palette::MUTED))
                }
            };

            Some(
                view()
                    .gap(px(10.0))
                    .child(
                        view()
                            .gap(px(5.0))
                            .child(bold("Sell", 11.5, palette::MUTED))
                            .child(view().flex_row().gap(px(6.0)).child(sell_tiles)),
                    )
                    .child(receive),
            )
        })
    };

    let recurring_section = move || {
        dynamic(move || {
            let (names, seat, my_turn, summary, active_opps, pending, cancel_impacts) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                let opps: Vec<PlayerId> = g.active_players().into_iter().filter(|&p| p != v.seat).collect();
                let impacts: Vec<_> = summary
                    .economy
                    .recurring_trades
                    .iter()
                    .map(|rt| (rt.id, g.action_economy_impact(v.seat, &Action::CancelRecurringTrade { id: rt.id })))
                    .collect();
                Some((
                    v.players.clone(),
                    v.seat,
                    g.is_active(v.seat) && g.trade.is_none(),
                    summary,
                    opps,
                    g.pending_recurring_trade.is_some(),
                    impacts,
                ))
            })?;
            let busy = app.busy.get();

            let active_section = (!summary.economy.recurring_trades.is_empty()).then(|| {
                let rows: Vec<View> = summary
                    .economy
                    .recurring_trades
                    .iter()
                    .map(|rt| {
                        let id = rt.id;
                        let partner = rules::player_name(&names, rt.partner);
                        let status = if rt.expected_to_settle {
                            bold("Settles next round", 11.0, palette::GO)
                        } else {
                            let why = rt.skip_reason.map_or("Skips", rules::recurring_skip_label);
                            bold(format!("Skips: {why}"), 11.0, palette::WARM)
                        };
                        let cancel_preview = cancel_impacts
                            .iter()
                            .find(|(cid, _)| *cid == id)
                            .and_then(|(_, imp)| economy_impact_table(imp, Some("If cancelled"), true, false, true));
                        let cancel_btn = {
                            let btn = view()
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(12.0))
                                .bg(hexa(palette::DANGER, 0.12))
                                .border_1()
                                .border_color(hexa(palette::DANGER, 0.35))
                                .opacity(if !busy { 1.0 } else { 0.4 })
                                .child(bold("Cancel", 12.0, palette::DANGER));
                            if !busy {
                                btn.active(|s| s.opacity(0.65).scale(0.96)).on_press(move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    app.send(Action::CancelRecurringTrade { id });
                                })
                            } else {
                                btn
                            }
                        };
                        view()
                            .px(px(10.0))
                            .py(px(8.0))
                            .gap(px(6.0))
                            .rounded(px(10.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hexa(palette::INK, 0.1))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(player_dot(app, rt.partner, 8.0))
                                            .child(bold(partner, 13.0, palette::INK)),
                                    )
                                    .child(status),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(cost_row(&rt.give, None, 18.0, 12.5))
                                            .child(label("→", 12.0, palette::MUTED))
                                            .child(cost_row(&rt.receive, None, 18.0, 12.5)),
                                    )
                                    .child(cancel_btn),
                            )
                            .child(cancel_preview)
                    })
                    .collect();
                view()
                    .gap(px(6.0))
                    .child(bold("Active (per round)", 11.5, palette::MUTED))
                    .child(view().gap(px(6.0)).child(rows))
            });

            let propose_section = my_turn.then(|| {
                if !summary.has_active_market {
                    view()
                        .px(px(12.0))
                        .py(px(10.0))
                        .rounded(px(10.0))
                        .bg(hexa(palette::GOLD, 0.16))
                        .border_1()
                        .border_color(hexa(0xb8860b, 0.3))
                        .child(bold("Build an active Market to propose recurring trades", 12.0, 0x7a5600))
                } else if pending {
                    view()
                        .px(px(10.0))
                        .py(px(8.0))
                        .rounded(px(10.0))
                        .bg(hex(0xfffdf6))
                        .border_1()
                        .border_color(hexa(palette::INK, 0.1))
                        .child(label("A recurring trade proposal is already pending.", 12.0, palette::MUTED))
                } else {
                    let picked_to = rec_to.get().filter(|p| active_opps.contains(p)).or_else(|| active_opps.first().copied());
                    let target_chips: Vec<View> = active_opps
                        .iter()
                        .copied()
                        .map(|p| {
                            target_chip(app, rules::player_name(&names, p), Some(p), picked_to == Some(p), move || {
                                rec_to.set(Some(p))
                            })
                        })
                        .collect();
                    let (rg, rw) = (rec_give.get(), rec_want.get());
                    let propose_impact = (!rg.is_empty() || !rw.is_empty())
                        .then(|| {
                            picked_to.and_then(|target| {
                                app.view.with(|v| {
                                    let g = v.as_ref()?.game.as_ref()?;
                                    Some(g.action_economy_impact(
                                        seat,
                                        &Action::ProposeRecurringTrade { to: target, give: rg, want: rw },
                                    ))
                                })
                            })
                        })
                        .flatten()
                        .and_then(|imp| {
                            economy_impact_table(&imp, None, false, false, false).map(|rows| {
                                view()
                                    .items_stretch()
                                    .gap(px(5.0))
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(10.0))
                                    .bg(hex(0xfffdf6))
                                    .border_1()
                                    .border_color(hexa(palette::INK, 0.1))
                                    .child(bold("Projected net income", 11.0, palette::MUTED))
                                    .child(rows)
                            })
                        });
                    let rec_body = active_section.is_none().then_some(body_h);
                    view()
                        .gap(px(8.0))
                        .child(trade_cells("Give / round", rec_give, rec_want, move || SIDE_MAX, rec_body))
                        .child(trade_cells("Get / round", rec_want, rec_give, move || SIDE_MAX, rec_body))
                        .child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .items_center()
                                .gap(px(5.0))
                                .child(label("With", 11.5, palette::MUTED).mr(px(2.0)))
                                .child(target_chips),
                        )
                        .child(propose_impact)
                }
            });

            let has_both = active_section.is_some() && propose_section.is_some();
            Some(
                view()
                    .gap(px(10.0))
                    .child(active_section)
                    .child(has_both.then(|| view().h(px(1.0)).bg(hexa(palette::INK, 0.1))))
                    .child(propose_section),
            )
        })
    };

    let recurring_footer = move || {
        dynamic(move || {
            let (my_turn, summary, active_opps, pending) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                let opps: Vec<PlayerId> = g.active_players().into_iter().filter(|&p| p != v.seat).collect();
                Some((
                    g.is_active(v.seat) && g.trade.is_none(),
                    summary,
                    opps,
                    g.pending_recurring_trade.is_some(),
                ))
            })?;
            if !my_turn || !summary.has_active_market || pending {
                return None;
            }
            let picked_to = rec_to.get().filter(|p| active_opps.contains(p)).or_else(|| active_opps.first().copied());
            let (rg, rw) = (rec_give.get(), rec_want.get());
            let can_send = summary.can_propose_recurring_trade
                && picked_to.is_some()
                && !rg.is_empty()
                && !rw.is_empty()
                && !app.busy.get();
            let dirty = !rg.is_empty() || !rw.is_empty();
            Some(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        pill("Propose recurring", palette::GO, 0xffffff, can_send, move || {
                            if let Some(target) = picked_to {
                                app.send(Action::ProposeRecurringTrade { to: target, give: rg, want: rw });
                                rec_give.set(Resources::ZERO);
                                rec_want.set(Resources::ZERO);
                                app.trade_open.set(false);
                            }
                        })
                        .flex_1(),
                    )
                    .child(dirty.then(|| {
                        quiet_pill("Clear", true, move || {
                            rec_give.set(Resources::ZERO);
                            rec_want.set(Resources::ZERO);
                        })
                    })),
            )
        })
    };

    let tab_bar = move || {
        dynamic(move || {
            let (my_turn, rec_count) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                Some((
                    g.is_active(v.seat) && g.trade.is_none(),
                    summary.economy.recurring_trades.len(),
                ))
            })?;
            if !my_turn {
                return None;
            }
            let cur = tab.get();
            let seg = |t: TradeTab, title: &'static str, badge: Option<usize>, id: &'static str| {
                let active = cur == t;
                view()
                    .flex_1()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .px(px(4.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(if active { hex(0xfffdf6) } else { hexa(0x000000, 0.0) })
                    .border_1()
                    .border_color(if active { hexa(palette::INK, 0.12) } else { hexa(0x000000, 0.0) })
                    .test_id(id)
                    .on_press(move || {
                        if !active {
                            sound::play(Cue::Tap, 0.25, 1.0);
                            tab.set(t);
                        }
                    })
                    .child(bold(title, 12.0, if active { palette::INK } else { palette::MUTED }))
                    .child(badge.filter(|&n| n > 0).map(|n| {
                        view()
                            .min_w(px(16.0))
                            .h(px(16.0))
                            .px(px(4.0))
                            .rounded(px(8.0))
                            .items_center()
                            .justify_center()
                            .bg(hex(palette::GO))
                            .child(bold(n.to_string(), 10.0, 0xffffff))
                    }))
            };
            Some(
                view()
                    .flex_row()
                    .gap(px(3.0))
                    .p(px(3.0))
                    .rounded(px(10.0))
                    .bg(hex(palette::PAPER_DIM))
                    .child(seg(TradeTab::Players, "Players", None, "trade-tab-players"))
                    .child(seg(TradeTab::Bank, "Bank", None, "trade-tab-bank"))
                    .child(seg(TradeTab::Recurring, "Recurring", Some(rec_count), "trade-tab-recurring")),
            )
        })
    };

    dynamic(move || {
        if !open.get() {
            return None;
        }
        let header = view()
            .w_full()
            .max_w(px(TRADE_CONTENT_WIDTH))
            .self_center()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .pl(px(14.0))
            .pr(px(8.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .child(glyph_icon(Glyph::Trade, 0, 20.0, 15.0))
            .child(bold("Trade", 16.0, palette::INK).flex_1())
            .child(sheets::close_icon_btn("trade-close", move || app.trade_open.set(false)));

        let effective_tab = computed(move || {
            let my_turn = app.view.with(|v| {
                v.as_ref()
                    .and_then(|v| v.game.as_ref().map(|g| g.is_active(v.seat) && g.trade.is_none()))
                    .unwrap_or(false)
            });
            if my_turn { tab.get() } else { TradeTab::Recurring }
        });
        let body = dynamic(move || {
            Some(match effective_tab.get() {
                TradeTab::Players => players_section(),
                TradeTab::Bank => view().child(bank_section()),
                TradeTab::Recurring => view().child(recurring_section()),
            })
        });
        let bottom_bar = dynamic(move || {
            let (my_turn, show_rec_footer) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let my_turn = g.is_active(v.seat) && g.trade.is_none();
                let summary = g.hud_summary(v.seat);
                Some((my_turn, my_turn && summary.has_active_market && g.pending_recurring_trade.is_none()))
            })?;
            let action = if my_turn {
                match effective_tab.get() {
                    TradeTab::Players => Some(view().child(players_footer())),
                    TradeTab::Bank => None,
                    TradeTab::Recurring => show_rec_footer.then(|| view().child(recurring_footer())),
                }
            } else {
                None
            };
            let close_bottom = pill("Close", palette::INK, 0xffffff, true, move || app.trade_open.set(false))
                .w_full()
                .test_id("trade-close-bottom");
            Some(
                view()
                    .border_t(px(1.0))
                    .border_color(hexa(palette::INK, 0.08))
                    .child(
                        view()
                            .w_full()
                            .max_w(px(TRADE_CONTENT_WIDTH))
                            .self_center()
                            .px(px(14.0))
                            .py(px(10.0))
                            .gap(px(8.0))
                            .child(action)
                            .child(my_turn.then(tab_bar))
                            .child(close_bottom),
                    ),
            )
        });
        Some(map_view_overlay(
            app,
            true,
            panel()
                .flex_1()
                .w_full()
                .min_h(px(0.0))
                .rounded(px(16.0))
                .border_color(hexa(palette::GOLD, 0.85))
                .test_id("trade-modal")
                .bind_motion(&motion().entering(MotionPreset::FadeInUp))
                .child(header)
                .child(
                    scroll()
                        .flex_1()
                        .min_h(px(0.0))
                        .on_layout(move |b: &Bounds<Points>| {
                            let h = b.size.height.0;
                            if untracked(|| body_h.try_get()).is_some_and(|prev| (prev - h).abs() > 1.0) {
                                body_h.try_set(h);
                            }
                        })
                        .child(
                            view()
                                .w_full()
                                .max_w(px(TRADE_CONTENT_WIDTH))
                                .self_center()
                                .px(px(14.0))
                                .py(px(6.0))
                                .child(body),
                        ),
                )
                .child(bottom_bar),
        ))
    })
}
