//! Modal sheets and overlays: global spellbook, mage upgrade picker,
//! rulebook, winner card, game menu, and ended-match notice.

use kings_cove_engine::{
    Action, Answer, BuildingKind, Game, Phase, PlayerId, Spell, TileBuildingKind, UnitId, VictoryReason, balance,
};
use nsh_core::prelude::*;

use crate::{
    art::{self, Glyph},
    hud::{MENU_WIDTH, bold, cost_row, glyph_icon, label, panel, pill},
    palette::{self, hex, hexa},
    rules,
    sound::{self, Cue},
    sprites,
    state::{AppState, DockSide, HandoffState, Menu, Mode},
};

/// The widest the rulebook grows.
const RULEBOOK_WIDTH: f32 = 640.0;
/// Compact centered sheet width shared by the hosting unlock and game mode dialogs.
pub(crate) const COMPACT_SHEET_WIDTH: f32 = 384.0;
/// Constrained desktop width for the compact in-match pause menu.
const IN_MATCH_MENU_WIDTH: f32 = 368.0;
/// Restrained crimson-umber accent for destructive in-match menu actions.
const EXIT_RED: u32 = 0xa83232;

/// Subtle upper-right close icon button for compact borderless dialogs.
pub(crate) fn close_icon_btn(test_id: &'static str, on_press: impl Fn() + 'static) -> View {
    view()
        .size(px(32.0))
        .rounded(px(16.0))
        .items_center()
        .justify_center()
        .label("Close")
        .test_id(test_id)
        .hover(|s| s.bg(hexa(palette::INK, 0.06)))
        .active(|s| s.opacity(0.55).scale(0.94))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on_press();
        })
        .child(canvas(move || art::close_icon(Painter::new(), 16.0, palette::MUTED)).size(px(16.0)))
}

/// A dimmed screen with a card in the middle while `open`. Made once per
/// opening, so the card zooms in only then; what it shows (`content`)
/// updates in place. The card swallows its own taps; `dismiss` hears the
/// taps outside it.
pub(crate) fn sheet(
    open: Memo<bool>,
    dismiss: impl Fn() + Copy + 'static,
    content: impl Fn() -> Option<View> + Copy + 'static,
) -> impl IntoElement {
    sheet_card(open, MENU_WIDTH, true, dismiss, content)
}

/// A cleaner modal sheet without the heavy gold border, using the subtle
/// parchment hairline border and compact width.
pub(crate) fn sheet_plain(
    open: Memo<bool>,
    max_width: f32,
    dismiss: impl Fn() + Copy + 'static,
    content: impl Fn() -> Option<View> + Copy + 'static,
) -> impl IntoElement {
    sheet_card(open, max_width, false, dismiss, content)
}

fn sheet_card(
    open: Memo<bool>,
    max_width: f32,
    gold_border: bool,
    dismiss: impl Fn() + Copy + 'static,
    content: impl Fn() -> Option<View> + Copy + 'static,
) -> impl IntoElement {
    when(open, move || {
        let mut card = panel()
            .w_full()
            .max_w(px(max_width))
            .max_h(relative(1.0))
            .min_h(px(0.0))
            .on_press(|| {})
            .bind_motion(&motion().entering(MotionPreset::ZoomIn));
        if gold_border {
            card = card.border_2().border_color(hex(palette::GOLD));
        } else {
            card = card.rounded(px(18.0)).shadow_lg();
        }
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .pt_safe_area_plus(px(16.0))
            .pb_safe_area_plus(px(16.0))
            .px(px(24.0))
            .bg(hexa(0x000000, 0.5))
            .on_press(dismiss)
            .child(
                card.child(
                    scroll()
                        .flex_shrink(1.0)
                        .min_h(px(0.0))
                        .rounded(px(if gold_border { 12.0 } else { 16.0 }))
                        .child(view().px(px(20.0)).py(px(20.0)).child(dynamic(content))),
                ),
            )
    })
}

/// Global spellbook powered strictly by `Game::global_spell_options`.
pub fn spellbook(app: AppState) -> impl IntoElement {
    let chosen = signal(Spell::Windfall);
    let close = move || app.spellbook_open.set(false);
    when(app.spellbook_open, move || {
        let status = dynamic(move || {
            let (mana, cap, rate) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                Some((
                    summary.economy.stockpile.mana,
                    summary.economy.mana_capacity,
                    summary.economy.production.passive_mana,
                ))
            })?;
            let rate_str = if rate > 0 {
                format!(" (+{rate}/turn)")
            } else {
                format!(" (full · Castle +{} cap)", kings_cove_engine::balance::CASTLE_MANA_CAPACITY)
            };
            Some(
                view()
                    .child(bold(format!("Mana pool: {mana}/{cap}{rate_str}"), 12.5, palette::MANA))
                    .child(label("No cooldowns — Global & Mage spells share Mana; Scrolls cast free.", 11.5, palette::MUTED)),
            )
        });
        let rows = dynamic(move || {
            let picked = chosen.get();
            let busy = app.busy.get();
            app.view.with(|v| {
                let view_ = v.as_ref()?;
                let g = view_.game.as_ref()?;
                let seat = view_.seat;
                let have = g.players[seat.index()].resources;
                let opts = g.global_spell_options(seat);
                let rows: Vec<View> = opts
                    .into_iter()
                    .map(|opt| {
                        let spell = opt.spell;
                        let open = spell == picked;
                        let head = view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(glyph_icon(Glyph::Spell(spell), palette::player_in(g, seat), 40.0, 40.0))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(1.0))
                                    .child(bold(rules::spell_title(spell), 15.0, palette::INK))
                                    .child(label(rules::spell_summary(spell), 12.0, palette::MUTED))
                                    .child(opt.has_scroll.then(|| bold("Free Scroll available!", 12.0, palette::GO))),
                            )
                            .child(if opt.has_scroll {
                                view().child(bold("Free", 13.0, palette::GO))
                            } else {
                                cost_row(&balance::mana(opt.mana_cost), Some(&have), 18.0, 13.0)
                            });
                        let row = view()
                            .px(px(10.0))
                            .py(px(8.0))
                            .gap(px(8.0))
                            .rounded(px(14.0))
                            .bg(hex(if open { 0xfff4d6 } else { 0xfffdf6 }))
                            .border_2()
                            .border_color(hex(if open { palette::GOLD } else { palette::PAPER_DIM }))
                            .on_press(move || chosen.set(spell))
                            .child(head);
                        if !open {
                            return row;
                        }
                        let lines: Vec<Text> =
                            rules::spell_rules(spell).into_iter().map(|l| label(l, 13.0, palette::INK)).collect();
                        let blocker_msg = opt.blocker.as_ref().map(rules::blocker_text);
                        let cast = pill(
                            format!("Cast {}", spell.name()),
                            palette::GO,
                            0xffffff,
                            opt.available && !busy,
                            move || {
                                app.spellbook_open.set(false);
                                if opt.target_count == 0 {
                                    app.send(Action::CastSpell { spell, tiles: Vec::new() });
                                } else {
                                    app.mode.set(Mode::Cast(spell, None));
                                }
                            },
                        );
                        row.child(view().gap(px(5.0)).child(lines))
                            .child(blocker_msg.map(|why| bold(why, 13.0, palette::DANGER).self_center()))
                            .child(cast)
                    })
                    .collect();
                Some(view().px(px(12.0)).pb(px(16.0)).gap(px(8.0)).child(rows))
            })
        });
        view()
            .absolute()
            .inset_0()
            .bg(hexa(0x000000, 0.55))
            .pt_safe_area_plus(px(16.0))
            .pb_safe_area_plus(px(16.0))
            .px(px(12.0))
            .items_center()
            .on_press(close)
            .child(
                panel()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .max_w(px(RULEBOOK_WIDTH))
                    .border_2()
                    .border_color(hex(palette::GOLD))
                    .on_press(|| {})
                    .bind_motion(&motion().entering(MotionPreset::FadeInUp))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .px(px(16.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .child(glyph_icon(Glyph::Spellbook, 0, 36.0, 40.0))
                            .child(view().flex_1().child(bold("Spells", 22.0, palette::INK)).child(status))
                            .child(pill("Close", palette::INK, 0xffffff, true, close)),
                    )
                    .child(scroll().flex_1().min_h(px(0.0)).child(rows)),
            )
    })
}

