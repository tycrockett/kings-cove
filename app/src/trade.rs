//! Trading & Commerce UI: Market 2:1 / Bank 4:1 exchanges, immediate
//! player-to-player offers, recurring trade agreements, and the inline "Short"
//! trade helper. All rates and unlock gates come strictly from engine queries.

use kings_cove_engine::{
    Action, Answer, Event, Phase, PlayerId, Resource, Resources, balance, bot::Style,
};
use nsh_core::prelude::*;

use crate::{
    art::Glyph,
    hud::{bold, cost_row, glyph_icon, label, panel, pill, resource_icon},
    palette::{self, hex, hexa},
    rules,
    state::{AppState, DockSide},
};

/// What either side of a trade may hold at most: nine of each tradeable resource.
const SIDE_MAX: Resources = Resources { wood: 9, stone: 9, food: 9, iron: 9, mana: 0 };
/// Maximum width of the prominent trade proposal card on wide screens.
const TRADE_OFFER_WIDTH: f32 = 640.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TradeTab {
    Immediate,
    Recurring,
}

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

fn step_button(t: &'static str, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .size(px(26.0))
        .rounded(px(13.0))
        .items_center()
        .justify_center()
        .bg(hex(palette::PAPER_DIM))
        .opacity(if enabled { 1.0 } else { 0.35 })
        .child(bold(t, 15.0, palette::INK));
    if enabled { v.active(|s| s.opacity(0.6)).on_press(on) } else { v }
}

/// One side of an offer as four tradeable resource cells (never Mana).
fn trade_cells(
    title: &'static str,
    side: Signal<Resources>,
    other: Signal<Resources>,
    cap: impl Fn() -> Resources + Copy + 'static,
    large: bool,
) -> View {
    let icon = if large { 44.0 } else { 28.0 };
    let count_font = if large { 18.0 } else { 16.0 };
    let cells: Vec<View> = Resource::TRADEABLE
        .iter()
        .map(|&r| {
            view().flex_1().items_center().child(dynamic(move || {
                let n = side.get().get(r);
                let can_add = n < cap().get(r);
                let tile = if large {
                    view().items_center().justify_center().gap(px(4.0)).px(px(8.0)).py(px(8.0))
                } else {
                    view().flex_row().items_center().justify_center().gap(px(4.0)).px(px(10.0)).py(px(7.0))
                }
                .rounded(px(12.0))
                .bg(hex(if n > 0 { 0xfff4d6 } else { 0xfffdf6 }))
                .border_2()
                .border_color(hex(if n > 0 { palette::GOLD } else { palette::PAPER_DIM }))
                .opacity(if can_add || n > 0 { 1.0 } else { 0.4 })
                .child(resource_icon(r, icon))
                .child(bold(n.to_string(), count_font, palette::INK).min_w(px(12.0)).text_center());
                let tile = if can_add {
                    tile.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                        side.update(|s| *s.get_mut(r) += 1);
                        other.update(|o| *o.get_mut(r) = 0);
                    })
                } else {
                    tile
                };
                Some(view().items_center().gap(px(3.0)).child(tile).child(if n > 0 {
                    step_button("−", true, move || side.update(|s| *s.get_mut(r) -= 1))
                } else {
                    view().size(px(26.0))
                }))
            }))
        })
        .collect();
    view()
        .gap(px(6.0))
        .child(bold(title, if large { 13.0 } else { 11.0 }, palette::MUTED))
        .child(view().flex_row().gap(px(6.0)).child(cells))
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
        .bg(hex(if highlight { 0xfff4d6 } else { 0xfffdf6 }))
        .border_2()
        .border_color(if highlight { hexa(palette::GOLD, 0.7) } else { hex(palette::PAPER_DIM) })
        .child(bold(title, 14.0, palette::MUTED))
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

fn offer_overlay(app: AppState, card: View) -> View {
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
    view()
        .absolute()
        .top(top_inset)
        .bottom(bottom_inset)
        .left(left_inset)
        .right(right_inset)
        .items_center()
        .justify_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(card)
}

