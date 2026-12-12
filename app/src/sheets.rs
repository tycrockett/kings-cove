//! Modal sheets and full-screen overlays: spellbook, item card, attack/ward
//! confirmation, rulebook, winner card, game menu, and ended-match notice.

use kings_cove_engine::{Action, BuildingKind, MageBranch, PlayerId, Resource, Resources, Spell, Target, UnitKind, balance};
use nsh_core::prelude::*;

use crate::{
    art::{self, Glyph},
    hud::{
        MENU_WIDTH, Use, bold, cost_row, glyph_icon, item_blocker, item_use, label, mana_state, panel, pill,
        sound_settings, spell_blocker, star_icon,
    },
    palette::{self, hex, hexa},
    rules,
    sound::{self, Cue},
    state::{AppState, DockSide, HandoffState, Menu, Mode},
    trade,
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

/// The spellbook: every spell with its price and what it does; pick one to
/// read it in full and cast it.
pub fn spellbook(app: AppState) -> impl IntoElement {
    let chosen = signal(Spell::Windfall);
    let close = move || app.spellbook_open.set(false);
    // Made once per opening, so it rises into view only then; the mana line
    // and the spells update in place, so picking one does not flash.
    when(app.spellbook_open, move || {
        let status = dynamic(move || {
            let (mana, castle) = app.view.with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                Some((mana_state(g, v.seat), g.has_city(v.seat)))
            })?;
            Some(view().child(label(format!("Mana: {mana}"), 12.0, palette::MUTED)).child(label(
                if castle { "Free: you have a castle" } else { "Free once you have a castle" },
                12.0,
                palette::MUTED,
            )))
        });
        let rows = dynamic(move || {
            let picked = chosen.get();
            let busy = app.busy.get();
            app.view.with(|v| {
                let view_ = v.as_ref()?;
                let g = view_.game.as_ref()?;
                let seat = view_.seat;
                let have = g.players[seat.index()].resources;
                let castle = g.has_city(seat);
                let rows: Vec<View> = Spell::GLOBAL
                    .into_iter()
                    .map(|spell| {
                        let open = spell == picked;
                        let free = g.players[seat.index()].scrolls.iter().filter(|&&s| s == spell).count();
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
                                    .child((free > 0).then(|| {
                                        bold(
                                            format!("{free} free scroll{}", if free == 1 { "" } else { "s" }),
                                            12.0,
                                            palette::GO,
                                        )
                                    })),
                            )
                            .child(if castle || free > 0 {
                                view().child(bold("Free", 13.0, palette::GO))
                            } else {
                                cost_row(&spell.cost(), Some(&have), 16.0, 12.0)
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
                        let blocker = spell_blocker(g, seat, spell);
                        let lines: Vec<Text> = rules::spell_rules(spell)
                            .into_iter()
                            .chain([rules::mana_rule()])
                            .map(|l| label(l, 13.0, palette::INK))
                            .collect();
                        let cast = pill(
                            format!("Cast {}", spell.name()),
                            palette::GO,
                            0xffffff,
                            blocker.is_none() && !busy,
                            move || {
                                app.spellbook_open.set(false);
                                if spell.targets() == 0 {
                                    app.send(Action::CastSpell { spell, tiles: Vec::new() });
                                } else {
                                    app.mode.set(Mode::Cast(spell, None));
                                }
                            },
                        );
                        row.child(view().gap(px(5.0)).child(lines))
                            .child(blocker.map(|why| bold(why, 13.0, palette::DANGER).self_center()))
                            // A scroll casts it free: nothing to trade for.
                            .child(
                                (free == 0)
                                    .then(|| trade::trade_for(app, g, seat, g.spell_price(seat, spell), close))
                                    .flatten(),
                            )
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

/// An item's card: what it is, what it costs, what it does, and the button
/// that buys it (or why it cannot be bought now).
pub fn item_card(app: AppState) -> impl IntoElement {
    let open = computed(move || app.item_card.with(Option::is_some));
    let close = move || app.item_card.set(None);
    sheet(open, close, move || {
        let item = app.item_card.get()?;
        let busy = app.busy.get();
        app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            let seat = view_.seat;
            let have = g.players[seat.index()].resources;
            let blocker = item_blocker(g, seat, item);
            let lines: Vec<Text> = item.rules().into_iter().map(|l| label(l, 14.0, palette::INK)).collect();
            let buy = pill(item.verb(), palette::GO, 0xffffff, blocker.is_none() && !busy, move || {
                app.item_card.set(None);
                match item_use(item) {
                    Use::Place(mode) => app.mode.set(mode),
                    Use::BuyVillager => app.send(Action::BuyVillager),
                }
            });
            Some(
                view()
                    .gap(px(12.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(12.0))
                            .child(glyph_icon(item.glyph(), palette::player(seat), 72.0, 52.0))
                            .child(
                                view()
                                    .flex_1()
                                    .gap(px(2.0))
                                    .child(bold(item.title(), 22.0, palette::INK))
                                    .child(label(item.summary(), 13.0, palette::MUTED)),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(bold("Cost", 13.0, palette::MUTED))
                            .child(cost_row(&item.cost(), Some(&have), 22.0, 15.0)),
                    )
                    .child(view().gap(px(6.0)).child(lines))
                    .child(blocker.map(|why| bold(why, 13.0, palette::DANGER).self_center()))
                    .child(trade::trade_for(app, g, seat, item.cost(), close))
                    .child(buy)
                    .child(pill("Close", 0x8a8070, 0xffffff, true, close)),
            )
        })
    })
}

/// An attack the player tapped, or a knight sent into a rival's ward: what
/// it will do, before it is done.
pub fn attack_confirm(app: AppState) -> impl IntoElement {
    let open = computed(move || app.confirm_attack.with(Option::is_some));
    let cancel = move || app.confirm_attack.set(None);
    sheet(open, cancel, move || {
        let action = app.confirm_attack.get()?;
        let busy = app.busy.get();
        let (title, outcome, mover_glyph, mover, victim, victim_color, verb) = app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            match action {
                Action::Attack { unit, target } => {
                    let (title, outcome) = rules::attack_outcome(g, &view_.players, unit, target)?;
                    let attacker = g.unit(unit)?;
                    let (victim, color) = match target {
                        Target::Robber(_) => (Glyph::Robber, 0x2b2b2e),
                        Target::Unit(u) => {
                            let d = g.unit(u)?;
                            (Glyph::Unit(d.kind), palette::player(d.owner))
                        }
                        Target::Building(vtx) => {
                            let b = g.building(vtx)?;
                            (Glyph::Building(b.kind), palette::player(b.owner))
                        }
                        Target::Road(e) => {
                            let r = g.road(e)?;
                            (Glyph::Road, palette::player(r.owner))
                        }
                        Target::TileBuilding(t) => {
                            let tb = g.tile_building(t)?;
                            (Glyph::TileBuilding(tb.kind), palette::player(tb.owner))
                        }
                    };
                    Some((title, outcome, Glyph::Unit(attacker.kind), attacker.owner, victim, color, "Attack"))
                }
                Action::MoveUnit { unit, to: tile } => {
                    let u = g.unit(unit)?;
                    let (title, outcome, caster) = rules::ward_outcome(g, &view_.players, view_.seat, tile)?;
                    Some((title, outcome, Glyph::Unit(u.kind), view_.seat, Glyph::Spell(Spell::Ward), palette::player(caster), "Move anyway"))
                }
                Action::Deploy { tile } => {
                    let (title, outcome, caster) = rules::ward_outcome(g, &view_.players, view_.seat, tile)?;
                    Some((title, outcome, Glyph::Unit(UnitKind::Villager), view_.seat, Glyph::Spell(Spell::Ward), palette::player(caster), "Deploy anyway"))
                }
                _ => None,
            }
        })?;
        Some(
            view()
                .gap(px(12.0))
                .items_center()
                .child(bold(title, 22.0, palette::INK))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(10.0))
                        .child(glyph_icon(mover_glyph, palette::player(mover), 64.0, 52.0))
                        .child(bold("vs", 18.0, palette::DANGER))
                        .child(glyph_icon(victim, victim_color, 64.0, 52.0)),
                )
                .child(label(outcome, 15.0, palette::INK).text_center())
                .child(
                    pill(verb, palette::DANGER, 0xffffff, !busy, move || {
                        app.confirm_attack.set(None);
                        app.mode.set(Mode::Idle);
                        app.send(action.clone());
                    })
                    .self_stretch(),
                )
                .child(pill("Cancel", 0x8a8070, 0xffffff, true, cancel).self_stretch()),
        )
    })
}

/// Battering ram raiding a rival's last settlement: pick up to 2 resources
/// from what they hold.
pub fn raid_picker(app: AppState) -> impl IntoElement {
    let picked = signal(Resources::ZERO);
    let open = computed(move || app.raid_picker.with(Option::is_some));
    let cancel = move || {
        picked.set(Resources::ZERO);
        app.raid_picker.set(None);
    };
    sheet(open, cancel, move || {
        let (unit, vertex) = app.raid_picker.get()?;
        let busy = app.busy.get();
        let (victim_name, avail) = app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            let b = g.building(vertex)?;
            Some((rules::player_name(&view_.players, b.owner), g.players[b.owner.index()].resources))
        })?;
        let need = avail.total().min(balance::RAM_RAID_STEAL);
        let cur = picked.get();
        // Clamp selection if victim's hand changed.
        let ready = cur.total() == need && avail.covers(&cur) && !busy;
        let buttons: Vec<View> = Resource::ALL
            .into_iter()
            .map(|r| {
                let held = avail.get(r);
                let chosen_n = cur.get(r);
                let can_add = chosen_n < held && cur.total() < need;
                view()
                    .flex_1()
                    .items_center()
                    .gap(px(4.0))
                    .py(px(8.0))
                    .rounded(px(10.0))
                    .bg(hex(if chosen_n > 0 { 0xfff4d6 } else { 0xfffdf6 }))
                    .border_2()
                    .border_color(hex(if chosen_n > 0 { palette::GOLD } else { palette::PAPER_DIM }))
                    .opacity(if held == 0 { 0.35 } else { 1.0 })
                    .on_press(move || {
                        if can_add {
                            picked.update(|p| *p.get_mut(r) += 1);
                        } else if chosen_n > 0 {
                            picked.update(|p| *p.get_mut(r) -= 1);
                        }
                    })
                    .child(canvas(move || art::resource_icon(Painter::new(), r, (14.0, 14.0), 26.0, 1.4)).size(px(28.0)))
                    .child(bold(format!("{chosen_n}/{held}"), 13.0, palette::INK))
            })
            .collect();
        Some(
            view()
                .gap(px(12.0))
                .items_center()
                .child(bold(format!("Raid {victim_name}"), 20.0, palette::INK))
                .child(
                    label(
                        if need == 0 {
                            format!("{victim_name} has no resources to steal.")
                        } else {
                            format!("Pick {need} resource{} to steal ({victim_name}'s last settlement cannot be razed).", if need == 1 { "" } else { "s" })
                        },
                        13.5,
                        palette::MUTED,
                    )
                    .text_center(),
                )
                .child(view().flex_row().self_stretch().gap(px(6.0)).child(buttons))
                .child(
                    pill("Raid!", palette::DANGER, 0xffffff, ready, move || {
                        let steal = picked.get_untracked();
                        picked.set(Resources::ZERO);
                        app.raid_picker.set(None);
                        app.mode.set(Mode::Idle);
                        app.send(Action::RaidSettlement { unit, vertex, steal });
                    })
                    .self_stretch(),
                )
                .child(pill("Cancel", 0x8a8070, 0xffffff, true, cancel).self_stretch()),
        )
    })
}

/// Spend player-wide XP to upgrade a specific mage along Warden, Battlemage
/// or Summoner branches.
pub fn mage_upgrade(app: AppState) -> impl IntoElement {
    let open = computed(move || app.mage_upgrade.with(Option::is_some));
    let close = move || app.mage_upgrade.set(None);
    sheet(open, close, move || {
        let unit = app.mage_upgrade.get()?;
        let busy = app.busy.get();
        let (xp, level, branch, seat) = app.view.with(|v| {
            let view_ = v.as_ref()?;
            let g = view_.game.as_ref()?;
            let u = g.unit(unit)?;
            Some((g.players[view_.seat.index()].xp, u.mage_level, u.mage_branch, view_.seat))
        })?;
        let body = if level == 1 {
            let cost = balance::MAGE_LV2_XP;
            let cards: Vec<View> = MageBranch::ALL
                .into_iter()
                .map(|b| {
                    let can = xp >= cost && !busy;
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
                                .child(bold(format!("{cost} XP"), 13.0, if xp >= cost { palette::GO } else { palette::DANGER })),
                        )
                        .child(label(rules::branch_summary(b), 12.5, palette::MUTED))
                        .child(pill(format!("Choose {}", b.name()), palette::GO, 0xffffff, can, move || {
                            app.mage_upgrade.set(None);
                            app.send(Action::UpgradeMage { unit, branch: Some(b) });
                        }))
                })
                .collect();
            view().gap(px(8.0)).child(cards)
        } else if level == 2 {
            let b = branch?;
            let cost = balance::MAGE_LV3_XP;
            let spell = b.lv3_spell();
            let can = xp >= cost && !busy;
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
                        .child(bold(format!("Upgrade Mage (Lv {level})"), 20.0, palette::INK).flex_1())
                        .child(bold(format!("{xp} XP"), 15.0, palette::GOLD)),
                )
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
                let w = g.winner()?;
                let me = w == view_.seat;
                let color = palette::player(w);
                let tournament = view_.tournament.as_ref();
                let is_champion = tournament.and_then(|t| t.champion).is_some();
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
                        .is_some_and(|g| g.winner().is_none() && !g.is_forfeited(v.seat));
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