/// Spend player-wide XP to upgrade a specific mage along Warden, Battlemage
/// or Summoner branches, powered strictly by `Game::unit_context`.
pub fn mage_upgrade(app: AppState) -> impl IntoElement {
    let open = computed(move || app.mage_upgrade.with(Option::is_some));
    let close = move || app.mage_upgrade.set(None);
    sheet(open, close, move || {
        let unit = app.mage_upgrade.get()?;
        let busy = app.busy.get();
        let (seat_color, up) = app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            let ctx = g.unit_context(view_.seat, unit)?;
            Some((palette::player_in(g, view_.seat), ctx.mage_upgrade?))
        })?;
        let blocker_view = up
            .blocker
            .as_ref()
            .map(|b| bold(rules::blocker_text(b), 12.5, palette::DANGER).self_center());
        let body = if up.current_level == 1 {
            let cost = up.xp_cost.unwrap_or(balance::MAGE_LV2_XP);
            let cards: Vec<View> = up
                .branches
                .iter()
                .copied()
                .map(|b| {
                    let can = up.available && !busy;
                    view()
                        .px(px(12.0))
                        .py(px(10.0))
                        .gap(px(6.0))
                        .rounded(px(12.0))
                        .bg(hex(0xfffdf6))
                        .border_2()
                        .border_color(hex(palette::PAPER_DIM))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(glyph_icon(Glyph::Spell(b.lv2_spell()), seat_color, 32.0, 32.0))
                                .child(bold(b.name(), 16.0, palette::INK).flex_1())
                                .child(bold(
                                    format!("{cost} XP"),
                                    13.0,
                                    if up.unit_xp >= cost { palette::GO } else { palette::DANGER },
                                )),
                        )
                        .child(label(rules::branch_summary(b), 12.5, palette::MUTED))
                        .child(pill(format!("Choose {}", b.name()), palette::GO, 0xffffff, can, move || {
                            app.mage_upgrade.set(None);
                            app.send(Action::UpgradeMage { unit, branch: Some(b) });
                        }))
                })
                .collect();
            view().gap(px(8.0)).child(cards)
        } else if up.current_level == 2 {
            let b = up.current_branch?;
            let cost = balance::MAGE_LV3_XP;
            let spell = b.lv3_spell();
            view()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(glyph_icon(Glyph::Spell(spell), seat_color, 42.0, 42.0))
                        .child(
                            view()
                                .flex_1()
                                .child(bold(format!("{} Lv 3: {}", b.name(), rules::spell_title(spell)), 16.0, palette::INK))
                                .child(label(rules::spell_summary(spell), 13.0, palette::MUTED)),
                        ),
                )
                .child(label(
                    format!("Auto-unlocks when this mage reaches {cost} XP (currently {} XP).", up.unit_xp),
                    13.0,
                    palette::MUTED,
                ))
        } else {
            view().child(label("This mage has reached maximum level (Lv 3).", 14.0, palette::MUTED))
        };
        Some(
            view()
                .gap(px(12.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .child(bold(format!("Upgrade Mage (Lv {})", up.current_level), 20.0, palette::INK).flex_1())
                        .child(bold(format!("{} XP", up.unit_xp), 15.0, palette::GOLD)),
                )
                .child(blocker_view)
                .child(body)
                .child(pill("Close", 0x8a8070, 0xffffff, true, close)),
        )
    })
}

/// Every rule, piece and price, from the home screen or the game menu.
pub fn rulebook(app: AppState) -> impl IntoElement {
    // Made once per opening; the pages update in place, keeping the scroll.
    when(app.rules_open, move || {
        let pages = dynamic(move || {
            let color = app.view.with(|v| {
                v.as_ref().map_or(palette::PLAYERS[0], |mv| palette::seat_in(mv, mv.seat))
            });
            let pages: Vec<View> = rules::rulebook()
                .into_iter()
                .map(|s| {
                    let lines: Vec<Text> = s.lines.into_iter().map(|l| label(l, 13.5, palette::INK)).collect();
                    view()
                        .gap(px(6.0))
                        .pb(px(14.0))
                        .border_b(px(1.0))
                        .border_color(hexa(palette::INK, 0.1))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(s.glyph.map(|g| glyph_icon(g, color, 44.0, 32.0)))
                                .child(bold(s.title, 17.0, palette::INK).flex_1())
                                .child(s.cost.map(|c| cost_row(&c, None, 18.0, 13.0))),
                        )
                        .child(lines)
                })
                .collect();
            Some(view().px(px(16.0)).pb(px(16.0)).gap(px(14.0)).child(pages))
        });
        let close = move || app.rules_open.set(false);
        view()
            .absolute()
            .inset_0()
            .bg(hexa(0x000000, 0.55))
            .pt_safe_area_plus(px(16.0))
            .pb_safe_area_plus(px(16.0))
            .px(px(12.0))
            .items_center()
            .on_press(close)
            .child(
                panel()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .max_w(px(RULEBOOK_WIDTH))
                    .border_2()
                    .border_color(hex(palette::GOLD))
                    .on_press(|| {})
                    .bind_motion(&motion().entering(MotionPreset::FadeInUp))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .px(px(16.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .child(bold("How to play", 22.0, palette::INK).flex_1())
                            .child(pill("Close", palette::INK, 0xffffff, true, close)),
                    )
                    .child(scroll().flex_1().min_h(px(0.0)).child(pages)),
            )
    })
}

