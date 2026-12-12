//! Everything over the board: players and dice at the top, the dock with
//! the inventory, the build tray and the turn button at the bottom, history
//! and reactions. Trading lives in [`crate::trade`] and modal sheets in
//! [`crate::sheets`].

use std::cell::Cell;
use std::rc::Rc;

use kings_cove_engine::{
    Action, Blockade, BuildingKind, Event, Game, Phase, PlayerId, Resource, Resources, SetupPlacing, Spell,
    TileBuildingKind, UnitKind, balance,
};
use kings_cove_protocol::{Reaction, SentReaction};
use nsh_core::{LayoutCurve, LayoutTransition, TouchPhase, element::TouchEvent, prelude::*};

use crate::{
    art::{self, Glyph},
    board, fx,
    nudge::{self, Anchor},
    palette::{self, hex, hexa},
    rules::{self, Item},
    sheets,
    sound::{self, Cue},
    state::{AppState, DockSide, Hud, Inspect, Menu, Mode, TrayCategory, now_ms},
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

/// Sidebar width for a viewport `w` points wide: roomy on tablets/desktops,
/// compact enough to still leave room for the board on narrower screens.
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

/// A drop of mana: full when a spell can be cast, hollow while it refills.
fn mana_icon(s: f32, full: bool) -> impl IntoElement {
    canvas(move || art::mana_drop(Painter::new(), (s / 2.0, s / 2.0), s * 0.92, if full { 1.0 } else { 0.0 }, 0.0, 1.0))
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
            format!("{} collected {amount} {}", n(*player), resource.name())
        }
        Event::ProductionBlocked { .. } => "A bandit blocked production".to_owned(),
        Event::BuiltRoad { player, .. } => format!("{} built a road", n(*player)),
        Event::Built { player, kind, .. } => {
            format!("{} placed {} {}", n(*player), article(*kind), kind.name())
        }
        Event::Upgraded { player, to, .. } => format!("{} upgraded to a {}", n(*player), to.name()),
        Event::TileBuildingBuilt { player, kind, .. } => format!("{} built a {}", n(*player), kind.name()),
        Event::CardBought { player } => format!("{} bought a villager token", n(*player)),
        Event::Deployed { player, kind, .. } => format!("{} deployed a {}", n(*player), kind.name()),
        Event::UnitConverted { player, to, .. } => format!("{} trained a {}", n(*player), to.name()),
        Event::TowerGarrisoned { player, .. } => format!("{} garrisoned a defense tower", n(*player)),
        Event::TowerFired { player, damage, .. } => format!("{}'s defense tower fired ({damage} dmg)", n(*player)),
        Event::MageUpgraded { player, branch, level, .. } => {
            format!("{} upgraded a mage to {} Lv {level}", n(*player), branch.name())
        }
        Event::Summoned { player, kind, .. } => format!("{}'s mage summoned a {}", n(*player), kind.name()),
        Event::SummonDismissed { .. } => return None,
        Event::UnitMoved { player, .. } => format!("{} moved a unit", n(*player)),
        Event::UnitAttacked { attacker, damage, .. } => format!("{} attacked ({damage} dmg)", n(*attacker)),
        Event::UnitDamaged { .. } | Event::RobberDamaged { .. } => return None,
        Event::UnitDied { player, kind, .. } => format!("{}'s {} fell", n(*player), kind.name()),
        Event::RobberKilled { by, .. } => format!("{} defeated a bandit", n(*by)),
        Event::BuildingDamaged { owner, kind, hp_left, .. } => {
            format!("{}'s {} took damage ({hp_left} HP left)", n(*owner), kind.name())
        }
        Event::BuildingDestroyed { attacker, owner, kind, conquest_vp, .. } => {
            let bonus = if *conquest_vp > 0 { format!(" (+{conquest_vp} VP)") } else { String::new() };
            format!("{} destroyed {}'s {}{bonus}", n(*attacker), n(*owner), kind.name())
        }
        Event::RoadDamaged { .. } => return None,
        Event::RoadDestroyed { attacker, owner, .. } => format!("{} destroyed {}'s road", n(*attacker), n(*owner)),
        Event::RoadCollapsed { owner, .. } => format!("{}'s cut-off road collapsed", n(*owner)),
        Event::TileBuildingDamaged { .. } => return None,
        Event::TileBuildingDestroyed { attacker, owner, kind, .. } => {
            format!("{} destroyed {}'s {}", n(*attacker), n(*owner), kind.name())
        }
        Event::SettlementRaided { attacker, defender, stolen, .. } => {
            format!("{} raided {} for {stolen}", n(*attacker), n(*defender))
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
        Event::RingPaid { player, resource, amount, .. } => {
            format!("{} collected {amount} {} from a ringed tile", n(*player), resource.name())
        }
        Event::TradeProposed { from, to, give, want } => {
            format!("{} offers {give} for {want}{}", n(*from), to.map(|p| format!(" to {}", n(p))).unwrap_or_default())
        }
        Event::TradeCancelled { from } => format!("{} withdrew the offer", n(*from)),
        Event::TradeDeclined { player } => format!("{} declined", n(*player)),
        Event::Traded { from, to, give, want } => {
            format!("{} traded {give} to {} for {want}", n(*from), n(*to))
        }
        Event::TradeAccepted { player } => format!("{} accepts", n(*player)),
        Event::TradeCountered { player, give, want } => {
            format!("{} counters: gives {want} for {give}", n(*player))
        }
        Event::MarketOpened { hot, warm, .. } => format!(
            "Market: {} sells {} for 1, {} {} for 1",
            hot.name(),
            balance::MARKET_HOT_RATE,
            warm.name(),
            balance::MARKET_WARM_RATE
        ),
        Event::BankTraded { player, give, get, rate } => {
            format!("{} traded {rate} {} to the bank for 1 {}", n(*player), give.name(), get.name())
        }
        Event::RoundEnded { .. } => return None,
        Event::PlayerForfeited { player } => format!("{} forfeited", n(*player)),
        Event::Won { player, points } => format!("{} wins with {points} points!", n(*player)),
    })
}

fn article(kind: BuildingKind) -> &'static str {
    if kind == BuildingKind::Outpost { "an" } else { "a" }
}

// ----- Top -----

/// A player's avatar: their initial on their color, ringed in gold while it
/// is their turn.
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

/// A player waiting for their turn, as the queue shows them.
#[derive(Clone, PartialEq)]
struct Waiting {
    id: PlayerId,
    name: String,
    points: u32,
}

