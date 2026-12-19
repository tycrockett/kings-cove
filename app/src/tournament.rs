//! Tournament bracket screen: shows every round, live pod scores,
//! spectate entry points, host "Start next round" control, and champion banner.

use kings_cove_engine::{BuildingKind, PlayerId};
use kings_cove_protocol::{PodStatus, PodSummary, RoundSummary};
use nsh_core::prelude::*;

use crate::{
    art::Glyph,
    card,
    hud::{self, bold, buildings_icon_for, glyph_icon, label, pill},
    palette::{self, hex, hexa},
    sheets,
    state::{AppState, Menu},
    water_backdrop,
};

/// Maximum width of the bracket screen on desktop/tablet viewports.
const BRACKET_WIDTH: f32 = 760.0;

pub fn bracket_screen(app: AppState) -> impl IntoElement {
    view()
        .flex_1()
        .min_h(px(0.0))
        .bg(hex(palette::TABLE))
        .child(water_backdrop())
        .child(scroll().flex_1().min_h(px(0.0)).child(view().p_safe_area().px(px(16.0)).py(px(20.0)).items_center().child(
            dynamic(move || {
                let busy = app.busy.get();
                app.view.with(|v| {
                    let mv = v.as_ref()?;
                    let tv = mv.tournament.as_ref()?;
                    let is_host = tv.my_seat == tv.host;
                    let host_name = tv.entrants.get(tv.host.index()).cloned().unwrap_or_else(|| "Host".to_owned());
                    let current_pods = tv.rounds.get(tv.current_round).map(|r| r.pods.as_slice()).unwrap_or(&[]);
                    let live_count = current_pods.iter().filter(|p| p.status == PodStatus::Playing).count();
                    let my_live_pod = tv.my_pod.and_then(|id| {
                        current_pods.iter().find(|p| p.id == id && p.status == PodStatus::Playing)
                    });
                    let next_round_name = tv
                        .rounds
                        .get(tv.current_round + 1)
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| "next round".to_owned());

                    let header = view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            view()
                                .gap(px(2.0))
                                .child(bold("Tournament Bracket", 24.0, palette::PAPER))
                                .child(label(
                                    format!("Room {} · {} players", mv.code, tv.entrants.len()),
                                    12.0,
                                    0xc9d3cf,
                                )),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(pill("Menu", palette::PAPER, palette::INK, true, move || {
                                    app.menu.set(Menu::Open)
                                })),
                        );

                    let champion_card = tv.champion.map(|champ| {
                        let champ_name =
                            tv.entrants.get(champ.index()).cloned().unwrap_or_else(|| "Champion".to_owned());
                        let is_me = champ == tv.my_seat;
                        card()
                            .border_2()
                            .border_color(hex(palette::GOLD))
                            .items_center()
                            .gap(px(8.0))
                            .child(glyph_icon(Glyph::Building(BuildingKind::City), palette::GOLD, 72.0, 54.0))
                            .child(bold(
                                if is_me {
                                    "You are the Tournament Champion!".to_owned()
                                } else {
                                    format!("{champ_name} wins the tournament!")
                                },
                                22.0,
                                palette::INK,
                            ))
                            .child(pill("Back to home", palette::INK, 0xffffff, true, move || app.leave_room()))
                    });

                    let banner_card = tv.champion.is_none().then(|| {
                        let mut c = card().gap(px(10.0));
                        let cur_round_name =
                            tv.rounds.get(tv.current_round).map_or("Current round", |r| r.name.as_str());
                        if tv.can_start_next_round {
                            c = c.border_2().border_color(hex(palette::GO)).child(bold(
                                format!("{cur_round_name} complete!"),
                                16.0,
                                palette::INK,
                            ));
                            if is_host {
                                c = c.child(pill(
                                    format!("Start {next_round_name}"),
                                    palette::GO,
                                    0xffffff,
                                    !busy,
                                    move || app.next_round(),
                                ));
                            } else {
                                c = c.child(label(
                                    format!("Waiting for {host_name} to start {next_round_name}…"),
                                    13.0,
                                    palette::MUTED,
                                ));
                            }
                        } else if let Some(pod) = my_live_pod {
                            let is_forfeited = pod
                                .players
                                .iter()
                                .find(|p| p.seat == tv.my_seat)
                                .is_some_and(|p| p.forfeited);
                            c = c.child(bold(
                                if is_forfeited {
                                    format!("You forfeited {} · {} live map(s) remaining", pod.label, live_count)
                                } else {
                                    format!("Your map ({}) is live!", pod.label)
                                },
                                15.0,
                                palette::INK,
                            ));
                            if !is_forfeited {
                                c = c.child(pill("Return to your map", palette::GO, 0xffffff, true, move || {
                                    app.watch(None)
                                }));
                            }
                        } else {
                            let status = if tv.my_pod.is_some() {
                                format!(
                                    "Your map finished · waiting for {live_count} other map{} · tap any map to spectate",
                                    if live_count == 1 { "" } else { "s" }
                                )
                            } else {
                                format!(
                                    "{live_count} map{} live in {cur_round_name} · tap any map to spectate",
                                    if live_count == 1 { "" } else { "s" },
                                )
                            };
                            c = c.child(label(status, 13.5, palette::INK));
                        }
                        c
                    });

                    let round_sections: Vec<View> = tv
                        .rounds
                        .iter()
                        .map(|round| round_section(app, round, tv.current_round, tv.my_seat, tv.my_pod))
                        .collect();

                    Some(
                        view()
                            .w_full()
                            .max_w(px(BRACKET_WIDTH))
                            .gap(px(16.0))
                            .child(header)
                            .child(champion_card)
                            .child(banner_card)
                            .child(view().gap(px(14.0)).child(round_sections))
                            .child(dynamic(move || {
                                app.toast.get().map(|t| bold(t, 13.0, palette::GOLD).self_center())
                            })),
                    )
                })
            },
        ))))
        .child(sheets::menu(app))
        .child(sheets::ended(app))
}