fn stat_cell(title: &'static str, value: u32, leader: bool) -> View {
    let highlight = leader && value > 0;
    let mut cell = view()
        .flex_1()
        .min_w(px(70.0))
        .px(px(8.0))
        .py(px(7.0))
        .rounded(px(10.0))
        .items_center()
        .gap(px(2.0))
        .bg(hex(if highlight { 0xfff3cc } else { palette::PAPER_DIM }));
    if highlight {
        cell = cell.border_1().border_color(hex(palette::GOLD));
    }
    cell.child(bold(
        if highlight { format!("{value} ★") } else { value.to_string() },
        15.0,
        if highlight { 0x7a4f00 } else { palette::INK },
    ))
    .child(label(title, 10.5, palette::MUTED))
}

pub fn winner(app: AppState) -> impl IntoElement {
    let won = computed(move || {
        !app.victory_dismissed.get()
            && app.view.with(|v| {
                let Some(mv) = v.as_ref() else { return false };
                if mv.tournament.as_ref().is_some_and(|t| t.spectating) {
                    return false;
                }
                mv.game.as_ref().and_then(|g| g.winner()).is_some()
            })
    });
    when(won, move || {
        let content = dynamic(move || {
            app.view.with(|v| {
                let view_ = v.as_ref()?;
                let g = view_.game.as_ref()?;
                let Phase::Finished { winner: w, reason } = g.phase else {
                    return None;
                };
                let me = w == view_.seat;
                let color = palette::player_in(g, w);
                let tournament = view_.tournament.as_ref();
                let team_game = g.is_team_game() && tournament.is_none();
                let win_team = g.team_of(w);
                let my_team_won = g.is_winner(view_.seat);
                let is_champion = tournament.and_then(|t| t.champion).is_some();
                let reason_text = if team_game {
                    format!("{} victory — all rival teams defeated!", win_team.label())
                } else {
                    match reason {
                        VictoryReason::LastSurvivor => "Victory by Conquest — Last Survivor!".to_owned(),
                    }
                };
                let headline = match (tournament.is_some(), is_champion, team_game, my_team_won, me) {
                    (true, true, _, _, true) => "Tournament Champion!".to_owned(),
                    (true, true, _, _, false) => format!("{} wins the tournament!", rules::player_name(&view_.players, w)),
                    (true, false, _, _, true) => "You advance!".to_owned(),
                    (true, false, _, _, false) => format!("{} advances!", rules::player_name(&view_.players, w)),
                    (false, _, true, true, _) => "Your team wins!".to_owned(),
                    (false, _, true, false, _) => format!("{} wins!", win_team.label()),
                    (false, _, false, _, true) => "You win!".to_owned(),
                    (false, _, false, _, false) => format!("{} wins!", rules::player_name(&view_.players, w)),
                };

                struct PlayerRow {
                    id: PlayerId,
                    name: String,
                    color: u32,
                    is_winner: bool,
                    is_me: bool,
                    is_bot: bool,
                    eliminated: bool,
                    forfeited: bool,
                    team_name: &'static str,
                    settlements: u32,
                    standing_units: u32,
                    standing_structures: u32,
                    resources_gained: u32,
                    built_total: u32,
                    captures: u32,
                    damage_dealt: u32,
                    units_killed: u32,
                    buildings_razed: u32,
                    spells_cast: u32,
                    units_recruited: u32,
                    bandits_killed: u32,
                    trades_completed: u32,
                    units_lost: u32,
                    eliminated_round: Option<u32>,
                }

                let mut rows: Vec<PlayerRow> = g
                    .players
                    .iter()
                    .map(|p| {
                        let st = p.stats;
                        let standing_units = g.units.iter().filter(|u| u.owner == p.id).count() as u32;
                        let standing_structures = g.structures.iter().filter(|s| s.owner == Some(p.id)).count() as u32;
                        PlayerRow {
                            id: p.id,
                            name: p.name.clone(),
                            color: palette::player_in(g, p.id),
                            is_winner: g.is_winner(p.id),
                            is_me: p.id == view_.seat,
                            is_bot: view_.bots.get(p.id.index()).is_some_and(Option::is_some),
                            eliminated: p.eliminated,
                            forfeited: p.forfeited,
                            team_name: p.team_id.label(),
                            settlements: g.player_corner_buildings(p.id),
                            standing_units,
                            standing_structures,
                            resources_gained: st.resources_gained,
                            built_total: st.buildings_built + st.roads_built,
                            captures: st.structures_captured,
                            damage_dealt: st.damage_dealt,
                            units_killed: st.units_killed,
                            buildings_razed: st.buildings_razed,
                            spells_cast: st.spells_cast,
                            units_recruited: st.units_recruited,
                            bandits_killed: st.bandits_killed,
                            trades_completed: st.trades_completed,
                            units_lost: st.units_lost,
                            eliminated_round: st.eliminated_round,
                        }
                    })
                    .collect();

                // Order: winners first, then surviving settlements desc, then latest elimination round, then damage.
                rows.sort_by_key(|r| {
                    (
                        std::cmp::Reverse(r.is_winner),
                        std::cmp::Reverse(!r.eliminated && !r.forfeited),
                        std::cmp::Reverse(r.settlements),
                        std::cmp::Reverse(r.eliminated_round.unwrap_or(u32::MAX)),
                        std::cmp::Reverse(r.damage_dealt),
                        r.id.0,
                    )
                });

                let max_settlements = rows.iter().map(|r| r.settlements).max().unwrap_or(0);
                let max_resources = rows.iter().map(|r| r.resources_gained).max().unwrap_or(0);
                let max_built = rows.iter().map(|r| r.built_total).max().unwrap_or(0);
                let max_captures = rows.iter().map(|r| r.captures).max().unwrap_or(0);
                let max_damage = rows.iter().map(|r| r.damage_dealt).max().unwrap_or(0);
                let max_kills = rows.iter().map(|r| r.units_killed).max().unwrap_or(0);
                let max_razed = rows.iter().map(|r| r.buildings_razed).max().unwrap_or(0);
                let max_spells = rows.iter().map(|r| r.spells_cast).max().unwrap_or(0);

                let cards: Vec<View> = rows
                    .into_iter()
                    .map(|r| {
                        let status_pill = if r.is_winner {
                            view()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(10.0))
                                .bg(hex(palette::GOLD))
                                .child(bold(if team_game { "Team Winner" } else { "Winner" }, 11.0, palette::INK))
                        } else if r.eliminated {
                            let tag = match r.eliminated_round {
                                Some(rd) => format!("Eliminated · R{rd}"),
                                None => "Eliminated".to_owned(),
                            };
                            view()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(10.0))
                                .bg(hex(palette::DANGER))
                                .child(bold(tag, 11.0, 0xffffff))
                        } else if r.forfeited {
                            view()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(10.0))
                                .bg(hex(palette::PAPER_DIM))
                                .child(bold("Forfeited", 11.0, palette::MUTED))
                        } else {
                            view()
                                .px(px(9.0))
                                .py(px(3.0))
                                .rounded(px(10.0))
                                .bg(hex(palette::PAPER_DIM))
                                .child(bold(format!("{} buildings", r.settlements), 11.0, palette::INK))
                        };

                        let mut display_name = r.name.clone();
                        if r.is_bot {
                            display_name.push_str(" · bot");
                        }
                        if r.is_me {
                            display_name.push_str(" (you)");
                        }
                        if team_game {
                            display_name.push_str(&format!(" · {}", r.team_name));
                        }

                        let row1 = view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(stat_cell("Settlements", r.settlements, r.settlements == max_settlements))
                            .child(stat_cell("Resources", r.resources_gained, r.resources_gained == max_resources))
                            .child(stat_cell("Built", r.built_total, r.built_total == max_built))
                            .child(stat_cell("Captures", r.captures, r.captures == max_captures));

                        let row2 = view()
                            .flex_row()
                            .gap(px(6.0))
                            .child(stat_cell("Damage", r.damage_dealt, r.damage_dealt == max_damage))
                            .child(stat_cell("Kills", r.units_killed, r.units_killed == max_kills))
                            .child(stat_cell("Razed", r.buildings_razed, r.buildings_razed == max_razed))
                            .child(stat_cell("Spells", r.spells_cast, r.spells_cast == max_spells));

                        let footnote = format!(
                            "Army: {} · Structures: {} · Recruited: {} · Bandits: {} · Trades: {} · Lost: {}",
                            r.standing_units,
                            r.standing_structures,
                            r.units_recruited,
                            r.bandits_killed,
                            r.trades_completed,
                            r.units_lost,
                        );

                        view()
                            .w_full()
                            .p(px(14.0))
                            .rounded(px(16.0))
                            .bg(hex(0xfffdf8))
                            .border(px(if r.is_winner { 2.0 } else { 1.0 }))
                            .border_color(if r.is_winner { hex(palette::GOLD) } else { hexa(palette::INK, 0.14) })
                            .gap(px(10.0))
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
                                            .gap(px(8.0))
                                            .child(
                                                view()
                                                    .size(px(16.0))
                                                    .rounded(px(8.0))
                                                    .bg(hex(r.color))
                                                    .border_1()
                                                    .border_color(hex(palette::INK)),
                                            )
                                            .child(bold(display_name, 15.5, palette::INK).flex_1()),
                                    )
                                    .child(status_pill),
                            )
                            .child(row1)
                            .child(row2)
                            .child(label(footnote, 11.0, palette::MUTED))
                    })
                    .collect();

                let meta = format!(
                    "Round {} · {} {} · {} players",
                    g.round,
                    view_.settings.map_size.label(),
                    view_.settings.map_shape.label(),
                    g.players.len(),
                );

                let header = view()
                    .w_full()
                    .items_center()
                    .pt_safe_area_plus(px(18.0))
                    .pb(px(16.0))
                    .px(px(20.0))
                    .bg(hexa(color, 0.12))
                    .border_b(px(2.0))
                    .border_color(hex(palette::GOLD))
                    .gap(px(6.0))
                    .child(glyph_icon(Glyph::Building(BuildingKind::City), color, 68.0, 52.0))
                    .child(bold(headline, 28.0, palette::INK).text_center())
                    .child(bold(reason_text, 13.5, palette::MUTED).text_center())
                    .child(
                        view()
                            .px(px(10.0))
                            .py(px(3.0))
                            .rounded(px(10.0))
                            .bg(hexa(palette::PAPER, 0.85))
                            .child(label(meta, 11.5, palette::MUTED)),
                    );

                let is_scenario = app.is_local_scenario();
                let owns_game = app.account.with(|a| a.as_ref().is_some_and(|a| a.owns_game));
                let scenario_banner = is_scenario.then(|| {
                    view()
                        .w_full()
                        .px(px(14.0))
                        .py(px(12.0))
                        .rounded(px(12.0))
                        .bg(hexa(palette::GOLD, 0.14))
                        .border_1()
                        .border_color(hexa(palette::GOLD, 0.55))
                        .gap(px(4.0))
                        .child(bold("Old Torsten · Harbor Quartermaster", 12.0, palette::INK))
                        .child(
                            text("“King's Cove is yours—you're ready for the islands! Jump into a match with friends or replay anytime.”")
                                .text_size(px(13.0))
                                .text_color(hex(palette::INK)),
                        )
                });

                let body = scroll().flex_1().min_h(px(0.0)).w_full().child(
                    view()
                        .w_full()
                        .items_center()
                        .px(px(16.0))
                        .py(px(16.0))
                        .child(
                            view()
                                .w_full()
                                .max_w(px(740.0))
                                .gap(px(12.0))
                                .child(scenario_banner)
                                .child(bold("Match Statistics", 14.0, palette::MUTED))
                                .child(cards),
                        ),
                );

                let mut footer_btns = view()
                    .w_full()
                    .max_w(px(740.0))
                    .flex_row()
                    .flex_wrap()
                    .gap(px(10.0))
                    .child(
                        pill("View map", 0x2f6db5, 0xffffff, true, move || {
                            app.victory_dismissed.set(true);
                            app.look_at(None);
                        })
                        .flex_1(),
                    );
                if is_scenario {
                    footer_btns = footer_btns
                        .child(
                            pill("Replay tutorial", palette::GO, 0xffffff, true, move || app.restart_scenario())
                                .flex_1(),
                        )
                        .child(
                            pill("Back to home", palette::INK, 0xffffff, true, move || {
                                app.leave();
                                if !owns_game {
                                    app.open_start_match();
                                }
                            })
                            .flex_1(),
                        );
                } else if tournament.is_some() {
                    footer_btns = footer_btns.child(
                        pill("View bracket", palette::GO, 0xffffff, true, move || app.open_bracket()).flex_1(),
                    );
                    if is_champion {
                        footer_btns = footer_btns.child(
                            pill("Leave tournament", palette::INK, 0xffffff, true, move || app.leave_room()).flex_1(),
                        );
                    }
                } else {
                    footer_btns = footer_btns
                        .child(pill("Leave match", palette::INK, 0xffffff, true, move || app.leave()).flex_1());
                }

                let footer = view()
                    .w_full()
                    .items_center()
                    .px(px(16.0))
                    .pt(px(12.0))
                    .pb_safe_area_plus(px(14.0))
                    .bg(hex(palette::PAPER))
                    .border_t(px(1.0))
                    .border_color(hexa(palette::INK, 0.14))
                    .child(footer_btns);

                Some(
                    view()
                        .flex_1()
                        .w_full()
                        .bg(hex(palette::PAPER))
                        .child(header)
                        .child(body)
                        .child(footer),
                )
            })
        });
        view()
            .absolute()
            .inset_0()
            .bg(hex(palette::PAPER))
            .bind_motion(&motion().entering(MotionPreset::FadeIn))
            .child(content)
    })
}

