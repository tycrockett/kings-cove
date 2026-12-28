//! Everything over the board: players at the top, the compact board-first dock
//! (resource stockpiles + net income, contextual board actions, and End Turn),
//! history, and reactions. Trading lives in [`crate::trade`] and modal sheets
//! in [`crate::sheets`].

use std::cell::Cell;
use std::rc::Rc;

use kings_cove_engine::{
    Action, ActionEconomyImpact, Blockade, BlockerReason, BuildingKind, Event, Faction, Game, Phase, PlayerId,
    RepairTarget, Resource, ResourceConsumptionSource, ResourceDelta, ResourceProductionSource, Resources, Season,
    SeasonalModifiers, SetupPlacing, Target, TileBuildingKind, TileId, UnitId, UnitKind, VictoryReason, balance,
};
use kings_cove_protocol::{Reaction, SentReaction};
use nsh_core::{LayoutCurve, LayoutTransition, MouseEvent, TouchPhase, element::TouchEvent, prelude::*};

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

/// A pill button: `fill` colors it, `enabled` dims it, framed with crisp Tiny Swords ink rim.
pub fn pill(text_: impl Into<String>, fill: u32, fg: u32, enabled: bool, on: impl Fn() + 'static) -> View {
    let v = view()
        .px(px(14.0))
        .py(px(9.0))
        .rounded(px(16.0))
        .items_center()
        .justify_center()
        .bg(hex(fill))
        .border_1()
        .border_color(hexa(palette::INK, 0.35))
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
                }))
                .child(
                    view()
                        .gap(px(4.0))
                        .child(crate::choice(
                            "Spectator",
                            &[true, false],
                            app.spectator_on.get(),
                            true,
                            text,
                            move |on| app.set_spectator(on),
                        ))
                        .child(label(
                            "Follow other players' turns & slow bot moves",
                            11.5,
                            palette::MUTED,
                        )),
                ),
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
        .bg(hexa(palette::PAPER, 0.98))
        .rounded(px(14.0))
        .border_2()
        .border_color(hexa(palette::WOOD, 0.72))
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

pub(crate) fn buildings_icon_for(s: f32, color: u32, faction: Faction) -> impl IntoElement {
    glyph_icon(Glyph::FactionBuilding(BuildingKind::City, faction), color, s * 1.15, s)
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
            view().flex_row().items_center().gap(px(2.0)).child(resource_icon(r, icon)).child(bold(
                cost.get(r).to_string(),
                font,
                if short { palette::DANGER } else { palette::INK },
            ))
        })
        .collect();
    view().flex_row().items_center().gap(px(5.0)).child(cells)
}

pub(crate) fn format_delta(d: i32) -> (String, u32) {
    if d > 0 {
        (format!("+{d}"), palette::GO)
    } else if d < 0 {
        (format!("{d}"), palette::DANGER)
    } else {
        ("0".to_owned(), palette::MUTED)
    }
}

/// Structured, column-aligned preview of an action's recurring per-turn delta
/// alongside projected net income before and after.
pub(crate) fn economy_impact_table(
    impact: &ActionEconomyImpact,
    left_header: Option<&str>,
    boxed: bool,
    on_gold: bool,
    compact: bool,
) -> Option<View> {
    if !impact.affects_recurring() {
        return None;
    }
    let affected = impact.affected_resources();
    if affected.is_empty() {
        return None;
    }

    let has_prod = impact.production_delta != ResourceDelta::ZERO;
    let has_upkeep = impact.upkeep_delta != ResourceDelta::ZERO;
    let has_trade = impact.trade_delta != ResourceDelta::ZERO;
    let header_left = left_header.unwrap_or(match (has_prod, has_upkeep, has_trade) {
        (false, true, false) => "Upkeep",
        (true, false, false) => "Income",
        (false, false, true) => "Trade",
        _ => "Per turn",
    });

    let deficit = impact.introduces_deficit();
    let hdr_font = if compact { 9.0 } else { 10.5 };
    let val_font = if compact { 10.5 } else { 12.0 };
    let before_font = if compact { 10.0 } else { 11.5 };
    let icon = if compact { 13.0 } else { 15.0 };
    let col_gap = if compact { 14.0 } else { 18.0 };

    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(col_gap))
        .child(label(header_left, hdr_font, palette::MUTED))
        .child(label("Net / turn", hdr_font, palette::MUTED));

    let divider_color = if deficit && !on_gold { hexa(palette::DANGER, 0.16) } else { hexa(palette::INK, 0.08) };
    let divider = view().h(px(1.0)).bg(divider_color);

    let rows: Vec<View> = affected
        .into_iter()
        .map(|r| {
            let before = impact.net_before.get(r);
            let after = impact.net_after.get(r);
            let delta = after - before;
            let (d_str, d_col) = format_delta(delta);
            let (b_str, _) = format_delta(before);
            let (a_str, a_col) = format_delta(after);

            let left = view()
                .flex_row()
                .items_center()
                .gap(px(if compact { 4.0 } else { 5.0 }))
                .child(resource_icon(r, icon))
                .child(bold(d_str, val_font, d_col));
            let right = view()
                .flex_row()
                .items_center()
                .gap(px(3.0))
                .child(label(b_str, before_font, palette::MUTED))
                .child(label("→", before_font, palette::MUTED))
                .child(bold(a_str, val_font, a_col));

            view().flex_row().items_center().justify_between().gap(px(col_gap)).child(left).child(right)
        })
        .collect();

    let table = view()
        .items_stretch()
        .gap(px(if compact { 3.5 } else { 5.0 }))
        .child(header)
        .child(divider)
        .child(view().items_stretch().gap(px(if compact { 3.0 } else { 4.5 })).child(rows));

    if boxed {
        let (bg, border) = if on_gold {
            (hexa(0xffffff, 0.72), hexa(palette::INK, 0.12))
        } else if deficit {
            (hexa(palette::DANGER, 0.08), hexa(palette::DANGER, 0.28))
        } else {
            (hex(palette::PAPER), hexa(palette::INK, 0.08))
        };
        Some(
            table
                .px(px(if compact { 8.0 } else { 10.0 }))
                .py(px(if compact { 5.5 } else { 7.0 }))
                .rounded(px(9.0))
                .bg(bg)
                .border_1()
                .border_color(border),
        )
    } else {
        Some(table)
    }
}

/// Compact single-line recurring economy strip for action cards (e.g.
/// `Upkeep  [F] -1  [I] -1`); full `before → after` projections preview live
/// on the resource bar.
fn economy_impact_strip(impact: &ActionEconomyImpact, on_gold: bool) -> Option<View> {
    if !impact.affects_recurring() {
        return None;
    }
    let affected = impact.affected_resources();
    if affected.is_empty() {
        return None;
    }

    let has_prod = impact.production_delta != ResourceDelta::ZERO;
    let has_upkeep = impact.upkeep_delta != ResourceDelta::ZERO;
    let has_trade = impact.trade_delta != ResourceDelta::ZERO;
    let header_left = match (has_prod, has_upkeep, has_trade) {
        (false, true, false) => "Upkeep",
        (true, false, false) => "Income",
        (false, false, true) => "Trade",
        _ => "/ turn",
    };

    let deficit = impact.introduces_deficit();
    let (bg, border) = if on_gold {
        (hexa(0xffffff, 0.72), hexa(palette::INK, 0.12))
    } else if deficit {
        (hexa(palette::DANGER, 0.09), hexa(palette::DANGER, 0.28))
    } else {
        (hex(palette::PAPER), hexa(palette::INK, 0.08))
    };
    let label_col = if deficit && !on_gold { palette::DANGER } else { palette::MUTED };

    let deltas: Vec<View> = affected
        .into_iter()
        .map(|r| {
            let delta = impact.net_after.get(r) - impact.net_before.get(r);
            let (d_str, d_col) = format_delta(delta);
            view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(resource_icon(r, 12.0))
                .child(bold(d_str, 10.0, d_col))
        })
        .collect();

    Some(
        view()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .px(px(6.5))
            .py(px(3.5))
            .rounded(px(7.0))
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(label(header_left, 9.5, label_col))
            .child(view().flex_row().items_center().gap(px(5.5)).child(deltas)),
    )
}

/// Attaches hover handlers to an action card so the resource bar previews its
/// projected `before → after` net income while the pointer is over the card.
fn with_economy_preview(card: View, app: AppState, impact: Option<&ActionEconomyImpact>) -> View {
    let Some(imp) = impact.filter(|i| i.affects_recurring()).cloned() else {
        return card;
    };
    let enter_imp = imp.clone();
    let leave_imp = imp;
    card.on_mouse_enter(move |_: &MouseEvent| {
        app.economy_preview.set(Some(enter_imp.clone()));
    })
    .on_mouse_leave(move |_: &MouseEvent| {
        app.economy_preview.update(|cur| {
            if cur.as_ref() == Some(&leave_imp) {
                *cur = None;
            }
        });
    })
}