/// Beside the active player's chip along the top: the players whose turns
/// come next, in order, each avatar over their points on a dark translucent
/// card. As the turn passes they shift left, and the player who just went
/// joins the end.
fn turn_queue(app: AppState) -> impl IntoElement {
    let queue = computed(move || {
        app.view.with(|v| {
            let Some(g) = v.as_ref().and_then(|v| v.game.as_ref()) else { return Vec::new() };
            let n = g.players.len();
            (1..n)
                .map(|k| &g.players[(g.current.index() + k) % n])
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

/// A player's chip: color and initial, name, and their points, resources,
/// knight tokens and mana.
fn player_chip(g: &Game, p: &kings_cove_engine::Player, me: bool, active: bool) -> View {
    let cards = p.cards.villagers;
    let color = palette::player(p.id);
    let stats = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(star_icon(12.0))
        .child(bold(g.points(p.id).to_string(), 11.0, palette::INK))
        .child(view().w(px(3.0)))
        .child(cards_icon(12.0))
        .child(bold(p.resources.total().to_string(), 11.0, palette::MUTED))
        .child((cards > 0).then(|| {
            view()
                .flex_row()
                .items_center()
                .child(view().w(px(3.0)))
                .child(glyph_icon(Glyph::Unit(UnitKind::Villager), color, 12.0, 12.0))
                .child(bold(cards.to_string(), 11.0, palette::MUTED))
        }))
        .child((p.xp > 0).then(|| {
            view()
                .flex_row()
                .items_center()
                .child(view().w(px(3.0)))
                .child(bold(format!("{}xp", p.xp), 10.5, 0x6b3fa0))
        }))
        .child({
            let wait = p.mana_ready_round.saturating_sub(g.round);
            view()
                .flex_row()
                .items_center()
                .child(view().w(px(3.0)))
                .child(mana_icon(12.0, wait == 0))
                .child((wait > 0).then(|| bold(wait.to_string(), 11.0, palette::MUTED)))
        });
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
                        format!(
                            "{}{}{}",
                            p.name,
                            if me { " (you)" } else { "" },
                            if p.forfeited { " · out" } else { "" }
                        ),
                        11.5,
                        if p.forfeited { palette::MUTED } else { palette::INK },
                    )
                    .number_of_lines(1)
                    .max_w(px(88.0)),
                )
                .child(stats),
        );
    if active { chip.shadow_lg() } else { chip }
}

/// The active player's chip; tapping it drops everyone's below it.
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
        // Out of the column's flow, so opening it moves nothing else; made
        // once per opening, so it slides in only then.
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
        Phase::Finished { winner } => format!("{} wins!", rules::player_name(names, winner)),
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
            Mode::Outpost => "Tap a spot on your roads for an outpost".to_owned(),
            Mode::UpgradeTown => "Tap an outpost to make it a town".to_owned(),
            Mode::UpgradeCity => "Tap a town to make it a castle".to_owned(),
            Mode::TileBuilding(kind) => format!("Tap a glowing tile for your {}", kind.name()),
            Mode::Deploy => "Tap a tile beside your town or castle for the villager".to_owned(),
            Mode::Cast(spell, first) => rules::spell_hint(spell, first.is_some()),
            Mode::MageSpell(_, spell) => rules::spell_hint(spell, false),
            Mode::Unit(u) => match g.unit(u) {
                Some(unit) => match unit.blockade {
                    Some(Blockade::Holding) => "Your knight holds a blockade: it can't move or attack".to_owned(),
                    Some(Blockade::Lifting { free_after }) => {
                        format!("Your knight is packing up: free after round {free_after}")
                    }
                    None => match unit.kind {
                        UnitKind::Villager => "Gold: move or repair · Stand on a specialist building to train".to_owned(),
                        UnitKind::Mage => format!("Mage Lv {} ({} AP) · Gold: move · Pick a spell or upgrade below", unit.mage_level, unit.ap),
                        UnitKind::BatteringRam => "Gold: move · Red: smash buildings, roads or raid last settlement".to_owned(),
                        UnitKind::Knight => "Gold: move · Red: attack units, bandits, roads, outposts & buildings".to_owned(),
                        UnitKind::Wolf => format!("Wolf ({} AP) · Gold: move · Red: attack units & bandits", unit.ap),
                        UnitKind::Giant => "Giant (5 HP) · Gold: move · Red: smash units, bandits & buildings".to_owned(),
                    },
                },
                None => return None,
            },
            Mode::Idle => return None,
        },
    })
}