/// Human-readable summary of remaining actions for `seat` (excluding held units)
/// shown inside the End Turn confirmation modal.
pub fn remaining_turn_action_lines(g: &Game, seat: PlayerId, held_units: &[UnitId]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut unit_total = 0usize;
    let mut unit_move = 0usize;
    let mut unit_act = 0usize;
    for u in g.units.iter().filter(|u| u.owner == seat && !held_units.contains(&u.id)) {
        if let Some(ctx) = g.unit_context(seat, u.id)
            && ctx.has_remaining_actions
        {
            unit_total += 1;
            if ctx.unit.ap > 0 && !ctx.move_targets.is_empty() {
                unit_move += 1;
            }
            if !ctx.attack_previews.is_empty()
                || !ctx.repair_targets.is_empty()
                || ctx.can_lay_blockade
                || ctx.can_lift_blockade
                || ctx.mage_spells.iter().any(|s| s.available)
                || ctx.mage_upgrade.as_ref().is_some_and(|m| m.available)
            {
                unit_act += 1;
            }
        }
    }
    if unit_total > 0 {
        let noun = if unit_total == 1 { "unit" } else { "units" };
        let line = match (unit_move > 0, unit_act > 0) {
            (true, true) => format!("{unit_total} {noun} can still move or act"),
            (true, false) => format!(
                "{unit_total} {noun} still {} movement AP",
                if unit_total == 1 { "has" } else { "have" }
            ),
            (false, true) => format!(
                "{unit_total} {noun} still {} an action",
                if unit_total == 1 { "has" } else { "have" }
            ),
            (false, false) => format!("{unit_total} {noun} can still act"),
        };
        lines.push(line);
    }

    let mut builds: Vec<&'static str> = Vec::new();
    if g.has_road_spot(seat) {
        builds.push("Road");
    }
    if g.has_outpost_spot(seat) {
        builds.push("Outpost");
    }
    if g.has_upgrade_spot(seat, BuildingKind::Town) {
        builds.push("Town upgrade");
    }
    if g.has_upgrade_spot(seat, BuildingKind::City) {
        builds.push("Castle upgrade");
    }
    for &kind in &TileBuildingKind::ALL {
        if g.has_tile_building_spot(seat, kind) {
            builds.push(rules::tile_building_title(kind));
        }
    }
    if !builds.is_empty() {
        let shown: Vec<&str> = builds.iter().take(3).copied().collect();
        let extra = builds.len().saturating_sub(3);
        let list = if extra > 0 {
            format!("{} (+{extra} more)", shown.join(", "))
        } else {
            shown.join(", ")
        };
        lines.push(format!("Can build: {list}"));
    }

    let spells = Spell::GLOBAL.iter().filter(|&&s| g.has_spell_target(seat, s)).count();
    if spells > 0 {
        lines.push(format!(
            "{spells} {} ready to cast",
            if spells == 1 { "spell is" } else { "spells are" }
        ));
    }

    if let Some(offer) = g.trade.as_ref()
        && offer.from == seat
        && g.trade_recipients(offer)
            .into_iter()
            .any(|r| matches!(offer.answer(r), Some(Answer::Accept | Answer::Counter { .. })))
    {
        lines.push("A trade offer is ready to confirm".to_owned());
    }

    lines
}

