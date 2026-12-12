//! Everything over the board: players at the top, the compact board-first dock
//! (resource stockpiles + net income, contextual board actions, and End Turn),
//! history, and reactions. Trading lives in [`crate::trade`] and modal sheets
//! in [`crate::sheets`].

use std::cell::Cell;
use std::rc::Rc;

use kings_cove_engine::{
    Action, Blockade, BuildingKind, Event, Game, Phase, PlayerId, RecruitSource, RepairTarget, Resource, Resources,
    SetupPlacing, TileBuildingKind, UnitId, UnitKind, VictoryReason, balance,
};
use kings_cove_protocol::{Reaction, SentReaction};
use nsh_core::{LayoutCurve, LayoutTransition, TouchPhase, element::TouchEvent, prelude::*};

use crate::{
    art::{self, Glyph},
    board, fx,
    nudge::{self, Anchor},
    palette::{self, hex, hexa},
    rules, sheets,
    sound::{self, Cue},
    state::{AppState, DockSide, Hud, Inspect, Menu, Mode, now_ms},
    trade,
};

// ----- Small pieces -----

pub fn label(s: impl Into<String>, size: f32, color: u32) -> Text {
    text(s.into()).text_size(px(size)).text_color(hex(color))
}

pub fn bold(s: impl Into<String>, size: f32, color: u32) -> Text {
    label(s, size, color).font_weight(FontWeight::BOLD)
}

/// A pill button: `fill` colors it, `enabled` dims it.
pub fn pill(text_: impl Into<String>, fill: u32, fg: u32, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .px(px(14.0))
        .py(px(9.0))
        .rounded(px(18.0))
        .items_center()
        .justify_center()
        .bg(hex(fill))
        .opacity(if enabled { 1.0 } else { 0.4 })
        .child(bold(text_, 14.0, fg));
    if enabled {
        v.active(|s| s.opacity(0.7).scale(0.97)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on()
        })
    } else {
        v
    }
}

/// Sound effects, music and tips, each on or off.
pub fn sound_settings(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let text = |on: bool| if on { "On" } else { "Off" }.to_owned();
        Some(
            view()
                .gap(px(10.0))
                .child(crate::choice("Sound effects", &[true, false], app.effects_on.get(), true, text, move |on| {
                    app.set_effects(on)
                }))
                .child(crate::choice("Music", &[true, false], app.music_on.get(), true, text, move |on| {
                    app.set_music(on)
                }))
                .child(crate::choice("Tips", &[true, false], app.tips_on.get(), true, text, move |on| {
                    app.set_tips(on)
                })),
        )
    })
}

/// The widest a menu card or column grows: phones fill their width, wider
/// screens keep a phone-sized column in the middle.
pub const MENU_WIDTH: f32 = 440.0;
/// The target width of the dock when anchored to the left or right edge.
pub const SIDE_DOCK_WIDTH: f32 = 240.0;

/// Sidebar width for a viewport `w` points wide.
pub fn side_dock_width(w: f32) -> f32 {
    SIDE_DOCK_WIDTH.min(w * 0.46).max(176.0)
}

pub(crate) fn panel() -> View {
    view()
        .bg(hexa(palette::PAPER, 0.97))
        .rounded(px(14.0))
        .border_1()
        .border_color(hexa(palette::INK, 0.15))
        .shadow_md()
}

/// A resource's badge, `s` points across.
pub fn resource_icon(r: Resource, s: f32) -> impl IntoElement {
    let line = (s / 24.0).clamp(1.0, 2.5);
    canvas(move || art::resource_icon(Painter::new(), r, (s / 2.0, s / 2.0), s - line - 0.5, line)).size(px(s))
}

pub(crate) fn glyph_icon(g: Glyph, color: u32, w: f32, h: f32) -> impl IntoElement {
    canvas(move || art::glyph(Painter::new(), g, color, w, h)).w(px(w)).h(px(h))
}

pub(crate) fn star_icon(s: f32) -> impl IntoElement {
    canvas(move || {
        art::star(Painter::new(), (s / 2.0, s / 2.0 + 0.5), s / 2.0)
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke_color(hex(0x8a5a10))
            .line_width(1.0)
            .stroke()
    })
    .size(px(s))
}

/// Two stacked cards: a hand of resources.
fn cards_icon(s: f32) -> impl IntoElement {
    canvas(move || {
        let card = |p: Painter, x: f32, color: u32| {
            art::rrect(p, (x, s / 2.0), s * 0.55, s * 0.8, 2.0)
                .fill_color(hex(color))
                .fill()
                .stroke_color(hex(palette::INK))
                .line_width(1.0)
                .stroke()
        };
        card(card(Painter::new(), s * 0.38, 0xd9cfb8), s * 0.62, 0xfffaf0)
    })
    .size(px(s))
}

/// Resources as icons with counts; counts the player lacks (`have`) in red.
pub(crate) fn cost_row(cost: &Resources, have: Option<&Resources>, icon: f32, font: f32) -> View {
    let cells: Vec<View> = Resource::ALL
        .iter()
        .filter(|&&r| cost.get(r) > 0)
        .map(|&r| {
            let short = have.is_some_and(|h| h.get(r) < cost.get(r));
            view().flex_row().items_center().gap(px(1.0)).child(resource_icon(r, icon)).child(bold(
                cost.get(r).to_string(),
                font,
                if short { palette::DANGER } else { palette::INK },
            ))
        })
        .collect();
    view().flex_row().items_center().gap(px(4.0)).child(cells)
}

fn format_delta(d: i32) -> (String, u32) {
    if d > 0 {
        (format!("+{d}"), palette::GO)
    } else if d < 0 {
        (format!("{d}"), palette::DANGER)
    } else {
        ("0".to_owned(), palette::MUTED)
    }
}

/// Updates one measured HUD dimension only when it moved noticeably.
fn update_hud(app: AppState, edit: impl FnOnce(&mut Hud)) {
    let cur = app.hud.get_untracked();
    let mut next = cur;
    edit(&mut next);
    if (next.top - cur.top).abs() >= 0.5
        || (next.strip - cur.strip).abs() >= 0.5
        || (next.dock - cur.dock).abs() >= 0.5
        || (next.side_w - cur.side_w).abs() >= 0.5
    {
        app.hud.set(next);
    }
}

/// One line of history for an event, or `None` for ones not worth a line.
pub fn describe(names: &[String], e: &Event) -> Option<String> {
    let n = |p: PlayerId| rules::player_name(names, p);
    Some(match e {
        Event::TurnStarted { player, round } => format!("Round {round}: {}'s turn", n(*player)),
        Event::Produced { player, resource, amount, .. } => {
            format!("{} harvested {amount} {}", n(*player), resource.name())
        }
        Event::ManaGenerated { player, castles, amount } => {
            format!(
                "{} generated {amount} Mana ({castles} castle{})",
                n(*player),
                if *castles == 1 { "" } else { "s" }
            )
        }
        Event::UpkeepPaid { player, resources } => format!("{} paid upkeep: {resources}", n(*player)),
        Event::TileBuildingStatusChanged { owner, kind, inactive, .. } => match inactive {
            Some(reason) => {
                format!("{}'s {} became inactive ({})", n(*owner), kind.name(), rules::inactive_label(*reason))
            }
            None => format!("{}'s {} is active again", n(*owner), kind.name()),
        },
        Event::UnitUpkeepDeficit { owner, deficit, damage, .. } => {
            if *damage > 0 {
                format!("{}'s unit suffered {} (-{damage} HP)", n(*owner), rules::deficit_label(*deficit))
            } else {
                format!("{}'s unit suffered {}", n(*owner), rules::deficit_label(*deficit))
            }
        }
        Event::ProductionBlocked { .. } => "A bandit blocked production".to_owned(),
        Event::BuiltRoad { player, .. } => format!("{} built a road", n(*player)),
        Event::Built { player, kind, .. } => format!("{} placed {} {}", n(*player), article(*kind), kind.name()),
        Event::Upgraded { player, to, .. } => format!("{} upgraded to a {}", n(*player), to.name()),
        Event::TileBuildingBuilt { player, kind, .. } => format!("{} built a {}", n(*player), kind.name()),
        Event::UnitRecruited { owner, kind, .. } => format!("{} recruited a {}", n(*owner), kind.name()),
        Event::TowerFired { player, damage, .. } => format!("{}'s defense tower fired ({damage} dmg)", n(*player)),
        Event::MageUpgraded { player, branch, level, .. } => {
            format!("{} upgraded a mage to {} Lv {level}", n(*player), branch.name())
        }
        Event::Summoned { player, kind, .. } => format!("{}'s mage summoned a {}", n(*player), kind.name()),
        Event::SummonDismissed { player, .. } => format!("{}'s summon dissipated", n(*player)),
        Event::UnitMoved { player, .. } => format!("{} moved a unit", n(*player)),
        Event::UnitAttacked { attacker, damage, .. } => format!("{} attacked ({damage} dmg)", n(*attacker)),
        Event::UnitDamaged { .. } | Event::RobberDamaged { .. } => return None,
        Event::UnitDied { player, kind, .. } => format!("{}'s {} fell", n(*player), kind.name()),
        Event::RobberKilled { by, .. } => format!("{} defeated a bandit", n(*by)),
        Event::BuildingDamaged { owner, kind, hp_left, .. } => {
            format!("{}'s {} took damage ({hp_left} HP left)", n(*owner), kind.name())
        }
        Event::BuildingDestroyed { attacker, owner, kind, .. } => {
            format!("{} destroyed {}'s {}", n(*attacker), n(*owner), kind.name())
        }
        Event::FinalStandActivated { owner, bonus_hp, .. } => {
            format!("{}'s final settlement fortified (+{bonus_hp} HP)", n(*owner))
        }
        Event::RoadDamaged { .. } => return None,
        Event::RoadDestroyed { attacker, owner, .. } => format!("{} destroyed {}'s road", n(*attacker), n(*owner)),
        Event::TileBuildingDamaged { .. } => return None,
        Event::TileBuildingDestroyed { attacker, owner, kind, .. } => {
            format!("{} destroyed {}'s {}", n(*attacker), n(*owner), kind.name())
        }
        Event::Repaired { player, hp, .. } => format!("{} repaired a structure ({hp} HP)", n(*player)),
        Event::UnitHealed { player, hp, .. } => format!("{} healed a unit ({hp} HP)", n(*player)),
        Event::XpGained { .. } => return None,
        Event::SpellCast { player, spell, .. } => format!("{} cast {}", n(*player), spell.name()),
        Event::MageSpellCast { player, spell, .. } => format!("{}'s mage cast {}", n(*player), spell.name()),
        Event::ProductionStopped { spell, .. } => format!("{} stopped a harvest", rules::spell_title(*spell)),
        Event::WindfallPaid { player, gained } => format!("{} collected a windfall: {gained}", n(*player)),
        Event::ItemAppeared { .. } => "An item appeared on the island".to_owned(),
        Event::ItemFound { player, kind, count, gained, scroll, .. } => {
            format!("{} found {}", n(*player), rules::item_found(*kind, *count, gained, *scroll))
        }
        Event::ItemVanished { .. } => "An item vanished".to_owned(),
        Event::ItemStolen { .. } => "A bandit took an item".to_owned(),
        Event::RelicDropped { player, count, .. } => {
            format!("{}'s fallen unit dropped {count} relic{}", n(*player), if *count == 1 { "" } else { "s" })
        }
        Event::RelicBanked { player, count, .. } => {
            format!(
                "{} delivered {count} relic{} (+{} VP)!",
                n(*player),
                if *count == 1 { "" } else { "s" },
                count * balance::RELIC_POINTS
            )
        }
        Event::SpellFaded { spell, .. } => format!("The {} faded", spell.name()),
        Event::RobberRelocated { player, .. } => format!("{} lured a bandit", n(*player)),
        Event::RobberWandered { .. } => "A bandit wandered".to_owned(),
        Event::RobberSpawned { .. } => "A bandit appeared".to_owned(),
        Event::StructureTaken { player, kind, .. } => {
            format!("{} claimed a {} ({})", n(*player), kind.name(), rules::structure_gain(*kind))
        }
        Event::StructureSeized { kind, .. } => format!("A bandit seized a {}", kind.name()),
        Event::StructurePaid { player, kind, resource, amount, .. } => {
            format!("{} collected {amount} {} from a {}", n(*player), resource.name(), kind.name())
        }
        Event::WardStruck { caster, victim, damage, .. } => match victim {
            Some(owner) => format!("{}'s ward struck {}'s unit ({damage} dmg)", n(*caster), n(*owner)),
            None => format!("{}'s ward struck a bandit ({damage} dmg)", n(*caster)),
        },
        Event::BlockadeLaid { player, .. } => format!("{}'s knight blockaded a tile", n(*player)),
        Event::BlockadeLifting { player, free_after, .. } => {
            format!("{}'s knight is packing up its blockade (free after round {free_after})", n(*player))
        }
        Event::BlockadeEnded { player, .. } => format!("{}'s blockade lifted", n(*player)),
        Event::ProductionBlockaded { player, .. } => format!("{}'s blockade stopped a harvest", n(*player)),
        Event::TradeProposed { from, to, give, want } => {
            format!("{} offers {give} for {want}{}", n(*from), to.map(|p| format!(" to {}", n(p))).unwrap_or_default())
        }
        Event::TradeCancelled { from } => format!("{} withdrew the offer", n(*from)),
        Event::TradeDeclined { player } => format!("{} declined", n(*player)),
        Event::Traded { from, to, give, want } => format!("{} traded {give} to {} for {want}", n(*from), n(*to)),
        Event::TradeAccepted { player } => format!("{} accepts", n(*player)),
        Event::TradeCountered { player, give, want } => format!("{} counters: gives {want} for {give}", n(*player)),
        Event::BankTraded { player, give, get, rate } => {
            format!("{} traded {rate} {} to the bank for 1 {}", n(*player), give.name(), get.name())
        }
        Event::RecurringTradeProposed { from, to, give, want } => {
            format!("{} proposed recurring trade to {}: {give} ↔ {want}", n(*from), n(*to))
        }
        Event::RecurringTradeDeclined { from, to } => {
            format!("{} declined {}'s recurring trade", n(*to), n(*from))
        }
        Event::RecurringTradeEstablished { party_a, party_b, a_gives, b_gives, .. } => {
            format!("{} & {} agreed: {a_gives} ↔ {b_gives} / round", n(*party_a), n(*party_b))
        }
        Event::RecurringTradeSettled { party_a, party_b, a_gives, b_gives, .. } => {
            format!("Recurring trade settled: {} ({a_gives}) ↔ {} ({b_gives})", n(*party_a), n(*party_b))
        }
        Event::RecurringTradeSkipped { reason, .. } => {
            format!("Recurring trade skipped ({})", rules::recurring_skip_label(*reason))
        }
        Event::RecurringTradeCancelled { by, .. } => match by {
            Some(p) => format!("{} cancelled a recurring trade", n(*p)),
            None => "A recurring trade ended".to_owned(),
        },
        Event::RoundEnded { .. } => return None,
        Event::PlayerForfeited { player } => format!("{} forfeited", n(*player)),
        Event::PlayerEliminated { player, by } => match by {
            Some(a) => format!("{} eliminated {}!", n(*a), n(*player)),
            None => format!("{} was eliminated!", n(*player)),
        },
        Event::Won { player, points, reason } => match reason {
            VictoryReason::VictoryPoints => format!("{} wins with {points} points!", n(*player)),
            VictoryReason::LastSurvivor => format!("{} wins by conquest!", n(*player)),
        },
    })
}