/// Resolves the recurring economy impact currently previewed on the resource bar:
/// explicit card hover > active Recruit/MageSpell targeting > single available
/// recurring-impact action on an inspected board element.
fn active_economy_preview(app: AppState) -> Option<ActionEconomyImpact> {
    if app.is_spectating() {
        return None;
    }
    let mode = app.mode.get();
    let inspect = app.inspect.get();
    if let Some(imp) = app.economy_preview.get()
        && imp.affects_recurring()
        && (inspect.is_some() || !matches!(mode, Mode::Idle))
    {
        return Some(imp);
    }
    app.view.with(|v| {
        let mv = v.as_ref()?;
        let g = mv.game.as_ref()?;
        let seat = mv.seat;
        match mode {
            Mode::MageSpell(unit_id, spell) => {
                let ctx = g.unit_context(seat, unit_id)?;
                let opt = ctx.mage_spells.into_iter().find(|s| s.spell == spell)?;
                return opt.economy_impact.filter(ActionEconomyImpact::affects_recurring);
            }
            _ => {}
        }
        let inspect = inspect?;
        let mut candidates: Vec<ActionEconomyImpact> = Vec::new();
        match inspect {
            Inspect::Vertex(vertex) => {
                let ctx = g.vertex_context(seat, vertex);
                if let Some(opt) = ctx.build_outpost
                    && opt.available
                    && opt.economy_impact.affects_recurring()
                {
                    candidates.push(opt.economy_impact);
                }
                if let Some(up) = ctx.upgrade
                    && up.available
                    && up.economy_impact.affects_recurring()
                {
                    candidates.push(up.economy_impact);
                }
            }
            Inspect::Tile(tile) => {
                let ctx = g.tile_context(seat, tile);
                if let Some(opt) = ctx.toggle_pause
                    && opt.available
                    && opt.economy_impact.affects_recurring()
                {
                    candidates.push(opt.economy_impact);
                }
                for opt in ctx.build_options {
                    if opt.available && opt.economy_impact.affects_recurring() {
                        candidates.push(opt.economy_impact);
                    }
                }
            }
            Inspect::Edge(edge) => {
                let ctx = g.edge_context(seat, edge);
                if let Some(opt) = ctx.build_road
                    && opt.available
                    && opt.economy_impact.affects_recurring()
                {
                    candidates.push(opt.economy_impact);
                }
            }
        }
        if candidates.len() == 1 { candidates.pop() } else { None }
    })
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

/// Faction-aware history line for an event, using each player's faction names.
pub fn describe_for(names: &[String], factions: &[Faction], e: &Event) -> Option<String> {
    let n = |p: PlayerId| rules::player_name(names, p);
    let fac = |p: PlayerId| factions.get(p.index()).copied().unwrap_or_default();
    let bname = |p: PlayerId, k: BuildingKind| k.name_for(fac(p));
    let caster = |p: PlayerId| if fac(p) == Faction::Undead { "necromancer" } else { "mage" };
    let blocker = |p: PlayerId| if fac(p) == Faction::Undead { "skeleton" } else { "knight" };
    Some(match e {
        Event::TurnStarted { player, round } => format!("Round {round}: {}'s turn", n(*player)),
        Event::Produced { player, resource, amount, .. } => {
            format!("{} harvested {amount} {}", n(*player), resource.name())
        }
        Event::ManaGenerated { player, amount, .. } => {
            format!("{} generated +{amount} Mana", n(*player))
        }
        Event::UpkeepPaid { player, resources } => format!("{} paid upkeep: {resources}", n(*player)),
        Event::SettlementWinterDeficit { owner, kind, damage, hp_left, .. } => {
            if *damage > 0 {
                format!("{}'s {} froze in Winter (-{damage} HP, {hp_left} left)", n(*owner), kind.name())
            } else {
                format!("{}'s {} went cold in Winter (recruitment locked)", n(*owner), kind.name())
            }
        }
        Event::StorageClamped { player, lost } => {
            format!("{}'s storage overflowed ({lost} lost at cap)", n(*player))
        }
        Event::TileBuildingStatusChanged { owner, kind, inactive, .. } => match inactive {
            Some(reason) => {
                format!("{}'s {} became inactive ({})", n(*owner), kind.name(), rules::inactive_label(*reason))
            }
            None => format!("{}'s {} is active again", n(*owner), kind.name()),
        },
        Event::TileBuildingPauseChanged { owner, kind, paused, resume_pending, .. } => {
            if *paused {
                format!("{} paused their {}", n(*owner), kind.name())
            } else if *resume_pending {
                format!("{} queued {} to resume next turn", n(*owner), kind.name())
            } else {
                format!("{} resumed their {}", n(*owner), kind.name())
            }
        }
        Event::TileBuildingDecayed { owner, kind, damage, destroyed, .. } => {
            if *destroyed {
                format!("{}'s {} collapsed from unpaid upkeep", n(*owner), kind.name())
            } else {
                format!("{}'s {} decayed from unpaid upkeep (-{damage} HP)", n(*owner), kind.name())
            }
        }
        Event::UnitUpkeepDeficit { owner, deficit, damage, .. } => {
            if matches!(deficit, kings_cove_engine::UnitDeficit::UnfundedNecromancer) {
                format!("{}'s necromancer is drained (spawning halted)", n(*owner))
            } else if *damage > 0 {
                format!("{}'s unit suffered {} (-{damage} HP)", n(*owner), rules::deficit_label(*deficit))
            } else {
                format!("{}'s unit suffered {}", n(*owner), rules::deficit_label(*deficit))
            }
        }
        Event::ProductionBlocked { .. } => "A bandit blocked production".to_owned(),
        Event::BuiltRoad { player, .. } => format!("{} built a road", n(*player)),
        Event::Built { player, kind, .. } => {
            format!("{} placed {} {}", n(*player), article_for(*kind, fac(*player)), bname(*player, *kind))
        }
        Event::Upgraded { player, to, .. } => format!("{} upgraded to a {}", n(*player), bname(*player, *to)),
        Event::TileBuildingBuilt { player, kind, .. } => format!("{} built a {}", n(*player), kind.name()),
        Event::UnitSpawned { owner, kind, .. } => format!("{}'s {} spawned", n(*owner), kind.name()),
        Event::UnitPromoted { player, kind, level, .. } => {
            format!("{}'s {} promoted to Lv {level}", n(*player), kind.name())
        }
        Event::MageUpgraded { player, branch, level, .. } => {
            format!("{} upgraded a {} to {} Lv {level}", n(*player), caster(*player), branch.name())
        }
        Event::Summoned { player, kind, .. } => format!("{}'s {} summoned a {}", n(*player), caster(*player), kind.name()),
        Event::SummonDismissed { player, .. } => format!("{}'s summon dissipated", n(*player)),
        Event::UnitMoved { player, .. } => format!("{} moved a unit", n(*player)),
        Event::UnitAttacked { attacker, damage, .. } => format!("{} attacked ({damage} dmg)", n(*attacker)),
        Event::UnitDamaged { .. } | Event::RobberDamaged { .. } => return None,
        Event::UnitDied { player, kind, .. } => format!("{}'s {} fell", n(*player), kind.name()),
        Event::RobberKilled { by, bounty, .. } => {
            if bounty.is_empty() {
                format!("{} defeated a bandit", n(*by))
            } else {
                format!("{} defeated a bandit (+{bounty})", n(*by))
            }
        }
        Event::BuildingDamaged { owner, kind, hp_left, .. } => {
            format!("{}'s {} took damage ({hp_left} HP left)", n(*owner), bname(*owner, *kind))
        }
        Event::BuildingDestroyed { attacker, owner, kind, .. } => {
            format!("{} destroyed {}'s {}", n(*attacker), n(*owner), bname(*owner, *kind))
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
        Event::SoulTollHarvested { player, mana, .. } => format!("{} reaped +{mana} Mana (Soul Toll)", n(*player)),
        Event::TideOfferingPaid { player, food, mana } => {
            format!("{} offered {food} Food for +{mana} Mana", n(*player))
        }
        Event::MireCurseStruck { caster, victim, damage, .. } => {
            format!("{}'s Sea-Mist withered {}'s unit ({damage} dmg)", n(*caster), n(*victim))
        }
        Event::FeralBite { player, friendly_fire, .. } => {
            if *friendly_fire {
                format!("{}'s feral skeleton gnawed its own building!", n(*player))
            } else {
                format!("{}'s feral skeleton lashed out!", n(*player))
            }
        }
        Event::BonePileDropped { .. } => return None,
        Event::BonePileCleared { player, .. } => format!("{} cleared a bone pile", n(*player)),
        Event::BonePileRaised { player, .. } => format!("{} raised a skeleton from fallen bones", n(*player)),
        Event::TileDiseased { .. } => "Unburied bones turned a tile diseased".to_owned(),
        Event::DiseaseStruck { player, damage, destroyed, .. } => {
            if *destroyed {
                format!("{}'s unit succumbed to disease", n(*player))
            } else {
                format!("{}'s unit lost {damage} HP to disease", n(*player))
            }
        }
        Event::DiseaseCleared { .. } => "Disease faded from a tile".to_owned(),
        Event::SpellCast { player, spell, .. } => format!("{} cast {}", n(*player), spell.name()),
        Event::MageSpellCast { player, spell, .. } => {
            format!("{}'s {} cast {}", n(*player), caster(*player), spell.name())
        }
        Event::ProductionStopped { spell, .. } => format!("{} stopped a harvest", rules::spell_title(*spell)),
        Event::WindfallPaid { player, gained } => format!("{} collected a windfall: {gained}", n(*player)),
        Event::ItemAppeared { .. } => "An item appeared on the island".to_owned(),
        Event::ItemFound { player, kind, count, gained, scroll, .. } => {
            format!("{} found {}", n(*player), rules::item_found(*kind, *count, gained, *scroll))
        }
        Event::ItemVanished { .. } => "An item vanished".to_owned(),
        Event::ItemStolen { .. } => "A bandit took an item".to_owned(),
        Event::SpellFaded { spell, .. } => format!("The {} faded", spell.name()),
        Event::RobberRelocated { player, .. } => format!("{} lured a roaming creature", n(*player)),
        Event::RobberWandered { .. } => "A roaming creature wandered".to_owned(),
        Event::RobberSpawned { .. } => "A roaming creature appeared".to_owned(),
        Event::SpiderWebSpun { .. } => "A Giant Spider spun a sticky web".to_owned(),
        Event::SpiderWebDamaged { damage, hp_left, .. } => {
            format!("A spider web took {damage} dmg ({hp_left} HP left)")
        }
        Event::SpiderWebDestroyed { by, .. } => match by {
            Some(p) => format!("{} cleared a spider web", n(*p)),
            None => "A spider web was cleared".to_owned(),
        },
        Event::SpiderWebFaded { .. } => "A spider web faded away".to_owned(),
        Event::UnitWebbed { player, turns, .. } => {
            format!("{}'s unit got stuck in a spider web ({turns} turns)", n(*player))
        }
        Event::UnitFreedFromWeb { player, .. } => format!("{}'s unit broke free from a spider web", n(*player)),
        Event::StoneGiantStomped { edges, .. } => {
            format!("A Stone Giant stomped, splitting {} tile edges!", edges.len())
        }
        Event::EarthCrackShrunk { rounds_remaining, .. } => {
            format!("A seismic crack narrowed ({rounds_remaining} rounds left)")
        }
        Event::EarthCrackSealed { .. } => "A seismic crack sealed shut".to_owned(),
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
        Event::BlockadeLaid { player, .. } => format!("{}'s {} blockaded a tile", n(*player), blocker(*player)),
        Event::BlockadeLifting { player, free_after, .. } => {
            format!("{}'s {} is packing up its blockade (free after round {free_after})", n(*player), blocker(*player))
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
        Event::SeasonChanged { to, round, .. } => format!("Round {round}: {} — {} began", to.name(), to.theme()),
        Event::SeasonApproaching { next, .. } => format!("{} is approaching", next.name()),
        Event::SeasonalEventStarted { event, duration, .. } => {
            format!("{} ({duration} rd{}): {}", event.name(), if *duration == 1 { "" } else { "s" }, event.summary())
        }
        Event::SeasonalEventEnded { event } => format!("{} ended", event.name()),
        Event::PlayerForfeited { player } => format!("{} forfeited", n(*player)),
        Event::PlayerEliminated { player, by } => match by {
            Some(a) => format!("{} eliminated {}!", n(*a), n(*player)),
            None => format!("{} was eliminated!", n(*player)),
        },
        Event::Won { player, reason } => match reason {
            VictoryReason::LastSurvivor => format!("{} wins by conquest!", n(*player)),
            VictoryReason::Dominion { lead } => format!("{} wins by Dominion (+{lead} pts)!", n(*player)),
            VictoryReason::KingOfTheHill => format!("{} wins King of the Hill!", n(*player)),
        },
    })
}

fn article_for(kind: BuildingKind, faction: Faction) -> &'static str {
    if kind == BuildingKind::Outpost && faction == Faction::Human { "an" } else { "a" }
}

// ----- Top -----

fn avatar(color: u32, name: &str, size: f32, active: bool) -> View {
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
    color: u32,
    faction: Faction,
    buildings: u32,
}

fn turn_queue(app: AppState) -> impl IntoElement {
    let queue = computed(move || {
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now).is_some();
        app.with_display_game(now, |_, g| {
            let n = g.players.len();
            if n == 0 {
                return Vec::new();
            }
            let count = if eor { n } else { n.saturating_sub(1) };
            (1..=count)
                .map(|k| &g.players[(g.current.index() + k) % n])
                .filter(|p| !p.forfeited && !p.eliminated)
                .map(|p| Waiting {
                    id: p.id,
                    name: p.name.clone(),
                    color: palette::player_in(g, p.id),
                    faction: p.faction,
                    buildings: g.player_corner_buildings(p.id),
                })
                .collect()
        })
        .unwrap_or_default()
    });
    let row = element_ref();
    let turn = stored(None::<(Option<PlayerId>, bool)>);
    effect(move || {
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now).is_some();
        let current = app.with_display_game(now, |_, g| g.current);
        let key = Some((current, eor));
        let before = turn.replace(key);
        if before.is_some() && before != key {
            row.animate_layout(LayoutTransition::new(LayoutCurve::EaseInEaseOut, 350.0));
        }
    });
    let card = |w: ReadSignal<Waiting>| {
        dynamic(move || {
            let w = w.get();
            let buildings = view()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(buildings_icon_for(11.0, w.color, w.faction))
                .child(bold(w.buildings.to_string(), 10.0, 0xffffff));
            Some(
                view()
                    .items_center()
                    .gap(px(2.0))
                    .px(px(4.0))
                    .pt(px(4.0))
                    .pb(px(2.0))
                    .rounded(px(12.0))
                    .bg(hexa(0x000000, 0.45))
                    .child(avatar(w.color, &w.name, 24.0, false))
                    .child(buildings),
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

fn player_chip(g: &Game, p: &kings_cove_engine::Player, viewer: PlayerId, me: bool, active: bool) -> View {
    let out = p.forfeited || p.eliminated;
    let color = palette::player_in(g, p.id);
    let show_mana = g.hud_summary(p.id).show_mana;
    let bld = g.player_corner_buildings(p.id);
    let bld_label = if matches!(g.win_condition, kings_cove_engine::WinCondition::Dominion { .. }) {
        format!("{}pt", g.player_dominion_points(p.id))
    } else {
        bld.to_string()
    };
    let bld_badge = if p.eliminated {
        view()
            .px(px(5.0))
            .py(px(1.0))
            .rounded(px(6.0))
            .bg(hex(palette::DANGER))
            .child(bold("Eliminated", 9.5, 0xffffff))
    } else {
        view()
            .flex_row()
            .items_center()
            .gap(px(3.0))
            .child(buildings_icon_for(12.0, color, p.faction))
            .child(bold(bld_label, 11.0, palette::INK))
    };
    let stats = view()
        .flex_row()
        .items_center()
        .gap(px(3.0))
        .child(bld_badge)
        .child(view().w(px(3.0)))
        .child(cards_icon(12.0))
        .child(bold((p.resources.total() - p.resources.mana).to_string(), 11.0, palette::MUTED))
        .child(show_mana.then(|| {
            view()
                .flex_row()
                .items_center()
                .gap(px(1.5))
                .child(view().w(px(3.0)))
                .child(resource_icon(Resource::Mana, 12.0))
                .child(bold(format!("{}/{}", p.resources.mana, g.mana_capacity(p.id)), 11.0, palette::MANA))
        }));
    let ally = g.is_team_game() && !me && g.are_allies(p.id, viewer);
    let tag = if p.eliminated {
        " · eliminated"
    } else if p.forfeited {
        " · out"
    } else if ally {
        " · ally"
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
        .child(avatar(color, &p.name, 28.0, active))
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

fn end_of_round_chip(round: u32) -> View {
    let badge = view()
        .size(px(28.0))
        .rounded(px(14.0))
        .bg(hex(0x3d4750))
        .border_2()
        .border_color(hex(palette::GOLD))
        .items_center()
        .justify_center()
        .child(bold(format!("R{round}"), 10.5, palette::GOLD));
    view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .pl(px(4.0))
        .pr(px(10.0))
        .py(px(4.0))
        .rounded(px(18.0))
        .bg(hexa(palette::PAPER, 1.0))
        .border_2()
        .border_color(hex(palette::GOLD))
        .child(badge)
        .child(
            view()
                .gap(px(1.0))
                .child(bold("End of round", 11.5, palette::INK).number_of_lines(1))
                .child(label(format!("Round {round}"), 10.5, palette::MUTED).number_of_lines(1)),
        )
        .shadow_lg()
}

fn players_bar(app: AppState) -> impl IntoElement {
    let everyone = move || {
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now).is_some();
        app.with_display_game(now, |mv, g| {
            let spec = mv.tournament.as_ref().is_some_and(|t| t.spectating);
            let finished = matches!(g.phase, Phase::Finished { .. });
            let chips: Vec<View> = g
                .players
                .iter()
                .map(|p| player_chip(g, p, mv.seat, !spec && p.id == mv.seat, !eor && p.id == g.current && !finished))
                .collect();
            view().gap(px(5.0)).items_start().child(chips)
        })
    };
    let current = move || {
        app.replay_step.get();
        let now = app.clock.get_untracked();
        if app.end_of_round_at(now).is_some() {
            return None;
        }
        app.with_display_game(now, |_, g| g.current)
    };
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
                            app.replay_step.get();
                            let now = app.clock.get_untracked();
                            let eor = app.end_of_round_at(now);
                            app.with_display_game(now, |mv, g| {
                                let finished = matches!(g.phase, Phase::Finished { .. });
                                let chip = if let Some(round) = eor.filter(|_| !finished) {
                                    end_of_round_chip(round)
                                } else {
                                    let spec = mv.tournament.as_ref().is_some_and(|t| t.spectating);
                                    let current = &g.players[g.current.index()];
                                    player_chip(g, current, mv.seat, !spec && current.id == mv.seat, !finished)
                                };
                                chip.active(|s| s.opacity(0.8))
                                    .on_press(move || app.players_open.update(|o| *o = !*o))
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
            VictoryReason::LastSurvivor => format!("{} wins by conquest!", rules::player_name(names, winner)),
            VictoryReason::Dominion { lead } => {
                format!("{} wins by Dominion (+{lead} pts)!", rules::player_name(names, winner))
            }
            VictoryReason::KingOfTheHill => {
                format!("{} wins King of the Hill!", rules::player_name(names, winner))
            }
        },
        Phase::Setup { step, placing } if g.current == seat => match placing {
            SetupPlacing::Building => {
                let kind_name = g.setup_building_kind(step).name_for(g.faction_of(seat));
                if g.home_island(seat).is_empty() {
                    format!("Tap a glowing spot for your starting {kind_name}")
                } else {
                    format!("Tap a glowing spot on your home island for your starting {kind_name}")
                }
            }
            SetupPlacing::Road { .. } => "Tap a glowing edge for a road beside it".to_owned(),
        },
        Phase::Setup { .. } => return None,
        Phase::Playing if g.current != seat => return None,
        Phase::Playing => match app.mode.get() {
            Mode::Road => "Tap a glowing edge to build a road".to_owned(),
            Mode::Outpost => {
                let fac = g.faction_of(seat);
                format!(
                    "Tap a glowing spot on your roads for {} {}",
                    article_for(BuildingKind::Outpost, fac),
                    BuildingKind::Outpost.name_for(fac)
                )
            }
            Mode::Cast(spell, first) => rules::spell_hint(spell, first.is_some()),
            Mode::MageSpell(_, spell) => rules::spell_hint(spell, false),
            Mode::ConfirmAttack(u, target) => match g.combat_preview(u, target) {
                Ok(preview) => {
                    let multi = attack_target_tile(g, target).is_some_and(|tile| {
                        g.unit_context(seat, u).is_some_and(|ctx| {
                            ctx.attack_previews
                                .iter()
                                .filter(|p| attack_target_tile(g, p.target) == Some(tile))
                                .count()
                                > 1
                        })
                    });
                    if multi {
                        format!(
                            "Tap again to attack {} ({}) · or pick unit/building below",
                            rules::target_label(g, names, target),
                            rules::combat_preview_badge(&preview)
                        )
                    } else {
                        format!(
                            "Tap again to attack {} ({})",
                            rules::target_label(g, names, target),
                            rules::combat_preview_badge(&preview)
                        )
                    }
                }
                Err(_) => "Tap target again to attack".to_owned(),
            },
            Mode::ConfirmWardMove(_, _) => {
                format!("Enemy ward: takes {} dmg on entry — tap again to confirm", balance::WARD_DAMAGE)
            }
            Mode::ConfirmGroupAttack(tile, filter, target) => {
                match crate::board::plan_group_attack(g, seat, tile, filter, target) {
                    Some(plan) => {
                        let suffix = if plan.kills {
                            format!("{}× · -{} HP · KILL", plan.attackers, plan.total_damage)
                        } else {
                            format!("{}× · -{} HP ({}→{})", plan.attackers, plan.total_damage, plan.hp_before, plan.hp_after)
                        };
                        format!("Tap again to attack {} ({suffix})", rules::target_label(g, names, target))
                    }
                    None => "Tap target again to attack".to_owned(),
                }
            }
            Mode::ConfirmGroupWardMove(tile, filter, to) => {
                let count = crate::board::plan_group_move_units(g, seat, tile, filter, to).len();
                format!(
                    "Enemy ward: {count} {} take {} dmg each — tap again to confirm",
                    if count == 1 { "unit will" } else { "units will" },
                    balance::WARD_DAMAGE
                )
            }
            Mode::TileUnits(tile, filter) => {
                if let Some(necro_id) = crate::board::tile_warband_necro(g, seat, tile, filter) {
                    let carried = g.necro_carried_skeletons(seat, necro_id).len();
                    let max_carry = g.necro_retinue_max();
                    let opts = crate::board::options(g, seat, Mode::TileUnits(tile, filter));
                    let mut hints = Vec::new();
                    if opts.iter().any(|o| o.kind == crate::board::OptKind::Move) {
                        hints.push("Gold: move warband");
                    }
                    if opts.iter().any(|o| o.kind == crate::board::OptKind::Attack) {
                        hints.push("Red: attack together");
                    }
                    hints.push("Tap tile for solo Necromancer");
                    format!("Necromancer · Herd {carried}/{max_carry} · {}", hints.join(" · "))
                } else {
                    let units = crate::board::tile_group_units_filtered(g, seat, tile, filter);
                    let count = units.len();
                    let opts = crate::board::options(g, seat, Mode::TileUnits(tile, filter));
                    let mut hints = Vec::new();
                    if opts.iter().any(|o| o.kind == crate::board::OptKind::Move) {
                        hints.push("Gold: move all");
                    }
                    if opts.iter().any(|o| o.kind == crate::board::OptKind::Attack) {
                        hints.push("Red: attack together");
                    }
                    hints.push("Tap tile to cycle");
                    let who = match filter {
                        Some(k) => format!("{count} {}", if count == 1 { rules::unit_title(k) } else { rules::unit_plural(k) }),
                        None => format!("{count} units"),
                    };
                    format!("{who} selected · {}", hints.join(" · "))
                }
            }
            Mode::Unit(u) => match g.unit_context(seat, u) {
                Some(ctx) if ctx.unit.is_webbed() => format!(
                    "{} is webbed ({}t left · stasis: cannot move, attack, or be attacked)",
                    rules::unit_title(ctx.unit.kind),
                    ctx.unit.webbed_turns
                ),
                Some(ctx) => match ctx.unit.blockade {
                    Some(Blockade::Holding) => {
                        format!("{} holds a blockade: lift it below to free the unit", rules::unit_title(ctx.unit.kind))
                    }
                    Some(Blockade::Lifting { free_after }) => {
                        format!("{} packing up blockade (free after round {free_after})", rules::unit_title(ctx.unit.kind))
                    }
                    None => {
                        let deg = if ctx.unsupplied {
                            if ctx.unit.kind == UnitKind::Necromancer {
                                " · Drained (spawning halted)"
                            } else {
                                " · Unsupplied (-1 dmg)"
                            }
                        } else {
                            ""
                        };
                        let unb = if ctx.unbound {
                            " · Feral (uncontrolled — wanders & bites)"
                        } else {
                            ""
                        };
                        let ret = if let Some(cap) = ctx.necro_retinue {
                            let mist = if g.is_dried_mist() { " · Dried Mist" } else { "" };
                            format!(" · Herd {}/{} · Pull {}t{mist}", cap.occupied, cap.max, ctx.necro_tether_radius)
                        } else {
                            String::new()
                        };
                        let lv = if ctx.unit.level > 0 {
                            match ctx.next_level_xp {
                                Some(need) => format!(" Lv {} ({}/{need} XP)", ctx.unit.level, ctx.unit.xp),
                                None => format!(" Lv {}", ctx.unit.level),
                            }
                        } else {
                            String::new()
                        };
                        let act = if ctx.unit.attacked_this_turn {
                            " · Attacked"
                        } else if ctx.unit.cast_this_turn {
                            " · Cast"
                        } else if !ctx.unit.action_ready {
                            " · Acted"
                        } else {
                            " · Action ready"
                        };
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
                            "{}{lv} ({}/{} HP · {} MP{deg}{unb}{ret}{act}) · {tail}",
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
                None if ctx.plains => "Plains".to_owned(),
                None if ctx.barren => "Barren".to_owned(),
                None => format!("{}{}", ctx.resource.name(), if ctx.rich { " · Rich (2×)" } else { "" }),
            };
            if let Some(tb) = ctx.tile_building {
                let status = match tb.inactive {
                    Some(r) => format!(" [{}]", rules::inactive_label(r)),
                    None => String::new(),
                };
                let cap = ctx
                    .tile_building_capacity
                    .map(|c| format!(" · {}", rules::capacity_label(c)))
                    .unwrap_or_default();
                let market = ctx.market_rate.map(|r| format!(" · {r}:1 Sell")).unwrap_or_default();
                s += &format!(
                    " · {}'s {} ({}/{} HP){cap}{market}{status}",
                    n(tb.owner),
                    tb.kind.name(),
                    tb.hp,
                    tb.kind.max_hp()
                );
            }
            for &uid in &ctx.unit_ids {
                if let Some(u) = g.unit(uid) {
                    let blockade = match u.blockade {
                        None => String::new(),
                        Some(Blockade::Holding) => " blockading".to_owned(),
                        Some(Blockade::Lifting { free_after }) => {
                            format!(" packing up (free after round {free_after})")
                        }
                    };
                    let lv = if u.level > 0 { format!(" Lv {}", u.level) } else { String::new() };
                    let deg = if g.is_unit_unsupplied(u) {
                        if u.kind == UnitKind::Necromancer { " [drained]" } else { " [unsupplied]" }
                    } else {
                        ""
                    };
                    let unb = if g.is_feral_skeleton(u) { " [feral]" } else { "" };
                    let web = if u.is_webbed() {
                        format!(" [webbed {}t · stasis]", u.webbed_turns)
                    } else {
                        String::new()
                    };
                    s += &format!(
                        " · {}'s {}{lv} ({}/{} HP){blockade}{deg}{unb}{web}{}",
                        n(u.owner),
                        u.kind.name(),
                        u.hp,
                        u.max_hp(),
                        if u.is_webbed() || u.ready() { "" } else { " (resting)" }
                    );
                }
            }
            if ctx.drowned_ground {
                if g.is_dried_mist() {
                    s += " · Dried Mist (Summer)";
                } else {
                    s += " · Drowned Ground (+1 HP/t)";
                }
            }
            if let Some(bp) = ctx.bone_pile {
                s += &format!(" · Fallen Bones (clear before round {} or turns diseased)", bp.last_round);
            }
            if let Some(dt) = ctx.diseased {
                s += &format!(" · Diseased (-{} HP/t living · ends after round {})", balance::DISEASED_TILE_DAMAGE, dt.last_round);
            }
            if let Some(ref r) = ctx.robber {
                let role = match r.kind {
                    kings_cove_engine::RobberKind::Bandit => "blocks tile",
                    kings_cove_engine::RobberKind::Spider => "Autumn weaver · spins webs",
                    kings_cove_engine::RobberKind::StoneGiant => "Summer earthshaker · immune to Lure & Press-Gang",
                };
                s += &format!(" · {} ({}/{} HP, {role})", r.kind.title(), r.hp, r.max_hp());
            }
            if let Some(w) = ctx.spider_web {
                s += &format!(
                    " · Spider Web ({}/{} HP · traps entering units for {}t · ends after round {})",
                    w.hp,
                    balance::SPIDER_WEB_HP,
                    balance::SPIDER_WEB_STUCK_TURNS,
                    w.last_round
                );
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
                s += &match (ctx.structure_holder, ctx.structure_capturer) {
                    (Some(p), Some(cap)) => {
                        format!(" · {} held by {} · {} capturing (1 turn)", kind.name(), n(p), n(cap))
                    }
                    (Some(p), None) => format!(" · {} held by {} ({gain})", kind.name(), n(p)),
                    (None, Some(cap)) => format!(" · {} · {} capturing (1 turn)", kind.name(), n(cap)),
                    (None, None) if ctx.robber.is_some() => format!(" · {} seized by a bandit", kind.name()),
                    (None, None) => format!(" · empty {}: stand 1 turn to capture ({gain})", kind.name()),
                };
            }
            s
        }
        Inspect::Vertex(v) => {
            let ctx = g.vertex_context(seat, v);
            match ctx.building {
                Some(b) => {
                    let owner_fac = g.faction_of(b.owner);
                    let stand = if b.final_stand_granted && ctx.is_final_settlement { " · Final Stand" } else { "" };
                    let mana = if b.kind == BuildingKind::City {
                        let bonus = if owner_fac == Faction::Undead {
                            balance::BONEKEEP_MANA_CAPACITY
                        } else {
                            balance::CASTLE_MANA_CAPACITY
                        };
                        format!(" · +{bonus} Mana cap")
                    } else {
                        String::new()
                    };
                    let cap = ctx
                        .building_capacity
                        .map(|c| format!(" · {}", rules::capacity_label(c)))
                        .unwrap_or_default();
                    format!(
                        "{}'s {} ({}/{} HP) · {}/tile{mana}{cap}{stand}",
                        n(b.owner),
                        b.kind.name_for(owner_fac),
                        b.hp,
                        ctx.max_hp,
                        b.kind.yield_per_tile()
                    )
                }
                None => "Empty corner".to_owned(),
            }
        }
        Inspect::Edge(e) => {
            let ctx = g.edge_context(seat, e);
            if let Some((rem, total)) = ctx.crack_rounds {
                format!("Seismic crack ({rem}/{total} rounds left · blocks movement, melee & roads)")
            } else {
                match ctx.road {
                    Some(r) => format!("{}'s road ({}/{} HP)", n(r.owner), r.hp, ctx.max_hp),
                    None => "Open edge".to_owned(),
                }
            }
        }
    }
}

/// Compact seasonal icon badge, `s` points across.
fn season_badge_icon(season: Season, s: f32) -> impl IntoElement {
    canvas(move || art::season_icon(Painter::new(), season, (s / 2.0, s / 2.0), s * 0.46)).size(px(s))
}

/// Compact tappable Season Indicator pill placed in the top-right HUD stack.
fn season_indicator(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let (season, approaching, active_event, warning) = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let warn = if app.is_spectating() { None } else { g.starvation_warning(mv.seat) };
            Some((g.season.current, g.season.approaching, g.season.active_event, warn))
        })?;
        let open = app.season_open.get();
        let accent = palette::season_accent(season);
        let next = season.next();
        let pill = view()
            .test_id("season-indicator")
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .px(px(9.0))
            .py(px(4.0))
            .rounded(px(12.0))
            .bg(if open { hex(0xfff4d6) } else { hexa(palette::PAPER, 0.94) })
            .border_1()
            .border_color(if open { hex(accent) } else { hexa(accent, 0.72) })
            .shadow_md()
            .active(|s| s.opacity(0.75).scale(0.97))
            .on_press(move || {
                sound::play(Cue::Tap, 0.25, 1.0);
                app.economy_resource.set(None);
                app.history_open.set(false);
                app.reactions_open.set(false);
                app.players_open.set(false);
                app.dismiss_briefing();
                app.season_open.update(|o| *o = !*o);
            })
            .child(season_badge_icon(season, 15.0))
            .child(bold(season.name(), 11.5, palette::INK))
            .child(active_event.map(|ev| {
                let col = if ev.event.is_positive() { palette::GO } else { palette::WARM };
                view()
                    .px(px(5.0))
                    .py(px(1.5))
                    .rounded(px(7.0))
                    .bg(hexa(col, 0.16))
                    .child(bold(ev.event.name(), 9.5, col))
            }))
            .child(approaching.then(|| {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(2.0))
                    .child(bold("→", 10.5, palette::season_accent(next)))
                    .child(season_badge_icon(next, 12.0))
            }));

        let warn_chip = warning.map(|w| {
            let (msg, urgent) = rules::starvation_warning_text(&w);
            let col = if urgent { palette::DANGER } else { palette::WARM };
            view()
                .test_id("starvation-warning")
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .py(px(3.5))
                .rounded(px(10.0))
                .bg(hex(if urgent { 0xfeeceb } else { 0xfff5e0 }))
                .border_1()
                .border_color(hexa(col, 0.7))
                .shadow_sm()
                .active(|s| s.opacity(0.75))
                .on_press(move || {
                    sound::play(Cue::Tap, 0.25, 1.0);
                    app.season_open.set(false);
                    app.economy_resource.set(Some(Resource::Food));
                })
                .child(resource_icon(Resource::Food, 13.0))
                .child(bold(msg, 10.0, col))
        });

        Some(view().items_end().gap(px(4.0)).child(pill).child(warn_chip))
    })
}

/// On-demand Season details popover opened by tapping the compact Season Indicator.
/// Reveals active modifiers, active seasonal events + duration, and approaching transition
/// without ever leaking the hidden exact season duration.
fn season_popover(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if !app.season_open.get() {
            return None;
        }
        let (season, approaching, active_event, mods) = app.view.with(|v| {
            let g = v.as_ref()?.game.as_ref()?;
            Some((g.season.current, g.season.approaching, g.season.active_event, g.seasonal_modifiers()))
        })?;
        let accent = palette::season_accent(season);
        let next = season.next();
        let next_accent = palette::season_accent(next);
        let top_y = (app.hud.get().top.max(52.0) + 6.0).min(120.0);
        let right_inset = match app.dock_side.get() {
            DockSide::Right => app.hud.get().side_w.max(0.0) + 8.0,
            _ => 8.0,
        };
        let mod_rows: Vec<View> = rules::season_modifier_lines(&mods)
            .into_iter()
            .map(|(line, positive)| {
                let col = if positive { palette::GO } else { palette::DANGER };
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(view().size(px(6.0)).rounded(px(3.0)).bg(hex(col)))
                    .child(label(line, 12.0, palette::INK))
            })
            .collect();

        let event_card = active_event.map(|ev| {
            let col = if ev.event.is_positive() { palette::GO } else { palette::WARM };
            let rds = if ev.rounds_remaining == 1 {
                "1 round left".to_owned()
            } else {
                format!("{} rounds left", ev.rounds_remaining)
            };
            view()
                .p(px(9.0))
                .rounded(px(10.0))
                .bg(hexa(col, 0.1))
                .border_1()
                .border_color(hexa(col, 0.4))
                .gap(px(3.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(bold(format!("Event: {}", ev.event.name()), 12.0, col))
                        .child(bold(rds, 10.5, col)),
                )
                .child(label(ev.event.summary(), 11.5, palette::INK))
        });

        let approaching_box = if approaching {
            view()
                .p(px(9.0))
                .rounded(px(10.0))
                .bg(hexa(next_accent, 0.12))
                .border_1()
                .border_color(hexa(next_accent, 0.45))
                .gap(px(3.0))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(season_badge_icon(next, 14.0))
                        .child(bold(format!("{} is approaching soon", next.name()), 12.0, palette::INK)),
                )
                .child(label(rules::season_brief(next), 11.0, palette::MUTED))
        } else {
            view()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .pt(px(2.0))
                .child(label("Next season:", 11.5, palette::MUTED))
                .child(season_badge_icon(next, 13.0))
                .child(bold(format!("{} — {}", next.name(), next.theme()), 11.5, palette::INK))
        };

        let card = panel()
            .test_id("season-popover")
            .w_full()
            .max_w(px(320.0))
            .p(px(12.0))
            .gap(px(8.0))
            .border_color(hexa(accent, 0.6))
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
                            .child(season_badge_icon(season, 18.0))
                            .child(bold(format!("{} — {}", season.name(), season.theme()), 14.5, palette::INK)),
                    )
                    .child(
                        view()
                            .px(px(8.0))
                            .py(px(3.0))
                            .rounded(px(9.0))
                            .bg(hex(palette::PAPER_DIM))
                            .active(|s| s.opacity(0.7))
                            .on_press(move || app.season_open.set(false))
                            .child(bold("Close", 11.0, palette::INK)),
                    ),
            )
            .child(event_card)
            .child(
                view()
                    .gap(px(4.0))
                    .child(bold("Active Modifiers", 11.0, palette::MUTED))
                    .child(view().gap(px(3.5)).child(mod_rows)),
            )
            .child(approaching_box);

        Some(
            view()
                .absolute()
                .top(px(top_y))
                .left(px(8.0))
                .right(px(right_inset))
                .items_end()
                .pointer_events(PointerEvents::BoxNone)
                .child(card),
        )
    })
}