/// Confirmation modal shown when the player presses End Turn while meaningful
/// actions (unit AP/orders, builds/upgrades, spells, or trades) are still available.
pub fn confirm_end_turn(app: AppState) -> impl IntoElement {
    let open = computed(move || {
        app.confirm_end_turn.get()
            && !app.is_spectating()
            && app.view.with(|v| {
                v.as_ref().is_some_and(|mv| {
                    !mv.ended
                        && mv
                            .game
                            .as_ref()
                            .is_some_and(|g| matches!(g.phase, Phase::Playing) && g.current == mv.seat)
                })
            })
    });
    sheet(
        open,
        move || app.confirm_end_turn.set(false),
        move || {
            let busy = app.busy.get();
            let held_units = app.held_units.get();
            let lines = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                Some(remaining_turn_action_lines(g, mv.seat, &held_units))
            })?;
            let list_rows: Vec<View> = lines
                .into_iter()
                .map(|line| {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(view().size(px(6.0)).rounded(px(3.0)).bg(hex(palette::WARM)))
                        .child(bold(line, 13.0, palette::INK).flex_1())
                })
                .collect();
            Some(
                view()
                    .gap(px(12.0))
                    .child(bold("End your turn?", 20.0, palette::INK).self_center())
                    .child(
                        label("You still have actions available this turn:", 13.5, palette::MUTED).self_center(),
                    )
                    .child(
                        (!list_rows.is_empty()).then(|| {
                            view()
                                .p(px(12.0))
                                .rounded(px(12.0))
                                .bg(hex(palette::PAPER_DIM))
                                .gap(px(8.0))
                                .child(list_rows)
                        }),
                    )
                    .child(pill("Keep playing", palette::GO, 0xffffff, true, move || {
                        app.confirm_end_turn.set(false);
                    }))
                    .child(pill("End turn anyway", palette::WARM, 0xffffff, !busy, move || {
                        app.commit_end_turn();
                    })),
            )
        },
    )
}

/// Subtle horizontal parchment divider between in-match menu sections.
fn menu_divider() -> View {
    view().w_full().h(px(1.0)).bg(hexa(palette::WOOD, 0.22))
}

/// Compact Tiny Swords neutral parchment utility button with icon above label.
fn menu_utility_btn(
    title: &'static str,
    test_id: &'static str,
    icon: impl IntoElement,
    on: impl Fn() + 'static,
) -> View {
    view()
        .flex_1()
        .min_h(px(54.0))
        .px(px(4.0))
        .py(px(7.0))
        .gap(px(4.0))
        .items_center()
        .justify_center()
        .test_id(test_id)
        .hover(|s| s.opacity(0.92))
        .active(|s| s.opacity(0.75).scale(0.97))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on();
        })
        .child(crate::ts_nine_slice_bg(sprites::UI_PAPER, 0.14))
        .child(icon)
        .child(bold(title, 11.5, palette::INK).text_center())
}

/// Compact medieval toggle switch (forest green when on, parchment when off).
fn menu_toggle_switch(on: bool) -> View {
    let track = view()
        .w(px(38.0))
        .h(px(22.0))
        .p(px(2.0))
        .rounded(px(11.0))
        .flex_row()
        .items_center()
        .bg(hex(if on { palette::GO } else { palette::PAPER_DIM }))
        .border_1()
        .border_color(hexa(palette::INK, if on { 0.32 } else { 0.24 }))
        .child(
            view()
                .size(px(16.0))
                .rounded(px(8.0))
                .bg(hex(0xfffdf6))
                .border_1()
                .border_color(hexa(palette::INK, 0.25)),
        );
    if on { track.justify_end() } else { track.justify_start() }
}