fn article(kind: BuildingKind) -> &'static str {
    if kind == BuildingKind::Outpost { "an" } else { "a" }
}

// ----- Top -----

fn avatar(id: PlayerId, name: &str, size: f32, active: bool) -> View {
    let color = palette::player(id);
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    view()
        .size(px(size))
        .rounded(px(size / 2.0))
        .items_center()
        .justify_center()
        .bg(hex(color))
        .border_2()
        .border_color(hex(if active { palette::GOLD } else { 0xffffff }))
        .child(bold(initial, size * 0.46, palette::ink_on(color)))
}

#[derive(Clone, PartialEq)]
struct Waiting {
    id: PlayerId,
    name: String,
    points: u32,
}

fn turn_queue(app: AppState) -> impl IntoElement {
    let queue = computed(move || {
        app.view.with(|v| {
            let Some(g) = v.as_ref().and_then(|v| v.game.as_ref()) else { return Vec::new() };
            let n = g.players.len();
            (1..n)
                .map(|k| &g.players[(g.current.index() + k) % n])
                .filter(|p| !p.forfeited && !p.eliminated)
                .map(|p| Waiting { id: p.id, name: p.name.clone(), points: g.points(p.id) })
                .collect()
        })
    });
    let row = element_ref();
    let turn = stored(None::<PlayerId>);
    effect(move || {
        let current = app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref()).map(|g| g.current));
        let before = turn.replace(current);
        if before.is_some() && before != current {
            row.animate_layout(LayoutTransition::new(LayoutCurve::EaseInEaseOut, 350.0));
        }
    });
    let card = |w: ReadSignal<Waiting>| {
        dynamic(move || {
            let w = w.get();
            let points = view().flex_row().items_center().gap(px(2.0)).child(star_icon(10.0)).child(bold(
                w.points.to_string(),
                10.0,
                0xffffff,
            ));
            Some(
                view()
                    .items_center()
                    .gap(px(2.0))
                    .px(px(4.0))
                    .pt(px(4.0))
                    .pb(px(2.0))
                    .rounded(px(12.0))
                    .bg(hexa(0x000000, 0.45))
                    .child(avatar(w.id, &w.name, 24.0, false))
                    .child(points),
            )
        })
    };
    view()
        .element_ref(&row)
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(5.0))
        .pointer_events(PointerEvents::None)
        .child(each(
            queue,
            |w: &Waiting| w.id,
            move |w, _| {
                let id = w.get_untracked().id;
                view()
                    .items_center()
                    .bind_motion(&motion().entering(MotionPreset::FadeInRight))
                    .child(card(w))
                    .child(reaction_bubbles(app, move || Some(id)))
            },
        ))
}

fn player_chip(g: &Game, p: &kings_cove_engine::Player, me: bool, active: bool) -> View {
    let out = p.forfeited || p.eliminated;
    let show_mana = g.hud_summary(p.id).show_mana;
    let stats = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(star_icon(12.0))
        .child(bold(g.points(p.id).to_string(), 11.0, palette::INK))
        .child(view().w(px(3.0)))
        .child(cards_icon(12.0))
        .child(bold((p.resources.total() - p.resources.mana).to_string(), 11.0, palette::MUTED))
        .child((p.xp > 0).then(|| {
            view()
                .flex_row()
                .items_center()
                .child(view().w(px(3.0)))
                .child(bold(format!("{}xp", p.xp), 10.5, palette::MANA))
        }))
        .child(show_mana.then(|| {
            view()
                .flex_row()
                .items_center()
                .gap(px(1.5))
                .child(view().w(px(3.0)))
                .child(resource_icon(Resource::Mana, 12.0))
                .child(bold(p.resources.mana.to_string(), 11.0, palette::MANA))
        }));
    let tag = if p.eliminated {
        " · eliminated"
    } else if p.forfeited {
        " · out"
    } else {
        ""
    };
    let chip = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .pl(px(4.0))
        .pr(px(10.0))
        .py(px(4.0))
        .rounded(px(18.0))
        .bg(hexa(palette::PAPER, if active { 1.0 } else { 0.8 }))
        .border_2()
        .border_color(hex(if active { palette::GOLD } else { palette::PAPER_DIM }))
        .child(avatar(p.id, &p.name, 28.0, active))
        .child(
            view()
                .gap(px(1.0))
                .child(
                    bold(
                        format!("{}{}{tag}", p.name, if me { " (you)" } else { "" }),
                        11.5,
                        if out { palette::MUTED } else { palette::INK },
                    )
                    .number_of_lines(1)
                    .max_w(px(96.0)),
                )
                .child(stats),
        );
    if active { chip.shadow_lg() } else { chip }
}

fn players_bar(app: AppState) -> impl IntoElement {
    let everyone = move || {
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let spec = mv.tournament.as_ref().is_some_and(|t| t.spectating);
            let finished = matches!(g.phase, Phase::Finished { .. });
            let chips: Vec<View> = g
                .players
                .iter()
                .map(|p| player_chip(g, p, !spec && p.id == mv.seat, p.id == g.current && !finished))
                .collect();
            Some(view().gap(px(5.0)).items_start().child(chips))
        })
    };
    let current = move || app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref()).map(|g| g.current));
    view()
        .flex_1()
        .items_start()
        .pointer_events(PointerEvents::BoxNone)
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    view()
                        .items_start()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(dynamic(move || {
                            app.view.with(|v| {
                                let mv = v.as_ref()?;
                                let g = mv.game.as_ref()?;
                                let finished = matches!(g.phase, Phase::Finished { .. });
                                let spec = mv.tournament.as_ref().is_some_and(|t| t.spectating);
                                let current = &g.players[g.current.index()];
                                Some(
                                    player_chip(g, current, !spec && current.id == mv.seat, !finished)
                                        .active(|s| s.opacity(0.8))
                                        .on_press(move || app.players_open.update(|o| *o = !*o)),
                                )
                            })
                        }))
                        .child(reaction_bubbles(app, current)),
                )
                .child(turn_queue(app)),
        )
        .child(when(app.players_open, move || {
            panel()
                .absolute()
                .top(px(46.0))
                .left(px(0.0))
                .w(px(240.0))
                .p(px(8.0))
                .gap(px(5.0))
                .items_start()
                .on_press(move || app.players_open.set(false))
                .bind_motion(&motion().entering(MotionPreset::FadeInDown))
                .child(dynamic(everyone))
        }))
}

/// What the board asks of the player now, if anything.
fn prompt(app: AppState, g: &Game, seat: PlayerId, names: &[String]) -> Option<String> {
    Some(match g.phase {
        Phase::Finished { winner, reason } => match reason {
            VictoryReason::VictoryPoints => format!("{} wins!", rules::player_name(names, winner)),
            VictoryReason::LastSurvivor => format!("{} wins by conquest!", rules::player_name(names, winner)),
        },
        Phase::Setup { step, placing } if g.current == seat => match placing {
            SetupPlacing::Building => {
                format!("Tap a glowing spot for your starting {}", g.setup_building_kind(step).name())
            }
            SetupPlacing::Road { .. } => "Tap a glowing edge for a road beside it".to_owned(),
        },
        Phase::Setup { .. } => return None,
        Phase::Playing if g.current != seat => return None,
        Phase::Playing => match app.mode.get() {
            Mode::Road => "Tap a glowing edge to build a road".to_owned(),
            Mode::Outpost => "Tap a glowing spot on your roads for an outpost".to_owned(),
            Mode::Recruit(kind, _) => format!("Tap a glowing tile to recruit a {}", kind.name()),
            Mode::Cast(spell, first) => rules::spell_hint(spell, first.is_some()),
            Mode::MageSpell(_, spell) => rules::spell_hint(spell, false),
            Mode::ConfirmAttack(u, target) => match g.combat_preview(u, target) {
                Ok(preview) => format!(
                    "Tap again to attack {} ({})",
                    rules::target_label(g, names, target),
                    rules::combat_preview_badge(&preview)
                ),
                Err(_) => "Tap target again to attack".to_owned(),
            },
            Mode::ConfirmWardMove(_, _) => {
                format!("Enemy ward: takes {} dmg on entry — tap again to confirm", balance::WARD_DAMAGE)
            }
            Mode::Unit(u) => match g.unit_context(seat, u) {
                Some(ctx) => match ctx.unit.blockade {
                    Some(Blockade::Holding) => "Knight holds a blockade: lift it below to free the unit".to_owned(),
                    Some(Blockade::Lifting { free_after }) => {
                        format!("Knight packing up blockade (free after round {free_after})")
                    }
                    None => {
                        let deg = if ctx.unit.equipment_degraded { " · Degraded (-1 dmg)" } else { "" };
                        let mut hints = Vec::new();
                        if !ctx.move_targets.is_empty() {
                            hints.push("Gold: move");
                        }
                        if !ctx.attack_previews.is_empty() {
                            hints.push("Red: attack");
                        }
                        if !ctx.repair_targets.is_empty() {
                            hints.push("Teal: repair");
                        }
                        let tail = if hints.is_empty() { "Select an action below".to_owned() } else { hints.join(" · ") };
                        format!(
                            "{} ({}/{} HP · {} AP{deg}) · {tail}",
                            rules::unit_title(ctx.unit.kind),
                            ctx.unit.hp,
                            ctx.max_hp,
                            ctx.unit.ap
                        )
                    }
                },
                None => return None,
            },
            Mode::Idle => return None,
        },
    })
}