enum BriefingIcon {
    Season(Season),
    Food,
}

struct BriefingNote {
    accent: u32,
    headline: String,
    detail: Option<String>,
    icon: BriefingIcon,
}

/// Collects seasonal transition, event, approaching-season, and Food-risk notes
/// that occurred entering `g.round` for display in the turn-start briefing modal.
fn seasonal_briefing_notes(g: &Game, seat: PlayerId) -> Vec<BriefingNote> {
    let round = g.round;
    let prev_round = round.saturating_sub(1);
    let mut notes = Vec::new();
    let mut saw_started_event = false;

    // Locate the slice of events produced at the end of `prev_round` (between
    // any earlier RoundEnded and `RoundEnded { round: prev_round }`).
    let end_idx = g
        .events
        .iter()
        .rposition(|e| matches!(e.event, Event::RoundEnded { round: r } if r == prev_round));
    let start_idx = match end_idx {
        Some(ei) => g.events[..ei]
            .iter()
            .rposition(|e| matches!(e.event, Event::RoundEnded { .. }))
            .map_or(0, |i| i + 1),
        None => 0,
    };
    let transition_slice = match end_idx {
        Some(ei) => &g.events[start_idx..=ei],
        None => &g.events[..],
    };

    for entry in transition_slice {
        match entry.event {
            Event::SeasonChanged { to, round: r, .. } if r == round => {
                notes.push(BriefingNote {
                    accent: palette::season_accent(to),
                    headline: format!("{} — {} has begun", to.name(), to.theme()),
                    detail: Some(rules::season_brief(to)),
                    icon: BriefingIcon::Season(to),
                });
            }
            Event::SeasonalEventStarted { event, duration, .. } => {
                saw_started_event = true;
                let col = if event.is_positive() { palette::GO } else { palette::WARM };
                let rds = if duration == 1 { "1 round".to_owned() } else { format!("{duration} rounds") };
                notes.push(BriefingNote {
                    accent: col,
                    headline: format!("{} ({rds})", event.name()),
                    detail: Some(event.summary().to_owned()),
                    icon: BriefingIcon::Season(event.season()),
                });
            }
            Event::SeasonApproaching { next, .. } => {
                notes.push(BriefingNote {
                    accent: palette::season_accent(next),
                    headline: format!("{} is approaching soon", next.name()),
                    detail: Some(rules::season_brief(next)),
                    icon: BriefingIcon::Season(next),
                });
            }
            Event::SeasonalEventEnded { event } => {
                notes.push(BriefingNote {
                    accent: palette::MUTED,
                    headline: format!("{} has ended", event.name()),
                    detail: None,
                    icon: BriefingIcon::Season(event.season()),
                });
            }
            _ => {}
        }
    }

    // Fallback when an event started directly on `round` (e.g. restored snapshot with trimmed log).
    if !saw_started_event
        && let Some(ev) = g.season.active_event
        && ev.started_round == round
    {
        let col = if ev.event.is_positive() { palette::GO } else { palette::WARM };
        let rds = if ev.rounds_remaining == 1 {
            "1 round left".to_owned()
        } else {
            format!("{} rounds left", ev.rounds_remaining)
        };
        notes.push(BriefingNote {
            accent: col,
            headline: format!("{} ({rds})", ev.event.name()),
            detail: Some(ev.event.summary().to_owned()),
            icon: BriefingIcon::Season(ev.event.season()),
        });
    }

    // When a seasonal update is being briefed, also surface any active starvation warning right alongside it.
    if !notes.is_empty()
        && let Some(warn) = g.starvation_warning(seat)
    {
        let (msg, urgent) = rules::starvation_warning_text(&warn);
        notes.push(BriefingNote {
            accent: if urgent { palette::DANGER } else { palette::WARM },
            headline: msg,
            detail: Some("Tap Food on the resource bar for details.".to_owned()),
            icon: BriefingIcon::Food,
        });
    }

    notes
}

fn briefing_icon_view(icon: BriefingIcon) -> View {
    let inner = match icon {
        BriefingIcon::Season(s) => view().child(season_badge_icon(s, 24.0)),
        BriefingIcon::Food => view().child(resource_icon(Resource::Food, 24.0)),
    };
    view().min_w(px(32.0)).items_center().justify_center().child(inner)
}