/// Single-row preference item: icon, label (+ optional muted description), and toggle switch.
fn menu_pref_toggle_row(
    title: &'static str,
    subtitle: Option<&'static str>,
    test_id: &'static str,
    icon_draw: fn(Painter, f32) -> Painter,
    on: bool,
    on_toggle: impl Fn(bool) + 'static,
) -> View {
    let mut label_col = view().flex_1().gap(px(1.0)).child(
        text(title.to_owned())
            .text_size(px(13.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hex(palette::INK)),
    );
    if let Some(sub) = subtitle {
        label_col = label_col.child(label(sub, 10.5, palette::MUTED));
    }
    view()
        .w_full()
        .min_h(px(34.0))
        .px(px(4.0))
        .py(px(3.0))
        .rounded(px(6.0))
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .test_id(test_id)
        .hover(|s| s.bg(hexa(palette::WOOD, 0.07)))
        .active(|s| s.opacity(0.75))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on_toggle(!on);
        })
        .child(canvas(move || icon_draw(Painter::new(), 17.0)).size(px(17.0)))
        .child(label_col)
        .child(menu_toggle_switch(on))
}

/// Compact 3-option icon selector for Dock position (Bottom, Left, Right).
fn menu_dock_row(app: AppState) -> View {
    let current = app.dock_side.get();
    let options: Vec<View> = [DockSide::Bottom, DockSide::Left, DockSide::Right]
        .into_iter()
        .map(|side| {
            let active = side == current;
            let opt_id = match side {
                DockSide::Bottom => "dock-opt-bottom",
                DockSide::Left => "dock-opt-left",
                DockSide::Right => "dock-opt-right",
            };
            let btn = view()
                .w(px(32.0))
                .h(px(26.0))
                .rounded(px(5.0))
                .items_center()
                .justify_center()
                .label(side.label())
                .test_id(opt_id)
                .bg(if active { hex(palette::INK) } else { hexa(palette::INK, 0.0) })
                .child(canvas(move || art::dock_option_icon(Painter::new(), 20.0, 14.0, side, active)).w(px(20.0)).h(px(14.0)));
            if active {
                btn
            } else {
                btn.hover(|s| s.bg(hexa(palette::WOOD, 0.14)))
                    .active(|s| s.opacity(0.7).scale(0.95))
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.3, 1.0);
                        app.set_dock_side(side);
                    })
            }
        })
        .collect();

    view()
        .w_full()
        .min_h(px(34.0))
        .px(px(4.0))
        .py(px(3.0))
        .flex_row()
        .items_center()
        .gap(px(9.0))
        .test_id("pref-dock-position")
        .child(canvas(move || art::dock_icon(Painter::new(), 17.0)).size(px(17.0)))
        .child(
            text("Dock position".to_owned())
                .text_size(px(13.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(hex(palette::INK))
                .flex_1(),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .p(px(2.0))
                .rounded(px(7.0))
                .bg(hex(palette::PAPER_DIM))
                .border_1()
                .border_color(hexa(palette::WOOD, 0.28))
                .child(options),
        )
}

/// Restrained red-accented destructive action row inside the expandable exit section.
fn menu_exit_row(
    title: impl Into<String>,
    test_id: &'static str,
    strong: bool,
    icon_draw: fn(Painter, f32, u32) -> Painter,
    on: impl Fn() + 'static,
) -> View {
    let fg = if strong { palette::DANGER } else { EXIT_RED };
    let border_alpha = if strong { 0.34 } else { 0.20 };
    view()
        .w_full()
        .min_h(px(34.0))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .bg(hexa(palette::PAPER, 0.85))
        .border_1()
        .border_color(hexa(fg, border_alpha))
        .test_id(test_id)
        .hover(|s| s.bg(hexa(fg, 0.08)))
        .active(|s| s.opacity(0.72).scale(0.99))
        .on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on();
        })
        .child(canvas(move || icon_draw(Painter::new(), 14.0, fg)).size(px(14.0)))
        .child(
            text(title.into())
                .text_size(px(13.0))
                .font_weight(if strong { FontWeight::BOLD } else { FontWeight::MEDIUM })
                .text_color(hex(fg))
                .flex_1(),
        )
        .child(canvas(move || art::chevron_right_icon(Painter::new(), 12.0, fg)).size(px(12.0)))
}