fn inspect_text(g: &Game, seat: PlayerId, names: &[String], i: Inspect) -> String {
    let n = |p: PlayerId| rules::player_name(names, p);
    match i {
        Inspect::Tile(t) => {
            let ctx = g.tile_context(seat, t);
            let mut s = match ctx.structure {
                Some(kind) => rules::structure_title(kind).to_owned(),
                None => format!("{}{}", ctx.resource.name(), if ctx.rich { " · Rich (2×)" } else { "" }),
            };
            if let Some(tb) = ctx.tile_building {
                let status = match tb.inactive {
                    Some(r) => format!(" [{}]", rules::inactive_label(r)),
                    None => String::new(),
                };
                s += &format!(" · {}'s {} ({}/{} HP){status}", n(tb.owner), tb.kind.name(), tb.hp, tb.kind.max_hp());
            }
            if let Some(u) = ctx.unit_id.and_then(|id| g.unit(id)) {
                let relics = match u.relics {
                    0 => String::new(),
                    1 => " carrying a relic".to_owned(),
                    k => format!(" carrying {k} relics"),
                };
                let blockade = match u.blockade {
                    None => String::new(),
                    Some(Blockade::Holding) => " blockading".to_owned(),
                    Some(Blockade::Lifting { free_after }) => format!(" packing up (free after round {free_after})"),
                };
                let lv = if u.kind == UnitKind::Mage { format!(" Lv {}", u.mage_level) } else { String::new() };
                let deg = if u.equipment_degraded { " [degraded]" } else { "" };
                s += &format!(
                    " · {}'s {}{lv} ({}/{} HP){relics}{blockade}{deg}{}",
                    n(u.owner),
                    u.kind.name(),
                    u.hp,
                    u.kind.max_hp(),
                    if u.ready() { "" } else { " (resting)" }
                );
            }
            if let Some(ref r) = ctx.robber {
                s += &format!(" · bandit ({}/{} HP, blocks tile)", r.hp, balance::ROBBER_HP);
            }
            if let Some(e) = ctx.enchantment {
                s += &format!(" · {} (ends after round {})", e.spell.name(), e.last_round);
            }
            if let Some(ward) = g.wards_over(t).find(|e| e.tile != t) {
                s += &format!(" · guarded by {}'s ward", n(ward.caster));
            }
            if let Some(owner) = ctx.influence.ring_owner {
                s += &format!(" · production ring (+{}/settlement) by {}", balance::RING_PRODUCTION_BONUS, n(owner));
            }
            if let Some(item) = ctx.item {
                let what = item.kind.map_or("an unknown item", rules::item_title);
                s += &format!(" · {what} (gone after round {})", item.last_round);
            }
            if let Some(kind) = ctx.structure {
                let gain = rules::structure_gain(kind);
                s += &match ctx.structure_holder {
                    Some(p) => format!(" · {} held by {} ({gain})", kind.name(), n(p)),
                    None if ctx.robber.is_some() => format!(" · {} held by a bandit", kind.name()),
                    None => format!(" · empty {}: any unit here gets {gain}", kind.name()),
                };
            }
            s
        }
        Inspect::Vertex(v) => {
            let ctx = g.vertex_context(seat, v);
            match ctx.building {
                Some(b) => {
                    let stand = if ctx.is_final_settlement { " · Final Stand" } else { "" };
                    let mana = if b.kind == BuildingKind::City {
                        format!(" · +{} Mana", balance::CASTLE_MANA_INCOME)
                    } else {
                        String::new()
                    };
                    format!(
                        "{}'s {} ({}/{} HP) · {} VP · {}/tile{mana}{stand}",
                        n(b.owner),
                        b.kind.name(),
                        b.hp,
                        ctx.max_hp,
                        b.kind.points(),
                        b.kind.yield_per_tile()
                    )
                }
                None => "Empty corner".to_owned(),
            }
        }
        Inspect::Edge(e) => {
            let ctx = g.edge_context(seat, e);
            match ctx.road {
                Some(r) => format!("{}'s road ({}/{} HP)", n(r.owner), r.hp, ctx.max_hp),
                None => "Open edge".to_owned(),
            }
        }
    }
}

fn top(app: AppState) -> impl IntoElement {
    let left_inset = move || {
        let hud = app.hud.get();
        px(if app.dock_side.get() == DockSide::Left { hud.side_w } else { 0.0 })
    };
    let right_inset = move || {
        let hud = app.hud.get();
        px(if app.dock_side.get() == DockSide::Right { hud.side_w } else { 0.0 })
    };
    view()
        .absolute()
        .top(px(0.0))
        .left(left_inset)
        .right(right_inset)
        .pt_safe_area_plus(px(8.0))
        .px(px(8.0))
        .pointer_events(PointerEvents::BoxNone)
        .on_layout(move |f: &Bounds<Points>| update_hud(app, |h| h.top = f.size.height.0))
        .child(view().flex_row().items_start().gap(px(6.0)).child(players_bar(app)).child(
            view()
                .items_end()
                .gap(px(4.0))
                .child(dynamic(move || {
                    let (round, goal) =
                        app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| (g.round, g.victory_points))))?;
                    let online = app.connected.get();
                    Some(bold(
                        if !online {
                            "reconnecting…".to_owned()
                        } else if round == 0 {
                            format!("SETUP · TO {goal}")
                        } else {
                            format!("ROUND {round} · TO {goal}")
                        },
                        10.0,
                        if online { 0xe7dfcb } else { palette::GOLD },
                    ))
                }))
                .child(dynamic(move || {
                    app.is_tournament().then(|| {
                        view()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(12.0))
                            .bg(hexa(palette::PAPER, 0.94))
                            .border_1()
                            .border_color(hex(palette::GOLD))
                            .shadow_md()
                            .active(|s| s.opacity(0.75))
                            .on_press(move || app.open_bracket())
                            .child(bold("Bracket", 11.5, palette::INK))
                    })
                })),
        ))
}

fn snap_side((x, y): (f32, f32), (w, h): (f32, f32)) -> DockSide {
    let (w, h) = (w.max(1.0), h.max(1.0));
    if x < w * 0.30 && y < h * 0.84 {
        DockSide::Left
    } else if x > w * 0.70 && y < h * 0.84 {
        DockSide::Right
    } else if y > h * 0.72 {
        DockSide::Bottom
    } else {
        let d_left = x;
        let d_right = w - x;
        let d_bottom = (h - y) * 1.15;
        if d_left <= d_right && d_left <= d_bottom {
            DockSide::Left
        } else if d_right <= d_bottom {
            DockSide::Right
        } else {
            DockSide::Bottom
        }
    }
}

fn dock_drag_handler(app: AppState, dragged: Rc<Cell<bool>>) -> impl Fn(&TouchEvent) + 'static {
    let start = Cell::new(None::<(f32, f32)>);
    let active = Cell::new(false);
    move |e: &TouchEvent| {
        let pt = e.points.first().map(|p| (p.page.x.0, p.page.y.0));
        match e.phase {
            TouchPhase::Start => {
                start.set(pt);
                active.set(false);
                dragged.set(false);
            }
            TouchPhase::Move => {
                let (Some(s), Some(p)) = (start.get(), pt) else { return };
                let dist = (p.0 - s.0).hypot(p.1 - s.1);
                if !active.get() && dist > 16.0 {
                    active.set(true);
                    dragged.set(true);
                }
                if active.get() {
                    let target = snap_side(p, (window().width.0, window().height.0));
                    if app.dock_drag.get_untracked() != Some(target) {
                        app.dock_drag.set(Some(target));
                    }
                }
            }
            TouchPhase::End => {
                start.set(None);
                if active.replace(false) {
                    let target = app.dock_drag.get_untracked();
                    app.dock_drag.set(None);
                    if let Some(target) = target
                        && target != app.dock_side.get_untracked()
                    {
                        app.set_dock_side(target);
                        sound::play(Cue::Tap, 0.35, 1.0);
                        haptic(Haptic::Impact(HapticImpact::Medium));
                    }
                }
            }
            TouchPhase::Cancel => {
                active.set(false);
                start.set(None);
                app.dock_drag.set(None);
            }
        }
    }
}

fn history_panel(app: AppState, bottom_docked: bool) -> impl IntoElement {
    when(app.history_open, move || {
        let p = panel()
            .px(px(12.0))
            .py(px(8.0))
            .gap(px(3.0))
            .mb(px(6.0))
            .on_press(move || app.history_open.set(false))
            .bind_motion(&motion().entering(MotionPreset::FadeInUp))
            .child(bold("History", 12.0, palette::MUTED))
            .child(scroll().max_h(px(240.0)).child(dynamic(move || {
                app.view.with(|v| {
                    let mv = v.as_ref()?;
                    let g = mv.game.as_ref()?;
                    let lines: Vec<Text> = g
                        .events
                        .iter()
                        .rev()
                        .filter_map(|e| describe(&mv.players, &e.event))
                        .take(14)
                        .map(|l| label(l, 12.0, palette::INK).number_of_lines(1))
                        .collect();
                    Some(view().gap(px(3.0)).child(lines))
                })
            })));
        if bottom_docked { p.mx(px(8.0)) } else { p }
    })
}

fn action_bar(app: AppState, side: DockSide) -> impl IntoElement {
    let dragged = Rc::new(Cell::new(false));
    let bottom_docked = !side.is_side();
    view().pointer_events(PointerEvents::BoxNone).child(history_panel(app, bottom_docked)).child(dynamic(move || {
        let dragged = Rc::clone(&dragged);
        let inspect = app.inspect.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let ask = match inspect {
                Some(i) => Some(inspect_text(g, seat, &mv.players, i)),
                None => prompt(app, g, seat, &mv.players),
            };
            let last = g.events.iter().rev().find_map(|e| describe(&mv.players, &e.event));
            let (last_size, last_color) = if ask.is_some() { (11.0, 0xbdb7aa) } else { (12.5, 0xffffff) };
            let content = view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(ask.map(|a| bold(a, 13.5, if g.is_active(seat) { 0xffe7a3 } else { 0xffffff })))
                        .child(last.map(|l| label(l, last_size, last_color).number_of_lines(1))),
                )
                .child(view().flex_row().items_center().gap(px(4.0)).child(star_icon(15.0)).child(bold(
                    g.points(seat).to_string(),
                    15.0,
                    0xffffff,
                )));
            let bar = view()
                .gap(px(5.0))
                .px(px(14.0))
                .pb(px(8.0))
                .bg(hexa(0x000000, 0.62))
                .active(|s| s.opacity(0.85))
                .on_layout(move |f: &Bounds<Points>| update_hud(app, |h| h.strip = f.size.height.0));
            Some(if bottom_docked {
                let grip = view().self_center().w(px(36.0)).h(px(3.5)).rounded(px(2.0)).bg(hexa(0xffffff, 0.38));
                let dragged_press = Rc::clone(&dragged);
                bar.pt(px(5.0))
                    .rounded_tl(px(22.0))
                    .rounded_tr(px(22.0))
                    .on_touch(dock_drag_handler(app, dragged))
                    .on_press(move || {
                        if !dragged_press.replace(false) {
                            app.history_open.update(|o| *o = !*o);
                        }
                    })
                    .child(grip)
                    .child(content)
            } else {
                bar.pt(px(8.0)).rounded(px(18.0)).on_press(move || app.history_open.update(|o| *o = !*o)).child(content)
            })
        })
    }))
}