fn inspect_text(g: &Game, names: &[String], i: Inspect) -> String {
    let n = |p: PlayerId| rules::player_name(names, p);
    match i {
        Inspect::Tile(t) => {
            let tile = g.board.tile(t);
            let mut s = match g.structure_at(t) {
                Some(kind) => rules::structure_title(kind).to_owned(),
                None => format!("{}{}", tile.resource.name(), if tile.rich { " · Rich (2×)" } else { "" }),
            };
            if let Some(tb) = g.tile_building(t) {
                let gar = if tb.kind == TileBuildingKind::Tower {
                    if tb.garrisoned { " (Defense active!)" } else { " (empty)" }
                } else {
                    ""
                };
                s += &format!(" · {}'s {} ({}/{} HP){gar}", n(tb.owner), tb.kind.name(), tb.hp, tb.kind.max_hp());
            }
            if let Some(u) = g.unit_at(t) {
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
                s += &format!(
                    " · {}'s {}{lv} ({}/{} HP){relics}{blockade}{}",
                    n(u.owner),
                    u.kind.name(),
                    u.hp,
                    u.kind.max_hp(),
                    if u.ready() { "" } else { " (resting)" }
                );
            }
            if let Some(r) = g.robber_at(t) {
                s += &format!(" · bandit ({}/{} HP, blocks tile)", r.hp, balance::ROBBER_HP);
            }
            if let Some(e) = g.enchantment_at(t) {
                s += &format!(" · {} (ends after round {})", e.spell.name(), e.last_round);
            }
            if let Some(ward) = g.wards_over(t).find(|e| e.tile != t) {
                s += &format!(" · guarded by {}'s ward", n(ward.caster));
            }
            if let Some(owner) = g.ring_owner(t) {
                s += &format!(" · ringed by {}", n(owner));
                if !g.city_on(t) {
                    s += " (pays once a castle stands on it)";
                }
            }
            if let Some(item) = g.item_at(t) {
                let what = item.kind.map_or("an unknown item", rules::item_title);
                s += &format!(" · {what} (gone after round {})", item.last_round);
            }
            if let Some(kind) = g.structure_at(t) {
                let gain = rules::structure_gain(kind);
                s += &match g.unit_at(t).map(|u| u.owner) {
                    Some(p) => format!(" · {} held by {} ({gain})", kind.name(), n(p)),
                    None if g.robber_at(t).is_some() => format!(" · {} held by a bandit", kind.name()),
                    None => format!(" · empty {}: any unit here gets {gain}", kind.name()),
                };
            }
            s
        }
        Inspect::Vertex(v) => match g.building(v) {
            Some(b) => format!(
                "{}'s {} ({}/{} HP) · {} VP · {} yield",
                n(b.owner),
                b.kind.name(),
                b.hp,
                b.kind.max_hp(),
                b.kind.points(),
                b.kind.yield_per_tile()
            ),
            None => "Empty spot".to_owned(),
        },
        Inspect::Edge(e) => match g.road(e) {
            Some(r) => format!("{}'s road ({}/{} HP)", n(r.owner), r.hp, balance::ROAD_HP),
            None => "Open edge".to_owned(),
        },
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

/// Which edge the pointer at `(x, y)` in a `(w, h)` viewport snaps the dock to.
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

/// Drag-to-reanchor touch handler shared by the dock header and side grip.
/// Sets `dragged` when the touch moved far enough to count as a drag, so a
/// sibling `on_press` can ignore the release. Uses plain `Cell`s rather than
/// `Stored` because `app.set_dock_side` synchronously disposes the old dock's
/// reactive scope while `TouchPhase::End` is still returning.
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

/// Recent game events, opened by tapping the action strip.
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

/// The strip over the bottom dock, or floating centered at the bottom of the
/// remaining map area when side-docked: what the board asks (or what was
/// tapped), the latest action, and the player's points. Includes a drag
/// handle when bottom-docked. Tapping it opens history.
fn action_bar(app: AppState, side: DockSide) -> impl IntoElement {
    let dragged = Rc::new(Cell::new(false));
    let bottom_docked = !side.is_side();
    view().pointer_events(PointerEvents::BoxNone).child(history_panel(app, bottom_docked)).child(dynamic(move || {
        let dragged = Rc::clone(&dragged);
        let inspect = app.inspect.get();
        let dice_hidden = app.dice_hidden.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let ask = match inspect {
                Some(i) => Some(inspect_text(g, &mv.players, i)),
                None => prompt(app, g, seat, &mv.players),
            };
            // The dice are still in the air: keep their result for the landing.
            let last = if dice_hidden {
                Some("Rolling…".to_owned())
            } else {
                g.events.iter().rev().find_map(|e| describe(&mv.players, &e.event))
            };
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

/// Returns the selected unit's id when in unit-control or mage-spell mode.
fn selected_unit_id(mode: Mode) -> Option<kings_cove_engine::UnitId> {
    match mode {
        Mode::Unit(id) | Mode::MageSpell(id, _) => Some(id),
        _ => None,
    }
}

/// Action cards replacing the build tray while a unit is selected:
/// - Villager on own specialist building: Convert / Garrison card
/// - Knight: Blockade / Lift blockade card
/// - Mage: Known spell cards + Upgrade (XP) card
/// - Any unit: compact status card when it has no extra button commands
fn tray_unit_actions(app: AppState, unit_id: kings_cove_engine::UnitId, vertical: bool) -> View {
    view().child(dynamic(move || {
        let mode = app.mode.get();
        let busy = app.busy.get();
        app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let seat = v.seat;
            let unit = g.unit(unit_id)?;
            let have = g.players[seat.index()].resources;
            let color = palette::player(seat);

            let make_action_card =
                |glyph: Glyph,
                 title: String,
                 sub: View,
                 selected: bool,
                 enabled: bool,
                 highlight_border: bool,
                 on_press: Box<dyn Fn()>| {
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
                        .opacity(if enabled || selected { 1.0 } else { 0.48 });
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
                            .child(glyph_icon(glyph, color, 34.0, 24.0))
                            .child(view().flex_1().gap(px(2.0)).child(bold(title, 12.0, palette::INK)).child(sub))
                    } else {
                        card.items_center()
                            .justify_center()
                            .gap(px(2.0))
                            .px(px(7.0))
                            .pt(px(5.0))
                            .pb(px(6.0))
                            .min_w(px(74.0))
                            .child(glyph_icon(glyph, color, 38.0, 25.0))
                            .child(bold(title, 11.5, palette::INK))
                            .child(sub)
                    }
                };

            let status_card = |hint: &str| {
                let stats = format!("{} HP · {} AP", unit.hp, unit.ap);
                let box_v = view()
                    .rounded(px(14.0))
                    .bg(hexa(palette::INK, 0.05))
                    .border_1()
                    .border_color(hexa(palette::INK, 0.12));
                if vertical {
                    box_v
                        .px(px(10.0))
                        .py(px(8.0))
                        .gap(px(3.0))
                        .child(bold(format!("{} · {stats}", rules::unit_title(unit.kind)), 12.0, palette::INK))
                        .child(label(hint, 11.0, palette::MUTED))
                } else {
                    box_v
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(6.0))
                        .child(glyph_icon(Glyph::Unit(unit.kind), color, 32.0, 24.0))
                        .child(
                            view()
                                .gap(px(1.0))
                                .child(bold(format!("{} · {stats}", unit_chip_title(unit.kind)), 12.0, palette::INK))
                                .child(label(hint, 10.5, palette::MUTED)),
                        )
                }
            };

            let mut cards: Vec<View> = Vec::new();
            match unit.kind {
                UnitKind::Villager => {
                    if let Some(tb) = g.tile_building(unit.tile).filter(|tb| tb.owner == seat)
                        && !(tb.kind == TileBuildingKind::Tower && tb.garrisoned)
                    {
                        let ok = g.can_convert_unit(seat, unit_id).is_ok() && !busy;
                        let (glyph, title, sub) = match tb.kind {
                            TileBuildingKind::Armory => (
                                Glyph::Unit(UnitKind::Knight),
                                "Train Knight".to_owned(),
                                cost_row(&tb.kind.convert_cost(), Some(&have), 13.5, 11.5),
                            ),
                            TileBuildingKind::Arcanum => (
                                Glyph::Unit(UnitKind::Mage),
                                "Train Mage".to_owned(),
                                cost_row(&tb.kind.convert_cost(), Some(&have), 13.5, 11.5),
                            ),
                            TileBuildingKind::Siegeworks => (
                                Glyph::Unit(UnitKind::BatteringRam),
                                "Build Ram".to_owned(),
                                cost_row(&tb.kind.convert_cost(), Some(&have), 13.5, 11.5),
                            ),
                            TileBuildingKind::Tower => (
                                Glyph::TileBuilding(TileBuildingKind::Tower),
                                "Garrison".to_owned(),
                                view().child(bold("Free", 11.0, palette::GO)),
                            ),
                        };
                        cards.push(make_action_card(
                            glyph,
                            title,
                            sub,
                            false,
                            ok,
                            ok,
                            Box::new(move || {
                                app.mode.set(Mode::Idle);
                                app.send(Action::ConvertUnit { unit: unit_id });
                            }),
                        ));
                    }
                    if cards.is_empty() {
                        cards.push(status_card("Tap a tile to move, or a building to repair"));
                    }
                }
                UnitKind::Knight => {
                    match unit.blockade {
                        None => {
                            let ok = g.can_lay_blockade(seat, unit_id).is_ok() && !busy;
                            cards.push(make_action_card(
                                Glyph::Unit(UnitKind::Knight),
                                "Blockade".to_owned(),
                                view().child(label("Stop tile yield", 10.5, palette::MUTED)),
                                false,
                                ok,
                                false,
                                Box::new(move || {
                                    app.mode.set(Mode::Idle);
                                    app.send(Action::LayBlockade { unit: unit_id });
                                }),
                            ));
                        }
                        Some(Blockade::Holding) => {
                            let ok = g.can_lift_blockade(seat, unit_id).is_ok() && !busy;
                            cards.push(make_action_card(
                                Glyph::Unit(UnitKind::Knight),
                                "Lift blockade".to_owned(),
                                view().child(label("Free in 2 rounds", 10.5, palette::MUTED)),
                                false,
                                ok,
                                ok,
                                Box::new(move || {
                                    app.mode.set(Mode::Idle);
                                    app.send(Action::LiftBlockade { unit: unit_id });
                                }),
                            ));
                        }
                        Some(Blockade::Lifting { free_after }) => {
                            cards.push(status_card(&format!("Packing up (free after round {free_after})")));
                        }
                    }
                    if unit.blockade.is_none() {
                        cards.push(status_card("Tap a tile to move or target to attack"));
                    }
                }
                UnitKind::Mage => {
                    let cur_spell = match mode {
                        Mode::MageSpell(_, s) => Some(s),
                        _ => None,
                    };
                    let wait = unit.spell_ready_round.saturating_sub(g.round);
                    let can_cast_any = !unit.cast_this_turn && wait == 0 && unit.ap > 0 && !busy;
                    for spell in unit.known_spells() {
                        let selected = cur_spell == Some(spell);
                        let has_targets = !g.mage_spell_targets(seat, unit_id, spell).is_empty();
                        let ok = can_cast_any && has_targets;
                        let sub_text = if selected {
                            "Tap target".to_owned()
                        } else if wait > 0 {
                            format!("{wait}r cooldown")
                        } else if unit.cast_this_turn {
                            "Cast used".to_owned()
                        } else if !has_targets {
                            "No target".to_owned()
                        } else {
                            "Free · 1 AP".to_owned()
                        };
                        let sub_col = if selected {
                            palette::INK
                        } else if ok {
                            0x5c3cb8
                        } else {
                            palette::MUTED
                        };
                        cards.push(make_action_card(
                            Glyph::Spell(spell),
                            rules::spell_title(spell).to_owned(),
                            view().child(bold(sub_text, 10.5, sub_col)),
                            selected,
                            ok,
                            false,
                            Box::new(move || {
                                if selected {
                                    app.mode.set(Mode::Unit(unit_id));
                                } else {
                                    app.mode.set(Mode::MageSpell(unit_id, spell));
                                }
                            }),
                        ));
                    }
                    if let Some(xp_cost) = unit.next_upgrade_xp() {
                        let xp = g.players[seat.index()].xp;
                        let can_up = xp >= xp_cost && !busy;
                        cards.push(make_action_card(
                            Glyph::Unit(UnitKind::Mage),
                            "Upgrade".to_owned(),
                            view().child(bold(
                                format!("{xp}/{xp_cost} XP"),
                                10.5,
                                if can_up { palette::GO } else { palette::MUTED },
                            )),
                            false,
                            can_up,
                            can_up,
                            Box::new(move || app.mage_upgrade.set(Some(unit_id))),
                        ));
                    }
                }
                UnitKind::BatteringRam => {
                    cards.push(status_card("Tap a tile to move or settlement to siege"));
                }
                UnitKind::Wolf | UnitKind::Giant => {
                    cards.push(status_card("Tap a tile to move or target to attack"));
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

// ----- Bottom -----

/// The player's resources, trade button, knight tokens and Spells chip. Each
/// piece tracks only its own state so mode/trade toggles do not rebuild the
/// resource icon canvases.
fn inventory(app: AppState, side: DockSide) -> impl IntoElement {
    let vertical = side.is_side();
    let shown = stored(None::<Resources>);
    let resources_sig = computed(move || {
        app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.players[v.seat.index()].resources)))
    });
    let resource_block = dynamic(move || {
        let mine = resources_sig.get()?;
        let before = shown.replace(Some(mine));
        let delay = (app.gains_at.get() - now_ms()).max(0.0) as f32;
        let make_chip = |r: Resource| {
            let n = mine.get(r);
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
            let chip = view()
                .flex_row()
                .items_center()
                .gap(px(if vertical { 4.0 } else { 2.0 }))
                .pl(px(if vertical { 5.0 } else { 2.0 }))
                .pr(px(if vertical { 6.0 } else { 3.0 }))
                .py(px(4.0))
                .rounded(px(12.0))
                .bg(hex(0xfffdf6))
                .border_1()
                .border_color(hexa(palette::INK, 0.12))
                .opacity(if n > 0 { 1.0 } else { 0.6 })
                .child(resource_icon(r, 22.0))
                .child(bold(n.to_string(), 16.0, palette::INK).min_w(px(10.0)))
                .child(gain_badge);
            let chip = if vertical { chip.flex_1().justify_center() } else { chip };
            if before.is_some_and(|b| n > b.get(r)) {
                chip.bind_motion(&motion().entering(MotionPreset::Tada.spec().timing(|t| t.delay(delay))))
            } else {
                chip
            }
        };
        if vertical {
            let row1 =
                view().flex_row().gap(px(4.0)).child(make_chip(Resource::ALL[0])).child(make_chip(Resource::ALL[1]));
            let row2 =
                view().flex_row().gap(px(4.0)).child(make_chip(Resource::ALL[2])).child(make_chip(Resource::ALL[3]));
            Some(view().gap(px(4.0)).child(row1).child(row2))
        } else {
            let chips: Vec<View> = Resource::ALL.into_iter().map(make_chip).collect();
            Some(view().flex_row().flex_1().gap(px(1.0)).child(chips))
        }
    });

    let trade_btn = dynamic(move || {
        let trading = app.trade_open.get();
        let (seat, trade_enabled) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let ok = g.is_active(v.seat) && matches!(g.phase, Phase::Playing) && g.trade.is_none();
            Some((v.seat, ok))
        })?;
        let trade = view()
            .items_center()
            .justify_center()
            .px(px(3.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(hex(if trading { palette::GOLD } else { 0xfffdf6 }))
            .border_1()
            .border_color(hex(if trading { 0xb8860b } else { palette::PAPER_DIM }))
            .opacity(if trade_enabled || trading { 1.0 } else { 0.45 })
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Trade))
            .element_ref(&app.anchors.get(Anchor::Trade))
            .child(nudge::ring(app, Anchor::Trade))
            .child(glyph_icon(Glyph::Trade, palette::player(seat), 26.0, 26.0));
        let trade = if vertical { trade.flex_1() } else { trade };
        Some(if trade_enabled {
            trade.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || app.trade_open.update(|o| *o = !*o))
        } else {
            trade
        })
    });

    let knight_chip = dynamic(move || {
        let selected = app.mode.get() == Mode::Deploy;
        let (seat, count, can_deploy) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            Some((v.seat, g.players[v.seat.index()].cards.villagers, g.is_active(v.seat) && matches!(g.phase, Phase::Playing)))
        })?;
        let enabled = can_deploy && count > 0;
        let v = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(2.0))
            .px(px(5.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(hex(if selected { palette::GOLD } else { 0x4a3c30 }))
            .opacity(if count > 0 { 1.0 } else { 0.45 })
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Knight))
            .element_ref(&app.anchors.get(Anchor::Knight))
            .child(nudge::ring(app, Anchor::Knight))
            .child(glyph_icon(Glyph::Unit(UnitKind::Villager), palette::player(seat), 22.0, 26.0))
            .child(bold(format!("×{count}"), 14.0, if selected { palette::INK } else { 0xffffff }));
        let v = if vertical { v.flex_1() } else { v };
        Some(if enabled {
            v.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                app.inspect.set(None);
                app.mode.set(if app.mode.get_untracked() == Mode::Deploy { Mode::Idle } else { Mode::Deploy });
            })
        } else {
            v
        })
    });

    let spells_chip = dynamic(move || {
        let casting = matches!(app.mode.get(), Mode::Cast(..));
        let refilling = app.mana_refilling.get();
        let (seat, scrolls, wait) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let me = &g.players[v.seat.index()];
            Some((v.seat, me.scrolls.len(), me.mana_ready_round.saturating_sub(g.round)))
        })?;
        let ready = wait == 0;
        let fg = if casting { palette::INK } else { 0xffffff };
        let status = if scrolls > 0 {
            view().child(bold(format!("×{scrolls}"), 14.0, fg))
        } else if ready && !refilling {
            view().bind_motion(&motion().entering(MotionPreset::PopIn)).child(mana_icon(16.0, true))
        } else if ready {
            // Hold hollow while the big mana drop is filling & flying here.
            view().child(mana_icon(16.0, false))
        } else {
            view().child(bold(wait.to_string(), 14.0, fg))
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
            .opacity(if scrolls > 0 || ready { 1.0 } else { 0.45 })
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Spells))
            .element_ref(&app.anchors.get(Anchor::Spells))
            .child(nudge::ring(app, Anchor::Spells))
            .child(glyph_icon(Glyph::Spellbook, palette::player(seat), 22.0, 26.0))
            .child(status)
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
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .child(trade_btn)
                    .child(knight_chip)
                    .child(spells_chip),
            )
    } else {
        view()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .child(resource_block)
            .child(trade_btn)
            .child(knight_chip)
            .child(spells_chip)
    }
}