fn offer_card(preset: MotionPreset) -> View {
    view()
        .w_full()
        .max_w(px(TRADE_OFFER_WIDTH))
        .max_h(relative(1.0))
        .min_h(px(0.0))
        .bg_linear(deg(180.0))
        .gradient_from(hex(0xfcf7eb))
        .gradient_to(hex(0xf0e6ce))
        .rounded(px(18.0))
        .border_2()
        .border_color(hex(palette::GOLD))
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
                    .child(cost_row(cg, None, 30.0, 16.0))
                    .child(label("for", 13.0, palette::MUTED))
                    .child(cost_row(cw, None, 30.0, 16.0))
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
                        .gap(px(10.0))
                        .child((!accepted).then(|| {
                            pill("Accept", palette::GO, 0xffffff, have.covers(&want) && !busy, move || {
                                app.send(Action::AcceptTrade)
                            })
                        }))
                        .child(pill("Counter", palette::GOLD, palette::INK, true, move || {
                            app.counter.set(Some((give, want)))
                        }))
                        .child(pill("Decline", 0x8a8070, 0xffffff, true, move || app.send(Action::DeclineTrade))),
                ),
        )
    }))
}

fn counter_editor(app: AppState, give: Resources, want: Resources) -> View {
    let (start_get, start_give) = app.counter.get_untracked().unwrap_or((give, want));
    let my_get = signal(start_get);
    let my_give = signal(start_give);
    let have = move || my_resources(app);
    view()
        .gap(px(12.0))
        .child(trade_cells("You give", my_give, my_get, have, true))
        .child(trade_cells("You get", my_get, my_give, move || SIDE_MAX, true))
        .child(
            view()
                .flex_row()
                .justify_center()
                .gap(px(10.0))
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
                .child(pill("Back", 0x8a8070, 0xffffff, true, move || app.counter.set(None))),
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
            if let Some(p) = g.pending_recurring_trade.as_ref() {
                if p.from == v.seat || (p.to == v.seat && settled) {
                    return Some((true, p.from == v.seat, p.from, Some(p.to), p.give, p.want));
                }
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
                                .px(px(18.0))
                                .py(px(18.0))
                                .gap(px(14.0))
                                .child(bold("Recurring trade proposed (every round)", 18.0, palette::INK))
                                .child(trade_exchange("You give / rd", &give, None, false, "You get / rd", &want, None, true))
                                .child(label(format!("Waiting for {to_name} to respond…"), 13.5, palette::MUTED).self_center()),
                        ),
                    ),
                ));
            }
            let from_name = untracked(move || app.view.with(|v| v.as_ref().map(|v| rules::player_name(&v.players, from))))
                .unwrap_or_default();
            let busy = app.busy.get();
            let header = view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    view()
                        .size(px(14.0))
                        .rounded(px(7.0))
                        .bg(hex(palette::player(from)))
                        .border_1()
                        .border_color(hex(palette::INK)),
                )
                .child(bold(format!("{from_name} proposes a recurring trade"), 18.0, palette::INK));
            return Some(offer_overlay(
                app,
                offer_card(MotionPreset::BounceIn).child(
                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                        view()
                            .px(px(18.0))
                            .py(px(18.0))
                            .gap(px(14.0))
                            .child(header)
                            .child(label("Settles automatically at the end of every round (all-or-nothing).", 13.0, palette::MUTED))
                            .child(trade_exchange("You get / rd", &give, None, true, "You give / rd", &want, None, false))
                            .child(
                                view()
                                    .flex_row()
                                    .justify_center()
                                    .gap(px(10.0))
                                    .child(pill("Accept recurring", palette::GO, 0xffffff, !busy, move || {
                                        app.send(Action::AcceptRecurringTrade)
                                    }))
                                    .child(pill("Decline", 0x8a8070, 0xffffff, !busy, move || {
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
                                    .child(cost_row(&cg, None, 32.0, 16.0))
                                    .child(label("for", 13.0, palette::MUTED))
                                    .child(cost_row(&cw, None, 32.0, 16.0)),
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
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(12.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hex(palette::PAPER_DIM))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(bold(who, 14.0, palette::INK).min_w(px(60.0)))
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
                        .child(view().gap(px(8.0)).child(rows))
                        .child(
                            view()
                                .flex_row()
                                .justify_center()
                                .gap(px(10.0))
                                .child(pill("Edit", palette::GOLD, palette::INK, true, move || {
                                    app.trade_give.set(give);
                                    app.trade_want.set(want);
                                    app.trade_to.set(to);
                                    app.trade_open.set(true);
                                    app.send(Action::CancelTrade)
                                }))
                                .child(pill("Withdraw", 0x8a8070, 0xffffff, true, move || {
                                    app.send(Action::CancelTrade)
                                })),
                        ),
                )
            });
            return Some(offer_overlay(
                app,
                offer_card(MotionPreset::PopIn).child(
                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(view().px(px(18.0)).py(px(18.0)).child(body)),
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
            .child(
                view()
                    .size(px(14.0))
                    .rounded(px(7.0))
                    .bg(hex(palette::player(from)))
                    .border_1()
                    .border_color(hex(palette::INK)),
            )
            .child(bold(format!("{from_name} offers a trade"), 19.0, palette::INK));
        Some(offer_overlay(
            app,
            offer_card(MotionPreset::BounceIn).child(
                scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                    view().px(px(18.0)).py(px(18.0)).gap(px(14.0)).child(header).child(answer),
                ),
            ),
        ))
    })
}

/// Commerce & Trading drawer: Market 2:1 / Bank 4:1 exchanges, immediate player
/// trades, and Recurring Trade Agreements (propose & cancel).
pub fn trade_composer(app: AppState) -> impl IntoElement {
    let (give, want, to) = (app.trade_give, app.trade_want, app.trade_to);
    let (rec_give, rec_want, rec_to) = (app.recurring_give, app.recurring_want, app.recurring_to);
    let bank_pick = signal(None::<Resource>);
    let tab = signal(TradeTab::Immediate);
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

    let bank = move || {
        dynamic(move || {
            let (my_turn, have, rates) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                Some((
                    g.is_active(v.seat) && g.trade.is_none(),
                    g.players[v.seat.index()].resources,
                    summary.bank_rates,
                ))
            })?;
            if !my_turn {
                return None;
            }
            let pick = bank_pick.get().filter(|&p| rates.iter().any(|&(r, rate)| r == p && have.get(r) >= rate));
            let tiles: Vec<View> = rates
                .iter()
                .map(|&(r, rate)| {
                    let affordable = have.get(r) >= rate;
                    let selected = pick == Some(r);
                    let is_market = rate == balance::MARKET_TRADE_RATE;
                    let tile = view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .py(px(6.0))
                        .rounded(px(10.0))
                        .bg(hex(if selected {
                            palette::GOLD
                        } else if is_market {
                            0xfff4d6
                        } else {
                            0xfffdf6
                        }))
                        .border_2()
                        .border_color(hex(if selected {
                            0xb8860b
                        } else if is_market {
                            palette::GOLD
                        } else {
                            palette::PAPER_DIM
                        }))
                        .opacity(if affordable { 1.0 } else { 0.35 })
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .child(resource_icon(r, 22.0))
                                .child(bold(format!("{rate}:1"), 12.5, palette::INK)),
                        )
                        .child(is_market.then(|| bold("Market", 9.5, 0x8a5a10)));
                    if affordable {
                        tile.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || bank_pick.set(Some(r)))
                    } else {
                        tile
                    }
                })
                .collect();
            let gets = pick.map(|p| {
                let gets: Vec<View> = Resource::TRADEABLE
                    .iter()
                    .filter(|&&r| r != p)
                    .map(|&r| {
                        view()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .py(px(6.0))
                            .rounded(px(10.0))
                            .bg(hex(0xfffdf6))
                            .border_2()
                            .border_color(hex(palette::PAPER_DIM))
                            .active(|s| s.opacity(0.7).scale(0.96))
                            .on_press(move || {
                                if !app.busy.get_untracked() {
                                    app.send(Action::TradeWithBank { give: p, get: r })
                                }
                            })
                            .child(resource_icon(r, 24.0))
                    })
                    .collect();
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(bold("for 1:", 12.0, palette::MUTED))
                    .child(view().flex_1().flex_row().gap(px(4.0)).child(gets))
            });
            Some(
                view()
                    .gap(px(6.0))
                    .child(bold("Bank & Market rates (tap to sell)", 12.0, palette::MUTED))
                    .child(view().flex_row().gap(px(4.0)).child(tiles))
                    .child(gets),
            )
        })
    };

    let tab_bar = move || {
        dynamic(move || {
            let cur = tab.get();
            let rec_count = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                Some(g.recurring_trades.iter().filter(|r| r.party_a == v.seat || r.party_b == v.seat).count())
            })?;
            let rec_label = if rec_count > 0 { format!("Recurring ({rec_count})") } else { "Recurring".to_owned() };
            let btn = |t: TradeTab, title: String| {
                let active = cur == t;
                view()
                    .flex_1()
                    .py(px(6.0))
                    .rounded(px(10.0))
                    .items_center()
                    .justify_center()
                    .bg(hex(if active { palette::INK } else { palette::PAPER_DIM }))
                    .on_press(move || tab.set(t))
                    .child(bold(title, 12.0, if active { 0xffffff } else { palette::INK }))
            };
            Some(
                view()
                    .flex_row()
                    .gap(px(6.0))
                    .child(btn(TradeTab::Immediate, "Immediate".to_owned()))
                    .child(btn(TradeTab::Recurring, rec_label)),
            )
        })
    };

    let immediate_section = move || {
        let targets = dynamic(move || {
            let (names, seat, active_opps) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let opps: Vec<PlayerId> = g.active_players().into_iter().filter(|&p| p != v.seat).collect();
                Some((v.players.clone(), v.seat, opps))
            })?;
            let _ = seat;
            let chips: Vec<View> = std::iter::once(None)
                .chain(active_opps.into_iter().map(Some))
                .map(|target| {
                    let title = target.map_or("Anyone".to_owned(), |p| rules::player_name(&names, p));
                    let selected = to.get() == target;
                    view()
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(12.0))
                        .bg(hex(if selected { palette::INK } else { palette::PAPER_DIM }))
                        .on_press(move || to.set(target))
                        .child(bold(title, 12.0, if selected { 0xffffff } else { palette::INK }))
                })
                .collect();
            Some(view().flex_row().flex_wrap().gap(px(5.0)).child(chips))
        });
        let actions = dynamic(move || {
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
                    .gap(px(8.0))
                    .child(pill("Offer", palette::GO, 0xffffff, ready, move || {
                        app.send(Action::ProposeTrade { to: to.get_untracked(), give: g_res, want: w_res });
                        app.trade_open.set(false);
                    }))
                    .child(dirty.then(|| {
                        pill("Clear", palette::GOLD, palette::INK, true, move || {
                            give.set(Resources::ZERO);
                            want.set(Resources::ZERO);
                        })
                    }))
                    .child(pill("Close", 0x8a8070, 0xffffff, true, move || app.trade_open.set(false))),
            )
        });
        view()
            .gap(px(8.0))
            .child(bold("Offer to players (one-time)", 12.0, palette::MUTED))
            .child(trade_cells("You give", give, want, mine, false))
            .child(trade_cells("You get", want, give, move || SIDE_MAX, false))
            .child(targets)
            .child(actions)
    };

    let recurring_section = move || {
        dynamic(move || {
            let (names, seat, summary, active_opps, pending) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                let opps: Vec<PlayerId> = g.active_players().into_iter().filter(|&p| p != v.seat).collect();
                Some((v.players.clone(), v.seat, summary, opps, g.pending_recurring_trade.is_some()))
            })?;
            let busy = app.busy.get();
            let _ = seat;

            // Active recurring agreements involving this player.
            let active_list = if summary.economy.recurring_trades.is_empty() {
                view().child(label("No active recurring trade agreements.", 12.0, palette::MUTED))
            } else {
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
                        view()
                            .px(px(10.0))
                            .py(px(7.0))
                            .gap(px(4.0))
                            .rounded(px(10.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hex(palette::PAPER_DIM))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .child(bold(format!("With {partner} (per round)"), 12.5, palette::INK))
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
                                            .gap(px(4.0))
                                            .child(label("Give", 11.5, palette::MUTED))
                                            .child(cost_row(&rt.give, None, 16.0, 12.0))
                                            .child(label("→ Get", 11.5, palette::MUTED))
                                            .child(cost_row(&rt.receive, None, 16.0, 12.0)),
                                    )
                                    .child(pill("Cancel", palette::DANGER, 0xffffff, !busy, move || {
                                        app.send(Action::CancelRecurringTrade { id })
                                    })),
                            )
                    })
                    .collect();
                view().gap(px(6.0)).child(rows)
            };

            let propose_ui = if !summary.has_active_market {
                view()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(hexa(palette::GOLD, 0.18))
                    .border_1()
                    .border_color(hexa(0xb8860b, 0.35))
                    .child(bold("Build an active Market to propose recurring trades", 12.0, 0x7a5600))
            } else if pending {
                view().child(label("A recurring trade proposal is already pending.", 12.0, palette::MUTED))
            } else {
                let picked_to = rec_to.get().filter(|p| active_opps.contains(p)).or_else(|| active_opps.first().copied());
                let target_chips: Vec<View> = active_opps
                    .iter()
                    .copied()
                    .map(|p| {
                        let sel = picked_to == Some(p);
                        view()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(12.0))
                            .bg(hex(if sel { palette::INK } else { palette::PAPER_DIM }))
                            .on_press(move || rec_to.set(Some(p)))
                            .child(bold(rules::player_name(&names, p), 12.0, if sel { 0xffffff } else { palette::INK }))
                    })
                    .collect();
                let (rg, rw) = (rec_give.get(), rec_want.get());
                let can_send = summary.can_propose_recurring_trade
                    && picked_to.is_some()
                    && !rg.is_empty()
                    && !rw.is_empty()
                    && !busy;
                view()
                    .gap(px(8.0))
                    .child(bold("Propose recurring trade (every round)", 12.0, palette::MUTED))
                    .child(trade_cells("You give / round", rec_give, rec_want, move || SIDE_MAX, false))
                    .child(trade_cells("You get / round", rec_want, rec_give, move || SIDE_MAX, false))
                    .child(view().flex_row().flex_wrap().gap(px(5.0)).child(target_chips))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .child(pill("Propose recurring", palette::GO, 0xffffff, can_send, move || {
                                if let Some(target) = picked_to {
                                    app.send(Action::ProposeRecurringTrade { to: target, give: rg, want: rw });
                                    rec_give.set(Resources::ZERO);
                                    rec_want.set(Resources::ZERO);
                                    app.trade_open.set(false);
                                }
                            }))
                            .child(pill("Close", 0x8a8070, 0xffffff, true, move || app.trade_open.set(false))),
                    )
            };

            Some(
                view()
                    .gap(px(8.0))
                    .child(bold("Active recurring agreements", 12.0, palette::MUTED))
                    .child(active_list)
                    .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.1)))
                    .child(propose_ui)
                    .child((!summary.has_active_market || pending).then(|| {
                        pill("Close", 0x8a8070, 0xffffff, true, move || app.trade_open.set(false))
                    })),
            )
        })
    };

    dynamic(move || {
        if !open.get() {
            return None;
        }
        let max_h = move || {
            let hud = app.hud.get();
            let bottom_inset = if app.dock_side.get().is_side() { hud.strip + 14.0 } else { hud.strip + hud.dock };
            px((window().height.0 - hud.top - bottom_inset - 24.0).max(160.0))
        };
        let body = dynamic(move || {
            Some(match tab.get() {
                TradeTab::Immediate => immediate_section(),
                TradeTab::Recurring => view().child(recurring_section()),
            })
        });
        Some(
            panel().max_h(max_h).min_h(px(0.0)).bind_motion(&motion().entering(MotionPreset::FadeInUp)).child(
                scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                    view()
                        .px(px(12.0))
                        .py(px(10.0))
                        .gap(px(8.0))
                        .child(bank())
                        .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                        .child(tab_bar())
                        .child(body),
                ),
            ),
        )
    })
}