// ----- Compact Resource HUD (Stockpiles + Net Income + On-Demand Economy Breakdown) -----

fn inventory(app: AppState, side: DockSide) -> impl IntoElement {
    let vertical = side.is_side();
    let shown = stored(None::<Resources>);

    let resource_block = dynamic(move || {
        let econ_open = app.economy_open.get();
        let summary = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            Some(g.hud_summary(mv.seat))
        })?;
        let mine = summary.economy.stockpile;
        let net = summary.economy.net_income;
        let has_alert = !summary.economy.projected_inactive_buildings.is_empty()
            || !summary.economy.projected_unit_deficits.is_empty();
        let before = shown.replace(Some(mine));
        let delay = (app.gains_at.get() - now_ms()).max(0.0) as f32;

        let make_chip = |r: Resource| {
            let n = mine.get(r);
            let (delta_str, delta_col) = format_delta(net.get(r));
            let gain_sig = computed(move || {
                let g = app.roll_gains.get();
                let amount = g.resources.get(r);
                (amount > 0).then_some((g.seq, amount))
            });
            let gain_badge = dynamic(move || {
                let (_, gain) = gain_sig.get()?;
                Some(
                    view()
                        .absolute()
                        .top(px(-8.0))
                        .right(px(if vertical { -3.0 } else { -1.0 }))
                        .px(px(4.0))
                        .py(px(1.0))
                        .min_w(px(18.0))
                        .rounded(px(9.0))
                        .items_center()
                        .justify_center()
                        .bg(hex(palette::GO))
                        .border_1()
                        .border_color(hex(0xffffff))
                        .shadow_sm()
                        .z_index(2)
                        .pointer_events(PointerEvents::None)
                        .bind_motion(&motion().entering(MotionPreset::PopIn))
                        .child(bold(format!("+{gain}"), 10.5, 0xffffff)),
                )
            });
            let num_col = view()
                .items_center()
                .child(bold(n.to_string(), if vertical { 14.5 } else { 14.0 }, palette::INK))
                .child(bold(delta_str, 9.5, delta_col));
            let chip = view()
                .flex_row()
                .items_center()
                .gap(px(if vertical { 4.0 } else { 2.5 }))
                .pl(px(if vertical { 5.0 } else { 3.0 }))
                .pr(px(if vertical { 6.0 } else { 4.0 }))
                .py(px(3.0))
                .rounded(px(12.0))
                .bg(hex(if econ_open { 0xfaf0d7 } else { 0xfffdf6 }))
                .border_1()
                .border_color(if econ_open {
                    hex(palette::GOLD)
                } else if has_alert && net.get(r) < 0 {
                    hex(palette::DANGER)
                } else {
                    hexa(palette::INK, 0.12)
                })
                .opacity(if n > 0 || net.get(r) != 0 { 1.0 } else { 0.65 })
                .child(resource_icon(r, if vertical { 20.0 } else { 19.0 }))
                .child(num_col)
                .child(gain_badge);
            let chip = if vertical { chip.flex_1().justify_center() } else { chip };
            if before.is_some_and(|b| n > b.get(r)) {
                chip.bind_motion(&motion().entering(MotionPreset::Tada.spec().timing(|t| t.delay(delay))))
            } else {
                chip
            }
        };

        let alert_dot = has_alert.then(|| {
            view()
                .absolute()
                .top(px(-3.0))
                .right(px(-3.0))
                .size(px(9.0))
                .rounded(px(4.5))
                .bg(hex(palette::DANGER))
                .border_1()
                .border_color(hex(0xffffff))
        });

        let bar = if vertical {
            let row1 = view()
                .flex_row()
                .gap(px(4.0))
                .child(make_chip(Resource::Wood))
                .child(make_chip(Resource::Stone));
            let row2 = view()
                .flex_row()
                .gap(px(4.0))
                .child(make_chip(Resource::Food))
                .child(make_chip(Resource::Iron));
            let mana_row = summary.show_mana.then(|| view().flex_row().gap(px(4.0)).child(make_chip(Resource::Mana)));
            view().gap(px(4.0)).child(row1).child(row2).child(mana_row).child(alert_dot)
        } else {
            let mut chips: Vec<View> = Resource::TRADEABLE.into_iter().map(make_chip).collect();
            if summary.show_mana {
                chips.push(make_chip(Resource::Mana));
            }
            view().flex_row().flex_1().gap(px(2.0)).child(chips).child(alert_dot)
        };

        Some(
            bar.active(|s| s.opacity(0.8)).on_press(move || {
                sound::play(Cue::Tap, 0.25, 1.0);
                app.economy_open.update(|o| *o = !*o);
            }),
        )
    });

    let trade_btn = dynamic(move || {
        let trading = app.trade_open.get();
        let (seat, trade_enabled, has_recurring) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let ok = g.is_active(v.seat) && matches!(g.phase, Phase::Playing) && g.trade.is_none();
            let has_rec = g.recurring_trades.iter().any(|rt| rt.party_a == v.seat || rt.party_b == v.seat);
            Some((v.seat, ok || has_rec, has_rec))
        })?;
        let trade = view()
            .items_center()
            .justify_center()
            .px(px(4.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(hex(if trading { palette::GOLD } else { 0xfffdf6 }))
            .border_1()
            .border_color(hex(if trading {
                0xb8860b
            } else if has_recurring {
                palette::GO
            } else {
                palette::PAPER_DIM
            }))
            .opacity(if trade_enabled || trading { 1.0 } else { 0.45 })
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Trade))
            .element_ref(&app.anchors.get(Anchor::Trade))
            .child(nudge::ring(app, Anchor::Trade))
            .child(glyph_icon(Glyph::Trade, palette::player(seat), 24.0, 24.0));
        let trade = if vertical { trade.flex_1() } else { trade };
        Some(if trade_enabled || trading {
            trade.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || app.trade_open.update(|o| *o = !*o))
        } else {
            trade
        })
    });

    let spells_chip = dynamic(move || {
        let casting = matches!(app.mode.get(), Mode::Cast(..));
        let (seat, show_spells, scrolls, mana, any_castable) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let hud = g.hud_summary(v.seat);
            let me = &g.players[v.seat.index()];
            let any_castable = g.global_spell_options(v.seat).iter().any(|s| s.available);
            let show = hud.show_mana || !me.scrolls.is_empty() || casting;
            Some((v.seat, show, me.scrolls.len(), me.resources.mana, any_castable))
        })?;
        if !show_spells {
            return None;
        }
        let fg = if casting { palette::INK } else { 0xffffff };
        let status_text = if scrolls > 0 {
            format!("×{scrolls}")
        } else {
            mana.to_string()
        };
        let chip = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(2.0))
            .px(px(5.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(hex(if casting { palette::GOLD } else { 0x4a3c30 }))
            .opacity(if any_castable || casting || scrolls > 0 { 1.0 } else { 0.55 })
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Spells))
            .element_ref(&app.anchors.get(Anchor::Spells))
            .child(nudge::ring(app, Anchor::Spells))
            .child(glyph_icon(Glyph::Spellbook, palette::player(seat), 20.0, 24.0))
            .child(bold(status_text, 13.0, fg))
            .active(|s| s.opacity(0.7).scale(0.96))
            .on_press(move || {
                app.inspect.set(None);
                if casting {
                    app.mode.set(Mode::Idle);
                } else {
                    app.spellbook_open.set(true);
                }
            });
        Some(if vertical { chip.flex_1() } else { chip })
    });

    if vertical {
        view()
            .gap(px(5.0))
            .child(resource_block)
            .child(view().flex_row().items_center().gap(px(4.0)).child(trade_btn).child(spells_chip))
    } else {
        view().flex_row().items_center().gap(px(3.0)).child(resource_block).child(trade_btn).child(spells_chip)
    }
}

// ----- Board-First Contextual Action Dock -----

fn unit_chip_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::BatteringRam => "Ram",
        _ => rules::unit_title(kind),
    }
}

fn action_card(
    glyph: Glyph,
    color: u32,
    title: String,
    sub: View,
    selected: bool,
    enabled: bool,
    highlight_border: bool,
    vertical: bool,
    on_press: impl Fn() + 'static,
) -> View {
    let card = view()
        .rounded(px(14.0))
        .bg(hex(if selected { palette::GOLD } else { 0xfffdf6 }))
        .border_2()
        .border_color(hex(if selected {
            0xb8860b
        } else if highlight_border {
            palette::GOLD
        } else {
            palette::PAPER_DIM
        }))
        .opacity(if enabled || selected { 1.0 } else { 0.52 });
    let card = if enabled || selected {
        card.active(|s| s.opacity(0.75).scale(0.95)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on_press();
        })
    } else {
        card
    };
    if vertical {
        card.flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(6.0))
            .child(glyph_icon(glyph, color, 32.0, 24.0))
            .child(view().flex_1().gap(px(2.0)).child(bold(title, 12.0, palette::INK)).child(sub))
    } else {
        card.items_center()
            .justify_center()
            .gap(px(2.0))
            .px(px(7.0))
            .pt(px(5.0))
            .pb(px(6.0))
            .min_w(px(76.0))
            .child(glyph_icon(glyph, color, 36.0, 24.0))
            .child(bold(title, 11.5, palette::INK))
            .child(sub)
    }
}

fn back_button(title: String, vertical: bool, on_back: impl Fn() + 'static) -> View {
    let btn = view()
        .rounded(px(14.0))
        .bg(hex(0x4a3c30))
        .active(|s| s.opacity(0.75).scale(0.95))
        .on_press(move || {
            sound::play(Cue::Tap, 0.25, 1.0);
            on_back();
        });
    if vertical {
        btn.flex_row()
            .items_center()
            .justify_between()
            .px(px(10.0))
            .py(px(6.0))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(bold("←", 13.0, 0xffffff))
                    .child(bold("Back", 12.0, 0xffffff)),
            )
            .child(label(title, 11.5, 0xd9cfb8))
    } else {
        btn.items_center()
            .justify_center()
            .gap(px(1.0))
            .px(px(10.0))
            .py(px(6.0))
            .min_w(px(52.0))
            .child(bold("←", 15.0, 0xffffff))
            .child(bold("Back", 11.0, 0xffffff))
    }
}

fn status_chip(title: String, subtitle: String, glyph: Glyph, color: u32, vertical: bool) -> View {
    let box_v = view()
        .rounded(px(14.0))
        .bg(hexa(palette::INK, 0.05))
        .border_1()
        .border_color(hexa(palette::INK, 0.12));
    if vertical {
        box_v
            .px(px(10.0))
            .py(px(7.0))
            .gap(px(2.0))
            .child(bold(title, 12.0, palette::INK))
            .child(label(subtitle, 10.5, palette::MUTED))
    } else {
        box_v
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .px(px(10.0))
            .py(px(6.0))
            .child(glyph_icon(glyph, color, 28.0, 22.0))
            .child(view().gap(px(1.0)).child(bold(title, 11.5, palette::INK)).child(label(subtitle, 10.5, palette::MUTED)))
    }
}