/// What buying an item does: pick a place on the board, or buy a villager token.
pub(crate) enum Use {
    Place(Mode),
    BuyVillager,
}

pub(crate) fn item_use(item: Item) -> Use {
    match item {
        Item::Road => Use::Place(Mode::Road),
        Item::Outpost => Use::Place(Mode::Outpost),
        Item::Town => Use::Place(Mode::UpgradeTown),
        Item::City => Use::Place(Mode::UpgradeCity),
        Item::Villager => Use::BuyVillager,
        Item::Armory => Use::Place(Mode::TileBuilding(TileBuildingKind::Armory)),
        Item::Arcanum => Use::Place(Mode::TileBuilding(TileBuildingKind::Arcanum)),
        Item::Siegeworks => Use::Place(Mode::TileBuilding(TileBuildingKind::Siegeworks)),
        Item::Tower => Use::Place(Mode::TileBuilding(TileBuildingKind::Tower)),
    }
}

/// Why the player cannot use `item` right now, or `None` when they can.
pub(crate) fn item_blocker(g: &Game, seat: PlayerId, item: Item) -> Option<String> {
    if !g.is_active(seat) || !matches!(g.phase, Phase::Playing) {
        return Some("Wait for your turn".to_owned());
    }
    if item.tile_building_kind().is_some() && !g.has_city(seat) {
        return Some("Build a castle first to unlock".to_owned());
    }
    if !g.players[seat.index()].resources.covers(&item.cost()) {
        return Some("Not enough resources".to_owned());
    }
    let usable = match item {
        Item::Road => g.has_road_spot(seat),
        Item::Outpost => g.has_outpost_spot(seat),
        Item::Town => g.has_upgrade_spot(seat, BuildingKind::Town),
        Item::City => g.has_upgrade_spot(seat, BuildingKind::City),
        Item::Villager => g.can_buy_villager(seat).is_ok(),
        Item::Armory => g.has_tile_building_spot(seat, TileBuildingKind::Armory),
        Item::Arcanum => g.has_tile_building_spot(seat, TileBuildingKind::Arcanum),
        Item::Siegeworks => g.has_tile_building_spot(seat, TileBuildingKind::Siegeworks),
        Item::Tower => g.has_tile_building_spot(seat, TileBuildingKind::Tower),
    };
    (!usable).then(|| item.no_place().to_owned())
}