/// Leaving the match, or (for the host) ending it for everyone, each asked
/// twice. Going from the menu to a question keeps the card.
pub fn menu(app: AppState) -> impl IntoElement {
    let open =
        computed(move || app.menu.get() != Menu::Closed && app.view.with(|v| v.as_ref().is_some_and(|v| !v.ended)));
    let dismiss = move || app.menu.set(Menu::Closed);

    when(open, move || {
        let exit_expanded = signal(false);
        let content = move || {
            let choice = app.menu.get();
            let (code, host, is_tournament, has_game, can_forfeit) = app.view.with(|v| {
                let v = v.as_ref()?;
                let is_t = v.tournament.is_some();
                let host = match v.tournament.as_ref() {
                    Some(t) => t.my_seat == t.host,
                    None => v.seat == PlayerId(0),
                };
                let spectating = v.tournament.as_ref().is_some_and(|t| t.spectating);
                let can_forfeit = !spectating
                    && v.game
                        .as_ref()
                        .is_some_and(|g| g.winner().is_none() && !g.is_inactive_player(v.seat));
                Some((v.code.clone(), host, is_t, v.game.is_some(), can_forfeit))
            })?;
            let scenario_id = app.active_scenario.get();
            let is_scenario = scenario_id.is_some();
            let busy = app.busy.get();
            let back = move || app.menu.set(Menu::Open);
            let kind_word = if is_tournament { "tournament" } else { "match" };

            Some(match choice {
                Menu::Open => {
                    let expanded = exit_expanded.get();
                    let menu_subtitle = if let Some(sid) = scenario_id {
                        sid.map_name()
                    } else if is_tournament {
                        "Tournament menu"
                    } else {
                        "Match menu"
                    };
                    let header = view()
                        .w_full()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .test_id("match-menu-header")
                        .child(
                            view()
                                .flex_1()
                                .gap(px(1.0))
                                .child(
                                    text(code.clone())
                                        .text_size(px(18.0))
                                        .font_weight(FontWeight::BOLD)
                                        .letter_spacing(px(1.2))
                                        .text_color(hex(palette::INK))
                                        .test_id("match-menu-code"),
                                )
                                .child(label(menu_subtitle, 11.0, palette::MUTED)),
                        )
                        .child(
                            view()
                                .size(px(32.0))
                                .rounded(px(7.0))
                                .items_center()
                                .justify_center()
                                .bg(hexa(palette::PAPER_DIM, 0.65))
                                .border_1()
                                .border_color(hexa(palette::WOOD, 0.30))
                                .label("Close")
                                .test_id("close-menu-button")
                                .hover(|s| s.bg(hexa(palette::WOOD, 0.14)))
                                .active(|s| s.opacity(0.6).scale(0.94))
                                .on_press(move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    app.menu.set(Menu::Closed);
                                })
                                .child(canvas(move || art::close_icon(Painter::new(), 14.0, palette::INK)).size(px(14.0))),
                        );

                    let resume_btn = view()
                        .w_full()
                        .min_h(px(40.0))
                        .px(px(14.0))
                        .py(px(9.0))
                        .rounded(px(8.0))
                        .items_center()
                        .justify_center()
                        .bg(hex(palette::GO))
                        .border_1()
                        .border_color(hexa(palette::INK, 0.35))
                        .test_id("resume-match-button")
                        .active(|s| s.opacity(0.8).scale(0.98))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.3, 1.0);
                            app.menu.set(Menu::Closed);
                        })
                        .child(bold(if is_scenario { "Resume tutorial" } else { "Resume match" }, 14.5, 0xffffff));

                    let bracket_btn = (is_tournament && has_game).then(|| {
                        view()
                            .w_full()
                            .min_h(px(34.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap(px(7.0))
                            .active(|s| s.opacity(0.75).scale(0.98))
                            .on_press(move || {
                                sound::play(Cue::Tap, 0.3, 1.0);
                                app.open_bracket();
                            })
                            .child(crate::ts_nine_slice_bg(sprites::UI_PAPER, 0.14))
                            .child(canvas(move || art::trophy_icon(Painter::new(), 16.0)).size(px(16.0)))
                            .child(bold("Tournament bracket", 12.5, palette::INK))
                    });

                    let utility_row = if is_scenario {
                        view()
                            .w_full()
                            .flex_row()
                            .gap(px(7.0))
                            .test_id("match-menu-utilities")
                            .child(menu_utility_btn(
                                "How to play",
                                "menu-how-to-play",
                                canvas(move || art::spellbook(Painter::new(), 18.0, 20.0)).w(px(18.0)).h(px(20.0)),
                                move || {
                                    app.menu.set(Menu::Closed);
                                    app.rules_open.set(true);
                                },
                            ))
                            .child(menu_utility_btn(
                                "Restart",
                                "menu-restart-tutorial",
                                canvas(move || art::refresh_icon(Painter::new(), 20.0)).size(px(20.0)),
                                move || app.restart_scenario(),
                            ))
                    } else {
                        view()
                            .w_full()
                            .flex_row()
                            .gap(px(7.0))
                            .test_id("match-menu-utilities")
                            .child(menu_utility_btn(
                                "How to play",
                                "menu-how-to-play",
                                canvas(move || art::spellbook(Painter::new(), 18.0, 20.0)).w(px(18.0)).h(px(20.0)),
                                move || {
                                    app.menu.set(Menu::Closed);
                                    app.rules_open.set(true);
                                },
                            ))
                            .child(menu_utility_btn(
                                "Switch device",
                                "menu-switch-device",
                                canvas(move || art::switch_device_icon(Painter::new(), 20.0)).size(px(20.0)),
                                move || app.open_switch_device(),
                            ))
                            .child(menu_utility_btn(
                                "Refresh",
                                "menu-refresh",
                                canvas(move || art::refresh_icon(Painter::new(), 20.0)).size(px(20.0)),
                                move || app.refresh(),
                            ))
                    };

                    let prefs = view()
                        .w_full()
                        .gap(px(2.0))
                        .test_id("match-menu-preferences")
                        .child(
                            text("Preferences")
                                .text_size(px(11.0))
                                .font_weight(FontWeight::BOLD)
                                .letter_spacing(px(0.5))
                                .text_color(hex(palette::MUTED))
                                .px(px(4.0))
                                .pb(px(2.0)),
                        )
                        .child(menu_pref_toggle_row(
                            "Sound effects",
                            None,
                            "pref-sound-effects",
                            art::sound_icon,
                            app.effects_on.get(),
                            move |on| app.set_effects(on),
                        ))
                        .child(menu_pref_toggle_row(
                            "Music",
                            None,
                            "pref-music",
                            art::music_icon,
                            app.music_on.get(),
                            move |on| app.set_music(on),
                        ))
                        .child(menu_pref_toggle_row(
                            "Tips",
                            None,
                            "pref-tips",
                            art::tips_icon,
                            app.tips_on.get(),
                            move |on| app.set_tips(on),
                        ))
                        .child(menu_pref_toggle_row(
                            "Spectator mode",
                            Some("Follow other players' turns & slow bot moves"),
                            "pref-spectator",
                            art::spectator_icon,
                            app.spectator_on.get(),
                            move |on| app.set_spectator(on),
                        ))
                        .child(has_game.then(|| menu_dock_row(app)));

                    let exit_heading = if is_tournament {
                        "Leave or end tournament"
                    } else {
                        "Leave or end match"
                    };
                    let exit_toggle = view()
                        .w_full()
                        .min_h(px(34.0))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .bg(hexa(EXIT_RED, if expanded { 0.08 } else { 0.04 }))
                        .border_1()
                        .border_color(hexa(EXIT_RED, if expanded { 0.28 } else { 0.18 }))
                        .test_id("exit-actions-toggle")
                        .hover(|s| s.bg(hexa(EXIT_RED, 0.09)))
                        .active(|s| s.opacity(0.75))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.3, 1.0);
                            exit_expanded.set(!expanded);
                        })
                        .child(canvas(move || art::exit_door_icon(Painter::new(), 15.0, EXIT_RED)).size(px(15.0)))
                        .child(
                            text(exit_heading.to_owned())
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(hex(EXIT_RED))
                                .flex_1(),
                        )
                        .child(
                            canvas(move || {
                                if expanded {
                                    art::chevron_down_icon(Painter::new(), 13.0, EXIT_RED)
                                } else {
                                    art::chevron_right_icon(Painter::new(), 13.0, EXIT_RED)
                                }
                            })
                            .size(px(13.0)),
                        );

                    let exit_drawer = expanded.then(|| {
                        view()
                            .w_full()
                            .p(px(6.0))
                            .gap(px(5.0))
                            .rounded(px(7.0))
                            .bg(hexa(EXIT_RED, 0.05))
                            .border_1()
                            .border_color(hexa(EXIT_RED, 0.16))
                            .test_id("exit-actions-drawer")
                            .child(can_forfeit.then(|| {
                                menu_exit_row(
                                    "Forfeit map",
                                    "menu-forfeit-map",
                                    false,
                                    art::forfeit_flag_icon,
                                    move || app.menu.set(Menu::ConfirmForfeit),
                                )
                            }))
                            .child(menu_exit_row(
                                format!("Leave {kind_word}"),
                                "menu-leave-match",
                                false,
                                art::exit_door_icon,
                                move || app.menu.set(Menu::ConfirmLeave),
                            ))
                            .child(host.then(|| {
                                menu_exit_row(
                                    format!("End {kind_word} for everyone"),
                                    "menu-end-match",
                                    true,
                                    art::close_icon,
                                    move || app.menu.set(Menu::ConfirmEnd),
                                )
                            }))
                    });

                    let exit_section = if is_scenario {
                        view().w_full().child(menu_exit_row(
                            "Exit tutorial",
                            "menu-exit-tutorial",
                            false,
                            art::exit_door_icon,
                            move || app.leave(),
                        ))
                    } else {
                        view().w_full().gap(px(5.0)).child(exit_toggle).child(exit_drawer)
                    };

                    let footer = label(
                        format!("v{} · {}", env!("CARGO_PKG_VERSION"), env!("KC_BUILD")),
                        10.5,
                        palette::MUTED,
                    )
                    .opacity(0.75)
                    .self_center();

                    view()
                        .w_full()
                        .gap(px(9.0))
                        .child(header)
                        .child(resume_btn)
                        .child(bracket_btn)
                        .child(utility_row)
                        .child(menu_divider())
                        .child(prefs)
                        .child(menu_divider())
                        .child(exit_section)
                        .child(footer)
                }
                Menu::SwitchDevice => {
                    let body = match app.handoff.get() {
                        HandoffState::Idle | HandoffState::Loading => {
                            view().py(px(10.0)).items_center().child(label("Getting a switch code…", 13.5, palette::MUTED))
                        }
                        HandoffState::Ready(h) => {
                            let copy_code = h.code.clone();
                            let share_code = h.code.clone();
                            let mins = (h.expires_in / 60).max(1);
                            view()
                                .gap(px(10.0))
                                .items_stretch()
                                .child(
                                    view()
                                        .self_center()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .active(|s| s.opacity(0.7))
                                        .on_press(move || app.copy_code(copy_code.clone()))
                                        .child(bold(h.code.clone(), 32.0, palette::INK))
                                        .child(dynamic(move || {
                                            let copied = app.code_copied.get();
                                            Some(
                                                view()
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .rounded(px(8.0))
                                                    .bg(hex(if copied { palette::GO } else { palette::INK }))
                                                    .child(bold(
                                                        if copied { "Copied ✓" } else { "Copy" },
                                                        12.0,
                                                        0xffffff,
                                                    )),
                                            )
                                        })),
                                )
                                .child(dynamic(move || {
                                    let (copied, code) = (app.link_copied.get(), share_code.clone());
                                    let text = if copied { "Link copied ✓" } else { "Share switch link" };
                                    Some(pill(
                                        text,
                                        if copied { palette::GO } else { 0x2f6db5 },
                                        0xffffff,
                                        true,
                                        move || app.share_handoff(code.clone()),
                                    ))
                                }))
                                .child(
                                    label(format!("Works once · expires in {mins} minutes"), 11.5, palette::MUTED)
                                        .self_center(),
                                )
                        }
                        HandoffState::Failed(err) => view()
                            .gap(px(10.0))
                            .items_stretch()
                            .child(bold(err, 13.0, palette::DANGER).self_center())
                            .child(pill("Try again", palette::GO, 0xffffff, true, move || app.request_handoff())),
                    };
                    view()
                        .gap(px(10.0))
                        .child(bold("Switch device", 18.0, palette::INK).self_center())
                        .child(label(
                            "Open the link or enter this code on your new device. This device signs out once you switch.",
                            13.0,
                            palette::MUTED,
                        ))
                        .child(body)
                        .child(pill("Back", 0x8a8070, 0xffffff, true, back))
                }
                Menu::ConfirmForfeit => view()
                    .gap(px(10.0))
                    .child(bold("Forfeit this map?", 18.0, palette::INK))
                    .child(label(
                        "Your turns will be skipped and the last player standing wins this map. This can't be undone.",
                        13.5,
                        palette::MUTED,
                    ))
                    .child(pill("Forfeit", palette::DANGER, 0xffffff, !busy, move || app.forfeit()))
                    .child(pill("Back", 0x8a8070, 0xffffff, true, back)),
                Menu::ConfirmLeave => view()
                    .gap(px(10.0))
                    .child(bold(format!("Leave this {kind_word}?"), 18.0, palette::INK))
                    .child(label(
                        if is_tournament {
                            "A bot will take over your seat so the tournament can keep going."
                        } else if host {
                            "Your seat stays and the others wait on your turns. To stop the game for everyone, end the match instead."
                        } else {
                            "Your seat stays and the others wait on your turns until the host ends the match."
                        },
                        13.5,
                        palette::MUTED,
                    ))
                    .child(pill("Leave", palette::DANGER, 0xffffff, true, move || app.leave_room()))
                    .child(pill("Back", 0x8a8070, 0xffffff, true, back)),
                Menu::ConfirmEnd => view()
                    .gap(px(10.0))
                    .child(bold(format!("End the {kind_word} for everyone?"), 18.0, palette::INK))
                    .child(label(
                        "Every player goes back to the home screen. This can't be undone.",
                        13.5,
                        palette::MUTED,
                    ))
                    .child(pill(
                        if is_tournament { "End tournament" } else { "End match" },
                        palette::DANGER,
                        0xffffff,
                        !busy,
                        move || app.end_match(),
                    ))
                    .child(pill("Back", 0x8a8070, 0xffffff, true, back)),
                Menu::Closed => return None,
            })
        };

        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .pt_safe_area_plus(px(14.0))
            .pb_safe_area_plus(px(14.0))
            .px(px(16.0))
            .bg(hexa(0x000000, 0.5))
            .on_press(dismiss)
            .child(
                view()
                    .w_full()
                    .max_w(px(IN_MATCH_MENU_WIDTH))
                    .max_h(relative(1.0))
                    .min_h(px(0.0))
                    .bg(hexa(palette::PAPER, 0.98))
                    .rounded(px(10.0))
                    .border_2()
                    .border_color(hex(palette::GOLD))
                    .shadow_lg()
                    .test_id("match-menu-card")
                    .on_press(|| {})
                    .bind_motion(&motion().entering(MotionPreset::ZoomIn))
                    .child(
                        scroll()
                            .flex_shrink(1.0)
                            .min_h(px(0.0))
                            .rounded(px(8.0))
                            .child(view().px(px(14.0)).py(px(12.0)).child(dynamic(content))),
                    ),
            )
    })
}

/// The host ended the match: everyone heads home.
pub fn ended(app: AppState) -> impl IntoElement {
    let open = computed(move || app.view.with(|v| v.as_ref().is_some_and(|v| v.ended)));
    sheet(
        open,
        || {},
        move || {
            let (is_tournament, by_me, host) = app.view.with(|v| {
                let v = v.as_ref()?;
                match v.tournament.as_ref() {
                    Some(t) => Some((true, t.my_seat == t.host, rules::player_name(&t.entrants, t.host))),
                    None => Some((false, v.seat == PlayerId(0), rules::player_name(&v.players, PlayerId(0)))),
                }
            })?;
            let kind = if is_tournament { "tournament" } else { "match" };
            Some(
                view()
                    .gap(px(12.0))
                    .items_center()
                    .child(bold(if is_tournament { "Tournament ended" } else { "Match ended" }, 26.0, palette::INK))
                    .child(label(
                        if by_me { format!("You ended the {kind}.") } else { format!("{host} ended the {kind}.") },
                        14.0,
                        palette::MUTED,
                    ))
                    .child(pill("Back to home", palette::GO, 0xffffff, true, move || app.leave()).self_stretch()),
            )
        },
    )
}