/// Inline confirmation bar for `Mode::ConfirmAttack` or `Mode::ConfirmWardMove`
/// (replaces the legacy full-screen `attack_confirm` modal).
fn inline_confirm_bar(app: AppState, vertical: bool) -> Option<View> {
    let mode = app.mode.get();
    let busy = app.busy.get();
    match mode {
        Mode::ConfirmAttack(u, target) => {
            let (target_name, badge, extra) = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                let preview = g.combat_preview(u, target).ok()?;
                let mut notes = Vec::new();
                if preview.final_stand_reduction > 0 {
                    notes.push(format!("Final Stand -{} dmg", preview.final_stand_reduction));
                }
                if preview.attacker_degraded {
                    notes.push("Degraded (-1 dmg)".to_owned());
                }
                if preview.xp_gained > 0 {
                    notes.push(format!("+{} XP", preview.xp_gained));
                }
                Some((rules::target_label(g, &mv.players, target), rules::combat_preview_badge(&preview), notes.join(" · ")))
            })?;
            let info = view()
                .flex_1()
                .gap(px(1.0))
                .child(bold(format!("Attack {target_name}"), 12.5, palette::INK))
                .child(bold(badge, 11.5, palette::DANGER))
                .child((!extra.is_empty()).then(|| label(extra, 10.0, palette::MUTED)));
            let btns = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(pill("Attack", palette::DANGER, 0xffffff, !busy, move || {
                    app.send(Action::Attack { unit: u, target });
                    let keep = app.view.with_untracked(|v| {
                        let mv = v.as_ref()?;
                        let g = mv.game.as_ref()?;
                        g.unit_context(mv.seat, u).map(|ctx| ctx.has_remaining_actions)
                    }).unwrap_or(false);
                    app.mode.set(if keep { Mode::Unit(u) } else { Mode::Idle });
                }))
                .child(pill("Cancel", palette::PAPER_DIM, palette::INK, true, move || {
                    app.mode.set(Mode::Unit(u));
                }));
            let bar = view()
                .rounded(px(14.0))
                .bg(hex(0xfff4f2))
                .border_2()
                .border_color(hex(palette::DANGER))
                .p(px(8.0))
                .gap(px(8.0));
            Some(if vertical {
                bar.child(info).child(btns)
            } else {
                bar.flex_row().items_center().child(info).child(btns)
            })
        }
        Mode::ConfirmWardMove(u, to) => {
            let info = view()
                .flex_1()
                .gap(px(1.0))
                .child(bold("Step into enemy ward?", 12.5, palette::INK))
                .child(bold(format!("Takes {} dmg on entry", balance::WARD_DAMAGE), 11.0, palette::DANGER));
            let btns = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(pill("Move", palette::DANGER, 0xffffff, !busy, move || {
                    app.send(Action::MoveUnit { unit: u, to });
                    let keep = app.view.with_untracked(|v| {
                        let mv = v.as_ref()?;
                        let g = mv.game.as_ref()?;
                        g.unit_context(mv.seat, u).map(|ctx| ctx.has_remaining_actions)
                    }).unwrap_or(false);
                    app.mode.set(if keep { Mode::Unit(u) } else { Mode::Idle });
                }))
                .child(pill("Cancel", palette::PAPER_DIM, palette::INK, true, move || {
                    app.mode.set(Mode::Unit(u));
                }));
            let bar = view()
                .rounded(px(14.0))
                .bg(hex(0xfff4f2))
                .border_2()
                .border_color(hex(palette::DANGER))
                .p(px(8.0))
                .gap(px(8.0));
            Some(if vertical {
                bar.child(info).child(btns)
            } else {
                bar.flex_row().items_center().child(info).child(btns)
            })
        }
        _ => None,
    }
}

/// Contextual actions for a selected unit, driven purely by `Game::unit_context`.
fn contextual_unit_actions(app: AppState, unit_id: UnitId, vertical: bool) -> View {
    view().child(dynamic(move || {
        let mode = app.mode.get();
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let ctx = g.unit_context(seat, unit_id)?;
            let color = palette::player(seat);
            let mut cards: Vec<View> = Vec::new();

            // Inline attack preview chips for adjacent enemy targets — the exact
            // deterministic damage & resulting HP are already shown on the card, so
            // tapping executes directly without a redundant confirmation click.
            for preview in &ctx.attack_previews {
                let target = preview.target;
                let t_label = rules::target_label(g, &mv.players, target);
                let badge = rules::combat_preview_badge(preview);
                cards.push(action_card(
                    Glyph::Unit(ctx.unit.kind),
                    palette::DANGER,
                    format!("Hit {t_label}"),
                    view().child(bold(badge, 10.5, palette::DANGER)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.send(Action::Attack { unit: unit_id, target });
                        let keep = app
                            .view
                            .with_untracked(|v| {
                                let mv = v.as_ref()?;
                                let g = mv.game.as_ref()?;
                                g.unit_context(mv.seat, unit_id).map(|c| c.has_remaining_actions)
                            })
                            .unwrap_or(false);
                        app.mode.set(if keep { Mode::Unit(unit_id) } else { Mode::Idle });
                    },
                ));
            }

            // Repair quick actions for Villagers (specifically naming each damaged target).
            for &target in &ctx.repair_targets {
                let repair_label = match target {
                    RepairTarget::Building(v) => g
                        .building(v)
                        .map(|b| format!("Repair {}", rules::building_title(b.kind)))
                        .unwrap_or_else(|| "Repair Building".to_owned()),
                    RepairTarget::Road(_) => "Repair Road".to_owned(),
                    RepairTarget::TileBuilding(t) => g
                        .tile_building(t)
                        .map(|tb| format!("Repair {}", rules::tile_building_title(tb.kind)))
                        .unwrap_or_else(|| "Repair Structure".to_owned()),
                };
                cards.push(action_card(
                    Glyph::Unit(UnitKind::Villager),
                    palette::GO,
                    repair_label,
                    view().child(bold(format!("+{} HP", balance::REPAIR_AMOUNT), 10.5, palette::GO)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.send(Action::Repair { unit: unit_id, target });
                        app.mode.set(Mode::Idle);
                    },
                ));
            }

            // Knight blockade controls.
            if ctx.can_lay_blockade {
                cards.push(action_card(
                    Glyph::Unit(UnitKind::Knight),
                    color,
                    "Blockade".to_owned(),
                    view().child(label("Stop tile yield", 10.5, palette::MUTED)),
                    false,
                    !busy,
                    false,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.send(Action::LayBlockade { unit: unit_id });
                    },
                ));
            } else if ctx.can_lift_blockade {
                cards.push(action_card(
                    Glyph::Unit(UnitKind::Knight),
                    color,
                    "Lift blockade".to_owned(),
                    view().child(label(format!("Free in {}r", balance::BLOCKADE_LIFT_ROUNDS), 10.5, palette::MUTED)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.send(Action::LiftBlockade { unit: unit_id });
                    },
                ));
            }

            // Mage spells (driven purely by ctx.mage_spells — mana costs, no cooldowns!).
            let cur_spell = match mode {
                Mode::MageSpell(_, s) => Some(s),
                _ => None,
            };
            for opt in &ctx.mage_spells {
                let spell = opt.spell;
                let selected = cur_spell == Some(spell);
                let ok = opt.available && !busy;
                let sub = if selected {
                    view().child(bold("Tap target", 10.5, palette::INK))
                } else if let Some(ref b) = opt.blocker {
                    view().child(label(rules::blocker_text(b), 10.0, palette::MUTED))
                } else {
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(2.0))
                        .child(resource_icon(Resource::Mana, 12.0))
                        .child(bold(opt.mana_cost.to_string(), 11.0, palette::MANA))
                };
                cards.push(action_card(
                    Glyph::Spell(spell),
                    color,
                    rules::spell_title(spell).to_owned(),
                    sub,
                    selected,
                    ok,
                    false,
                    vertical,
                    move || {
                        if selected {
                            app.mode.set(Mode::Unit(unit_id));
                        } else {
                            app.mode.set(Mode::MageSpell(unit_id, spell));
                        }
                    },
                ));
            }

            // Mage specialization / level upgrade.
            if let Some(ref up) = ctx.mage_upgrade
                && let Some(xp_cost) = up.xp_cost
            {
                let can_up = up.available && !busy;
                cards.push(action_card(
                    Glyph::Unit(UnitKind::Mage),
                    color,
                    "Upgrade".to_owned(),
                    view().child(bold(
                        format!("{}/{xp_cost} XP", up.player_xp),
                        10.5,
                        if can_up { palette::GO } else { palette::MUTED },
                    )),
                    false,
                    can_up,
                    can_up,
                    vertical,
                    move || app.mage_upgrade.set(Some(unit_id)),
                ));
            }

            // Always show a concise status/upkeep chip if no extra cards exist.
            if cards.is_empty() {
                let upkeep_txt = if ctx.upkeep.is_empty() {
                    "No upkeep".to_owned()
                } else {
                    format!("Upkeep: {}/t", ctx.upkeep)
                };
                let hint = if ctx.unit.ap == 0 {
                    format!("Resting · {upkeep_txt}")
                } else if !ctx.move_targets.is_empty() {
                    format!("Tap glowing tile to move · {upkeep_txt}")
                } else {
                    upkeep_txt
                };
                cards.push(status_chip(
                    format!("{} · {}/{} HP", unit_chip_title(ctx.unit.kind), ctx.unit.hp, ctx.max_hp),
                    hint,
                    Glyph::Unit(ctx.unit.kind),
                    color,
                    vertical,
                ));
            }

            Some(if vertical {
                view().gap(px(5.0)).child(cards)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(cards)
            })
        })
    }))
}