fn round_section(
    app: AppState,
    round: &RoundSummary,
    current_round: usize,
    my_seat: PlayerId,
    my_pod: Option<u32>,
) -> View {
    let is_current = round.index == current_round;
    let pods: Vec<View> = round
        .pods
        .iter()
        .map(|pod| pod_card(app, pod, is_current, my_seat, my_pod))
        .collect();
    view()
        .gap(px(8.0))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(bold(round.name.clone(), 16.0, if is_current { palette::GOLD } else { palette::PAPER }))
                .child(is_current.then(|| {
                    view()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(10.0))
                        .bg(hex(palette::GOLD))
                        .child(bold("CURRENT", 10.0, palette::INK))
                })),
        )
        .child(view().flex_row().flex_wrap().gap(px(10.0)).child(pods))
}

fn pod_card(
    app: AppState,
    pod: &PodSummary,
    is_current: bool,
    my_seat: PlayerId,
    my_pod: Option<u32>,
) -> View {
    let is_mine = is_current && my_pod == Some(pod.id);
    let (status_text, status_bg, status_fg) = match pod.status {
        PodStatus::Playing => ("LIVE", palette::GO, 0xffffff),
        PodStatus::Finished => ("DONE", palette::INK, 0xffffff),
        PodStatus::Upcoming => ("UPCOMING", palette::PAPER_DIM, palette::MUTED),
    };
    let meta = pod.settings.map(|s| format!("{} · {}", s.map_size.short_label(), s.map_shape.label()));

    let rows: Vec<View> = if pod.players.is_empty() {
        vec![label("Waiting for previous round winners…", 12.5, palette::MUTED)]
            .into_iter()
            .map(|t| view().py(px(6.0)).child(t))
            .collect()
    } else {
        pod.players
            .iter()
            .enumerate()
            .map(|(local_i, p)| {
                let color = palette::player(PlayerId(local_i as u8));
                let active_turn = pod.active_turn == Some(p.seat);
                let mut suffix = String::new();
                if p.seat == my_seat {
                    suffix.push_str(" (you)");
                }
                if p.bot.is_some() {
                    suffix.push_str(" · bot");
                }
                if p.eliminated {
                    suffix.push_str(" · eliminated");
                } else if p.forfeited {
                    suffix.push_str(" · forfeited");
                } else if p.winner {
                    suffix.push_str(" · winner");
                }
                let name_color = if p.eliminated || p.forfeited {
                    palette::MUTED
                } else if p.winner {
                    palette::GO
                } else {
                    palette::INK
                };
                let right_badge = if p.eliminated {
                    view()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(8.0))
                        .bg(hex(palette::DANGER))
                        .child(bold("Eliminated", 10.5, 0xffffff))
                } else {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(3.0))
                        .child(buildings_icon_for(13.0, color, kings_cove_engine::Faction::Human))
                        .child(bold(p.buildings.to_string(), 13.0, palette::INK))
                };
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .py(px(3.0))
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                view()
                                    .size(px(14.0))
                                    .rounded(px(7.0))
                                    .bg(hex(color))
                                    .border_2()
                                    .border_color(hex(if active_turn { palette::GOLD } else { palette::INK })),
                            )
                            .child(
                                bold(format!("{}{suffix}", p.name), 13.5, name_color)
                                    .number_of_lines(1),
                            ),
                    )
                    .child(right_badge)
            })
            .collect()
    };

    let pod_id = pod.id;
    let action_btn = match pod.status {
        PodStatus::Upcoming => None,
        PodStatus::Playing if is_mine => {
            let out = pod.players.iter().find(|p| p.seat == my_seat).is_some_and(|p| p.forfeited || p.eliminated);
            Some(pill(
                if out { "Spectate" } else { "Play" },
                if out { 0x2f6db5 } else { palette::GO },
                0xffffff,
                true,
                move || {
                    if out {
                        app.watch(Some(pod_id));
                    } else {
                        app.watch(None);
                    }
                },
            ))
        }
        PodStatus::Playing => Some(pill("Spectate", 0x2f6db5, 0xffffff, true, move || app.watch(Some(pod_id)))),
        PodStatus::Finished => Some(pill("View board", palette::INK, 0xffffff, true, move || app.watch(Some(pod_id)))),
    };

    let mut c = view()
        .flex_1()
        .min_w(px(220.0))
        .max_w(px(hud::MENU_WIDTH))
        .bg(hex(palette::PAPER))
        .rounded(px(16.0))
        .p(px(14.0))
        .gap(px(8.0))
        .shadow_md()
        .border_2()
        .border_color(if is_mine { hex(palette::GOLD) } else { hexa(palette::INK, 0.12) })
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
                        .child(bold(pod.label.clone(), 15.0, palette::INK))
                        .child(meta.map(|m| label(m, 11.5, palette::MUTED))),
                )
                .child(
                    view()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(10.0))
                        .bg(hex(status_bg))
                        .child(bold(status_text, 10.0, status_fg)),
                ),
        )
        .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.1)))
        .child(view().gap(px(2.0)).child(rows));

    if let Some(btn) = action_btn {
        c = c.child(btn);
    }
    c
}
