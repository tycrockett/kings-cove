//! Modal sheets and overlays: global spellbook, on-demand economy breakdown,
//! mage upgrade picker, rulebook, winner card, game menu, and ended-match notice.

use kings_cove_engine::{
    Action, BuildingKind, Phase, PlayerId, Resource, Spell, VictoryReason, balance,
};
use nsh_core::prelude::*;

use crate::{
    art::{self, Glyph},
    hud::{MENU_WIDTH, bold, cost_row, glyph_icon, label, panel, pill, resource_icon, sound_settings, star_icon},
    palette::{self, hex, hexa},
    rules,
    sound::{self, Cue},
    state::{AppState, DockSide, HandoffState, Menu, Mode},
};

/// The widest the rulebook grows.
const RULEBOOK_WIDTH: f32 = 640.0;
/// Compact centered sheet width shared by the hosting unlock and game mode dialogs.
pub(crate) const COMPACT_SHEET_WIDTH: f32 = 384.0;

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
            let (mana, castle_mana) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let summary = g.hud_summary(v.seat);
                Some((summary.economy.stockpile.mana, summary.economy.production.castle_mana))
            })?;
            let rate = if castle_mana > 0 {
                format!(" (+{castle_mana}/turn from Castles)")
            } else {
                " · Build a Castle for +2 Mana/turn".to_owned()
            };
            Some(
                view()
                    .child(bold(format!("Mana pool: {mana}{rate}"), 12.5, palette::MANA))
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
                            .child(glyph_icon(Glyph::Spell(spell), palette::player(seat), 40.0, 40.0))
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

/// On-demand Economy Breakdown drawer fed directly by `hud_summary.economy`
/// (`EconomyProjection`). Shows production, recurring trades, upkeep, net income,
/// and exact deficit / inactive building warnings.
pub fn economy_breakdown(app: AppState) -> impl IntoElement {
    let close = move || app.economy_open.set(false);
    when(app.economy_open, move || {
        let body = dynamic(move || {
            app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                let seat = mv.seat;
                let summary = g.hud_summary(seat);
                let eco = &summary.economy;
                let resources: Vec<Resource> = if summary.show_mana {
                    Resource::ALL.to_vec()
                } else {
                    Resource::TRADEABLE.to_vec()
                };

                // 1. Warnings banner for projected deficits or inactive buildings.
                let has_warnings =
                    !eco.projected_inactive_buildings.is_empty() || !eco.projected_unit_deficits.is_empty();
                let warnings_banner = has_warnings.then(|| {
                    let mut lines = Vec::new();
                    if !eco.projected_inactive_buildings.is_empty() {
                        lines.push(format!(
                            "{} special building(s) will turn Inactive next turn (unfunded upkeep).",
                            eco.projected_inactive_buildings.len()
                        ));
                    }
                    if !eco.projected_unit_deficits.is_empty() {
                        lines.push(format!(
                            "{} unit(s) face upkeep deficits next turn (starvation / degradation / collapse).",
                            eco.projected_unit_deficits.len()
                        ));
                    }
                    view()
                        .px(px(12.0))
                        .py(px(8.0))
                        .gap(px(3.0))
                        .rounded(px(12.0))
                        .bg(hexa(palette::DANGER, 0.12))
                        .border_1()
                        .border_color(hexa(palette::DANGER, 0.45))
                        .child(bold("Upkeep Warnings", 13.0, palette::DANGER))
                        .child(lines.into_iter().map(|l| label(l, 12.0, palette::INK)).collect::<Vec<_>>())
                });

                // 2. Per-resource ledger (Stockpile, Prod, Upkeep, Net, Projected).
                let ledger_rows: Vec<View> = resources
                    .iter()
                    .copied()
                    .map(|r| {
                        let stock = eco.stockpile.get(r);
                        let prod = eco.production.total.get(r);
                        let up = eco.upkeep.total.get(r);
                        let net = eco.net_income.get(r);
                        let next_stock = eco.projected_stockpile.get(r);
                        let (net_str, net_col) = if net > 0 {
                            (format!("+{net}"), palette::GO)
                        } else if net < 0 {
                            (net.to_string(), palette::DANGER)
                        } else {
                            ("0".to_owned(), palette::MUTED)
                        };
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(10.0))
                            .bg(hex(0xfffdf6))
                            .border_1()
                            .border_color(hex(palette::PAPER_DIM))
                            .child(resource_icon(r, 20.0))
                            .child(bold(r.name(), 13.0, palette::INK).min_w(px(52.0)))
                            .child(label(format!("Have {stock}"), 12.0, palette::MUTED).flex_1())
                            .child(label(format!("+{prod} / -{up}"), 12.0, palette::MUTED).min_w(px(56.0)))
                            .child(bold(net_str, 13.5, net_col).min_w(px(30.0)).text_center())
                            .child(label(format!("→ {next_stock}"), 12.0, palette::INK).min_w(px(38.0)))
                    })
                    .collect();

                // 3. Production breakdown.
                let mut prod_rows: Vec<View> = Vec::new();
                for t in &eco.production.tiles {
                    let mut tags = Vec::new();
                    if t.rich {
                        tags.push("2× Rich");
                    }
                    if t.ringed {
                        tags.push("Ring");
                    }
                    if t.bounty {
                        tags.push("Bounty");
                    }
                    if t.blocked {
                        tags.push("Blocked");
                    }
                    let tag_str = if tags.is_empty() { String::new() } else { format!(" · {}", tags.join(" · ")) };
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(resource_icon(t.resource, 16.0))
                            .child(bold(
                                if t.blocked { "0".to_owned() } else { format!("+{}", t.amount) },
                                12.5,
                                if t.blocked { palette::DANGER } else { palette::GO },
                            ))
                            .child(label(format!("{}{tag_str}", t.resource.name()), 12.0, palette::INK)),
                    );
                }
                if eco.production.castle_mana > 0 {
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(resource_icon(Resource::Mana, 16.0))
                            .child(bold(format!("+{}", eco.production.castle_mana), 12.5, palette::MANA))
                            .child(label("Castle Mana generation", 12.0, palette::INK)),
                    );
                }
                for st in &eco.production.structures {
                    let what = st.resource.map_or("Iron/Stone", Resource::name);
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(bold(format!("+{}", st.amount), 12.5, palette::GO))
                            .child(label(format!("{what} ({})", rules::structure_title(st.kind)), 12.0, palette::INK)),
                    );
                }
                if prod_rows.is_empty() {
                    prod_rows.push(view().child(label("No tile production yet.", 12.0, palette::MUTED)));
                }

                // 4. Recurring trades breakdown.
                let trade_rows: Vec<View> = eco
                    .recurring_trades
                    .iter()
                    .map(|rt| {
                        let partner = rules::player_name(&mv.players, rt.partner);
                        let status = if rt.expected_to_settle {
                            bold("Expected to settle", 11.5, palette::GO)
                        } else {
                            let why = rt.skip_reason.map_or("Skips", rules::recurring_skip_label);
                            bold(format!("Expected skip ({why})"), 11.5, palette::WARM)
                        };
                        view()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(bold(partner, 12.0, palette::INK))
                            .child(label(format!("Give {} → Get {}", rt.give, rt.receive), 12.0, palette::MUTED))
                            .child(status)
                    })
                    .collect();

                // 5. Upkeep breakdown (buildings + units).
                let mut upkeep_rows: Vec<View> = Vec::new();
                for b in &eco.upkeep.buildings {
                    let status = if !b.supported {
                        bold("No influence (0 upkeep)", 11.5, palette::MUTED)
                    } else if b.funded {
                        bold("Funded", 11.5, palette::GO)
                    } else {
                        bold("Unfunded → Inactive", 11.5, palette::DANGER)
                    };
                    upkeep_rows.push(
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
                                    .child(bold(rules::tile_building_title(b.kind), 12.0, palette::INK))
                                    .child((!b.cost.is_empty()).then(|| cost_row(&b.cost, None, 14.0, 11.5))),
                            )
                            .child(status),
                    );
                }
                for u in &eco.upkeep.units {
                    let kind_label = g.unit(u.unit).map_or("Unit", |unit| rules::unit_title(unit.kind));
                    let status = if u.deficits.is_empty() {
                        bold("Funded", 11.5, palette::GO)
                    } else {
                        let defs: Vec<String> = u.deficits.iter().copied().map(rules::deficit_label).collect();
                        bold(defs.join(" · "), 11.5, palette::DANGER)
                    };
                    upkeep_rows.push(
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
                                    .child(bold(kind_label, 12.0, palette::INK))
                                    .child(cost_row(&u.cost, None, 14.0, 11.5)),
                            )
                            .child(status),
                    );
                }
                if upkeep_rows.is_empty() {
                    upkeep_rows.push(view().child(label("No upkeep obligations (settlements & roads are free).", 12.0, palette::MUTED)));
                }

                Some(
                    view()
                        .px(px(16.0))
                        .pb(px(16.0))
                        .gap(px(12.0))
                        .child(warnings_banner)
                        .child(view().gap(px(5.0)).child(bold("Next Turn Net Income", 13.0, palette::MUTED)).child(ledger_rows))
                        .child(view().gap(px(4.0)).child(bold("Production", 13.0, palette::MUTED)).child(prod_rows))
                        .child((!trade_rows.is_empty()).then(|| {
                            view().gap(px(4.0)).child(bold("Recurring Trades", 13.0, palette::MUTED)).child(trade_rows)
                        }))
                        .child(view().gap(px(4.0)).child(bold("Upkeep", 13.0, palette::MUTED)).child(upkeep_rows)),
                )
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
                            .px(px(16.0))
                            .pt(px(14.0))
                            .pb(px(10.0))
                            .child(bold("Economy Breakdown", 20.0, palette::INK).flex_1())
                            .child(pill("Close", palette::INK, 0xffffff, true, close)),
                    )
                    .child(scroll().flex_1().min_h(px(0.0)).child(body)),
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
        let (seat, up) = app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            let ctx = g.unit_context(view_.seat, unit)?;
            Some((view_.seat, ctx.mage_upgrade?))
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
                                .child(glyph_icon(Glyph::Spell(b.lv2_spell()), palette::player(seat), 32.0, 32.0))
                                .child(bold(b.name(), 16.0, palette::INK).flex_1())
                                .child(bold(
                                    format!("{cost} XP"),
                                    13.0,
                                    if up.player_xp >= cost { palette::GO } else { palette::DANGER },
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
            let cost = up.xp_cost.unwrap_or(balance::MAGE_LV3_XP);
            let spell = b.lv3_spell();
            let can = up.available && !busy;
            view()
                .gap(px(10.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(glyph_icon(Glyph::Spell(spell), palette::player(seat), 42.0, 42.0))
                        .child(
                            view()
                                .flex_1()
                                .child(bold(format!("{} Lv 3: {}", b.name(), rules::spell_title(spell)), 16.0, palette::INK))
                                .child(label(rules::spell_summary(spell), 13.0, palette::MUTED)),
                        ),
                )
                .child(pill(format!("Unlock ({cost} XP)"), palette::GO, 0xffffff, can, move || {
                    app.mage_upgrade.set(None);
                    app.send(Action::UpgradeMage { unit, branch: None });
                }))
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
                        .child(bold(format!("{} XP", up.player_xp), 15.0, palette::GOLD)),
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
            let color = app.seat().map_or(palette::PLAYERS[0], palette::player);
            let goal = app.view.with(|v| v.as_ref().map(|v| v.settings.victory_points).filter(|&g| g > 0));
            let pages: Vec<View> = rules::rulebook(goal)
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

pub fn winner(app: AppState) -> impl IntoElement {
    let won = computed(move || {
        app.view.with(|v| {
            let Some(mv) = v.as_ref() else { return false };
            if mv.tournament.as_ref().is_some_and(|t| t.spectating) {
                return false;
            }
            mv.game.as_ref().and_then(|g| g.winner()).is_some()
        })
    });
    // Made once, so it bounces in once; the scores update in place.
    when(won, move || {
        let content = dynamic(move || {
            app.view.with(|v| {
                let view_ = v.as_ref()?;
                let g = view_.game.as_ref()?;
                let Phase::Finished { winner: w, reason } = g.phase else {
                    return None;
                };
                let me = w == view_.seat;
                let color = palette::player(w);
                let tournament = view_.tournament.as_ref();
                let is_champion = tournament.and_then(|t| t.champion).is_some();
                let reason_text = match reason {
                    VictoryReason::VictoryPoints => format!("Victory by points ({} VP)", g.points(w)),
                    VictoryReason::LastSurvivor => "Victory by Conquest — Last Survivor!".to_owned(),
                };
                let scores: Vec<View> = g
                    .players
                    .iter()
                    .map(|p| {
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                view()
                                    .size(px(12.0))
                                    .rounded(px(6.0))
                                    .bg(hex(palette::player(p.id)))
                                    .border_1()
                                    .border_color(hex(palette::INK)),
                            )
                            .child(bold(p.name.clone(), 13.0, palette::INK))
                            .child(star_icon(13.0))
                            .child(bold(g.points(p.id).to_string(), 13.0, palette::INK))
                    })
                    .collect();
                let headline = match (tournament.is_some(), is_champion, me) {
                    (true, true, true) => "Tournament Champion!".to_owned(),
                    (true, true, false) => format!("{} wins the tournament!", rules::player_name(&view_.players, w)),
                    (true, false, true) => "You advance!".to_owned(),
                    (true, false, false) => format!("{} advances!", rules::player_name(&view_.players, w)),
                    (false, _, true) => "You win!".to_owned(),
                    (false, _, false) => format!("{} wins!", rules::player_name(&view_.players, w)),
                };
                let mut col = view()
                    .items_center()
                    .gap(px(12.0))
                    .child(glyph_icon(Glyph::Building(BuildingKind::City), color, 80.0, 60.0))
                    .child(bold(headline, 28.0, palette::INK).text_center())
                    .child(bold(reason_text, 14.0, palette::MUTED).text_center())
                    .child(view().flex_row().flex_wrap().justify_center().gap(px(10.0)).child(scores));
                if tournament.is_some() {
                    col = col.child(
                        pill("View bracket", palette::GO, 0xffffff, true, move || app.open_bracket()).self_stretch(),
                    );
                    if is_champion {
                        col = col.child(
                            pill("Leave tournament", palette::INK, 0xffffff, true, move || app.leave_room())
                                .self_stretch(),
                        );
                    }
                } else {
                    col = col.child(pill("Leave match", palette::INK, 0xffffff, true, move || app.leave()));
                }
                Some(col)
            })
        });
        view()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .pt_safe_area_plus(px(16.0))
            .pb_safe_area_plus(px(16.0))
            .px(px(24.0))
            .bg(hexa(0x000000, 0.5))
            .child(
                panel()
                    .w_full()
                    .max_w(px(MENU_WIDTH))
                    .max_h(relative(1.0))
                    .min_h(px(0.0))
                    .border_2()
                    .border_color(hex(palette::GOLD))
                    .bind_motion(&motion().entering(MotionPreset::BounceIn))
                    .child(
                        scroll()
                            .flex_shrink(1.0)
                            .min_h(px(0.0))
                            .rounded(px(12.0))
                            .child(view().px(px(30.0)).py(px(26.0)).child(content)),
                    ),
            )
    })
}

/// Leaving the match, or (for the host) ending it for everyone, each asked
/// twice. Going from the menu to a question keeps the card.
pub fn menu(app: AppState) -> impl IntoElement {
    let open =
        computed(move || app.menu.get() != Menu::Closed && app.view.with(|v| v.as_ref().is_some_and(|v| !v.ended)));
    sheet(
        open,
        move || app.menu.set(Menu::Closed),
        move || {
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
            let busy = app.busy.get();
            let back = move || app.menu.set(Menu::Open);
            let card = view().gap(px(12.0));
            let kind_word = if is_tournament { "tournament" } else { "match" };
            Some(match choice {
                Menu::Open => card
                    .child(
                        bold(
                            format!("{} {code}", if is_tournament { "Tournament" } else { "Match" }),
                            20.0,
                            palette::INK,
                        )
                        .self_center(),
                    )
                    .child(pill("Resume", palette::GO, 0xffffff, true, move || app.menu.set(Menu::Closed)))
                    .child((is_tournament && has_game).then(|| {
                        pill("Tournament bracket", 0x2f6db5, 0xffffff, true, move || app.open_bracket())
                    }))
                    .child(pill("How to play", palette::INK, 0xffffff, true, move || {
                        app.menu.set(Menu::Closed);
                        app.rules_open.set(true);
                    }))
                    .child(pill("Switch device", 0x2f6db5, 0xffffff, true, move || app.open_switch_device()))
                    .child(pill("Refresh", palette::INK, 0xffffff, true, move || app.refresh()))
                    .child(sound_settings(app))
                    .child(has_game.then(|| {
                        crate::choice(
                            "Dock",
                            &[DockSide::Bottom, DockSide::Left, DockSide::Right],
                            app.dock_side.get(),
                            true,
                            |s| s.label().to_owned(),
                            move |s| app.set_dock_side(s),
                        )
                    }))
                    .child(can_forfeit.then(|| {
                        pill("Forfeit map", palette::WARM, 0xffffff, true, move || {
                            app.menu.set(Menu::ConfirmForfeit)
                        })
                    }))
                    .child(pill(format!("Leave {kind_word}"), 0x8a8070, 0xffffff, true, move || {
                        app.menu.set(Menu::ConfirmLeave)
                    }))
                    .child(host.then(|| {
                        pill(format!("End {kind_word} for everyone"), palette::DANGER, 0xffffff, true, move || {
                            app.menu.set(Menu::ConfirmEnd)
                        })
                    }))
                    .child(
                        label(format!("v{} · {}", env!("CARGO_PKG_VERSION"), env!("KC_BUILD")), 11.0, palette::MUTED)
                            .self_center(),
                    ),
                Menu::SwitchDevice => {
                    let body = match app.handoff.get() {
                        HandoffState::Idle | HandoffState::Loading => {
                            view().py(px(12.0)).items_center().child(label("Getting a switch code…", 14.0, palette::MUTED))
                        }
                        HandoffState::Ready(h) => {
                            let copy_code = h.code.clone();
                            let share_code = h.code.clone();
                            let mins = (h.expires_in / 60).max(1);
                            view()
                                .gap(px(12.0))
                                .items_stretch()
                                .child(
                                    view()
                                        .self_center()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .active(|s| s.opacity(0.7))
                                        .on_press(move || app.copy_code(copy_code.clone()))
                                        .child(bold(h.code.clone(), 34.0, palette::INK))
                                        .child(dynamic(move || {
                                            let copied = app.code_copied.get();
                                            Some(
                                                view()
                                                    .px(px(10.0))
                                                    .py(px(5.0))
                                                    .rounded(px(12.0))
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
                                    label(format!("Works once · expires in {mins} minutes"), 12.0, palette::MUTED)
                                        .self_center(),
                                )
                        }
                        HandoffState::Failed(err) => view()
                            .gap(px(10.0))
                            .items_stretch()
                            .child(bold(err, 13.0, palette::DANGER).self_center())
                            .child(pill("Try again", palette::GO, 0xffffff, true, move || app.request_handoff())),
                    };
                    card.child(bold("Switch device", 20.0, palette::INK).self_center())
                        .child(label(
                            "Open the link or enter this code on your new device. This device signs out once you switch.",
                            13.5,
                            palette::MUTED,
                        ))
                        .child(body)
                        .child(pill("Back", 0x8a8070, 0xffffff, true, back))
                }
                Menu::ConfirmForfeit => card
                    .child(bold("Forfeit this map?", 20.0, palette::INK))
                    .child(label(
                        "Your turns will be skipped and the last player standing wins this map. This can't be undone.",
                        14.0,
                        palette::MUTED,
                    ))
                    .child(pill("Forfeit", palette::DANGER, 0xffffff, !busy, move || app.forfeit()))
                    .child(pill("Back", 0x8a8070, 0xffffff, true, back)),
                Menu::ConfirmLeave => card
                    .child(bold(format!("Leave this {kind_word}?"), 20.0, palette::INK))
                    .child(label(
                        if is_tournament {
                            "A bot will take over your seat so the tournament can keep going."
                        } else if host {
                            "Your seat stays and the others wait on your turns. To stop the game for everyone, end the match instead."
                        } else {
                            "Your seat stays and the others wait on your turns until the host ends the match."
                        },
                        14.0,
                        palette::MUTED,
                    ))
                    .child(pill("Leave", palette::DANGER, 0xffffff, true, move || app.leave_room()))
                    .child(pill("Back", 0x8a8070, 0xffffff, true, back)),
                Menu::ConfirmEnd => card
                    .child(bold(format!("End the {kind_word} for everyone?"), 20.0, palette::INK))
                    .child(label(
                        "Every player goes back to the home screen. This can't be undone.",
                        14.0,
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
        },
    )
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