/// Contextual board actions for an inspected Vertex, Tile, or Edge.
fn contextual_inspect_actions(app: AppState, inspect: Inspect, vertical: bool) -> View {
    view().child(dynamic(move || {
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let have = g.players[seat.index()].resources;
            let color = palette::player(seat);
            let mut cards: Vec<View> = Vec::new();

            match inspect {
                Inspect::Vertex(vertex) => {
                    let ctx = g.vertex_context(seat, vertex);
                    if let Some(opt) = ctx.build_outpost {
                        let sub = if let Some(ref b) = opt.blocker {
                            view()
                                .gap(px(1.0))
                                .child(cost_row(&opt.cost, Some(&have), 12.0, 10.5))
                                .child(label(rules::blocker_text(b), 9.5, palette::DANGER))
                        } else {
                            cost_row(&opt.cost, Some(&have), 13.0, 11.0)
                        };
                        let action = opt.action.clone();
                        cards.push(action_card(
                            Glyph::Building(BuildingKind::Outpost),
                            color,
                            "Build Outpost".to_owned(),
                            sub,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        ));
                    }
                    if let Some(up) = ctx.upgrade {
                        let yield_note = if up.mana_per_turn_after > 0 {
                            format!("{}→{}/tile · +{}M", up.yield_before, up.yield_after, up.mana_per_turn_after)
                        } else {
                            format!("{}→{}/tile · {} tiles", up.yield_before, up.yield_after, up.influence_after)
                        };
                        let sub = view()
                            .items_center()
                            .gap(px(1.0))
                            .child(cost_row(&up.cost, Some(&have), 12.0, 10.5))
                            .child(match up.blocker {
                                Some(ref b) => label(rules::blocker_text(b), 9.5, palette::DANGER),
                                None => label(yield_note, 9.5, palette::GO),
                            });
                        let action = up.action.clone();
                        cards.push(action_card(
                            Glyph::Building(up.to),
                            color,
                            format!("Upgrade {}", rules::building_title(up.to)),
                            sub,
                            false,
                            up.available && !busy,
                            up.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        ));
                    }
                    if let Some(rec) = ctx.recruit_villager {
                        let sub = view()
                            .items_center()
                            .gap(px(1.0))
                            .child(cost_row(&rec.cost, Some(&have), 12.0, 10.5))
                            .child(match rec.blocker {
                                Some(ref b) => label(rules::blocker_text(b), 9.5, palette::DANGER),
                                None => label(format!("Upkeep: {}/t", rec.upkeep), 9.5, palette::MUTED),
                            });
                        let spawns = rec.spawn_tiles.clone();
                        cards.push(action_card(
                            Glyph::Unit(UnitKind::Villager),
                            color,
                            "Recruit Villager".to_owned(),
                            sub,
                            false,
                            rec.available && !busy,
                            rec.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                let source = RecruitSource::Settlement(vertex);
                                if spawns.len() == 1 {
                                    app.send(Action::Recruit {
                                        kind: UnitKind::Villager,
                                        source,
                                        tile: spawns[0],
                                    });
                                } else {
                                    app.mode.set(Mode::Recruit(UnitKind::Villager, source));
                                }
                            },
                        ));
                    }
                    if cards.is_empty() {
                        let title = ctx
                            .building
                            .map(|b| rules::building_title(b.kind).to_owned())
                            .unwrap_or_else(|| "Corner".to_owned());
                        cards.push(status_chip(
                            title,
                            "No actions available here".to_owned(),
                            Glyph::Building(BuildingKind::Outpost),
                            color,
                            vertical,
                        ));
                    }
                }
                Inspect::Tile(tile) => {
                    let ctx = g.tile_context(seat, tile);
                    if let Some(rec) = ctx.recruit_option {
                        let kind = rec.kind;
                        let sub = view()
                            .items_center()
                            .gap(px(1.0))
                            .child(cost_row(&rec.cost, Some(&have), 12.0, 10.5))
                            .child(match rec.blocker {
                                Some(ref b) => label(rules::blocker_text(b), 9.5, palette::DANGER),
                                None => label(format!("Upkeep: {}/t", rec.upkeep), 9.5, palette::MUTED),
                            });
                        let spawns = rec.spawn_tiles.clone();
                        cards.push(action_card(
                            Glyph::Unit(kind),
                            color,
                            format!("Recruit {}", unit_chip_title(kind)),
                            sub,
                            false,
                            rec.available && !busy,
                            rec.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                let source = RecruitSource::TileBuilding(tile);
                                if spawns.len() == 1 {
                                    app.send(Action::Recruit { kind, source, tile: spawns[0] });
                                } else {
                                    app.mode.set(Mode::Recruit(kind, source));
                                }
                            },
                        ));
                    }
                    if let Some(rate) = ctx.market_rate {
                        cards.push(action_card(
                            Glyph::TileBuilding(TileBuildingKind::Market),
                            color,
                            format!("Market {rate}:1"),
                            view().child(bold(format!("Sell {}", ctx.resource.name()), 10.0, palette::GO)),
                            false,
                            g.is_active(seat) && !busy,
                            true,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                app.trade_open.set(true);
                            },
                        ));
                    }
                    for opt in ctx.build_options {
                        let Action::BuildTileBuilding { kind, tile: target_tile } = opt.action else { continue };
                        let upkeep = balance::tile_building_upkeep(kind);
                        let upkeep_str = if upkeep.is_empty() {
                            "No upkeep".to_owned()
                        } else {
                            format!("Upkeep: {upkeep}/t")
                        };
                        let sub = view()
                            .items_center()
                            .gap(px(1.0))
                            .child(cost_row(&opt.cost, Some(&have), 12.0, 10.5))
                            .child(match opt.blocker {
                                Some(ref b) => label(rules::blocker_text(b), 9.5, palette::DANGER),
                                None => label(upkeep_str, 9.5, palette::MUTED),
                            });
                        cards.push(action_card(
                            Glyph::TileBuilding(kind),
                            color,
                            rules::tile_building_title(kind).to_owned(),
                            sub,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                app.send(Action::BuildTileBuilding { kind, tile: target_tile });
                            },
                        ));
                    }
                    if cards.is_empty() {
                        let sub = if let Some(tb) = ctx.tile_building {
                            match tb.inactive {
                                Some(r) => format!("Inactive: {}", rules::inactive_label(r)),
                                None => ctx
                                    .tile_building_upkeep
                                    .filter(|u| !u.is_empty())
                                    .map(|u| format!("Active · Upkeep: {u}/t"))
                                    .unwrap_or_else(|| "Active".to_owned()),
                            }
                        } else if ctx.barren {
                            "Neutral structure tile".to_owned()
                        } else {
                            "Build a Town or Castle nearby to develop this tile".to_owned()
                        };
                        cards.push(status_chip(
                            ctx.resource.name().to_owned(),
                            sub,
                            Glyph::TileBuilding(TileBuildingKind::Market),
                            color,
                            vertical,
                        ));
                    }
                }
                Inspect::Edge(edge) => {
                    let ctx = g.edge_context(seat, edge);
                    if let Some(opt) = ctx.build_road {
                        let sub = view()
                            .items_center()
                            .gap(px(1.0))
                            .child(cost_row(&opt.cost, Some(&have), 12.0, 10.5))
                            .child(opt.blocker.as_ref().map(|b| label(rules::blocker_text(b), 9.5, palette::DANGER)));
                        let action = opt.action.clone();
                        cards.push(action_card(
                            Glyph::Road,
                            color,
                            "Build Road".to_owned(),
                            sub,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        ));
                    } else {
                        cards.push(status_chip(
                            "Road".to_owned(),
                            "Connects settlements and production rings".to_owned(),
                            Glyph::Road,
                            color,
                            vertical,
                        ));
                    }
                }
            }

            Some(if vertical {
                view().gap(px(5.0)).child(cards)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(cards)
            })
        })
    }))
}

/// Default compact quick-action bar when nothing is selected: Road, Outpost,
/// and quick-select chips for units that still have meaningful actions.
fn idle_quick_bar(app: AppState, vertical: bool) -> View {
    view().child(dynamic(move || {
        let mode = app.mode.get();
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let have = g.players[seat.index()].resources;
            let color = palette::player(seat);
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
            let road_ok = my_move && !busy && g.has_road_spot(seat);
            let outpost_ok = my_move && !busy && g.has_outpost_spot(seat);

            let mut cards: Vec<View> = Vec::new();
            cards.push(action_card(
                Glyph::Road,
                color,
                "Road".to_owned(),
                cost_row(&balance::ROAD_COST, Some(&have), 12.0, 10.5),
                mode == Mode::Road,
                road_ok,
                false,
                vertical,
                move || {
                    app.inspect.set(None);
                    app.mode.set(if app.mode.get_untracked() == Mode::Road { Mode::Idle } else { Mode::Road });
                },
            ));
            cards.push(action_card(
                Glyph::Building(BuildingKind::Outpost),
                color,
                "Outpost".to_owned(),
                cost_row(&balance::OUTPOST_COST, Some(&have), 12.0, 10.5),
                mode == Mode::Outpost,
                outpost_ok,
                false,
                vertical,
                move || {
                    app.inspect.set(None);
                    app.mode.set(if app.mode.get_untracked() == Mode::Outpost { Mode::Idle } else { Mode::Outpost });
                },
            ));

            if my_move {
                for u in g.units.iter().filter(|u| u.owner == seat) {
                    let Some(ctx) = g.unit_context(seat, u.id) else { continue };
                    if !ctx.has_remaining_actions {
                        continue;
                    }
                    let unit_id = u.id;
                    let tile = u.tile;
                    let sub = if u.kind == UnitKind::Mage {
                        format!("Lv {} · {} AP", u.mage_level, u.ap)
                    } else if u.relics > 0 {
                        format!("{} AP · Relic", u.ap)
                    } else {
                        format!("{} AP · {} HP", u.ap, u.hp)
                    };
                    cards.push(action_card(
                        Glyph::Unit(u.kind),
                        color,
                        unit_chip_title(u.kind).to_owned(),
                        view().child(label(sub, 10.0, palette::GO)),
                        false,
                        !busy,
                        true,
                        vertical,
                        move || {
                            app.inspect.set(None);
                            app.mode.set(Mode::Unit(unit_id));
                            app.look_at(Some(tile));
                        },
                    ));
                }
            }

            if cards.len() == 2 && my_move {
                cards.push(status_chip(
                    "Tap the board".to_owned(),
                    "Select a settlement or tile to develop & recruit".to_owned(),
                    Glyph::Building(BuildingKind::Town),
                    color,
                    vertical,
                ));
            }

            Some(if vertical {
                view().gap(px(5.0)).child(cards)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(cards)
            })
        })
    }))
}

fn selected_unit_id(mode: Mode) -> Option<UnitId> {
    match mode {
        Mode::Unit(id) | Mode::MageSpell(id, _) => Some(id),
        _ => None,
    }
}

fn selected_unit_header(app: AppState, unit_id: UnitId) -> String {
    app.view
        .with(|v| {
            let g = v.as_ref()?.game.as_ref()?;
            let u = g.unit(unit_id)?;
            Some(if u.kind == UnitKind::Mage {
                format!("Mage Lv {}", u.mage_level)
            } else {
                rules::unit_title(u.kind).to_owned()
            })
        })
        .unwrap_or_else(|| "Unit".to_owned())
}

fn tray(app: AppState, side: DockSide) -> impl IntoElement {
    let vertical = side.is_side();
    let content = move || {
        if let Some(confirm) = inline_confirm_bar(app, vertical) {
            return Some(confirm);
        }
        let mode = app.mode.get();
        if let Mode::Recruit(kind, _) = mode {
            let back = back_button(format!("Recruit {}", unit_chip_title(kind)), vertical, move || {
                app.mode.set(Mode::Idle);
            });
            let hint = status_chip(
                format!("Recruit {}", rules::unit_title(kind)),
                "Tap a glowing tile on the board".to_owned(),
                Glyph::Unit(kind),
                palette::GOLD,
                vertical,
            );
            return Some(if vertical {
                view().gap(px(5.0)).child(back).child(hint)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(back).child(hint)
            });
        }
        if let Some(uid) = selected_unit_id(mode) {
            let title = selected_unit_header(app, uid);
            let back = back_button(title, vertical, move || {
                app.mode.set(Mode::Idle);
                app.look_at(None);
            });
            let actions = contextual_unit_actions(app, uid, vertical);
            return Some(if vertical {
                view().gap(px(5.0)).child(back).child(actions)
            } else {
                view()
                    .flex_row()
                    .items_stretch()
                    .gap(px(6.0))
                    .child(back)
                    .child(scroll().flex_1().min_w(px(0.0)).horizontal().child(actions))
            });
        }
        if let Some(inspect) = app.inspect.get() {
            let title = match inspect {
                Inspect::Vertex(_) => "Settlement".to_owned(),
                Inspect::Tile(_) => "Tile".to_owned(),
                Inspect::Edge(_) => "Road".to_owned(),
            };
            let back = back_button(title, vertical, move || {
                app.inspect.set(None);
                app.look_at(None);
            });
            let actions = contextual_inspect_actions(app, inspect, vertical);
            return Some(if vertical {
                view().gap(px(5.0)).child(back).child(actions)
            } else {
                view()
                    .flex_row()
                    .items_stretch()
                    .gap(px(6.0))
                    .child(back)
                    .child(scroll().flex_1().min_w(px(0.0)).horizontal().child(actions))
            });
        }
        let idle = idle_quick_bar(app, vertical);
        Some(if vertical {
            idle
        } else {
            view()
                .flex_row()
                .flex_1()
                .min_w(px(0.0))
                .child(scroll().flex_1().min_w(px(0.0)).horizontal().child(idle))
        })
    };

    if vertical {
        let view_h = signal(0.0_f32);
        let content_h = signal(0.0_f32);
        let overflows = computed(move || {
            let (vh, ch) = (view_h.get(), content_h.get());
            vh > 0.0 && ch > vh + 0.5
        });
        view()
            .flex_1()
            .min_h(px(0.0))
            .child(
                scroll()
                    .flex_1()
                    .min_h(px(0.0))
                    .scrollable(overflows)
                    .bounces(overflows)
                    .scrollbar(overflows)
                    .on_layout(move |f: &Bounds<Points>| {
                        let h = f.size.height.0;
                        if (view_h.get_untracked() - h).abs() >= 0.5 {
                            view_h.set(h);
                        }
                    })
                    .child(
                        view()
                            .on_layout(move |f: &Bounds<Points>| {
                                let h = f.size.height.0;
                                if (content_h.get_untracked() - h).abs() >= 0.5 {
                                    content_h.set(h);
                                }
                            })
                            .child(dynamic(content)),
                    ),
            )
            .into_element()
    } else {
        view().child(dynamic(content)).into_element()
    }
}

