//! Trading UI: the bank market, player-to-player offer composer, incoming
//! offer answer/counter view, and the inline "Short" helper on build/spell cards.

use kings_cove_engine::{
    Action, Answer, Event, Game, Phase, PlayerId, Resource, Resources, balance, bot::Style, suggest_offer,
};
use nsh_core::prelude::*;

use crate::{
    art::Glyph,
    hud::{bold, cost_row, glyph_icon, label, panel, pill, resource_icon},
    palette::{self, hex, hexa},
    rules,
    state::{AppState, DockSide},
};

/// What either side of a trade may hold at most: nine of each.
const SIDE_MAX: Resources = Resources { wood: 9, stone: 9, food: 9, iron: 9 };
/// Maximum width of the prominent trade proposal card on wide screens.
const TRADE_OFFER_WIDTH: f32 = 640.0;
/// The player's resources, tracked by whoever reads them.
fn my_resources(app: AppState) -> Resources {
    app.view.with(|v| {
        v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.players[v.seat.index()].resources)).unwrap_or_default()
    })
}

/// A short line a bot says about an answer it gave: its own words by style,
/// one of three picked by `seed` so it stays the same while it is shown.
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

/// One side of an offer as four big cells: tap a resource to add one, the
/// minus beneath it takes one back. Adding to one side clears it from the
/// `other`; `cap` is the most each resource may reach.
fn trade_cells(
    title: &'static str,
    side: Signal<Resources>,
    other: Signal<Resources>,
    cap: impl Fn() -> Resources + Copy + 'static,
    large: bool,
) -> View {
    let icon = if large { 44.0 } else { 28.0 };
    let count_font = if large { 18.0 } else { 16.0 };
    let cells: Vec<View> = Resource::ALL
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

/// Large resource icon size for the main trade proposal exchange, adapted to
/// viewport width and how many distinct resources sit on the wider side.
fn offer_icon_size(max_types: usize) -> f32 {
    if window().width.0 >= 560.0 {
        if max_types <= 2 { 84.0 } else { 68.0 }
    } else if max_types <= 1 {
        72.0
    } else {
        58.0
    }
}

/// One side of a submitted trade proposal with large resource icons and counts.
fn trade_side(title: &'static str, res: &Resources, have: Option<&Resources>, highlight: bool, icon: f32) -> View {
    let count_font = if icon >= 72.0 { 24.0 } else { 20.0 };
    let items: Vec<View> = Resource::ALL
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

/// Two-sided visual exchange showing the resources being traded at large scale.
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
    let count_types = |r: &Resources| Resource::ALL.iter().filter(|&&res| r.get(res) > 0).count();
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

/// What a recipient has to say about an offer: its terms from their side,
/// where they stand, and the ways to answer. Updates in place.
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
            Some(Answer::Accept) => {
                Some(view().items_center().child(bold(
                    format!("You accepted · waiting for {from} to pick"),
                    14.0,
                    palette::GO,
                )))
            }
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

/// A counter to an offer, put together in the same cells as an offer: they
/// start at the offer's terms, flipped to the recipient's side.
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

/// The open offer: answer it, or watch it as its maker. Only a new offer
/// makes the panel again (one to the player bounces in); what changes while
/// it stands, the answers and what the player can pay, updates in place.
pub fn trade_offer(app: AppState) -> impl IntoElement {
    // Someone else's offer shows once the board has played out what came
    // before it (a bot rolls, then offers, in one go).
    let shown = computed(move || {
        if app.is_spectating() {
            return None;
        }
        let settled = app.settled.get();
        app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let o = g.trade.as_ref()?;
            let for_me = o.recipients(g.players.len()).any(|p| p == v.seat)
                && !matches!(o.answer(v.seat), Some(Answer::Decline));
            (o.from == v.seat || (for_me && settled)).then_some((o.from == v.seat, o.from, o.give, o.want))
        })
    });
    let editing = computed(move || app.counter.with(Option::is_some));
    let overlay = move |card: View| {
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
    };
    let offer_card = |preset: MotionPreset| {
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
    };
    dynamic(move || {
        let (mine, from, give, want) = shown.get()?;
        if mine {
            let body = dynamic(move || {
                let (o, have, rows) = app.view.with(|v| {
                    let v = v.as_ref()?;
                    let g = v.game.as_ref()?;
                    let o = g.trade.as_ref()?.clone();
                    let rows: Vec<_> = o
                        .recipients(g.players.len())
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
            return Some(overlay(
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
        Some(overlay(
            offer_card(MotionPreset::BounceIn).child(
                scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                    view().px(px(18.0)).py(px(18.0)).gap(px(14.0)).child(header).child(answer),
                ),
            ),
        ))
    })
}

/// Trading: the bank's rates this round, or an offer to the other players.
/// Only opening and closing rebuild the panel; each part tracks what it
/// shows, so counts and choices update without a flash. The draft lives in
/// the app state, so it survives closing the panel.
pub fn trade_composer(app: AppState) -> impl IntoElement {
    let (give, want, to) = (app.trade_give, app.trade_want, app.trade_to);
    let bank_pick = signal(None::<Resource>);
    let open = computed(move || {
        app.trade_open.get()
            && app.view.with(|v| {
                v.as_ref()
                    .and_then(|v| v.game.as_ref().map(|g| (g, v.seat)))
                    .is_some_and(|(g, seat)| g.is_active(seat) && g.dice.is_some() && g.trade.is_none())
            })
    });
    let mine = move || my_resources(app);
    let market = move || {
        dynamic(move || {
            let market = app.view.with(|v| {
                let g = v.as_ref()?.game.as_ref()?;
                Some(g.market.as_ref().map(|m| (m.hot, m.warm)))
            })?;
            let strip =
                view().flex_row().flex_wrap().items_center().gap(px(5.0)).child(bold("Market:", 12.0, palette::MUTED));
            Some(match market {
                Some((hot, warm)) => strip
                    .child(resource_icon(hot, 18.0))
                    .child(bold(format!("{} for 1", balance::MARKET_HOT_RATE), 12.0, palette::INK))
                    .child(label("·", 12.0, palette::MUTED))
                    .child(resource_icon(warm, 18.0))
                    .child(bold(format!("{} for 1", balance::MARKET_WARM_RATE), 12.0, palette::INK))
                    .child(label("·", 12.0, palette::MUTED))
                    .child(label(format!("others {} for 1", balance::BANK_TRADE_RATE), 12.0, palette::INK)),
                None => strip.child(label(format!("all {} for 1", balance::BANK_TRADE_RATE), 12.0, palette::INK)),
            })
        })
    };
    let bank = move || {
        dynamic(move || {
            let (have, rates, market) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let rates: [(Resource, u32); 4] = Resource::ALL.map(|r| (r, g.bank_rate(r)));
                Some((g.players[v.seat.index()].resources, rates, g.market.as_ref().map(|m| (m.hot, m.warm))))
            })?;
            let pick = bank_pick.get().filter(|&p| rates.iter().any(|&(r, rate)| r == p && have.get(r) >= rate));
            let tiles: Vec<View> = rates
                .iter()
                .map(|&(r, rate)| {
                    let affordable = have.get(r) >= rate;
                    let selected = pick == Some(r);
                    let special = market.is_some_and(|(hot, warm)| r == hot || r == warm);
                    let tile = view()
                        .flex_1()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(3.0))
                        .py(px(6.0))
                        .rounded(px(10.0))
                        .bg(hex(if selected {
                            palette::GOLD
                        } else if special {
                            0xfff4d6
                        } else {
                            0xfffdf6
                        }))
                        .border_2()
                        .border_color(hex(if selected {
                            0xb8860b
                        } else if special {
                            palette::GOLD
                        } else {
                            palette::PAPER_DIM
                        }))
                        .opacity(if affordable { 1.0 } else { 0.35 })
                        .child(resource_icon(r, 24.0))
                        .child(bold(format!("×{rate}"), 13.0, palette::INK));
                    if affordable {
                        tile.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || bank_pick.set(Some(r)))
                    } else {
                        tile
                    }
                })
                .collect();
            let gets = pick.map(|p| {
                let gets: Vec<View> = Resource::ALL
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
                    .child(bold("Bank: tap what to sell", 12.0, palette::MUTED))
                    .child(view().flex_row().gap(px(4.0)).child(tiles))
                    .child(gets),
            )
        })
    };
    let targets = move || {
        dynamic(move || {
            let players = app.view.with(|v| v.as_ref().map(|v| (v.players.clone(), v.seat)));
            let (names, seat) = players?;
            let chips: Vec<View> = std::iter::once(None)
                .chain((0..names.len() as u8).map(PlayerId).filter(|&p| p != seat).map(Some))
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
        })
    };
    let actions = move || {
        dynamic(move || {
            let (g, w) = (give.get(), want.get());
            let ready = !g.is_empty() && !w.is_empty() && mine().covers(&g) && !app.busy.get();
            let dirty = !g.is_empty() || !w.is_empty();
            Some(
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .child(pill("Offer", palette::GO, 0xffffff, ready, move || {
                        app.send(Action::ProposeTrade { to: to.get_untracked(), give: g, want: w });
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
        Some(
            panel().max_h(max_h).min_h(px(0.0)).bind_motion(&motion().entering(MotionPreset::FadeInUp)).child(
                scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                    view()
                        .px(px(12.0))
                        .py(px(10.0))
                        .gap(px(8.0))
                        .child(market())
                        .child(bank())
                        .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                        .child(bold("Offer to players", 12.0, palette::MUTED))
                        .child(trade_cells("You give", give, want, mine, false))
                        .child(trade_cells("You get", want, give, move || SIDE_MAX, false))
                        .child(targets())
                        .child(actions()),
                ),
            ),
        )
    })
}

/// "Short: …" with ways to cover `cost` from the table or the bank, when
/// it is the player's turn to trade and they cannot pay it. `leave` closes
/// the card it sits in when the table is asked.
pub fn trade_for(app: AppState, g: &Game, seat: PlayerId, cost: Resources, leave: impl Fn() + 'static) -> Option<View> {
    let have = g.players[seat.index()].resources;
    let can_trade = g.is_active(seat) && g.dice.is_some() && matches!(g.phase, Phase::Playing) && g.trade.is_none();
    if !can_trade || have.covers(&cost) {
        return None;
    }
    let bank = g.bank_step(&have, &cost).map(|(give, get)| (give, get, g.bank_rate(give)));
    let busy = app.busy.get();
    Some(
        view()
            .gap(px(6.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(bold("Short", 13.0, palette::MUTED))
                    .child(cost_row(&have.shortfall(&cost), None, 22.0, 15.0)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(pill("Ask the table", palette::GOLD, palette::INK, !busy, move || {
                        let (give, want) = suggest_offer(&have, &cost);
                        app.trade_give.set(give);
                        app.trade_want.set(want);
                        app.trade_to.set(None);
                        leave();
                        app.trade_open.set(true);
                    }))
                    .child(bank.map(|(give, get, rate)| {
                        pill(
                            format!("Bank {rate} {} → 1 {}", give.name(), get.name()),
                            palette::INK,
                            0xffffff,
                            !busy,
                            move || app.send(Action::TradeWithBank { give, get }),
                        )
                    })),
            ),
    )
}