/// Short label for unit quick-select chips in the tray.
fn unit_chip_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::BatteringRam => "Ram",
        _ => rules::unit_title(kind),
    }
}

/// One build/upgrade/buy card in the tray.
fn tray_item_card(app: AppState, item: Item, vertical: bool) -> View {
    view().child(dynamic(move || {
        let current = app.mode.get();
        let selected = matches!(item_use(item), Use::Place(m) if m == current);
        let (have, color, usable, my_move, locked) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let seat = v.seat;
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
            let locked = item.tile_building_kind().is_some() && !g.has_city(seat);
            Some((
                g.players[seat.index()].resources,
                palette::player(seat),
                item_blocker(g, seat, item).is_none(),
                my_move,
                locked,
            ))
        })?;
        let opacity = if usable || selected {
            1.0
        } else if locked {
            0.48
        } else if my_move {
            0.62
        } else {
            0.5
        };
        let card = view()
            .rounded(px(14.0))
            .bg(hex(if selected { palette::GOLD } else { 0xfffdf6 }))
            .border_2()
            .border_color(hex(if selected { 0xb8860b } else { palette::PAPER_DIM }))
            .opacity(opacity)
            .active(|s| s.opacity(0.75).scale(0.95))
            .on_press(move || {
                app.inspect.set(None);
                if selected {
                    app.mode.set(Mode::Idle);
                } else {
                    app.item_card.set(Some(item));
                }
            });
        Some(if vertical {
            card.flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(8.0))
                .py(px(6.0))
                .child(glyph_icon(item.glyph(), color, 34.0, 24.0))
                .child(
                    view()
                        .flex_1()
                        .gap(px(2.0))
                        .child(bold(item.title(), 12.0, palette::INK))
                        .child(cost_row(&item.cost(), Some(&have), 13.5, 11.5)),
                )
        } else {
            card.items_center()
                .gap(px(2.0))
                .px(px(6.0))
                .pt(px(5.0))
                .pb(px(6.0))
                .min_w(px(68.0))
                .child(glyph_icon(item.glyph(), color, 40.0, 26.0))
                .child(bold(item.title(), 11.5, palette::INK))
                .child(cost_row(&item.cost(), Some(&have), 14.0, 11.5))
        })
    }))
}

/// Quick-select chips for every ready unit owned by the player on the board.
fn tray_ready_units(app: AppState, vertical: bool) -> View {
    view().child(dynamic(move || {
        let current = app.mode.get();
        let (color, my_move, units) = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let seat = v.seat;
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
            let units: Vec<_> = if my_move {
                g.units
                    .iter()
                    .filter(|u| u.owner == seat && u.ready())
                    .map(|u| (u.id, u.kind, u.tile, u.hp, u.ap, u.mage_level, u.relics))
                    .collect()
            } else {
                Vec::new()
            };
            Some((palette::player(seat), my_move, units))
        })?;
        if units.is_empty() {
            let msg = if my_move { "No ready units" } else { "Ready on your turn" };
            let empty = view()
                .items_center()
                .justify_center()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(14.0))
                .bg(hexa(palette::INK, 0.05))
                .border_1()
                .border_color(hexa(palette::INK, 0.1))
                .child(label(msg, 11.5, palette::MUTED));
            return Some(empty);
        }
        let chips: Vec<View> = units
            .into_iter()
            .map(|(unit_id, kind, tile, hp, ap, mage_level, relics)| {
                let selected = matches!(current, Mode::Unit(id) | Mode::MageSpell(id, _) if id == unit_id);
                let sub = if kind == UnitKind::Mage {
                    if relics > 0 {
                        format!("Lv {mage_level} · {ap} AP · Relic")
                    } else {
                        format!("Lv {mage_level} · {ap} AP")
                    }
                } else if relics > 0 {
                    format!("{ap} AP · Relic")
                } else {
                    format!("{ap} AP · {hp} HP")
                };
                let chip = view()
                    .rounded(px(14.0))
                    .bg(hex(if selected { palette::GOLD } else { 0xfffdf6 }))
                    .border_2()
                    .border_color(hex(if selected { 0xb8860b } else { palette::PAPER_DIM }))
                    .active(|s| s.opacity(0.75).scale(0.95))
                    .on_press(move || {
                        app.inspect.set(None);
                        sound::play(Cue::Tap, 0.3, 1.0);
                        if selected {
                            app.mode.set(Mode::Idle);
                            app.look_at(None);
                        } else {
                            app.mode.set(Mode::Unit(unit_id));
                            app.look_at(Some(tile));
                        }
                    });
                if vertical {
                    chip.flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(8.0))
                        .py(px(6.0))
                        .child(glyph_icon(Glyph::Unit(kind), color, 34.0, 24.0))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(2.0))
                                .child(bold(unit_chip_title(kind), 12.0, palette::INK))
                                .child(label(sub, 11.0, palette::MUTED)),
                        )
                } else {
                    chip.items_center()
                        .gap(px(2.0))
                        .px(px(7.0))
                        .pt(px(5.0))
                        .pb(px(6.0))
                        .min_w(px(72.0))
                        .child(glyph_icon(Glyph::Unit(kind), color, 40.0, 26.0))
                        .child(bold(unit_chip_title(kind), 11.5, palette::INK))
                        .child(label(sub, 10.5, palette::MUTED))
                }
            })
            .collect();
        Some(if vertical {
            view().gap(px(5.0)).child(chips)
        } else {
            view().flex_row().gap(px(6.0)).child(chips)
        })
    }))
}