/// The main button: End turn (with accurate readiness coloring from
/// `hud_summary.has_meaningful_actions`) or whose turn it is.
fn primary(app: AppState, compact: bool) -> impl IntoElement {
    let inner = dynamic(move || {
        let busy = app.busy.get();
        let settled = app.settled.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let replaying = matches!(g.phase, Phase::Playing) && g.current == seat && !settled;
            let playing = if replaying {
                let active = g.active_players();
                active
                    .iter()
                    .position(|&p| p == seat)
                    .map(|i| active[(i + active.len() - 1) % active.len()])
                    .unwrap_or(g.current)
            } else {
                g.current
            };
            let current = rules::player_name(&mv.players, playing);
            Some(match g.phase {
                Phase::Playing if g.current == seat && !replaying => {
                    let has_more = g.hud_summary(seat).has_meaningful_actions;
                    let fill = if has_more { 0x4d6b57 } else { palette::GO };
                    big_button(fill, !busy, compact, move || {
                        app.mode.set(Mode::Idle);
                        app.inspect.set(None);
                        app.trade_open.set(false);
                        app.economy_open.set(false);
                        app.send(Action::EndTurn)
                    })
                    .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::EndTurn))
                    .element_ref(&app.anchors.get(Anchor::EndTurn))
                    .child(nudge::ring(app, Anchor::EndTurn))
                    .child(bold("End turn", if compact { 16.0 } else { 18.0 }, 0xffffff))
                }
                Phase::Setup { .. } if g.current == seat => big_button(0xfff0c2, false, compact, || {})
                    .border_2()
                    .border_color(hex(palette::GOLD))
                    .child(bold("Your move: tap the board", if compact { 13.5 } else { 16.0 }, palette::INK)),
                Phase::Playing | Phase::Setup { .. } => big_button(0x3d4750, false, compact, || {}).child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            view()
                                .size(px(12.0))
                                .rounded(px(6.0))
                                .bg(hex(palette::player(playing)))
                                .border_1()
                                .border_color(hex(0xffffff)),
                        )
                        .child(
                            bold(format!("{current} is playing…"), if compact { 13.5 } else { 16.0 }, 0xffffff)
                                .number_of_lines(1),
                        ),
                ),
                Phase::Finished { .. } => return None,
            })
        })
    });
    if compact { view().child(inner) } else { view().flex_1().child(inner) }
}

pub(crate) fn undo_shown(app: AppState) -> bool {
    let can = app.view.with(|v| {
        v.as_ref().is_some_and(|v| {
            v.can_undo
                && v.game
                    .as_ref()
                    .is_some_and(|g| g.is_active(v.seat) && matches!(g.phase, Phase::Playing))
        })
    });
    can && !app.busy.get()
}

fn undo_button(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if !undo_shown(app) {
            return None;
        }
        let hud = app.hud.get();
        let side = app.dock_side.get();
        let side_w = if hud.side_w > 0.0 { hud.side_w } else { side_dock_width(window().width.0) };
        let narrow_map = window().width.0 - side_w < 380.0;
        let side_bottom = if narrow_map { hud.strip + 6.0 } else { 0.0 };
        let btn = pill("Undo", palette::PAPER, palette::INK, true, move || app.undo()).shadow_md();
        Some(match side {
            DockSide::Bottom => view()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(hud.strip + hud.dock + 6.0))
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    view()
                        .w_full()
                        .max_w(px(MENU_WIDTH))
                        .px(px(8.0))
                        .items_end()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(btn),
                ),
            DockSide::Right => view()
                .absolute()
                .right(px(side_w + 8.0))
                .bottom(px(side_bottom))
                .pb_safe_area_plus(px(10.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(btn),
            DockSide::Left => view()
                .absolute()
                .right(px(8.0))
                .bottom(px(side_bottom))
                .pb_safe_area_plus(px(10.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(btn),
        })
    })
}

fn big_button(fill: u32, enabled: bool, compact: bool, on: impl Fn() + 'static) -> View {
    let h = if compact { 46.0 } else { 52.0 };
    let v = view().h(px(h)).rounded(px(h / 2.0)).items_center().justify_center().bg(hex(fill)).shadow_md();
    if enabled { v.active(|s| s.opacity(0.8).scale(0.97)).on_press(on) } else { v }
}

fn toast_banner(app: AppState) -> impl IntoElement {
    dynamic(move || {
        app.toast.get().map(|t| {
            view()
                .self_center()
                .px(px(14.0))
                .py(px(8.0))
                .rounded(px(16.0))
                .bg(hexa(0x3a1f1c, 0.92))
                .bind_motion(&motion().entering(MotionPreset::FadeInUp))
                .child(bold(t, 13.0, 0xffffff))
        })
    })
}

fn side_popups(app: AppState, side: DockSide) -> impl IntoElement {
    let right_side = side == DockSide::Right;
    let width = move || {
        let hud = app.hud.get();
        let side_w = if hud.side_w > 0.0 { hud.side_w } else { side_dock_width(window().width.0) };
        px((window().width.0 - side_w - 16.0).clamp(180.0, MENU_WIDTH))
    };
    let offset = move || {
        let hud = app.hud.get();
        let side_w = if hud.side_w > 0.0 { hud.side_w } else { side_dock_width(window().width.0) };
        px(side_w + 8.0)
    };
    let above_strip = move || {
        let strip = app.hud.get().strip;
        px(if strip > 0.0 { strip + 6.0 } else { 0.0 })
    };
    let host = view()
        .absolute()
        .bottom(above_strip)
        .pb_safe_area_plus(px(8.0))
        .w(width)
        .gap(px(6.0))
        .pointer_events(PointerEvents::BoxNone);
    let host = if right_side { host.right(offset) } else { host.left(offset) };
    host.child(toast_banner(app)).child(trade::trade_composer(app)).child(reaction_picker(app, side))
}

fn side_action_bar(app: AppState, side: DockSide) -> impl IntoElement {
    let is_right = side == DockSide::Right;
    let side_w = move || {
        let measured = app.hud.get().side_w;
        if measured > 0.0 { measured } else { side_dock_width(window().width.0) }
    };
    let left_inset = move || px(if is_right { 0.0 } else { side_w() });
    let right_inset = move || px(if is_right { side_w() } else { 0.0 });
    let bar_w = move || {
        let rem = (window().width.0 - side_w()).max(0.0);
        let clear = if rem >= 380.0 { 216.0 } else { 16.0 };
        px((rem - clear).clamp(160.0, MENU_WIDTH))
    };
    view()
        .absolute()
        .bottom(px(0.0))
        .left(left_inset)
        .right(right_inset)
        .pb_safe_area_plus(px(8.0))
        .items_center()
        .pointer_events(PointerEvents::BoxNone)
        .child(view().w(bar_w).pointer_events(PointerEvents::BoxNone).child(action_bar(app, side)))
}

fn bottom(app: AppState) -> impl IntoElement {
    let active = computed(move || {
        !app.is_spectating()
            && app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.is_active(v.seat)))).unwrap_or(false)
    });
    let dock = dynamic(move || {
        if app.is_spectating() {
            let (title, can_next, is_host) = app.view.with(|v| {
                let Some(mv) = v.as_ref() else {
                    return ("Spectating".to_owned(), false, false);
                };
                let out = mv.game.as_ref().is_some_and(|g| g.is_inactive_player(mv.seat));
                let Some(tv) = mv.tournament.as_ref() else {
                    return (
                        if out { "Eliminated · Spectating".to_owned() } else { "Spectating".to_owned() },
                        false,
                        false,
                    );
                };
                let pod_label = tv
                    .watching_pod
                    .and_then(|id| tv.rounds.iter().flat_map(|r| &r.pods).find(|p| p.id == id))
                    .map(|p| p.label.clone())
                    .unwrap_or_else(|| "Map".to_owned());
                let title = if out && !tv.spectating {
                    format!("Out · {pod_label}")
                } else {
                    format!("Spectating · {pod_label}")
                };
                (title, tv.can_start_next_round, tv.my_seat == tv.host)
            });
            let side_border = move || px(if window().width.0 > MENU_WIDTH { 2.0 } else { 0.0 });
            let busy = app.busy.get();
            return Some(
                view()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .bottom(px(0.0))
                    .items_center()
                    .pointer_events(PointerEvents::BoxNone)
                    .child(
                        view()
                            .w_full()
                            .max_w(px(MENU_WIDTH))
                            .pointer_events(PointerEvents::BoxNone)
                            .child(toast_banner(app))
                            .child(action_bar(app, DockSide::Bottom))
                            .child(
                                view()
                                    .bg_linear(deg(180.0))
                                    .gradient_from(hex(0xfbf6ea))
                                    .gradient_to(hex(0xe9dfc6))
                                    .border_t(px(2.0))
                                    .border_l(side_border)
                                    .border_r(side_border)
                                    .border_color(hex(palette::GOLD))
                                    .shadow_lg()
                                    .px(px(12.0))
                                    .pt(px(10.0))
                                    .pb_safe_area_plus(px(10.0))
                                    .gap(px(8.0))
                                    .on_layout(move |f: &Bounds<Points>| update_hud(app, |h| h.dock = f.size.height.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(bold(title, 14.0, palette::INK).flex_1())
                                            .child(app.is_tournament().then(|| {
                                                pill("Bracket", palette::GO, 0xffffff, true, move || {
                                                    app.open_bracket()
                                                })
                                            }))
                                            .child(menu_button(app, false)),
                                    )
                                    .child((can_next && is_host).then(|| {
                                        pill("Start next round", palette::GO, 0xffffff, !busy, move || {
                                            app.next_round()
                                        })
                                    })),
                            ),
                    ),
            );
        }
        let side = app.dock_side.get();
        let border_col = move || hex(if active.get() { palette::GOLD } else { 0xcbbf9f });
        match side {
            DockSide::Bottom => {
                let side_border = move || px(if window().width.0 > MENU_WIDTH { 2.0 } else { 0.0 });
                Some(
                    view()
                        .absolute()
                        .left(px(0.0))
                        .right(px(0.0))
                        .bottom(px(0.0))
                        .items_center()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(
                            view()
                                .w_full()
                                .max_w(px(MENU_WIDTH))
                                .gap(px(6.0))
                                .pointer_events(PointerEvents::BoxNone)
                                .on_layout(move |_: &Bounds<Points>| nudge::measure_all(app))
                                .child(toast_banner(app))
                                .child(
                                    view()
                                        .px(px(8.0))
                                        .gap(px(6.0))
                                        .pointer_events(PointerEvents::BoxNone)
                                        .child(trade::trade_composer(app)),
                                )
                                .child(reaction_picker(app, side))
                                .child(
                                    view().pointer_events(PointerEvents::BoxNone).child(action_bar(app, side)).child(
                                        view()
                                            .bg_linear(deg(180.0))
                                            .gradient_from(hex(0xfbf6ea))
                                            .gradient_to(hex(0xe9dfc6))
                                            .border_t(px(2.0))
                                            .border_l(side_border)
                                            .border_r(side_border)
                                            .border_color(border_col)
                                            .shadow_lg()
                                            .px(px(8.0))
                                            .pt(px(8.0))
                                            .pb_safe_area_plus(px(8.0))
                                            .gap(px(7.0))
                                            .on_layout(move |f: &Bounds<Points>| {
                                                update_hud(app, |h| h.dock = f.size.height.0);
                                                nudge::measure_all(app);
                                            })
                                            .child(inventory(app, side))
                                            .child(tray(app, side))
                                            .child(
                                                view()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(reaction_button(app, false))
                                                    .child(primary(app, false))
                                                    .child(menu_button(app, false)),
                                            ),
                                    ),
                                ),
                        ),
                )
            }
            DockSide::Left | DockSide::Right => {
                let is_right = side == DockSide::Right;
                let edge_dragged = Rc::new(Cell::new(false));
                let edge_grip = view()
                    .absolute()
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(px(14.0))
                    .items_center()
                    .justify_center()
                    .on_touch(dock_drag_handler(app, edge_dragged))
                    .child(view().w(px(4.0)).h(px(42.0)).rounded(px(2.0)).bg(hexa(palette::INK, 0.25)));
                let edge_grip = if is_right { edge_grip.left(px(0.0)) } else { edge_grip.right(px(0.0)) };
                let panel = view()
                    .absolute()
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(move || px(side_dock_width(window().width.0)))
                    .bg_linear(deg(180.0))
                    .gradient_from(hex(0xfbf6ea))
                    .gradient_to(hex(0xe9dfc6))
                    .border_color(border_col)
                    .shadow_lg()
                    .pt_safe_area_plus(px(8.0))
                    .pb_safe_area_plus(px(8.0))
                    .pl(px(if is_right { 14.0 } else { 8.0 }))
                    .pr(px(if is_right { 8.0 } else { 14.0 }))
                    .gap(px(7.0))
                    .on_layout(move |f: &Bounds<Points>| {
                        update_hud(app, |h| h.side_w = f.size.width.0);
                        nudge::measure_all(app);
                    })
                    .child(inventory(app, side))
                    .child(tray(app, side))
                    .child(
                        view()
                            .gap(px(6.0))
                            .child(primary(app, true))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(reaction_button(app, true))
                                    .child(menu_button(app, true)),
                            ),
                    )
                    .child(edge_grip);
                let panel = if is_right {
                    panel.right(px(0.0)).border_l(px(2.0))
                } else {
                    panel.left(px(0.0)).border_r(px(2.0))
                };
                Some(
                    view()
                        .absolute()
                        .inset_0()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(side_action_bar(app, side))
                        .child(side_popups(app, side))
                        .child(panel),
                )
            }
        }
    });
    view().absolute().inset_0().pointer_events(PointerEvents::BoxNone).child(dock).child(nudge::layer(app))
}