/// Turn-start briefing modal shown over the map when a new season, seasonal event,
/// or approaching seasonal transition occurs entering the player's turn.
/// Dismissible via Dismiss, tapping the board, or taking any action.
fn turn_briefing_overlay(app: AppState) -> impl IntoElement {
    dynamic(move || {
        if app.is_spectating() || !app.settled.get() {
            return None;
        }
        if app.menu.get() != Menu::Closed
            || app.rules_open.get()
            || app.spellbook_open.get()
            || app.mage_upgrade.get().is_some()
            || app.confirm_end_turn.get()
            || app.trade_open.get()
            || app.season_open.get()
            || app.economy_resource.get().is_some()
        {
            return None;
        }
        let dismissed = app.briefing_dismissed.get();
        let (round, seat, season, notes) = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            if !matches!(g.phase, Phase::Playing)
                || g.current != mv.seat
                || g.trade.is_some()
                || g.pending_recurring_trade.is_some()
            {
                return None;
            }
            if dismissed == Some((g.round, mv.seat)) {
                return None;
            }
            let notes = seasonal_briefing_notes(g, mv.seat);
            (!notes.is_empty()).then_some((g.round, mv.seat, g.season.current, notes))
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
                    .border_color(hexa(n.accent, 0.45))
                    .child(briefing_icon_view(n.icon))
                    .child(
                        view()
                            .flex_1()
                            .gap(px(2.0))
                            .child(bold(n.headline, 13.5, palette::INK))
                            .child(n.detail.map(|d| label(d, 11.5, palette::MUTED))),
                    )
            })
            .collect();

        let dismiss = move || {
            sound::play(Cue::Tap, 0.25, 1.0);
            app.briefing_dismissed.set(Some((round, seat)));
        };

        let close_btn = view()
            .px(px(10.0))
            .py(px(4.5))
            .rounded(px(12.0))
            .bg(hexa(palette::INK, 0.1))
            .active(|s| s.opacity(0.65).scale(0.95))
            .on_press(dismiss)
            .child(bold("Dismiss", 11.5, palette::INK));

        let accent = palette::season_accent(season);
        let card = view()
            .test_id("turn-briefing")
            .w_full()
            .max_w(px(360.0))
            .bg_linear(deg(180.0))
            .gradient_from(hex(0xfcf7eb))
            .gradient_to(hex(0xf0e6ce))
            .rounded(px(18.0))
            .border_2()
            .border_color(hex(accent))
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
                            .child(season_badge_icon(season, 18.0))
                            .child(bold(format!("Round {round} · Turn Briefing"), 14.5, palette::INK)),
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

/// Compact live progress badge shown under the season indicator for non-default
/// match win conditions (`Dominion` point lead or `King of the Hill` shrine control).
fn win_condition_badge(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let info = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            if matches!(g.phase, Phase::Finished { .. }) {
                return None;
            }
            if let Some((my_pts, rival_pts, lead)) = g.dominion_status(mv.seat) {
                let diff = my_pts as i32 - rival_pts as i32;
                let sign = if diff >= 0 { "+" } else { "" };
                let close = diff >= lead as i32 - 1;
                let text = format!("Dominion {sign}{diff}/+{lead}");
                let bg = if close { hexa(palette::GOLD, 0.94) } else { hexa(0x1f1912, 0.88) };
                let fg = if close { palette::INK } else { 0xf5f1e7 };
                let border = if close { palette::GOLD } else { palette::WOOD };
                return Some((text, bg, fg, border));
            }
            if let Some((owned, total, holder, contested)) = g.koth_status(mv.seat) {
                let (text, bg, fg, border) = if let Some(h) = holder {
                    if g.are_allies(h, mv.seat) {
                        ("Shrines held · Win next turn!".to_owned(), hexa(palette::GOLD, 0.96), palette::INK, palette::GOLD)
                    } else {
                        let who = rules::player_name(&mv.players, h);
                        (format!("{who} wins next turn!"), hexa(palette::DANGER, 0.94), 0xffffff, palette::DANGER)
                    }
                } else if contested {
                    (format!("Shrines {owned}/{total} · Contested"), hexa(0x2b1d12, 0.92), palette::GOLD, palette::GOLD)
                } else {
                    (format!("Shrines {owned}/{total}"), hexa(0x1f1912, 0.88), 0xf5f1e7, palette::WOOD)
                };
                return Some((text, bg, fg, border));
            }
            None
        })?;
        let (label_text, bg, fg, border) = info;
        Some(
            view()
                .px(px(8.0))
                .py(px(3.5))
                .rounded(px(10.0))
                .bg(bg)
                .border_1()
                .border_color(hexa(border, 0.78))
                .shadow_md()
                .test_id("hud-win-condition-badge")
                .child(bold(label_text, 10.5, fg)),
        )
    })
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
                    let round = app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.round)))?;
                    let online = app.connected.get();
                    Some(bold(
                        if !online {
                            "reconnecting…".to_owned()
                        } else if round == 0 {
                            "SETUP".to_owned()
                        } else {
                            format!("ROUND {round}")
                        },
                        10.0,
                        if online { 0xe7dfcb } else { palette::GOLD },
                    ))
                }))
                .child(season_indicator(app))
                .child(win_condition_badge(app))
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
                } else if app.dock_drag.get_untracked().is_some() {
                    app.dock_drag.set(None);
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
                        .filter_map(|e| describe_for(&mv.players, &mv.factions, &e.event))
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
    let has_game = computed(move || app.view.with(|v| v.as_ref().is_some_and(|v| v.game.is_some())));
    // Keep the outer bar (and its touch/drag handler) stable across `app.view`
    // updates so incoming polls or opponent moves never orphan an active dock drag.
    let bar = when(has_game, move || {
        let content = dynamic(move || {
            let inspect = app.inspect.get();
            app.replay_step.get();
            app.with_display_game(app.clock.get_untracked(), |mv, g| {
                let seat = mv.seat;
                let ask = match inspect {
                    Some(i) => Some(inspect_text(g, seat, &mv.players, i)),
                    None => prompt(app, g, seat, &mv.players),
                };
                let last = g.events.iter().rev().find_map(|e| describe_for(&mv.players, &mv.factions, &e.event));
                let (last_size, last_color) = if ask.is_some() { (11.0, 0xbdb7aa) } else { (12.5, 0xffffff) };
                view()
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
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(buildings_icon_for(15.0, palette::player_in(g, seat), g.faction_of(seat)))
                            .child(bold(g.player_corner_buildings(seat).to_string(), 15.0, 0xffffff)),
                    )
            })
        });
        let bar = view()
            .gap(px(5.0))
            .px(px(14.0))
            .pb(px(8.0))
            .bg(hexa(0x000000, 0.62))
            .active(|s| s.opacity(0.85))
            .on_layout(move |f: &Bounds<Points>| update_hud(app, |h| h.strip = f.size.height.0));
        if bottom_docked {
            let grip = view().self_center().w(px(36.0)).h(px(3.5)).rounded(px(2.0)).bg(hexa(0xffffff, 0.38));
            let dragged_touch = Rc::clone(&dragged);
            let dragged_press = Rc::clone(&dragged);
            bar.pt(px(5.0))
                .rounded_tl(px(22.0))
                .rounded_tr(px(22.0))
                .on_touch(dock_drag_handler(app, dragged_touch))
                .on_press(move || {
                    if !dragged_press.replace(false) {
                        app.economy_resource.set(None);
                        app.history_open.update(|o| *o = !*o);
                    }
                })
                .child(grip)
                .child(content)
        } else {
            bar.pt(px(8.0))
                .rounded(px(18.0))
                .on_press(move || {
                    app.economy_resource.set(None);
                    app.history_open.update(|o| *o = !*o);
                })
                .child(content)
        }
    });
    view().pointer_events(PointerEvents::BoxNone).child(history_panel(app, bottom_docked)).child(bar)
}

// ----- Compact Resource HUD (Stockpiles + Net Income + Lightweight Contextual Breakdown) -----

fn resource_test_id(r: Resource) -> &'static str {
    match r {
        Resource::Wood => "res-wood",
        Resource::Stone => "res-stone",
        Resource::Food => "res-food",
        Resource::Iron => "res-iron",
        Resource::Mana => "res-mana",
    }
}

/// Lightweight contextual breakdown popover anchored near the HUD when a
/// single resource card is selected (no full-screen dimmed modal).
fn resource_breakdown_popover(app: AppState) -> impl IntoElement {
    dynamic(move || {
        let r = app.economy_resource.get()?;
        if app.is_spectating() {
            return None;
        }
        let (bd, names, seat_faction) = app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let summary = g.hud_summary(mv.seat);
            if r == Resource::Mana && !summary.show_mana {
                return None;
            }
            let bd = g.resource_breakdown_from(mv.seat, &summary.economy, r);
            Some((bd, mv.players.clone(), g.faction_of(mv.seat)))
        })?;

        let (net_str, net_col) = format_delta(bd.net_income);
        let close = move || app.economy_resource.set(None);

        let stat_pill = |title: &'static str, value: String, color: u32| {
            view()
                .flex_1()
                .items_center()
                .px(px(6.0))
                .py(px(5.0))
                .rounded(px(10.0))
                .bg(hex(0xfffdf6))
                .border_1()
                .border_color(hex(palette::PAPER_DIM))
                .child(label(title, 10.0, palette::MUTED))
                .child(bold(value, 14.0, color))
        };

        let header = view()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(resource_icon(r, 20.0))
            .child(bold(r.name(), 15.0, palette::INK).flex_1())
            .child(sheets::close_icon_btn("economy-close", close));

        let reserves_val = match bd.capacity {
            Some(cap) => format!("{}/{cap}", bd.reserves),
            None => bd.reserves.to_string(),
        };
        let next_val = match bd.capacity {
            Some(cap) => format!("{}/{cap}", bd.projected_reserves),
            None => bd.projected_reserves.to_string(),
        };
        let summary_strip = view()
            .flex_row()
            .gap(px(6.0))
            .child(stat_pill("Reserves", reserves_val, palette::INK))
            .child(stat_pill("Net / turn", net_str.clone(), net_col))
            .child(stat_pill("Next turn", next_val, palette::INK));

        let runway_banner = bd.turns_until_insufficient.map(|turns| {
            let msg = if turns == 1 {
                "Deficit: insufficient reserves next turn (1 turn)".to_owned()
            } else {
                format!("Deficit: insufficient reserves in {turns} turns")
            };
            view()
                .px(px(10.0))
                .py(px(6.0))
                .rounded(px(10.0))
                .bg(hexa(palette::DANGER, 0.12))
                .border_1()
                .border_color(hexa(palette::DANGER, 0.4))
                .child(bold(msg, 11.5, palette::DANGER))
        });

        // Production sources.
        let mut prod_rows: Vec<View> = Vec::new();
        for src in &bd.production_sources {
            match *src {
                ResourceProductionSource::TileHarvest { amount, rich, ringed, bounty, blocked, .. } => {
                    let mut tags = Vec::new();
                    if rich {
                        tags.push("2× Rich");
                    }
                    if ringed {
                        tags.push("Ring");
                    }
                    if bounty {
                        tags.push("Bounty");
                    }
                    if blocked {
                        tags.push("Blocked");
                    }
                    let desc = if tags.is_empty() {
                        "Tile harvest".to_owned()
                    } else {
                        format!("Tile harvest · {}", tags.join(" · "))
                    };
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(label(desc, 11.5, palette::INK).flex_1())
                            .child(bold(
                                if blocked { "0".to_owned() } else { format!("+{amount}") },
                                11.5,
                                if blocked { palette::DANGER } else { palette::GO },
                            )),
                    );
                }
                ResourceProductionSource::PassiveMana { amount, capacity, at_cap } => {
                    let desc = if at_cap {
                        format!("Turn regen (at cap {capacity})")
                    } else {
                        format!("Turn regen (cap {capacity})")
                    };
                    let (val, col) =
                        if at_cap { ("0".to_owned(), palette::MUTED) } else { (format!("+{amount}"), palette::MANA) };
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(label(desc, 11.5, palette::INK).flex_1())
                            .child(bold(val, 11.5, col)),
                    );
                }
                ResourceProductionSource::HeldStructure { kind, amount, random_pool, .. } => {
                    let title = if random_pool {
                        format!("{} (Iron or Stone)", rules::structure_title(kind))
                    } else {
                        rules::structure_title(kind).to_owned()
                    };
                    let (val, col) = if random_pool {
                        (format!("+{amount}?"), palette::WARM)
                    } else {
                        (format!("+{amount}"), palette::GO)
                    };
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(label(title, 11.5, palette::INK).flex_1())
                            .child(bold(val, 11.5, col)),
                    );
                }
                ResourceProductionSource::SeasonalModifier { season, event, delta_pct, delta } => {
                    let sign = if delta_pct > 0 { "+" } else { "" };
                    let base_season_pct = SeasonalModifiers::compute(season, None).production_pct_for(r);
                    let desc = match event {
                        Some(ev) if base_season_pct == 0 => format!("{} ({sign}{delta_pct}%)", ev.name()),
                        Some(ev) => format!("{} · {} ({sign}{delta_pct}%)", season.name(), ev.name()),
                        None => format!("{} ({sign}{delta_pct}%)", season.name()),
                    };
                    let (val, col) = format_delta(delta);
                    prod_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(label(desc, 11.5, palette::INK).flex_1())
                            .child(bold(val, 11.5, col)),
                    );
                }
            }
        }
        if prod_rows.is_empty() {
            prod_rows.push(view().child(label("None", 11.0, palette::MUTED)));
        }

        // Consumption sources.
        let mut cons_rows: Vec<View> = Vec::new();
        for src in &bd.consumption_sources {
            match *src {
                ResourceConsumptionSource::Settlement { kind, amount, funded, .. } => {
                    let season_lbl = if seat_faction == Faction::Undead { "Summer" } else { "Winter" };
                    let (status_txt, status_col) = if funded {
                        (format!("{season_lbl} upkeep · Funded"), palette::GO)
                    } else {
                        ("Unfunded → Cold".to_owned(), palette::DANGER)
                    };
                    cons_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .flex_1()
                                    .child(bold(rules::building_title_for(kind, seat_faction), 11.5, palette::INK))
                                    .child(bold(format!("-{amount}"), 11.5, palette::DANGER)),
                            )
                            .child(bold(status_txt, 11.0, status_col)),
                    );
                }
                ResourceConsumptionSource::SpecialBuilding { kind, amount, supported, funded, .. } => {
                    let (status_txt, status_col) = if !supported {
                        ("No influence".to_owned(), palette::MUTED)
                    } else if funded {
                        ("Funded".to_owned(), palette::GO)
                    } else {
                        ("Unfunded → Inactive".to_owned(), palette::DANGER)
                    };
                    cons_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .flex_1()
                                    .child(bold(rules::tile_building_title(kind), 11.5, palette::INK))
                                    .child(bold(
                                        if supported { format!("-{amount}") } else { "0".to_owned() },
                                        11.5,
                                        if supported { palette::DANGER } else { palette::MUTED },
                                    )),
                            )
                            .child(bold(status_txt, 11.0, status_col)),
                    );
                }
                ResourceConsumptionSource::Unit { kind, amount, deficit, .. } => {
                    let (status_txt, status_col) = match deficit {
                        Some(d) => (rules::deficit_label(d), palette::DANGER),
                        None => ("Funded".to_owned(), palette::GO),
                    };
                    cons_rows.push(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(5.0))
                                    .flex_1()
                                    .child(bold(rules::unit_title(kind), 11.5, palette::INK))
                                    .child(bold(format!("-{amount}"), 11.5, palette::DANGER)),
                            )
                            .child(bold(status_txt, 11.0, status_col)),
                    );
                }
            }
        }
        if cons_rows.is_empty() {
            cons_rows.push(view().child(label("None", 11.0, palette::MUTED)));
        }

        // Incoming and outgoing recurring trades.
        let mut trade_rows: Vec<View> = Vec::new();
        for t in &bd.incoming_trades {
            let partner = rules::player_name(&names, t.partner);
            let (st_txt, st_col) = if t.expected_to_settle {
                ("Settles".to_owned(), palette::GO)
            } else {
                let why = t.skip_reason.map_or("Skips", rules::recurring_skip_label);
                (format!("Skips ({why})"), palette::WARM)
            };
            trade_rows.push(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .flex_1()
                            .child(bold(format!("+{}", t.amount), 11.5, palette::GO))
                            .child(label(format!("Incoming from {partner}"), 11.5, palette::INK)),
                    )
                    .child(bold(st_txt, 11.0, st_col)),
            );
        }
        for t in &bd.outgoing_trades {
            let partner = rules::player_name(&names, t.partner);
            let (st_txt, st_col) = if t.expected_to_settle {
                ("Settles".to_owned(), palette::GO)
            } else {
                let why = t.skip_reason.map_or("Skips", rules::recurring_skip_label);
                (format!("Skips ({why})"), palette::WARM)
            };
            trade_rows.push(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .flex_1()
                            .child(bold(format!("-{}", t.amount), 11.5, palette::DANGER))
                            .child(label(format!("Outgoing to {partner}"), 11.5, palette::INK)),
                    )
                    .child(bold(st_txt, 11.0, st_col)),
            );
        }
        let trade_summary = if !r.is_tradeable() {
            label("Not tradeable", 11.5, palette::MUTED).into_element()
        } else if trade_rows.is_empty() {
            label("None", 11.5, palette::MUTED).into_element()
        } else {
            view()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(bold(
                    format!("+{}", bd.total_incoming_trades),
                    11.5,
                    if bd.total_incoming_trades > 0 { palette::GO } else { palette::MUTED },
                ))
                .child(label("/", 11.5, palette::MUTED))
                .child(bold(
                    format!("-{}", bd.total_outgoing_trades),
                    11.5,
                    if bd.total_outgoing_trades > 0 { palette::DANGER } else { palette::MUTED },
                ))
                .into_element()
        };

        // Applicable deficit consequences.
        let conseq_rows: Vec<View> = if bd.deficit_consequences.is_empty() {
            vec![view().child(label("No recurring obligations at risk", 11.0, palette::MUTED))]
        } else {
            bd.deficit_consequences
                .iter()
                .map(|c| {
                    let (txt, urgent) = rules::deficit_consequence_text(c);
                    view().child(if urgent {
                        bold(txt, 11.5, palette::DANGER)
                    } else {
                        label(txt, 11.5, palette::INK)
                    })
                })
                .collect()
        };

        let max_h = move || {
            let hud = app.hud.get();
            let bottom_inset = if app.dock_side.get().is_side() { hud.strip + 14.0 } else { hud.strip + hud.dock };
            px((window().height.0 - hud.top - bottom_inset - 24.0).max(150.0))
        };

        Some(
            panel()
                .max_h(max_h)
                .min_h(px(0.0))
                .border_color(hexa(palette::GOLD, 0.85))
                .bind_motion(&motion().entering(MotionPreset::FadeInUp))
                .child(
                    scroll().flex_shrink(1.0).min_h(px(0.0)).child(
                        view()
                            .px(px(12.0))
                            .py(px(10.0))
                            .gap(px(8.0))
                            .child(header)
                            .child(summary_strip)
                            .child(runway_banner)
                            .child(
                                view()
                                    .gap(px(3.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(bold("Production", 12.0, palette::MUTED))
                                            .child(bold(
                                                format!("+{}", bd.total_production),
                                                12.0,
                                                if bd.total_production > 0 { palette::GO } else { palette::MUTED },
                                            )),
                                    )
                                    .child(prod_rows),
                            )
                            .child(
                                view()
                                    .gap(px(3.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(bold("Recurring consumption", 12.0, palette::MUTED))
                                            .child(bold(
                                                if bd.total_consumption > 0 {
                                                    format!("-{}", bd.total_consumption)
                                                } else {
                                                    "0".to_owned()
                                                },
                                                12.0,
                                                if bd.total_consumption > 0 { palette::DANGER } else { palette::MUTED },
                                            )),
                                    )
                                    .child(cons_rows),
                            )
                            .child(
                                view()
                                    .gap(px(3.0))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(bold("Recurring trades", 12.0, palette::MUTED))
                                            .child(trade_summary),
                                    )
                                    .child((!trade_rows.is_empty()).then(|| view().gap(px(2.0)).child(trade_rows))),
                            )
                            .child(view().h(px(1.0)).bg(hexa(palette::INK, 0.1)))
                            .child(
                                view()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(bold("Net income", 12.5, palette::INK))
                                    .child(bold(format!("{net_str}/turn"), 12.5, net_col)),
                            )
                            .child(
                                view()
                                    .gap(px(2.0))
                                    .child(bold(
                                        "Deficit consequences",
                                        12.0,
                                        if bd.net_income < 0 || bd.immediate_deficit {
                                            palette::DANGER
                                        } else {
                                            palette::MUTED
                                        },
                                    ))
                                    .child(conseq_rows),
                            ),
                    ),
                ),
        )
    })
}