/// Top-level category buttons shown in the build tray before drilling in.
fn tray_category_buttons(app: AppState, vertical: bool) -> View {
    let cards: Vec<View> = TrayCategory::ALL
        .into_iter()
        .map(|cat| {
            let slot = dynamic(move || {
                let (color, locked, dot, subtitle, highlight_sub) = app.view.with(|v| {
                    let v = v.as_ref()?;
                    let g = v.game.as_ref()?;
                    let seat = v.seat;
                    let has_city = g.has_city(seat);
                    let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
                    let ready_units = if my_move {
                        g.units.iter().filter(|u| u.owner == seat && u.ready()).count()
                    } else {
                        0
                    };
                    let locked = cat == TrayCategory::Special && !has_city;
                    let actionable = match cat {
                        TrayCategory::Basic => Item::BASIC.into_iter().any(|i| item_blocker(g, seat, i).is_none()),
                        TrayCategory::Special => {
                            has_city && Item::SPECIAL.into_iter().any(|i| item_blocker(g, seat, i).is_none())
                        }
                        TrayCategory::Units => item_blocker(g, seat, Item::Villager).is_none() || ready_units > 0,
                    };
                    let (subtitle, highlight_sub) = match cat {
                        TrayCategory::Basic => ("Roads & towns".to_owned(), false),
                        TrayCategory::Special if !has_city => ("Needs Castle".to_owned(), false),
                        TrayCategory::Special => ("Armory, Tower…".to_owned(), false),
                        TrayCategory::Units if ready_units > 0 => (format!("{ready_units} ready"), true),
                        TrayCategory::Units => ("Buy & select".to_owned(), false),
                    };
                    Some((palette::player(seat), locked, actionable, subtitle, highlight_sub))
                })?;
                let glyph = match cat {
                    TrayCategory::Basic => Glyph::Building(BuildingKind::City),
                    TrayCategory::Special => Glyph::TileBuilding(TileBuildingKind::Armory),
                    TrayCategory::Units => Glyph::Unit(UnitKind::Knight),
                };
                let sub_color = if highlight_sub {
                    palette::GO
                } else if locked {
                    0x9a6d18
                } else {
                    palette::MUTED
                };
                let dot_view = dot.then(|| {
                    view()
                        .size(px(8.0))
                        .rounded(px(4.0))
                        .bg(hex(palette::GOLD))
                        .border_1()
                        .border_color(hex(0xb8860b))
                });
                let card = view()
                    .rounded(px(14.0))
                    .bg(hex(0xfffdf6))
                    .border_2()
                    .border_color(hex(if dot { palette::GOLD } else { palette::PAPER_DIM }))
                    .opacity(if locked { 0.72 } else { 1.0 })
                    .active(|s| s.opacity(0.75).scale(0.96))
                    .on_press(move || {
                        sound::play(Cue::Tap, 0.3, 1.0);
                        app.tray_menu.set(Some(cat));
                    });
                Some(if vertical {
                    card.flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(10.0))
                        .py(px(8.0))
                        .child(glyph_icon(glyph, color, 34.0, 24.0))
                        .child(
                            view()
                                .flex_1()
                                .gap(px(1.0))
                                .child(bold(cat.label(), 13.0, palette::INK))
                                .child(label(subtitle, 11.0, sub_color)),
                        )
                        .child(dot_view)
                } else {
                    card.items_center()
                        .justify_center()
                        .gap(px(2.0))
                        .px(px(8.0))
                        .pt(px(6.0))
                        .pb(px(6.0))
                        .child(dot_view.map(|d| d.absolute().top(px(6.0)).right(px(6.0))))
                        .child(glyph_icon(glyph, color, 40.0, 26.0))
                        .child(bold(cat.label(), 12.5, palette::INK))
                        .child(label(subtitle, 10.5, sub_color))
                })
            });
            if vertical { view().child(slot) } else { view().flex_1().child(slot) }
        })
        .collect();
    if vertical {
        view().gap(px(5.0)).child(cards)
    } else {
        view().flex_row().items_stretch().gap(px(6.0)).child(cards)
    }
}

/// Inline Back button shown when a build-tray category or a unit is active.
fn tray_back_button(title: String, vertical: bool, on_back: impl Fn() + 'static) -> View {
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

/// Subtle unlock hint shown inside the Special category before a player owns a Castle.
fn special_lock_banner(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if selected_unit_id(app.mode.get()).is_some() || app.tray_menu.get() != Some(TrayCategory::Special) {
            return None;
        }
        let locked = app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            Some(!g.has_city(v.seat))
        })?;
        locked.then(|| {
            view()
                .items_center()
                .justify_center()
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(8.0))
                .bg(hexa(palette::GOLD, 0.2))
                .border_1()
                .border_color(hexa(0xb8860b, 0.35))
                .child(bold("Build a Castle to unlock", 10.5, 0x7a5600))
        })
    })
}

/// Items inside a drilled-in build-tray category.
fn tray_category_items(app: AppState, cat: TrayCategory, vertical: bool) -> View {
    match cat {
        TrayCategory::Basic => {
            let cards: Vec<View> = Item::BASIC.into_iter().map(|i| tray_item_card(app, i, vertical)).collect();
            if vertical { view().gap(px(5.0)).child(cards) } else { view().flex_row().gap(px(6.0)).child(cards) }
        }
        TrayCategory::Special => {
            let cards: Vec<View> = Item::SPECIAL.into_iter().map(|i| tray_item_card(app, i, vertical)).collect();
            if vertical { view().gap(px(5.0)).child(cards) } else { view().flex_row().gap(px(6.0)).child(cards) }
        }
        TrayCategory::Units => {
            let buy = tray_item_card(app, Item::Villager, vertical);
            let ready = tray_ready_units(app, vertical);
            if vertical {
                view().gap(px(5.0)).child(buy).child(ready)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(buy).child(ready)
            }
        }
    }
}

/// Selected unit's header label (e.g. `"Mage Lv 1"` or `"Knight"`).
fn selected_unit_header(app: AppState, unit_id: kings_cove_engine::UnitId) -> String {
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

/// Drill-down build tray: top-level category buttons (`Basic`, `Special`,
/// `Units`) that replace inline with `← Back` + that category's items, or with
/// the selected unit's actions while a unit is selected.
fn tray(app: AppState, side: DockSide) -> impl IntoElement {
    let vertical = side.is_side();
    let active_unit = computed(move || selected_unit_id(app.mode.get()));
    if vertical {
        let view_h = signal(0.0_f32);
        let content_h = signal(0.0_f32);
        let overflows = computed(move || {
            let (vh, ch) = (view_h.get(), content_h.get());
            vh > 0.0 && ch > vh + 0.5
        });
        let back_header = dynamic(move || {
            if let Some(uid) = active_unit.get() {
                let title = selected_unit_header(app, uid);
                return Some(tray_back_button(title, true, move || {
                    app.mode.set(Mode::Idle);
                    app.look_at(None);
                }));
            }
            app.tray_menu.get().map(|cat| {
                tray_back_button(cat.label().to_owned(), true, move || app.tray_menu.set(None))
            })
        });
        let body = dynamic(move || {
            if let Some(uid) = active_unit.get() {
                return Some(tray_unit_actions(app, uid, true));
            }
            Some(match app.tray_menu.get() {
                None => tray_category_buttons(app, true),
                Some(cat) => tray_category_items(app, cat, true),
            })
        });
        view()
            .flex_1()
            .min_h(px(0.0))
            .gap(px(5.0))
            .child(back_header)
            .child(special_lock_banner(app))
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
                            .child(body),
                    ),
            )
            .into_element()
    } else {
        view()
            .gap(px(5.0))
            .child(special_lock_banner(app))
            .child(dynamic(move || {
                if let Some(uid) = active_unit.get() {
                    let title = selected_unit_header(app, uid);
                    return Some(
                        view()
                            .flex_row()
                            .items_stretch()
                            .gap(px(6.0))
                            .child(tray_back_button(title, false, move || {
                                app.mode.set(Mode::Idle);
                                app.look_at(None);
                            }))
                            .child(
                                scroll()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .horizontal()
                                    .child(tray_unit_actions(app, uid, false)),
                            ),
                    );
                }
                Some(match app.tray_menu.get() {
                    None => tray_category_buttons(app, false),
                    Some(cat) => view()
                        .flex_row()
                        .items_stretch()
                        .gap(px(6.0))
                        .child(tray_back_button(cat.label().to_owned(), false, move || app.tray_menu.set(None)))
                        .child(
                            scroll()
                                .flex_1()
                                .min_w(px(0.0))
                                .horizontal()
                                .child(tray_category_items(app, cat, false)),
                        ),
                })
            }))
            .into_element()
    }
}

/// The player's mana, in a word or two.
pub(crate) fn mana_state(g: &Game, seat: PlayerId) -> String {
    match g.players[seat.index()].mana_ready_round.saturating_sub(g.round) {
        0 => "ready".to_owned(),
        1 => "1 round".to_owned(),
        n => format!("{n} rounds"),
    }
}