fn dock_snap_preview(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let target = app.dock_drag.get()?;
        let zone = |side: DockSide| {
            let active = target == side;
            let fill = if active { hexa(palette::GOLD, 0.28) } else { hexa(0xffffff, 0.08) };
            let stroke = if active { hex(palette::GOLD) } else { hexa(0xffffff, 0.3) };
            let badge = active.then(|| {
                view().px(px(14.0)).py(px(7.0)).rounded(px(18.0)).bg(hex(palette::GOLD)).shadow_md().child(bold(
                    format!("Dock {}", side.label()),
                    14.0,
                    palette::INK,
                ))
            });
            let v = view()
                .absolute()
                .items_center()
                .justify_center()
                .rounded(px(16.0))
                .bg(fill)
                .border_2()
                .border_color(stroke)
                .child(badge);
            match side {
                DockSide::Bottom => v.bottom(px(8.0)).left(px(8.0)).right(px(8.0)).h(px(120.0)),
                DockSide::Left => {
                    v.top(px(8.0)).bottom(px(8.0)).left(px(8.0)).w(move || px(side_dock_width(window().width.0) - 16.0))
                }
                DockSide::Right => v
                    .top(px(8.0))
                    .bottom(px(8.0))
                    .right(px(8.0))
                    .w(move || px(side_dock_width(window().width.0) - 16.0)),
            }
        };
        Some(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .child(zone(DockSide::Bottom))
                .child(zone(DockSide::Left))
                .child(zone(DockSide::Right)),
        )
    })
}

fn recenter_button(app: AppState) -> impl IntoElement {
    let state = computed(move || {
        app.focus.with(Option::is_some).then(|| {
            let hud = app.hud.get();
            let side = app.dock_side.get();
            let side_w = if hud.side_w > 0.0 { hud.side_w } else { side_dock_width(window().width.0) };
            (side, hud.strip + hud.dock + 6.0, side_w, hud.strip)
        })
    });
    dynamic(move || {
        let (side, above, side_w, strip) = state.get()?;
        let narrow_map = window().width.0 - side_w < 380.0;
        let side_bottom = if narrow_map { strip + 6.0 } else { 0.0 };
        let btn = pill("Recenter", palette::PAPER, palette::INK, true, move || app.look_at(None)).shadow_md();
        Some(match side {
            DockSide::Bottom => view()
                .absolute()
                .left(px(0.0))
                .right(px(0.0))
                .bottom(px(above))
                .items_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(
                    view()
                        .w_full()
                        .max_w(px(MENU_WIDTH))
                        .px(px(8.0))
                        .items_start()
                        .pointer_events(PointerEvents::BoxNone)
                        .child(btn),
                ),
            DockSide::Left => view()
                .absolute()
                .left(px(side_w + 8.0))
                .bottom(px(side_bottom))
                .pb_safe_area_plus(px(10.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(btn),
            DockSide::Right => view()
                .absolute()
                .left(px(8.0))
                .bottom(px(side_bottom))
                .pb_safe_area_plus(px(10.0))
                .pointer_events(PointerEvents::BoxNone)
                .child(btn),
        })
    })
}

fn menu_button(app: AppState, wide: bool) -> View {
    let s = if wide { 22.0_f32 } else { 28.0_f32 };
    let gear = canvas(move || {
        let c = s / 2.0;
        let (outer, inner) = (s * 0.48, s * 0.36);
        let mut p = Painter::new().begin_path();
        for k in 0..8 {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            let at = |r: f32, a: f32| (c + r * a.cos(), c + r * a.sin());
            let pts = [at(inner, a - 0.36), at(outer, a - 0.2), at(outer, a + 0.2), at(inner, a + 0.36)];
            for (i, (x, y)) in pts.into_iter().enumerate() {
                p = if k == 0 && i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
            }
        }
        p.close_path()
            .fill_color(hex(palette::INK))
            .fill()
            .begin_path()
            .arc(c, c, s * 0.15, 0.0, std::f32::consts::TAU)
            .fill_color(hex(0xfffdf6))
            .fill()
    })
    .size(px(s));
    if wide {
        compact_button(move || app.menu.set(Menu::Open)).child(gear).child(bold("Menu", 13.0, palette::INK))
    } else {
        round_button(move || app.menu.set(Menu::Open)).child(gear)
    }
}

fn compact_button(on: impl Fn() + 'static) -> View {
    view()
        .flex_1()
        .flex_row()
        .h(px(40.0))
        .gap(px(5.0))
        .rounded(px(20.0))
        .items_center()
        .justify_center()
        .bg(hex(0xfffdf6))
        .border_2()
        .border_color(hex(palette::PAPER_DIM))
        .shadow_md()
        .active(|s| s.opacity(0.7).scale(0.95))
        .on_press(on)
}

fn round_button(on: impl Fn() + 'static) -> View {
    view()
        .size(px(52.0))
        .rounded(px(26.0))
        .items_center()
        .justify_center()
        .bg(hex(0xfffdf6))
        .border_2()
        .border_color(hex(palette::PAPER_DIM))
        .shadow_md()
        .active(|s| s.opacity(0.7).scale(0.94))
        .on_press(on)
}

fn reaction_button(app: AppState, wide: bool) -> View {
    if wide {
        compact_button(move || app.reactions_open.update(|o| *o = !*o))
            .child(text(Reaction::Wave.emoji()).text_size(px(19.0)))
            .child(bold("React", 13.0, palette::INK))
    } else {
        round_button(move || app.reactions_open.update(|o| *o = !*o))
            .child(text(Reaction::Wave.emoji()).text_size(px(24.0)))
    }
}

fn reaction_picker(app: AppState, side: DockSide) -> impl IntoElement {
    const CHOICE: f32 = 44.0;
    const GAP: f32 = 2.0;
    dynamic(move || {
        if !app.reactions_open.get() {
            return None;
        }
        let row = |reactions: &[Reaction]| {
            let choices: Vec<View> = reactions
                .iter()
                .map(|&r| {
                    view()
                        .size(px(CHOICE))
                        .rounded(px(CHOICE / 2.0))
                        .items_center()
                        .justify_center()
                        .active(|s| s.opacity(0.6).scale(0.9))
                        .on_press(move || app.react(r))
                        .child(text(r.emoji()).text_size(px(26.0)))
                })
                .collect();
            view().flex_row().gap(px(GAP)).child(choices)
        };
        let (top, bottom) = Reaction::ALL.split_at(Reaction::ALL.len().div_ceil(2));
        let p = panel()
            .items_start()
            .p(px(4.0))
            .gap(px(GAP))
            .rounded(px(26.0))
            .bind_motion(&motion().entering(MotionPreset::FadeInUp))
            .child(row(top))
            .child(row(bottom).ml(px((CHOICE + GAP) / 2.0)));
        Some(match side {
            DockSide::Right => p.self_end(),
            DockSide::Left => p.self_start(),
            DockSide::Bottom => p.self_start().ml(px(8.0)),
        })
    })
}

fn reaction_bubbles(app: AppState, seat: impl Fn() -> Option<PlayerId> + 'static) -> impl IntoElement {
    let theirs = computed(move || {
        let seat = seat();
        app.reactions_shown.with(|s| s.iter().filter(|r| Some(r.seat) == seat).copied().collect::<Vec<_>>())
    });
    let bubbles = each(
        theirs,
        |r: &SentReaction| r.seq,
        move |r, _| {
            let r = r.get_untracked();
            let emoji =
                text(r.reaction.emoji()).text_size(px(26.0)).bind_motion(&motion().entering(MotionPreset::Tada));
            let tail = view()
                .absolute()
                .top(px(-5.0))
                .left(px(0.0))
                .right(px(0.0))
                .items_center()
                .child(view().size(px(12.0)).bg(hex(palette::PAPER)).rotate(deg(45.0)));
            view()
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(18.0))
                .bg(hex(palette::PAPER))
                .shadow_lg()
                .bind_motion(&motion().entering(MotionPreset::PopIn))
                .child(tail)
                .child(emoji)
        },
    );
    view()
        .absolute()
        .top(px(48.0))
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .pointer_events(PointerEvents::None)
        .child(bubbles)
}

fn turn_glow(app: AppState) -> impl IntoElement {
    let mine = computed(move || {
        !app.is_spectating()
            && app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.is_active(v.seat)))).unwrap_or(false)
    });
    dynamic(move || {
        mine.get().then(|| {
            view()
                .absolute()
                .inset_0()
                .border(px(5.0))
                .border_color(hexa(palette::GOLD, 0.9))
                .pointer_events(PointerEvents::None)
                .bind_motion(&motion().entering(MotionPreset::Glow))
        })
    })
}

/// The game screen: the board, the turn frame, the compact board-first HUD, and
/// on-demand overlays (no blocking confirmation modals or mandatory turn briefings).
pub fn game_screen(app: AppState) -> impl IntoElement {
    effect(move || {
        if lifecycle() != nsh_core::platform::Lifecycle::Background {
            untracked(move || app.resume_clock());
        }
    });
    effect(move || {
        let on = app.music_on.get() && lifecycle() != nsh_core::platform::Lifecycle::Background;
        untracked(move || app.play_music(on));
    });
    cleanup(move || app.play_music(false));
    // Leave a selection only when the unit no longer has meaningful actions (or turn ended).
    effect(move || {
        let mode = untracked(move || app.mode.get());
        let (stale, inactive) = app.view.with(|v| {
            let Some(view_) = v.as_ref() else { return (false, false) };
            let Some(g) = view_.game.as_ref() else { return (false, false) };
            let stale = match mode {
                Mode::Unit(u) | Mode::MageSpell(u, _) | Mode::ConfirmAttack(u, _) | Mode::ConfirmWardMove(u, _) => {
                    g.unit_context(view_.seat, u).is_none_or(|ctx| !ctx.has_remaining_actions)
                }
                Mode::Idle => false,
                _ => !g.is_active(view_.seat),
            };
            (stale, !g.is_active(view_.seat))
        });
        if stale {
            app.mode.set(Mode::Idle);
        }
        if inactive {
            app.mage_upgrade.set(None);
        }
    });
    view()
        .flex_1()
        .bg(hex(palette::TABLE))
        .child(board::board_view(app))
        .child(turn_glow(app))
        .child(top(app))
        .child(recenter_button(app))
        .child(undo_button(app))
        .child(trade::trade_offer(app))
        .child(bottom(app))
        .child(dock_snap_preview(app))
        .child(sheets::winner(app))
        .child(fx::fx_layer(app))
        .child(sheets::economy_breakdown(app))
        .child(sheets::spellbook(app))
        .child(sheets::mage_upgrade(app))
        .child(sheets::menu(app))
        .child(sheets::ended(app))
}