fn inventory(app: AppState, side: DockSide) -> impl IntoElement {
    let vertical = side.is_side();
    let shown = stored(None::<Resources>);
    let preview_sig = computed(move || active_economy_preview(app));
    // Memoize the displayed economy numbers so unrelated `app.view` updates
    // (unit moves, selections, opponent turns) do not recreate the 5 resource `<canvas>` icons.
    let inv_state = computed(move || {
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let summary = g.hud_summary(mv.seat);
            Some((
                summary.economy.stockpile,
                summary.economy.storage_capacity,
                summary.economy.mana_capacity,
                summary.economy.net_income,
                summary.show_mana,
            ))
        })
    });

    let resource_block = dynamic(move || {
        let selected_res = app.economy_resource.get();
        let preview = preview_sig.get();
        let (mine, storage_cap, mana_cap, net, show_mana) = inv_state.get()?;
        let before = shown.replace(Some(mine));
        let delay = (app.gains_at.get() - now_ms()).max(0.0) as f32;

        let make_chip = |r: Resource| {
            let n = mine.get(r);
            let cap = if r == Resource::Mana { mana_cap } else { storage_cap };
            let over_cap = cap > 0 && n > cap;
            let progress = if cap == 0 { 0.0 } else { (n as f32 / cap as f32).clamp(0.0, 1.0) };
            let net_val = net.get(r);
            let (delta_str, _) = format_delta(net_val);
            let is_selected = selected_res == Some(r);
            let preview_change = preview.as_ref().and_then(|imp| {
                let b = imp.net_before.get(r);
                let a = imp.net_after.get(r);
                (b != a).then_some((b, a))
            });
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
                        .top(px(-6.0))
                        .right(px(if vertical { -2.0 } else { 0.0 }))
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

            // Single horizontal line: clean icon + bold dark count + tinted +/-n pill.
            let icon_s = if vertical { 21.0 } else { 17.0 };
            let icon = resource_icon(r, icon_s);
            let reserve_sz: f32 = if vertical { 15.0 } else { 14.0 };
            let delta_sz: f32 = if vertical { 10.5 } else { 10.0 };

            // Mana normally regenerates passively (+1 up to cap), so hide its delta pill
            // unless there is an active deficit (summon upkeep) or live action preview.
            let show_delta = r != Resource::Mana || net_val < 0 || preview_change.is_some();

            let delta_pill = show_delta.then(|| {
                if let Some((b, a)) = preview_change {
                    let (b_str, _) = format_delta(b);
                    let (a_str, a_col) = format_delta(a);
                    let small = if vertical { 9.5 } else { 9.0 };
                    let pill_bg = if a < 0 {
                        hexa(palette::DANGER, 0.14)
                    } else if a > b {
                        hexa(palette::GO, 0.14)
                    } else {
                        hexa(palette::GOLD, 0.22)
                    };
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(1.0))
                        .px(px(3.5))
                        .py(px(1.0))
                        .rounded(px(5.5))
                        .bg(pill_bg)
                        .child(label(b_str, small, palette::MUTED))
                        .child(label("→", small, palette::MUTED))
                        .child(bold(a_str, delta_sz, a_col))
                } else {
                    let (pill_bg, pill_fg) = if net_val > 0 {
                        (hexa(palette::GO, 0.14), palette::GO)
                    } else if net_val < 0 {
                        (hexa(palette::DANGER, 0.14), palette::DANGER)
                    } else {
                        (hexa(palette::INK, 0.06), palette::MUTED)
                    };
                    view()
                        .items_center()
                        .justify_center()
                        .px(px(3.5))
                        .py(px(1.0))
                        .rounded(px(5.5))
                        .bg(pill_bg)
                        .child(bold(delta_str, delta_sz, pill_fg))
                }
            });

            let main_row = view()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(if vertical { 5.0 } else { 3.5 }))
                .child(delta_pill)
                .child(icon)
                .child(bold(n.to_string(), reserve_sz, palette::INK));

            // Thin horizontal capacity fill bar directly underneath (replaces /cap text noise).
            let fill_ratio = if over_cap { 1.0 } else { progress };
            let bar_col = if over_cap { 0xd97706 } else { palette::resource(r) };
            let cap_bar = view()
                .flex_row()
                .w_full()
                .h(px(3.0))
                .rounded(px(1.5))
                .bg(hexa(palette::INK, 0.10))
                .child((fill_ratio > 0.001).then(|| {
                    view().w(px(0.0)).h(px(3.0)).rounded(px(1.5)).flex_grow(fill_ratio).bg(hex(bar_col))
                }))
                .child((fill_ratio < 0.999).then(|| view().w(px(0.0)).h(px(3.0)).flex_grow(1.0 - fill_ratio)));

            // Flat on parchment at rest; highlight only when selected or actively previewing a change.
            let (bg, border) = if is_selected {
                (Some(hexa(palette::GOLD, 0.22)), hexa(0xb8860b, 0.35))
            } else if let Some((b, a)) = preview_change {
                if a < 0 {
                    (Some(hexa(palette::DANGER, 0.12)), hexa(palette::DANGER, 0.40))
                } else if a > b {
                    (Some(hexa(palette::GO, 0.12)), hexa(palette::GO, 0.38))
                } else {
                    (Some(hexa(palette::GOLD, 0.20)), hexa(0xb8860b, 0.34))
                }
            } else {
                (None, hexa(palette::INK, 0.0))
            };
            let chip = view()
                .justify_center()
                .gap(px(3.5))
                .px(px(if vertical { 4.5 } else { 2.0 }))
                .py(px(3.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(border)
                .opacity(if n > 0 || net_val != 0 || is_selected || preview_change.is_some() { 1.0 } else { 0.68 })
                .test_id(resource_test_id(r))
                .active(|s| s.opacity(0.75).scale(0.96))
                .on_press(move || {
                    sound::play(Cue::Tap, 0.25, 1.0);
                    app.trade_open.set(false);
                    app.history_open.set(false);
                    app.reactions_open.set(false);
                    app.economy_resource.update(|cur| {
                        *cur = if *cur == Some(r) { None } else { Some(r) };
                    });
                })
                .child(main_row)
                .child(cap_bar)
                .child(gain_badge);
            let chip = if vertical { chip.flex_1() } else { chip };
            let chip = if let Some(bg) = bg { chip.bg(bg) } else { chip };
            if before.is_some_and(|b| n > b.get(r)) {
                chip.bind_motion(&motion().entering(MotionPreset::Tada.spec().timing(|t| t.delay(delay))))
            } else {
                chip
            }
        };

        let bar = if vertical {
            let row1 = view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(make_chip(Resource::Wood))
                .child(make_chip(Resource::Stone));
            let row2 = view()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(make_chip(Resource::Food))
                .child(make_chip(Resource::Iron));
            let mana_section = show_mana.then(|| {
                view()
                    .gap(px(5.0))
                    .child(view().w_full().h(px(1.0)).bg(hexa(palette::INK, 0.12)))
                    .child(view().flex_row().items_center().gap(px(10.0)).child(make_chip(Resource::Mana)))
            });
            view().gap(px(6.0)).child(row1).child(row2).child(mana_section)
        } else {
            let mut items: Vec<View> = Resource::TRADEABLE.into_iter().map(make_chip).collect();
            if show_mana {
                items.push(view().w(px(1.0)).h(px(22.0)).bg(hexa(palette::INK, 0.14)));
                items.push(make_chip(Resource::Mana));
            }
            view().flex_row().flex_1().items_center().justify_between().gap(px(4.0)).px(px(2.0)).child(items)
        };

        Some(bar)
    });

    let trade_state = computed(move || {
        app.view.with(|v| {
            let v = v.as_ref()?;
            let g = v.game.as_ref()?;
            let ok = g.is_active(v.seat) && matches!(g.phase, Phase::Playing) && g.trade.is_none();
            let has_rec = g.recurring_trades.iter().any(|rt| rt.party_a == v.seat || rt.party_b == v.seat);
            Some((palette::player_in(g, v.seat), ok || has_rec, has_rec))
        })
    });

    let trade_chip = dynamic(move || {
        let trading = app.trade_open.get();
        let (seat_color, trade_enabled, has_recurring) = trade_state.get()?;
        let trade = view()
            .items_center()
            .justify_center()
            .px(px(6.0))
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
            .test_id("tray-trade")
            .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Trade))
            .element_ref(&app.anchors.get(Anchor::Trade))
            .child(nudge::ring(app, Anchor::Trade))
            .child(glyph_icon(Glyph::Trade, seat_color, 24.0, 24.0));
        Some(if trade_enabled || trading {
            trade.active(|s| s.opacity(0.7).scale(0.96)).on_press(move || {
                app.economy_resource.set(None);
                app.collapse_scenario_card();
                let opening = !app.trade_open.get_untracked();
                if opening && app.is_local_scenario_untracked() {
                    app.trade_tab.set(crate::state::TradeTab::Bank);
                }
                app.trade_open.set(opening);
            })
        } else {
            trade
        })
    });

    if vertical {
        view().gap(px(5.0)).child(resource_block).child(trade_chip)
    } else {
        view().flex_row().items_center().gap(px(8.0)).child(resource_block).child(trade_chip)
    }
}

// ----- Board-First Contextual Action Dock -----

fn unit_chip_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::BatteringRam => "Ram",
        UnitKind::BoneCatapult => "Catapult",
        UnitKind::LanternShade => "Shade",
        UnitKind::RisenCrewman => "Crewman",
        UnitKind::SeaColossus => "Colossus",
        _ => rules::unit_title(kind),
    }
}

fn unit_kind_order(kind: UnitKind) -> u8 {
    match kind {
        UnitKind::Knight => 0,
        UnitKind::Skeleton => 1,
        UnitKind::Archer => 2,
        UnitKind::Mage => 3,
        UnitKind::Necromancer => 4,
        UnitKind::BatteringRam => 5,
        UnitKind::BoneCatapult => 6,
        UnitKind::Giant => 7,
        UnitKind::SeaColossus => 8,
        UnitKind::Wolf => 9,
        UnitKind::BoneSlinger => 10,
        UnitKind::RisenCrewman => 11,
        UnitKind::Scout => 12,
        UnitKind::LanternShade => 13,
        UnitKind::Villager => 14,
        UnitKind::Thrall => 15,
    }
}

fn action_card(
    glyph: Glyph,
    color: u32,
    title: String,
    sub: impl Into<Option<View>>,
    selected: bool,
    enabled: bool,
    highlight_border: bool,
    vertical: bool,
    on_press: impl Fn() + 'static,
) -> View {
    let sub = sub.into();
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
        let content = if let Some(sub) = sub {
            view().flex_1().gap(px(2.0)).child(bold(title, 12.0, palette::INK)).child(sub)
        } else {
            view().flex_1().child(bold(title, 12.0, palette::INK))
        };
        card.flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .py(px(6.0))
            .child(glyph_icon(glyph, color, 32.0, 24.0))
            .child(content)
    } else {
        let card = card
            .items_center()
            .justify_center()
            .gap(px(2.0))
            .px(px(7.0))
            .pt(px(5.0))
            .pb(px(6.0))
            .min_w(px(76.0))
            .child(glyph_icon(glyph, color, 36.0, 24.0))
            .child(bold(title, 11.5, palette::INK));
        if let Some(sub) = sub { card.child(sub) } else { card }
    }
}

fn action_cost_row(cost: &Resources, have: &Resources) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(label("Cost", 9.5, palette::MUTED))
        .child(cost_row(cost, Some(have), 12.0, 10.5))
}

fn blocker_badge(blocker: &BlockerReason) -> View {
    view()
        .px(px(6.5))
        .py(px(2.0))
        .rounded(px(6.0))
        .bg(hexa(palette::DANGER, 0.10))
        .items_center()
        .child(bold(rules::blocker_text(blocker), 9.5, palette::DANGER))
}