/// Why the player cannot cast `spell` right now, or `None` when they can.
pub(crate) fn spell_blocker(g: &Game, seat: PlayerId, spell: Spell) -> Option<String> {
    if !g.is_active(seat) || !matches!(g.phase, Phase::Playing) {
        return Some("Wait for your turn".to_owned());
    }
    // A scroll of the spell casts it free, whatever the mana.
    if !g.players[seat.index()].scrolls.contains(&spell) {
        let wait = g.players[seat.index()].mana_ready_round.saturating_sub(g.round);
        if wait > 0 {
            return Some(format!("Your mana refills in {wait} round{}", if wait == 1 { "" } else { "s" }));
        }
        if !g.players[seat.index()].resources.covers(&g.spell_price(seat, spell)) {
            return Some("Not enough resources".to_owned());
        }
    }
    if spell.targets() == 0 {
        return g.can_cast(seat, spell, &[]).err().map(|e| e.to_string());
    }
    (!g.has_spell_target(seat, spell)).then(|| "Nowhere to cast it right now".to_owned())
}

/// The one big button: roll, end the turn, or whose turn it is.
fn primary(app: AppState, compact: bool) -> impl IntoElement {
    let inner = dynamic(move || {
        let busy = app.busy.get();
        let settled = app.settled.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            // The turn came back, but the board still shows the last one being
            // played (moves, bandits, finds): the player before is still "playing".
            let replaying = matches!(g.phase, Phase::Playing) && g.current == seat && !settled;
            let playing = if replaying {
                PlayerId(((seat.index() + g.players.len() - 1) % g.players.len()) as u8)
            } else {
                g.current
            };
            let current = rules::player_name(&mv.players, playing);
            Some(match g.phase {
                Phase::Playing if g.current == seat && !replaying => {
                    big_button(palette::GO, !busy, compact, move || {
                        app.mode.set(Mode::Idle);
                        app.trade_open.set(false);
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

/// Whether the player may take back their last action now: their turn,
/// after the roll, with nothing in flight.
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

/// Undo, at the right over the action strip (or at the bottom right of the
/// remaining map screen beside the centered action bar when side-docked),
/// across from Recenter, while the player may take back their last action.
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

/// Floating popups (toast, trade, reactions) placed beside a side-docked
/// menu, lifted above the bottom action bar so they never overlap it.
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
    host.child(toast_banner(app))
        .child(trade::trade_composer(app))
        .child(reaction_picker(app, side))
}

/// The action bar (and its history panel) centered at the bottom of the
/// remaining map screen when the dock sits on the left or right edge.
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
        // Leave symmetrical room for Recenter on the left and Undo on the right
        // when the remaining map area is wide enough.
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
                let forfeited = mv.game.as_ref().is_some_and(|g| g.is_forfeited(mv.seat));
                let Some(tv) = mv.tournament.as_ref() else {
                    return (
                        if forfeited { "Forfeited · Spectating".to_owned() } else { "Spectating".to_owned() },
                        false,
                        false,
                    );
                };
                let pod_label = tv
                    .watching_pod
                    .and_then(|id| tv.rounds.iter().flat_map(|r| &r.pods).find(|p| p.id == id))
                    .map(|p| p.label.clone())
                    .unwrap_or_else(|| "Map".to_owned());
                let title = if forfeited && !tv.spectating {
                    format!("Forfeited · {pod_label}")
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
                                        .child(trade::trade_composer(app))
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
                // Vertical grip pill along the inner board-facing edge so the
                // player can also grab the sidebar's side edge to re-anchor it.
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

/// Visual drop-zone overlay shown while dragging the dock to another edge.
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

/// Over the action strip on the left (or at the bottom left of the remaining
/// map screen beside the centered action bar when side-docked) while zoomed
/// in on a tile: back to the whole island.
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

/// The gear button beside/under the main button: it opens the menu.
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

/// A compact wide pill button for the side-docked footer.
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

/// A round button the main button's height, on either side of it.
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

/// The button across from the menu: it opens the reactions.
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

/// The reactions to pick from, over (or beside) the dock: two rows, the
/// second set half a choice in, so its choices sit between those above.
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

/// The reactions `seat` (read reactively) just sent, each a chat bubble
/// hanging below their chip for a moment.
fn reaction_bubbles(app: AppState, seat: impl Fn() -> Option<PlayerId> + 'static) -> impl IntoElement {
    let theirs = computed(move || {
        let seat = seat();
        app.reactions_shown.with(|s| s.iter().filter(|r| Some(r.seat) == seat).copied().collect::<Vec<_>>())
    });
    // One bubble per reaction, kept while it shows, so each pops in only once.
    let bubbles = each(
        theirs,
        |r: &SentReaction| r.seq,
        move |r, _| {
            let r = r.get_untracked();
            // The emoji in it does a little dance as it pops in.
            let emoji =
                text(r.reaction.emoji()).text_size(px(26.0)).bind_motion(&motion().entering(MotionPreset::Tada));
            // The bubble's tail, pointing up at the chip.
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

/// A gold frame that glows around the screen while it is the player's turn.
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

/// One highlight row inside the turn-start briefing card.
struct BriefingNote {
    accent: u32,
    headline: String,
    icon: BriefingIcon,
}

enum BriefingIcon {
    Mana,
    Scroll(Spell),
    Market { hot: Resource, warm: Resource },
    Resource(Resource),
    Bandit,
    Star,
    Knight(PlayerId),
}

/// Builds concise, informational start-of-turn highlights while waiting to roll.
fn briefing_notes(g: &Game, seat: PlayerId) -> Vec<BriefingNote> {
    let me = &g.players[seat.index()];
    let mut notes = Vec::new();

    // 1. Victory close.
    let left = g.victory_points.saturating_sub(g.points(seat));
    if left > 0 && left <= 2 {
        notes.push(BriefingNote {
            accent: palette::GOLD,
            headline: format!("{left} VP from victory!"),
            icon: BriefingIcon::Star,
        });
    }

    // 2. Mana & spells.
    let mana_wait = me.mana_ready_round.saturating_sub(g.round);
    let just_refilled = me.mana_ready_round == g.round && g.round > 1;
    let can_afford_any = g.has_city(seat) || Spell::ALL.into_iter().any(|s| me.resources.covers(&s.cost()));
    if just_refilled {
        notes.push(BriefingNote { accent: 0x2f6db5, headline: "Mana refilled!".to_owned(), icon: BriefingIcon::Mana });
    } else if mana_wait == 0 && can_afford_any {
        notes.push(BriefingNote { accent: 0x2f6db5, headline: "Mana ready".to_owned(), icon: BriefingIcon::Mana });
    }
    if let Some(&first_scroll) = me.scrolls.first() {
        let n = me.scrolls.len();
        let headline = if n == 1 {
            format!("{} scroll in hand", rules::spell_title(first_scroll))
        } else {
            format!("{n} spell scrolls in hand")
        };
        notes.push(BriefingNote { accent: 0x6b3fa0, headline, icon: BriefingIcon::Scroll(first_scroll) });
    }

    // 3. Bank market rates.
    if let Some(m) = g.market {
        notes.push(BriefingNote {
            accent: palette::resource(m.hot),
            headline: format!(
                "Market: {}:1 {} · {}:1 {}",
                balance::MARKET_HOT_RATE,
                m.hot.name(),
                balance::MARKET_WARM_RATE,
                m.warm.name()
            ),
            icon: BriefingIcon::Market { hot: m.hot, warm: m.warm },
        });
    }

    // 4. Passive income collected at the start of this turn (ringed tiles / mines / mills).
    let mut passive = Resources::ZERO;
    let mut lead_res = None;
    for entry in g.events.iter().rev() {
        match entry.event {
            Event::RingPaid { player, resource, amount, .. }
            | Event::StructurePaid { player, resource, amount, .. }
                if player == seat =>
            {
                *passive.get_mut(resource) += amount;
                lead_res.get_or_insert(resource);
            }
            Event::TurnStarted { player, .. } if player == seat => break,
            Event::TurnStarted { .. } => break,
            _ => {}
        }
    }
    if !passive.is_empty()
        && let Some(r) = lead_res
    {
        notes.push(BriefingNote {
            accent: palette::GO,
            headline: format!("Tribute collected: +{passive}"),
            icon: BriefingIcon::Resource(r),
        });
    } else if let Some(blocked_tile) = g
        .ringed_tiles(seat)
        .into_iter()
        .find(|&t| g.city_on(t) && (g.robber_at(t).is_some() || g.blockaded(t)))
    {
        let res = g.board.tile(blocked_tile).resource;
        notes.push(BriefingNote {
            accent: palette::DANGER,
            headline: format!("Ringed {} tile blocked", res.name()),
            icon: BriefingIcon::Bandit,
        });
    }

    // 5. Knight tokens in hand if there's room.
    if notes.len() < 3 {
        let tokens = me.cards.villagers;
        if tokens > 0 && g.has_deploy_spot(seat) {
            notes.push(BriefingNote {
                accent: palette::player(seat),
                headline: format!("{tokens} villager token{} in hand", if tokens == 1 { "" } else { "s" }),
                icon: BriefingIcon::Knight(seat),
            });
        }
    }

    notes.truncate(4);
    notes
}

fn briefing_icon_view(icon: BriefingIcon) -> View {
    let inner = match icon {
        BriefingIcon::Mana => view().child(mana_icon(24.0, true)),
        BriefingIcon::Scroll(s) => view().child(glyph_icon(Glyph::Spell(s), palette::INK, 26.0, 26.0)),
        BriefingIcon::Market { hot, warm } => view()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .child(resource_icon(hot, 22.0))
            .child(resource_icon(warm, 16.0)),
        BriefingIcon::Resource(r) => view().child(resource_icon(r, 24.0)),
        BriefingIcon::Bandit => view().child(glyph_icon(Glyph::Robber, palette::INK, 24.0, 24.0)),
        BriefingIcon::Star => view().child(star_icon(24.0)),
        BriefingIcon::Knight(p) => view().child(glyph_icon(Glyph::Unit(UnitKind::Villager), palette::player(p), 24.0, 24.0)),
    };
    view().min_w(px(36.0)).items_center().justify_center().child(inner)
}

/// Turn-start dispatch card shown over the map while waiting to "Roll the dice".
/// Dismissible by tapping its close button or by rolling the dice.
fn turn_briefing_overlay(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if app.is_spectating() || !app.settled.get() || app.briefing_hidden.get() {
            return None;
        }
        if app.menu.get() != Menu::Closed
            || app.rules_open.get()
            || app.spellbook_open.get()
            || app.item_card.get().is_some()
            || app.trade_open.get()
            || app.confirm_attack.get().is_some()
        {
            return None;
        }
        let dismissed = app.briefing_dismissed.get();
        let (round, seat, notes) = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            if !matches!(g.phase, Phase::Playing) || g.current != mv.seat {
                return None;
            }
            if dismissed == Some((g.round, mv.seat)) {
                return None;
            }
            let notes = briefing_notes(g, mv.seat);
            (!notes.is_empty()).then_some((g.round, mv.seat, notes))
        })?;

        let hud = app.hud.get();
        let side = app.dock_side.get();
        let top_inset = (if hud.top > 0.0 { hud.top } else { 72.0 }) + 10.0;
        let bottom_inset = match side {
            DockSide::Bottom => (if hud.dock > 0.0 { hud.dock + hud.strip } else { 218.0 }) + 12.0,
            DockSide::Left | DockSide::Right => (if hud.strip > 0.0 { hud.strip } else { 58.0 }) + 14.0,
        };
        let left_inset = if side == DockSide::Left {
            if hud.side_w > 0.0 { hud.side_w + 10.0 } else { 244.0 }
        } else {
            12.0
        };
        let right_inset = if side == DockSide::Right {
            if hud.side_w > 0.0 { hud.side_w + 10.0 } else { 244.0 }
        } else {
            12.0
        };

        let rows: Vec<View> = notes
            .into_iter()
            .map(|n| {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(12.0))
                    .bg(hex(0xfffdf6))
                    .border_1()
                    .border_color(hexa(n.accent, 0.35))
                    .child(briefing_icon_view(n.icon))
                    .child(bold(n.headline, 13.5, palette::INK).flex_1())
            })
            .collect();

        let dismiss = move || {
            sound::play(Cue::Tap, 0.25, 1.0);
            app.briefing_dismissed.set(Some((round, seat)));
        };

        let close_btn = view()
            .px(px(9.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(hexa(palette::INK, 0.1))
            .active(|s| s.opacity(0.65).scale(0.95))
            .on_press(dismiss)
            .child(bold("Dismiss", 11.5, palette::INK));

        let card = view()
            .w_full()
            .max_w(px(340.0))
            .bg_linear(deg(180.0))
            .gradient_from(hex(0xfcf7eb))
            .gradient_to(hex(0xf0e6ce))
            .rounded(px(18.0))
            .border_2()
            .border_color(hex(palette::GOLD))
            .shadow_lg()
            .p(px(12.0))
            .gap(px(8.0))
            .bind_motion(&motion().entering(MotionPreset::PopIn))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(star_icon(16.0))
                            .child(bold(format!("Round {round} · Turn Briefing"), 15.0, palette::INK)),
                    )
                    .child(close_btn),
            )
            .child(view().gap(px(6.0)).child(rows));

        Some(
            view()
                .absolute()
                .top(px(top_inset))
                .bottom(px(bottom_inset))
                .left(px(left_inset))
                .right(px(right_inset))
                .items_center()
                .justify_center()
                .pointer_events(PointerEvents::BoxNone)
                .child(card),
        )
    })
}

/// The game screen: the board, the turn frame, the HUD, the celebrations.
pub fn game_screen(app: AppState) -> impl IntoElement {
    // The clock rests in the background; coming back, it picks up again.
    effect(move || {
        if lifecycle() != nsh_core::platform::Lifecycle::Background {
            untracked(move || app.resume_clock());
        }
    });
    // Music plays while a match is on screen, in front, if the player wants it.
    effect(move || {
        let on = app.music_on.get() && lifecycle() != nsh_core::platform::Lifecycle::Background;
        untracked(move || app.play_music(on));
    });
    cleanup(move || app.play_music(false));
    // Leave a selection that no longer applies (the unit died, the 7 passed).
    effect(move || {
        let mode = untracked(move || app.mode.get());
        let (stale, inactive) = app.view.with(|v| {
            let Some(view_) = v.as_ref() else { return (false, false) };
            let Some(g) = view_.game.as_ref() else { return (false, false) };
            let stale = match mode {
                Mode::Unit(u) | Mode::MageSpell(u, _) => g.unit(u).is_none_or(|u| !u.ready()),
                Mode::Idle => false,
                _ => !g.is_active(view_.seat),
            };
            (stale, !g.is_active(view_.seat))
        });
        if stale {
            app.mode.set(Mode::Idle);
        }
        if inactive {
            app.confirm_attack.set(None);
            app.raid_picker.set(None);
            app.mage_upgrade.set(None);
        }
    });
    view()
        .flex_1()
        .bg(hex(palette::TABLE))
        .child(board::board_view(app))
        .child(turn_glow(app))
        .child(top(app))
        .child(turn_briefing_overlay(app))
        .child(recenter_button(app))
        .child(undo_button(app))
        .child(trade::trade_offer(app))
        .child(bottom(app))
        .child(dock_snap_preview(app))
        .child(sheets::winner(app))
        .child(fx::fx_layer(app))
        .child(sheets::item_card(app))
        .child(sheets::spellbook(app))
        .child(sheets::attack_confirm(app))
        .child(sheets::raid_picker(app))
        .child(sheets::mage_upgrade(app))
        .child(sheets::menu(app))
        .child(sheets::ended(app))
}