/// Compact structured action card for contextual actions (recruitment, building,
/// upgrades, recurring-upkeep spells) with a left-aligned header, labeled cost
/// row, and single-line recurring impact strip.
#[allow(clippy::too_many_arguments)]
fn detail_action_card(
    glyph: Glyph,
    color: u32,
    title: String,
    subtitle: impl Into<Option<View>>,
    body: impl Into<Option<View>>,
    selected: bool,
    enabled: bool,
    highlight_border: bool,
    vertical: bool,
    on_press: impl Fn() + 'static,
) -> View {
    let subtitle = subtitle.into();
    let body = body.into();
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
        .opacity(if enabled || selected { 1.0 } else { 0.56 })
        .items_stretch()
        .px(px(9.0))
        .py(px(6.5))
        .gap(px(4.5));
    let card = if !vertical { card.min_w(px(142.0)) } else { card };
    let card = if enabled || selected {
        card.active(|s| s.opacity(0.75).scale(0.96)).on_press(move || {
            sound::play(Cue::Tap, 0.3, 1.0);
            on_press();
        })
    } else {
        card
    };

    let title_col = view().flex_1().gap(px(0.5)).child(bold(title, 11.5, palette::INK)).child(subtitle);
    let header = view()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(glyph_icon(glyph, color, 24.0, 22.0))
        .child(title_col);

    card.child(header).child(body)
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

fn attack_target_tile(g: &Game, target: Target) -> Option<TileId> {
    match target {
        Target::Robber(r) => g.robber(r).map(|r| r.tile),
        Target::Unit(u) => g.unit(u).map(|u| u.tile),
        Target::TileBuilding(t) | Target::SpiderWeb(t) => Some(t),
        Target::Building(_) | Target::Road(_) => None,
    }
}

fn short_tile_target_label(g: &Game, target: Target) -> String {
    match target {
        Target::Robber(r) => g.robber(r).map(|r| r.kind.title()).unwrap_or("Bandit").to_owned(),
        Target::Unit(u) => g.unit(u).map(|u| rules::unit_title(u.kind).to_owned()).unwrap_or_else(|| "Unit".to_owned()),
        Target::TileBuilding(t) => g
            .tile_building(t)
            .map(|tb| rules::tile_building_title(tb.kind).to_owned())
            .unwrap_or_else(|| "Building".to_owned()),
        Target::Building(v) => g
            .building(v)
            .map(|b| rules::building_title_for(b.kind, g.faction_of(b.owner)).to_owned())
            .unwrap_or_else(|| "Building".to_owned()),
        Target::Road(_) => "Road".to_owned(),
        Target::SpiderWeb(_) => "Spider Web".to_owned(),
    }
}

/// Inline confirmation bar for `Mode::ConfirmAttack` or `Mode::ConfirmWardMove`
/// (replaces the legacy full-screen `attack_confirm` modal).
fn inline_confirm_bar(app: AppState, vertical: bool) -> Option<View> {
    let mode = app.mode.get();
    let busy = app.busy.get();
    match mode {
        Mode::ConfirmAttack(u, target) => {
            let (target_name, badge, extra, tile_choices, can_move_tile) = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                let preview = g.combat_preview(u, target).ok()?;
                let mut notes = Vec::new();
                if preview.final_stand_reduction > 0 {
                    notes.push(format!("Final Stand -{} dmg", preview.final_stand_reduction));
                }
                if preview.attacker_unsupplied {
                    notes.push("Unsupplied (-1 dmg)".to_owned());
                }
                if preview.heal_on_kill > 0 {
                    notes.push(format!("+{} HP on kill", preview.heal_on_kill));
                }
                if preview.soul_toll_on_kill > 0 {
                    notes.push(format!("+{} Mana on kill", preview.soul_toll_on_kill));
                }
                if preview.xp_gained > 0 {
                    if preview.promotes_attacker {
                        notes.push(format!("+{} XP · Level up!", preview.xp_gained));
                    } else {
                        notes.push(format!("+{} XP", preview.xp_gained));
                    }
                }
                let tile_choices: Vec<(Target, String)> = attack_target_tile(g, target)
                    .and_then(|tile| {
                        let ctx = g.unit_context(mv.seat, u)?;
                        let choices: Vec<(Target, String)> = ctx
                            .attack_previews
                            .into_iter()
                            .filter(|p| attack_target_tile(g, p.target) == Some(tile))
                            .map(|p| (p.target, format!("{} (-{})", short_tile_target_label(g, p.target), p.damage)))
                            .collect();
                        (choices.len() > 1).then_some(choices)
                    })
                    .unwrap_or_default();
                let can_move_tile = match target {
                    Target::TileBuilding(tile) | Target::SpiderWeb(tile) if g.can_move(mv.seat, u, tile).is_ok() => {
                        Some((tile, g.warded_against(tile, mv.seat)))
                    }
                    _ => None,
                };
                Some((
                    rules::target_label(g, &mv.players, target),
                    rules::combat_preview_badge(&preview),
                    notes.join(" · "),
                    tile_choices,
                    can_move_tile,
                ))
            })?;
            let switcher = (!tile_choices.is_empty()).then(|| {
                let mut row = view().flex_row().flex_wrap().items_center().gap(px(5.0)).pt(px(2.0));
                for (choice, choice_label) in tile_choices {
                    let active = choice == target;
                    let mut chip = view()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(12.0))
                        .bg(hex(if active { palette::DANGER } else { palette::PAPER_DIM }))
                        .active(|s| s.opacity(0.75).scale(0.96))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.25, 1.0);
                            app.mode.set(Mode::ConfirmAttack(u, choice));
                        })
                        .child(bold(choice_label, 11.0, if active { 0xffffff } else { palette::INK }));
                    if !active {
                        chip = chip.border_1().border_color(hexa(palette::INK, 0.16));
                    }
                    row = row.child(chip);
                }
                row
            });
            let info = view()
                .flex_1()
                .gap(px(2.0))
                .child(bold(format!("Attack {target_name}"), 12.5, palette::INK))
                .child(bold(badge, 11.5, palette::DANGER))
                .child((!extra.is_empty()).then(|| label(extra, 10.0, palette::MUTED)))
                .child(switcher);
            let mut btns = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(pill("Attack", palette::DANGER, 0xffffff, !busy, move || {
                    app.send(Action::Attack { unit: u, target });
                    app.mode.set(Mode::Idle);
                }));
            if let Some((to, warded)) = can_move_tile {
                btns = btns.child(pill("Move", palette::GOLD, palette::INK, !busy, move || {
                    if warded {
                        app.mode.set(Mode::ConfirmWardMove(u, to));
                    } else {
                        app.send(Action::MoveUnit { unit: u, to });
                        app.mode.set(Mode::Idle);
                    }
                }));
            }
            btns = btns.child(pill("Cancel", palette::PAPER_DIM, palette::INK, true, move || {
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
                    app.mode.set(Mode::Idle);
                    app.send(Action::MoveUnit { unit: u, to });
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
        Mode::ConfirmGroupAttack(tile, filter, target) => {
            let (target_name, plan, tile_choices, can_move_tile) = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                let plan = crate::board::plan_group_attack(g, mv.seat, tile, filter, target)?;
                let tile_choices: Vec<(Target, String)> = attack_target_tile(g, target)
                    .map(|t_tile| {
                        let choices: Vec<(Target, String)> =
                            crate::board::tile_group_attack_targets(g, mv.seat, tile, filter)
                                .into_iter()
                                .filter(|(t, _)| attack_target_tile(g, *t) == Some(t_tile))
                                .map(|(t, p)| (t, format!("{} ({}× -{})", short_tile_target_label(g, t), p.attackers, p.total_damage)))
                                .collect();
                        if choices.len() > 1 { choices } else { Vec::new() }
                    })
                    .unwrap_or_default();
                let can_move_tile = match target {
                    Target::TileBuilding(to) | Target::SpiderWeb(to)
                        if crate::board::plan_group_move(g, mv.seat, tile, filter, to).is_some() =>
                    {
                        Some((to, g.warded_against(to, mv.seat)))
                    }
                    _ => None,
                };
                Some((rules::target_label(g, &mv.players, target), plan, tile_choices, can_move_tile))
            })?;
            let badge = if plan.kills {
                format!(
                    "{} {} · -{} HP · Destroys target!",
                    plan.attackers,
                    if plan.attackers == 1 { "unit" } else { "units" },
                    plan.total_damage
                )
            } else {
                format!(
                    "{} {} · -{} HP ({} → {} HP)",
                    plan.attackers,
                    if plan.attackers == 1 { "unit" } else { "units" },
                    plan.total_damage,
                    plan.hp_before,
                    plan.hp_after
                )
            };
            let switcher = (!tile_choices.is_empty()).then(|| {
                let mut row = view().flex_row().flex_wrap().items_center().gap(px(5.0)).pt(px(2.0));
                for (choice, choice_label) in tile_choices {
                    let active = choice == target;
                    let mut chip = view()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(12.0))
                        .bg(hex(if active { palette::DANGER } else { palette::PAPER_DIM }))
                        .active(|s| s.opacity(0.75).scale(0.96))
                        .on_press(move || {
                            sound::play(Cue::Tap, 0.25, 1.0);
                            app.mode.set(Mode::ConfirmGroupAttack(tile, filter, choice));
                        })
                        .child(bold(choice_label, 11.0, if active { 0xffffff } else { palette::INK }));
                    if !active {
                        chip = chip.border_1().border_color(hexa(palette::INK, 0.16));
                    }
                    row = row.child(chip);
                }
                row
            });
            let info = view()
                .flex_1()
                .gap(px(2.0))
                .child(bold(format!("Attack {target_name}"), 12.5, palette::INK))
                .child(bold(badge, 11.5, palette::DANGER))
                .child(switcher);
            let actions = plan.actions.clone();
            let mut btns = view().flex_row().items_center().gap(px(6.0)).child(pill(
                format!("Attack ({})", plan.attackers),
                palette::DANGER,
                0xffffff,
                !busy,
                move || {
                    app.mode.set(Mode::Idle);
                    app.send_batch(actions.clone());
                },
            ));
            if let Some((to, warded)) = can_move_tile {
                btns = btns.child(pill("Move", palette::GOLD, palette::INK, !busy, move || {
                    if warded {
                        app.mode.set(Mode::ConfirmGroupWardMove(tile, filter, to));
                    } else if let Some((g, seat)) = app.game().zip(app.seat())
                        && let Some(action) = crate::board::plan_group_move(&g, seat, tile, filter, to)
                    {
                        app.mode.set(Mode::Idle);
                        app.send(action);
                    }
                }));
            }
            btns = btns.child(pill("Cancel", palette::PAPER_DIM, palette::INK, true, move || {
                app.mode.set(Mode::TileUnits(tile, filter));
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
        Mode::ConfirmGroupWardMove(tile, filter, to) => {
            let (action, count) = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                let count = crate::board::plan_group_move_units(g, mv.seat, tile, filter, to).len();
                let action = crate::board::plan_group_move(g, mv.seat, tile, filter, to)?;
                Some((action, count))
            })?;
            let info = view()
                .flex_1()
                .gap(px(1.0))
                .child(bold(
                    format!("Move {count} {} into enemy ward?", if count == 1 { "unit" } else { "units" }),
                    12.5,
                    palette::INK,
                ))
                .child(bold(format!("Each takes {} dmg on entry", balance::WARD_DAMAGE), 11.0, palette::DANGER));
            let btns = view()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(pill(format!("Move ({count})"), palette::DANGER, 0xffffff, !busy, move || {
                    app.mode.set(Mode::Idle);
                    app.send(action.clone());
                }))
                .child(pill("Cancel", palette::PAPER_DIM, palette::INK, true, move || {
                    app.mode.set(Mode::TileUnits(tile, filter));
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
        let held = app.is_unit_held(unit_id);
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let ctx = g.unit_context(seat, unit_id)?;
            let color = palette::player_in(g, seat);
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
                        app.mode.set(Mode::Idle);
                        app.send(Action::Attack { unit: unit_id, target });
                    },
                ));
            }

            // Repair quick actions for Villagers (specifically naming each damaged target).
            for &target in &ctx.repair_targets {
                let repair_label = match target {
                    RepairTarget::Building(v) => g
                        .building(v)
                        .map(|b| format!("Repair {}", rules::building_title_for(b.kind, g.faction_of(b.owner))))
                        .unwrap_or_else(|| "Repair Building".to_owned()),
                    RepairTarget::Road(_) => "Repair Road".to_owned(),
                    RepairTarget::TileBuilding(t) => g
                        .tile_building(t)
                        .map(|tb| format!("Repair {}", rules::tile_building_title(tb.kind)))
                        .unwrap_or_else(|| "Repair Structure".to_owned()),
                };
                cards.push(action_card(
                    Glyph::Unit(UnitKind::civilian_for(g.faction_of(seat))),
                    palette::GO,
                    repair_label,
                    view().child(bold(format!("+{} HP", balance::REPAIR_AMOUNT), 10.5, palette::GO)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.send(Action::Repair { unit: unit_id, target });
                    },
                ));
            }

            // Knight / Skeleton blockade controls.
            if ctx.can_lay_blockade {
                let impact_view = ctx.blockade_impact.as_ref().and_then(|imp| economy_impact_strip(imp, false));
                if let Some(impact_view) = impact_view {
                    let card = detail_action_card(
                        Glyph::Unit(ctx.unit.kind),
                        color,
                        "Blockade".to_owned(),
                        view().child(label("Stop tile yield", 9.5, palette::MUTED)),
                        impact_view,
                        false,
                        !busy,
                        false,
                        vertical,
                        move || {
                            app.economy_preview.set(None);
                            app.mode.set(Mode::Idle);
                            app.send(Action::LayBlockade { unit: unit_id });
                        },
                    );
                    cards.push(with_economy_preview(card, app, ctx.blockade_impact.as_ref()));
                } else {
                    cards.push(action_card(
                        Glyph::Unit(ctx.unit.kind),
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
                }
            } else if ctx.can_lift_blockade {
                cards.push(action_card(
                    Glyph::Unit(ctx.unit.kind),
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

            // Necromancer full-turn self-heal (0 Mana, consumes all MP + action -> full HP).
            if ctx.can_necromancer_heal {
                let missing = ctx.max_hp.saturating_sub(ctx.unit.hp);
                cards.push(action_card(
                    Glyph::Unit(UnitKind::Necromancer),
                    palette::GO,
                    "Heal (Full)".to_owned(),
                    view().child(bold(format!("+{missing} HP · Full turn"), 10.0, palette::GO)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.send(Action::NecromancerHeal { unit: unit_id });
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
                let impact_view = opt.economy_impact.as_ref().and_then(|imp| economy_impact_strip(imp, selected));
                let cost_view = view()
                    .flex_row()
                    .items_center()
                    .gap(px(2.5))
                    .child(resource_icon(Resource::Mana, 12.0))
                    .child(bold(opt.mana_cost.to_string(), 10.5, palette::MANA));
                if let Some(impact_view) = impact_view {
                    let cost_line = if selected {
                        view().items_center().child(bold("Tap target", 10.0, palette::INK))
                    } else {
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(label("Cost", 9.5, palette::MUTED))
                            .child(cost_view)
                    };
                    let body = view()
                        .items_stretch()
                        .gap(px(4.0))
                        .child(cost_line)
                        .child(impact_view)
                        .child((!selected).then(|| opt.blocker.as_ref().map(blocker_badge)).flatten());
                    let card = detail_action_card(
                        Glyph::Spell(spell),
                        color,
                        rules::spell_title(spell).to_owned(),
                        None,
                        body,
                        selected,
                        ok,
                        false,
                        vertical,
                        move || {
                            app.economy_preview.set(None);
                            if selected {
                                app.mode.set(Mode::Unit(unit_id));
                            } else {
                                app.mode.set(Mode::MageSpell(unit_id, spell));
                            }
                        },
                    );
                    cards.push(with_economy_preview(card, app, opt.economy_impact.as_ref()));
                } else {
                    let sub = if selected {
                        view().items_center().child(bold("Tap target", 10.5, palette::INK))
                    } else {
                        view()
                            .items_center()
                            .gap(px(1.5))
                            .child(cost_view)
                            .child(opt.blocker.as_ref().map(|b| label(rules::blocker_text(b), 9.5, palette::DANGER)))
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
            }

            // Mage specialization / level upgrade.
            if let Some(ref up) = ctx.mage_upgrade
                && let Some(xp_cost) = up.xp_cost
            {
                let can_up = up.available && !busy;
                cards.push(action_card(
                    Glyph::Unit(ctx.unit.kind),
                    color,
                    "Upgrade".to_owned(),
                    view().child(bold(
                        format!("{}/{xp_cost} XP", up.unit_xp),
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

            // Always show a concise status/upkeep chip if no combat/spell/repair cards exist.
            if cards.is_empty() {
                let upkeep_txt = if ctx.upkeep.is_empty() {
                    "No upkeep".to_owned()
                } else {
                    format!("Upkeep: {}/t", ctx.upkeep)
                };
                let hint = if ctx.unit.ap == 0 && !ctx.move_targets.is_empty() {
                    format!("Tap glowing tile to reposition · {upkeep_txt}")
                } else if !ctx.has_remaining_actions {
                    format!("Resting · {upkeep_txt}")
                } else if held {
                    format!("Holding · {upkeep_txt}")
                } else if ctx.unit.attacked_this_turn && !ctx.move_targets.is_empty() {
                    format!("Already attacked · Tap glowing tile to move · {upkeep_txt}")
                } else if ctx.unit.attacked_this_turn {
                    format!("Already attacked · {upkeep_txt}")
                } else if !ctx.unit.action_ready && !ctx.move_targets.is_empty() {
                    format!("Action used · Tap glowing tile to move · {upkeep_txt}")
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

            if ctx.has_remaining_actions {
                if held {
                    cards.push(action_card(
                        Glyph::Hold,
                        palette::GO,
                        "Resume".to_owned(),
                        view().child(label("Mark ready", 10.0, palette::GO)),
                        false,
                        !busy,
                        true,
                        vertical,
                        move || {
                            app.unhold_unit(unit_id);
                        },
                    ));
                } else {
                    cards.push(action_card(
                        Glyph::Hold,
                        palette::MUTED,
                        "Hold".to_owned(),
                        view().child(label("Skip this turn", 10.0, palette::MUTED)),
                        false,
                        !busy,
                        false,
                        vertical,
                        move || {
                            app.hold_unit(unit_id);
                            app.mode.set(Mode::Idle);
                            app.units_open.set(false);
                            if app.focus.get_untracked().is_some() {
                                app.look_at(None);
                            }
                        },
                    ));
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

/// Contextual board actions for an inspected Vertex, Tile, or Edge.
fn contextual_inspect_actions(app: AppState, inspect: Inspect, vertical: bool) -> View {
    view().child(dynamic(move || {
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let have = g.players[seat.index()].resources;
            let color = palette::player_in(g, seat);
            let mut cards: Vec<View> = Vec::new();

            match inspect {
                Inspect::Vertex(vertex) => {
                    let faction = g.faction_of(seat);
                    let ctx = g.vertex_context(seat, vertex);
                    if let Some(opt) = ctx.build_outpost {
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(action_cost_row(&opt.cost, &have))
                            .child(economy_impact_strip(&opt.economy_impact, false))
                            .child(opt.blocker.as_ref().map(blocker_badge));
                        let action = opt.action.clone();
                        let card = detail_action_card(
                            Glyph::FactionBuilding(BuildingKind::Outpost, faction),
                            color,
                            format!("Build {}", rules::building_title_for(BuildingKind::Outpost, faction)),
                            None,
                            body,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.economy_preview.set(None);
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        );
                        cards.push(with_economy_preview(card, app, Some(&opt.economy_impact)));
                    }
                    if let Some(up) = ctx.upgrade {
                        let impact_view = economy_impact_strip(&up.economy_impact, false);
                        let sub = if up.mana_capacity_bonus > 0 {
                            let note = if impact_view.is_none() {
                                format!("{}→{}/tile · +{}M cap", up.yield_before, up.yield_after, up.mana_capacity_bonus)
                            } else {
                                format!("+{} Mana cap", up.mana_capacity_bonus)
                            };
                            Some(view().child(label(note, 9.5, palette::MANA)))
                        } else if impact_view.is_none() {
                            let note = format!("{}→{}/tile · {} tiles", up.yield_before, up.yield_after, up.influence_after);
                            Some(view().child(label(note, 9.5, palette::GO)))
                        } else {
                            None
                        };
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(action_cost_row(&up.cost, &have))
                            .child(impact_view)
                            .child(up.blocker.as_ref().map(blocker_badge));
                        let action = up.action.clone();
                        let card = detail_action_card(
                            Glyph::FactionBuilding(up.to, faction),
                            color,
                            format!("Upgrade {}", rules::building_title_for(up.to, faction)),
                            sub,
                            body,
                            false,
                            up.available && !busy,
                            up.available,
                            vertical,
                            move || {
                                app.economy_preview.set(None);
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        );
                        cards.push(with_economy_preview(card, app, Some(&up.economy_impact)));
                    }
                    if let Some(st) = ctx.spawner_status {
                        cards.push(
                            status_chip(
                                rules::capacity_label(st.capacity),
                                rules::spawner_status_text(&st),
                                Glyph::Unit(st.unit_kind),
                                color,
                                vertical,
                            )
                            .test_id("spawner-status-vertex"),
                        );
                    }
                    if cards.is_empty() {
                        let (title, icon_kind, icon_fac) = ctx
                            .building
                            .map(|b| {
                                let owner_fac = g.faction_of(b.owner);
                                (rules::building_title_for(b.kind, owner_fac).to_owned(), b.kind, owner_fac)
                            })
                            .unwrap_or_else(|| ("Corner".to_owned(), BuildingKind::Outpost, faction));
                        cards.push(status_chip(
                            title,
                            "No actions available here".to_owned(),
                            Glyph::FactionBuilding(icon_kind, icon_fac),
                            color,
                            vertical,
                        ));
                    }
                }
                Inspect::Tile(tile) => {
                    let ctx = g.tile_context(seat, tile);
                    if let Some(ref r) = ctx.robber {
                        let desc = match r.kind {
                            kings_cove_engine::RobberKind::Bandit => {
                                "Blocks tile production · steals items & seizes structures"
                            }
                            kings_cove_engine::RobberKind::Spider => {
                                "Autumn weaver · spins 10 HP stasis webs between players"
                            }
                            kings_cove_engine::RobberKind::StoneGiant => {
                                "Summer earthshaker · splits tile edges · immune to Lure & Press-Gang"
                            }
                        };
                        cards.push(status_chip(
                            format!("{} ({}/{} HP)", r.kind.title(), r.hp, r.max_hp()),
                            desc.to_owned(),
                            Glyph::Creature(r.kind),
                            palette::INK,
                            vertical,
                        ));
                    }
                    if let Some(w) = ctx.spider_web {
                        cards.push(status_chip(
                            format!("Spider Web ({}/{} HP)", w.hp, balance::SPIDER_WEB_HP),
                            format!(
                                "Traps entering units in {}t stasis · attack or cast spell to clear",
                                balance::SPIDER_WEB_STUCK_TURNS
                            ),
                            Glyph::SpiderWeb,
                            0x5c3c8a,
                            vertical,
                        ));
                    }
                    if let Some(st) = ctx.spawner_status {
                        cards.push(
                            status_chip(
                                rules::capacity_label(st.capacity),
                                rules::spawner_status_text(&st),
                                Glyph::Unit(st.unit_kind),
                                color,
                                vertical,
                            )
                            .test_id("spawner-status-tile"),
                        );
                    }
                    if let Some(opt) = ctx.toggle_pause {
                        let Action::SetTileBuildingPaused { paused: next_paused, .. } = opt.action else { unreachable!() };
                        let title = if next_paused { "Pause Spawner" } else { "Resume Next Turn" };
                        let sub_txt = if next_paused {
                            "0 upkeep · units -1 dmg"
                        } else {
                            "Pays upkeep next turn"
                        };
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(economy_impact_strip(&opt.economy_impact, false))
                            .child(opt.blocker.as_ref().map(blocker_badge));
                        let action = opt.action.clone();
                        let kind = ctx.tile_building.map(|tb| tb.kind).unwrap_or(TileBuildingKind::Armory);
                        let card = detail_action_card(
                            Glyph::TileBuilding(kind),
                            if next_paused { palette::WARM } else { palette::GO },
                            title.to_owned(),
                            view().child(label(sub_txt, 9.5, palette::MUTED)),
                            body,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.economy_preview.set(None);
                                app.send(action.clone());
                            },
                        )
                        .test_id("toggle-spawner-pause");
                        cards.push(with_economy_preview(card, app, Some(&opt.economy_impact)));
                    }
                    if let Some(opt) = ctx.tide_offering {
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(action_cost_row(&opt.cost, &have))
                            .child(opt.blocker.as_ref().map(blocker_badge));
                        let action = opt.action.clone();
                        cards.push(
                            detail_action_card(
                                Glyph::TileBuilding(TileBuildingKind::Tollhouse),
                                palette::MANA,
                                "Tide-Offering".to_owned(),
                                view().child(bold(
                                    format!(
                                        "{} Food → +{} Mana",
                                        balance::TIDE_OFFERING_FOOD_COST,
                                        balance::TIDE_OFFERING_MANA_GAIN
                                    ),
                                    9.5,
                                    palette::MANA,
                                )),
                                body,
                                false,
                                opt.available && !busy,
                                opt.available,
                                vertical,
                                move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    app.send(action.clone());
                                },
                            )
                            .test_id("tide-offering-button"),
                        );
                    }
                    if !ctx.market_rates.is_empty() {
                        let give = ctx.resource;
                        for &(get, rate) in &ctx.market_rates {
                            let affordable = have.get(give) >= rate;
                            let enabled = g.is_active(seat) && affordable && !busy;
                            let cost_pill = view()
                                .flex_row()
                                .items_center()
                                .gap(px(3.0))
                                .child(resource_icon(give, 14.0))
                                .child(bold(
                                    format!("{rate}→1"),
                                    10.5,
                                    if affordable { palette::INK } else { palette::DANGER },
                                ));
                            let card = view()
                                .rounded(px(14.0))
                                .bg(hex(0xfffdf6))
                                .border_2()
                                .border_color(hex(if enabled { palette::GOLD } else { palette::PAPER_DIM }))
                                .opacity(if enabled { 1.0 } else { 0.52 });
                            let card = if enabled {
                                card.active(|s| s.opacity(0.75).scale(0.95)).on_press(move || {
                                    sound::play(Cue::Tap, 0.3, 1.0);
                                    app.send(Action::TradeAtMarket { tile, get });
                                })
                            } else {
                                card
                            };
                            let card = if vertical {
                                card.flex_row()
                                    .items_center()
                                    .gap(px(8.0))
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .child(resource_icon(get, 26.0))
                                    .child(
                                        view()
                                            .flex_1()
                                            .gap(px(2.0))
                                            .child(bold(get.name(), 12.0, palette::INK))
                                            .child(cost_pill),
                                    )
                            } else {
                                card.items_center()
                                    .justify_center()
                                    .gap(px(3.0))
                                    .px(px(8.0))
                                    .pt(px(6.0))
                                    .pb(px(6.0))
                                    .min_w(px(76.0))
                                    .child(resource_icon(get, 24.0))
                                    .child(bold(get.name(), 11.5, palette::INK))
                                    .child(cost_pill)
                            };
                            cards.push(card);
                        }
                    }
                    for opt in ctx.build_options {
                        let Action::BuildTileBuilding { kind, tile: target_tile } = opt.action else { continue };
                        let impact_view = economy_impact_strip(&opt.economy_impact, false);
                        let zero_upkeep_sub =
                            impact_view.is_none().then(|| view().child(label("0 upkeep", 9.5, palette::MUTED)));
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(action_cost_row(&opt.cost, &have))
                            .child(impact_view)
                            .child(opt.blocker.as_ref().map(blocker_badge));
                        let card = detail_action_card(
                            Glyph::TileBuilding(kind),
                            color,
                            rules::tile_building_title(kind).to_owned(),
                            zero_upkeep_sub,
                            body,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.economy_preview.set(None);
                                app.inspect.set(None);
                                app.send(Action::BuildTileBuilding { kind, tile: target_tile });
                            },
                        );
                        cards.push(with_economy_preview(card, app, Some(&opt.economy_impact)));
                    }
                    if cards.is_empty() {
                        let sub = if let Some(tb) = ctx.tile_building {
                            match tb.inactive {
                                Some(kings_cove_engine::InactiveReason::Unfunded) => {
                                    let grace = balance::BUILDING_UNFUNDED_GRACE_TURNS;
                                    if tb.unfunded_turns >= grace {
                                        format!("Unfunded · decays -{} HP/turn", balance::BUILDING_DECAY_DAMAGE)
                                    } else {
                                        let left = grace - tb.unfunded_turns;
                                        format!(
                                            "Unfunded · decays in {} turn{}",
                                            left,
                                            if left == 1 { "" } else { "s" }
                                        )
                                    }
                                }
                                Some(r) => format!("Inactive: {}", rules::inactive_label(r)),
                                None => ctx
                                    .tile_building_upkeep
                                    .filter(|u| !u.is_empty())
                                    .map(|u| format!("Active · Upkeep: {u}/t"))
                                    .unwrap_or_else(|| "Active".to_owned()),
                            }
                        } else if ctx.barren {
                            "Neutral structure tile".to_owned()
                        } else if ctx.plains {
                            "Open plains · No harvest · Supports military & arcane buildings".to_owned()
                        } else if g.is_undead(seat) {
                            "Build a Barrow or Bonekeep nearby to develop this tile".to_owned()
                        } else {
                            "Build a Town or Castle nearby to develop this tile".to_owned()
                        };
                        let tile_title = if ctx.plains {
                            "Plains".to_owned()
                        } else if ctx.barren {
                            "Barren".to_owned()
                        } else {
                            ctx.resource.name().to_owned()
                        };
                        let tile_icon = if g.is_undead(seat) {
                            TileBuildingKind::Tollhouse
                        } else {
                            TileBuildingKind::Market
                        };
                        cards.push(status_chip(
                            tile_title,
                            sub,
                            Glyph::TileBuilding(tile_icon),
                            color,
                            vertical,
                        ));
                    }
                }
                Inspect::Edge(edge) => {
                    let ctx = g.edge_context(seat, edge);
                    if let Some((rem, total)) = ctx.crack_rounds {
                        cards.push(status_chip(
                            format!("Seismic Crack ({rem}/{total} rounds)"),
                            "Blocks movement, melee attacks & roads · seals gradually".to_owned(),
                            Glyph::Creature(kings_cove_engine::RobberKind::StoneGiant),
                            0x9a5b2c,
                            vertical,
                        ));
                    } else if let Some(opt) = ctx.build_road {
                        let body = view()
                            .items_stretch()
                            .gap(px(4.0))
                            .child(action_cost_row(&opt.cost, &have))
                            .child(economy_impact_strip(&opt.economy_impact, false))
                            .child(opt.blocker.as_ref().map(blocker_badge));
                        let action = opt.action.clone();
                        let card = detail_action_card(
                            Glyph::Road,
                            color,
                            "Build Road".to_owned(),
                            None,
                            body,
                            false,
                            opt.available && !busy,
                            opt.available,
                            vertical,
                            move || {
                                app.economy_preview.set(None);
                                app.inspect.set(None);
                                app.send(action.clone());
                            },
                        );
                        cards.push(with_economy_preview(card, app, Some(&opt.economy_impact)));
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

/// Default compact 3-card quick-action bar when nothing is selected:
/// Build, Spells, and Units.
fn idle_quick_bar(app: AppState, vertical: bool) -> View {
    view().child(dynamic(move || {
        let busy = app.busy.get();
        let casting = matches!(app.mode.get(), Mode::Cast(..));
        let spellbook_open = app.spellbook_open.get();
        let held_units = app.held_units.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let color = palette::player_in(g, seat);
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
            let build_ok = my_move && !busy;
            let me = &g.players[seat.index()];
            let scrolls = me.scrolls.len();
            let any_castable = g.global_spell_options(seat).iter().any(|s| s.available);
            let spells_ok = !busy || casting;

            let mut own_units = 0usize;
            let mut ready_units = 0usize;
            for u in g.units.iter().filter(|u| u.owner == seat) {
                own_units += 1;
                if my_move
                    && !held_units.contains(&u.id)
                    && g.unit_context(seat, u.id).is_some_and(|ctx| ctx.has_remaining_actions)
                {
                    ready_units += 1;
                }
            }

            let root_card = |c: View| {
                if vertical { c } else { c.flex_1().min_w(px(0.0)).px(px(4.0)) }
            };

            let faction = g.faction_of(seat);
            let build_card = root_card(
                action_card(
                    Glyph::FactionBuilding(BuildingKind::Town, faction),
                    color,
                    "Build".to_owned(),
                    None,
                    false,
                    build_ok,
                    false,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.mode.set(Mode::Idle);
                        app.trade_open.set(false);
                        app.units_open.set(false);
                        app.collapse_scenario_card();
                        app.build_open.set(true);
                    },
                )
                .test_id("tray-build")
                .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Build))
                .element_ref(&app.anchors.get(Anchor::Build))
                .child(nudge::ring(app, Anchor::Build)),
            );

            let spells_sub = if scrolls > 0 {
                Some(view().child(label(format!("×{scrolls} free"), 10.0, palette::GO)))
            } else if any_castable {
                Some(view().child(label("Ready", 10.0, palette::MANA)))
            } else {
                None
            };
            let spells_card = root_card(
                action_card(
                    Glyph::Spellbook,
                    color,
                    "Spells".to_owned(),
                    spells_sub,
                    casting || spellbook_open,
                    spells_ok,
                    false,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.build_open.set(false);
                        app.units_open.set(false);
                        app.economy_resource.set(None);
                        app.collapse_scenario_card();
                        if casting {
                            app.mode.set(Mode::Idle);
                        } else {
                            app.spellbook_open.set(true);
                        }
                    },
                )
                .test_id("hud-spells")
                .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Spells))
                .element_ref(&app.anchors.get(Anchor::Spells))
                .child(nudge::ring(app, Anchor::Spells)),
            );

            let (units_sub_text, units_sub_col) = if own_units == 0 {
                ("None".to_owned(), palette::MUTED)
            } else if ready_units > 0 {
                (format!("{ready_units} ready"), palette::GO)
            } else {
                ("0 ready".to_owned(), palette::MUTED)
            };
            let units_glyph = if faction == Faction::Undead { UnitKind::Skeleton } else { UnitKind::Knight };
            let units_card = root_card(
                action_card(
                    Glyph::Unit(units_glyph),
                    color,
                    "Units".to_owned(),
                    view().child(label(units_sub_text, 10.0, units_sub_col)),
                    false,
                    own_units > 0 && !busy,
                    ready_units > 0,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.mode.set(Mode::Idle);
                        app.trade_open.set(false);
                        app.build_open.set(false);
                        app.collapse_scenario_card();
                        app.units_open.set(true);
                    },
                )
                .test_id("tray-units"),
            );

            let cards = vec![build_card, spells_card, units_card];
            Some(if vertical {
                view().gap(px(5.0)).child(cards)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(cards)
            })
        })
    }))
}

/// Build sub-view inside the action tray: Road and Outpost placement toggles.
fn build_tray_bar(app: AppState, vertical: bool) -> View {
    let container = if vertical { view() } else { view().flex_1().min_w(px(0.0)) };
    container.child(dynamic(move || {
        let mode = app.mode.get();
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let have = g.players[seat.index()].resources;
            let color = palette::player_in(g, seat);
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
            let road_ok = my_move && !busy && g.has_road_spot(seat);
            let outpost_ok = my_move && !busy && g.has_outpost_spot(seat);
            let road_cost = g.road_cost();
            let outpost_cost = g.outpost_cost();

            let wrap_card = |c: View| {
                if vertical { c } else { c.flex_1().min_w(px(0.0)).px(px(4.0)) }
            };

            let road_card = wrap_card(
                action_card(
                    Glyph::Road,
                    color,
                    "Road".to_owned(),
                    cost_row(&road_cost, Some(&have), 12.0, 10.5),
                    mode == Mode::Road,
                    road_ok,
                    false,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.units_open.set(false);
                        app.mode.set(if app.mode.get_untracked() == Mode::Road { Mode::Idle } else { Mode::Road });
                    },
                )
                .test_id("tray-road")
                .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Road))
                .element_ref(&app.anchors.get(Anchor::Road))
                .child(nudge::ring(app, Anchor::Road)),
            );

            let faction = g.faction_of(seat);
            let outpost_card = wrap_card(
                action_card(
                    Glyph::FactionBuilding(BuildingKind::Outpost, faction),
                    color,
                    rules::building_title_for(BuildingKind::Outpost, faction).to_owned(),
                    cost_row(&outpost_cost, Some(&have), 12.0, 10.5),
                    mode == Mode::Outpost,
                    outpost_ok,
                    false,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.units_open.set(false);
                        app.mode
                            .set(if app.mode.get_untracked() == Mode::Outpost { Mode::Idle } else { Mode::Outpost });
                    },
                )
                .test_id("tray-outpost")
                .on_layout(move |_: &Bounds<Points>| nudge::measure(app, Anchor::Outpost))
                .element_ref(&app.anchors.get(Anchor::Outpost))
                .child(nudge::ring(app, Anchor::Outpost)),
            );

            let cards = vec![road_card, outpost_card];
            Some(if vertical {
                view().gap(px(5.0)).child(cards)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(cards)
            })
        })
    }))
}

/// Ordered list of all owned units inside the Units tray sub-view:
/// ready units with AP first, then held units (dimmed, still tappable),
/// followed by dimmed 0-AP / resting units.
fn units_tray_bar(app: AppState, vertical: bool) -> View {
    view().child(dynamic(move || {
        let busy = app.busy.get();
        let held_units = app.held_units.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let color = palette::player_in(g, seat);
            let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);

            let mut entries: Vec<_> = g
                .units
                .iter()
                .filter(|u| u.owner == seat)
                .map(|u| {
                    let ctx = my_move.then(|| g.unit_context(seat, u.id)).flatten();
                    let can_act = ctx.as_ref().is_some_and(|c| c.has_remaining_actions);
                    let can_select = ctx.as_ref().is_some_and(|c| c.can_interact());
                    let held = can_act && held_units.contains(&u.id);
                    (u, can_act, can_select, held)
                })
                .collect();

            entries.sort_by_key(|(u, can_act, can_select, held)| {
                let has_moves = u.ap > 0;
                (
                    !(*can_act && !*held),
                    !(*can_act && *held),
                    !*can_select,
                    !has_moves,
                    std::cmp::Reverse(u.ap),
                    unit_kind_order(u.kind),
                    u.id.0,
                )
            });

            let mut cards: Vec<View> = Vec::new();
            for (u, can_act, can_select, held) in entries {
                let unit_id = u.id;
                let tile = u.tile;
                let dimmed = !can_act || held;
                let sub = if held {
                    format!("Holding · {} MP", u.ap)
                } else if u.level > 0 {
                    format!("Lv {} · {} MP · {} HP", u.level, u.ap, u.hp)
                } else {
                    format!("{} MP · {} HP", u.ap, u.hp)
                };
                let sub_col = if can_act && !dimmed { palette::GO } else { palette::MUTED };
                let card = action_card(
                    Glyph::Unit(u.kind),
                    color,
                    unit_chip_title(u.kind).to_owned(),
                    view().child(label(sub, 10.0, sub_col)),
                    false,
                    can_select && !busy,
                    can_act && !dimmed,
                    vertical,
                    move || {
                        app.inspect.set(None);
                        app.mode.set(Mode::Unit(unit_id));
                        app.look_at(Some(tile));
                    },
                );
                let card = if dimmed { card.opacity(if held { 0.58 } else { 0.52 }) } else { card };
                cards.push(card);
            }

            if cards.is_empty() {
                let faction = g.faction_of(seat);
                let empty_msg = if faction == Faction::Undead {
                    "Barrows, Bonekeeps, and military spawners auto-produce units at end of turn"
                } else {
                    "Towns, Castles, and military spawners auto-produce units at end of turn"
                };
                cards.push(status_chip(
                    "No units".to_owned(),
                    empty_msg.to_owned(),
                    Glyph::Unit(UnitKind::civilian_for(faction)),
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

/// Contextual actions for a multi-selected stack of friendly units on `tile`:
/// group attack volleys, solo unit chips to command one unit individually,
/// optional tile-building inspection, and Hold All.
fn contextual_tile_units_actions(app: AppState, tile: TileId, filter: Option<UnitKind>, vertical: bool) -> View {
    view().child(dynamic(move || {
        let busy = app.busy.get();
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let units = crate::board::tile_group_units_filtered(g, seat, tile, filter);
            if units.is_empty() {
                return None;
            }
            let color = palette::player_in(g, seat);
            let mut cards: Vec<View> = Vec::new();

            // Quick group-attack cards for targets in range.
            for (target, plan) in crate::board::tile_group_attack_targets(g, seat, tile, filter) {
                let t_label = rules::target_label(g, &mv.players, target);
                let badge = if plan.kills {
                    format!("{}× · -{} HP · KILL", plan.attackers, plan.total_damage)
                } else {
                    format!("{}× · -{} HP ({}→{})", plan.attackers, plan.total_damage, plan.hp_before, plan.hp_after)
                };
                let actions = plan.actions.clone();
                let icon_kind = g.unit(units[0]).map_or(UnitKind::Knight, |u| u.kind);
                cards.push(action_card(
                    Glyph::Unit(icon_kind),
                    palette::DANGER,
                    format!("Hit {t_label}"),
                    view().child(bold(badge, 10.5, palette::DANGER)),
                    false,
                    !busy,
                    true,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.send_batch(actions.clone());
                    },
                ));
            }

            // Individual unit chips so the player can command any single unit solo (e.g. repair, blockade, mage spells).
            // Skip non-interactive Skeletons riding with a Necromancer so they don't clutter the tray with dead chips.
            for &uid in &units {
                if let Some(u) = g.unit(uid) {
                    if u.kind == UnitKind::Skeleton && !g.unit_context(seat, uid).is_some_and(|ctx| ctx.can_interact()) {
                        continue;
                    }
                    let sub = format!("{} AP · Tap for solo", u.ap);
                    cards.push(action_card(
                        Glyph::Unit(u.kind),
                        color,
                        rules::unit_title(u.kind).to_owned(),
                        view().child(label(sub, 10.0, palette::MUTED)),
                        false,
                        !busy,
                        false,
                        vertical,
                        move || {
                            app.mode.set(Mode::Unit(uid));
                        },
                    ));
                }
            }
            // Any interactive Villagers sharing the tile aren't part of the group,
            // but keep a solo button here so they're easy to select on small screens.
            for uid in crate::board::tile_interactive_units(g, seat, tile) {
                if units.contains(&uid) {
                    continue;
                }
                if let Some(u) = g.unit(uid) {
                    cards.push(action_card(
                        Glyph::Unit(u.kind),
                        color,
                        rules::unit_title(u.kind).to_owned(),
                        view().child(label("Not in group · Solo", 10.0, palette::MUTED)),
                        false,
                        !busy,
                        false,
                        vertical,
                        move || {
                            app.mode.set(Mode::Unit(uid));
                        },
                    ));
                }
            }

            // Allow inspecting a tile building underneath the unit stack.
            if let Some(tb) = g.tile_building(tile) {
                cards.push(action_card(
                    Glyph::TileBuilding(tb.kind),
                    palette::player_in(g, tb.owner),
                    format!("Inspect {}", rules::tile_building_title(tb.kind)),
                    view().child(label("Building details", 10.0, palette::MUTED)),
                    false,
                    !busy,
                    false,
                    vertical,
                    move || {
                        app.mode.set(Mode::Idle);
                        app.inspect.set(Some(Inspect::Tile(tile)));
                    },
                ));
            }

            // Hold all stacked units for this turn.
            let hold_ids = units.clone();
            cards.push(action_card(
                Glyph::Hold,
                palette::MUTED,
                "Hold all".to_owned(),
                view().child(label("Skip this turn", 10.0, palette::MUTED)),
                false,
                !busy,
                false,
                vertical,
                move || {
                    for &uid in &hold_ids {
                        app.hold_unit(uid);
                    }
                    app.mode.set(Mode::Idle);
                    app.units_open.set(false);
                    if app.focus.get_untracked().is_some() {
                        app.look_at(None);
                    }
                },
            ));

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
            Some(if u.level > 0 {
                format!("{} Lv {}", rules::unit_title(u.kind), u.level)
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
        if let Mode::TileUnits(tile, filter) = mode {
            let warband_necro = app.view.with(|v| {
                let mv = v.as_ref()?;
                let g = mv.game.as_ref()?;
                crate::board::tile_warband_necro(g, mv.seat, tile, filter)
            });
            if let Some(necro_id) = warband_necro {
                let title = selected_unit_header(app, necro_id);
                let back = back_button(title, vertical, move || {
                    app.mode.set(Mode::Idle);
                    if app.focus.get_untracked().is_some() {
                        app.look_at(None);
                    }
                });
                let actions = contextual_unit_actions(app, necro_id, vertical);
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
            let count = app
                .view
                .with(|v| {
                    let mv = v.as_ref()?;
                    let g = mv.game.as_ref()?;
                    Some(crate::board::tile_group_units_filtered(g, mv.seat, tile, filter).len())
                })
                .unwrap_or(0);
            let title = match filter {
                Some(k) => format!("{count} {}", if count == 1 { rules::unit_title(k) } else { rules::unit_plural(k) }),
                None => format!("{count} units"),
            };
            let back = back_button(title, vertical, move || {
                app.mode.set(Mode::Idle);
                if app.focus.get_untracked().is_some() {
                    app.look_at(None);
                }
            });
            let actions = contextual_tile_units_actions(app, tile, filter, vertical);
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
        if let Some(uid) = selected_unit_id(mode) {
            let title = selected_unit_header(app, uid);
            let back = back_button(title, vertical, move || {
                app.mode.set(Mode::Idle);
                if app.focus.get_untracked().is_some() {
                    app.look_at(None);
                }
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
        if app.units_open.get() {
            let back = back_button("Units".to_owned(), vertical, move || {
                app.units_open.set(false);
            });
            let units = units_tray_bar(app, vertical);
            return Some(if vertical {
                view().gap(px(5.0)).child(back).child(units)
            } else {
                view()
                    .flex_row()
                    .items_stretch()
                    .gap(px(6.0))
                    .child(back)
                    .child(scroll().flex_1().min_w(px(0.0)).horizontal().child(units))
            });
        }
        if app.build_open.get() || matches!(mode, Mode::Road | Mode::Outpost) {
            let back = back_button("Build".to_owned(), vertical, move || {
                app.build_open.set(false);
                if matches!(app.mode.get_untracked(), Mode::Road | Mode::Outpost) {
                    app.mode.set(Mode::Idle);
                }
            });
            let builds = build_tray_bar(app, vertical);
            return Some(if vertical {
                view().gap(px(5.0)).child(back).child(builds)
            } else {
                view().flex_row().items_stretch().gap(px(6.0)).child(back).child(builds)
            });
        }
        Some(idle_quick_bar(app, vertical))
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
                        if untracked(|| view_h.try_get()).is_some_and(|prev| (prev - h).abs() >= 0.5) {
                            view_h.try_set(h);
                        }
                    })
                    .child(
                        view()
                            .on_layout(move |f: &Bounds<Points>| {
                                let h = f.size.height.0;
                                if untracked(|| content_h.try_get()).is_some_and(|prev| (prev - h).abs() >= 0.5) {
                                    content_h.try_set(h);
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
        let held_units = app.held_units.get();
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now);
        let replaying_timeline = app.is_replaying(now);
        let display_current = app.with_display_game(now, |_, g| g.current);
        app.view.with(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            let seat = mv.seat;
            let replaying = matches!(g.phase, Phase::Playing) && g.current == seat && !settled;
            let status_pill = |dot: u32, text: String| {
                big_button(0x3d4750, false, compact, || {}).child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            view()
                                .size(px(12.0))
                                .rounded(px(6.0))
                                .bg(hex(dot))
                                .border_1()
                                .border_color(hex(0xffffff)),
                        )
                        .child(bold(text, if compact { 13.5 } else { 16.0 }, 0xffffff).number_of_lines(1)),
                )
            };
            Some(match g.phase {
                Phase::Playing if eor.is_some() => status_pill(palette::GOLD, "End of round…".to_owned()),
                Phase::Playing if g.current == seat && !replaying => {
                    let has_more = g.has_meaningful_actions_ignoring(seat, &held_units);
                    let fill = if has_more { 0x4d6b57 } else { palette::GO };
                    big_button(fill, !busy, compact, move || {
                        if has_more {
                            app.confirm_end_turn.set(true);
                        } else {
                            app.commit_end_turn();
                        }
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
                Phase::Playing | Phase::Setup { .. } => {
                    if replaying && !replaying_timeline && display_current == Some(seat) {
                        status_pill(palette::player_in(g, seat), "Your turn…".to_owned())
                    } else {
                        let playing = if replaying {
                            display_current.filter(|&p| p != seat).unwrap_or_else(|| {
                                let active = g.active_players();
                                active
                                    .iter()
                                    .position(|&p| p == seat)
                                    .map(|i| active[(i + active.len() - 1) % active.len()])
                                    .unwrap_or(g.current)
                            })
                        } else {
                            display_current.unwrap_or(g.current)
                        };
                        let current = rules::player_name(&mv.players, playing);
                        status_pill(palette::player_in(g, playing), format!("{current} is playing…"))
                    }
                }
                Phase::Finished { .. } => big_button(palette::GOLD, true, compact, move || {
                    app.victory_dismissed.set(false);
                })
                .child(bold("Victory stats", if compact { 15.0 } else { 17.0 }, palette::INK)),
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
    host.child(toast_banner(app))
        .child(resource_breakdown_popover(app))
        .child(reaction_picker(app, side))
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
    let spectating = computed(move || app.is_spectating());
    let active = computed(move || {
        !spectating.get()
            && app.view.with(|v| v.as_ref().and_then(|v| v.game.as_ref().map(|g| g.is_active(v.seat)))).unwrap_or(false)
    });
    let dock = dynamic(move || {
        if spectating.get() {
            let side_border = move || px(if window().width.0 > MENU_WIDTH { 2.0 } else { 0.0 });
            let spectating_body = dynamic(move || {
                let (title, can_next, is_host, is_tournament, finished) = app.view.with(|v| {
                    let Some(mv) = v.as_ref() else {
                        return ("Spectating".to_owned(), false, false, false, false);
                    };
                    let out = mv.game.as_ref().is_some_and(|g| g.is_inactive_player(mv.seat));
                    let fin = mv.game.as_ref().and_then(|g| g.winner()).is_some();
                    let Some(tv) = mv.tournament.as_ref() else {
                        return (
                            if fin {
                                "Match complete · Inspecting map".to_owned()
                            } else if out {
                                "Eliminated · Spectating".to_owned()
                            } else {
                                "Spectating".to_owned()
                            },
                            false,
                            false,
                            false,
                            fin,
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
                    (title, tv.can_start_next_round, tv.my_seat == tv.host, true, fin && !tv.spectating)
                });
                let busy = app.busy.get();
                Some(
                    view()
                        .gap(px(8.0))
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap(px(8.0))
                                .child(bold(title, 14.0, palette::INK).flex_1())
                                .child(finished.then(|| {
                                    pill("Victory stats", palette::GOLD, palette::INK, true, move || {
                                        app.victory_dismissed.set(false);
                                    })
                                }))
                                .child(is_tournament.then(|| {
                                    pill("Bracket", palette::GO, 0xffffff, true, move || app.open_bracket())
                                }))
                                .child(menu_button(app, false)),
                        )
                        .child((can_next && is_host).then(|| {
                            pill("Start next round", palette::GO, 0xffffff, !busy, move || app.next_round())
                        })),
                )
            });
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
                                    .child(spectating_body),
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
                                        .child(resource_breakdown_popover(app)),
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
        let btn = pill("Recenter", palette::PAPER, palette::INK, true, move || app.recenter()).shadow_md();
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
        round_button(move || app.menu.set(Menu::Open)).label("Menu").child(gear)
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
        compact_button(move || {
            app.economy_resource.set(None);
            app.reactions_open.update(|o| *o = !*o);
        })
            .child(text(Reaction::Wave.emoji()).text_size(px(19.0)))
            .child(bold("React", 13.0, palette::INK))
    } else {
        round_button(move || {
            app.economy_resource.set(None);
            app.reactions_open.update(|o| *o = !*o);
        })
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
                .bind_motion(&motion().entering(MotionPreset::FadeIn))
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
    cleanup(move || {
        app.play_music(false);
        app.dock_drag.set(None);
    });
    // Leave a selection or inspect target when it is out of bounds, no longer has
    // valid targets, or the turn ended.
    effect(move || {
        let mode = untracked(move || app.mode.get());
        let inspect = untracked(move || app.inspect.get());
        let mage_up = untracked(move || app.mage_upgrade.get());
        let spectating = app.is_spectating();
        let (stale_mode, stale_inspect, stale_mage, inactive) = app.view.with(|v| {
            let Some(view_) = v.as_ref() else { return (false, inspect.is_some(), mage_up.is_some(), false) };
            let Some(g) = view_.game.as_ref() else { return (false, inspect.is_some(), mage_up.is_some(), false) };
            let stale_mode = match mode {
                Mode::Unit(u) | Mode::MageSpell(u, _) | Mode::ConfirmAttack(u, _) | Mode::ConfirmWardMove(u, _) => {
                    g.unit_context(view_.seat, u).is_none_or(|ctx| !ctx.can_interact())
                }
                Mode::TileUnits(t, filter)
                | Mode::ConfirmGroupAttack(t, filter, _)
                | Mode::ConfirmGroupWardMove(t, filter, _) => {
                    t.index() >= g.board.tiles.len()
                        || crate::board::tile_group_units_filtered(g, view_.seat, t, filter).is_empty()
                }
                Mode::Road => !g.is_active(view_.seat) || !g.has_road_spot(view_.seat),
                Mode::Outpost => !g.is_active(view_.seat) || !g.has_outpost_spot(view_.seat),
                Mode::Idle => false,
                _ => !g.is_active(view_.seat),
            };
            let stale_inspect = match inspect {
                Some(Inspect::Tile(t)) => t.index() >= g.board.tiles.len(),
                Some(Inspect::Vertex(v)) => v.index() >= g.board.vertices.len(),
                Some(Inspect::Edge(e)) => e.index() >= g.board.edges.len(),
                None => false,
            };
            let stale_mage = mage_up.is_some_and(|u| {
                g.unit_context(view_.seat, u).and_then(|ctx| ctx.mage_upgrade).is_none()
            });
            (stale_mode, stale_inspect, stale_mage, !g.is_active(view_.seat))
        });
        if stale_mode {
            app.mode.set(Mode::Idle);
        }
        if stale_inspect {
            app.inspect.set(None);
        }
        if stale_mage {
            app.mage_upgrade.set(None);
        }
        if spectating && app.dock_drag.with_untracked(Option::is_some) {
            app.dock_drag.set(None);
        }
        if inactive {
            app.mage_upgrade.set(None);
            app.confirm_end_turn.set(false);
            app.build_open.set(false);
            app.units_open.set(false);
        }
    });
    view()
        .flex_1()
        .bg(hex(palette::TABLE))
        .child(board::board_view(app))
        .child(turn_glow(app))
        .child(top(app))
        .child(crate::tutorial::objective_overlay(app))
        .child(turn_briefing_overlay(app))
        .child(season_popover(app))
        .child(recenter_button(app))
        .child(undo_button(app))
        .child(crate::tutorial::bark_overlay(app))
        .child(trade::trade_composer(app))
        .child(trade::trade_offer(app))
        .child(bottom(app))
        .child(dock_snap_preview(app))
        .child(crate::cutscene::overlay(app))
        .child(sheets::winner(app))
        .child(fx::fx_layer(app))
        .child(sheets::spellbook(app))
        .child(sheets::mage_upgrade(app))
        .child(sheets::confirm_end_turn(app))
        .child(sheets::menu(app))
        .child(sheets::ended(app))
}
