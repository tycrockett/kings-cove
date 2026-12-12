//! Tips: a small bubble near the dock that points at what the player can
//! do right now (cast a spell, trade at a Market or bank, or end the turn
//! once no meaningful actions remain). All eligibility comes strictly from
//! `kings_cove_engine::queries`.

use kings_cove_engine::{Game, Phase, PlayerId, Resource, Spell, balance};
use nsh_core::prelude::*;

use crate::{
    hud::{bold, undo_shown},
    palette::{self, hex, hexa},
    state::{AppState, DockSide, Hud, Menu, Mode},
};

/// The width of the line from the bubble to its anchor.
const LINE_W: f32 = 2.0;
/// How far the ring stands out from its anchor.
const RING_GAP: f32 = 3.0;
/// Minimum margin from the tooltip bubble to any viewport edge.
const SCREEN_MARGIN: f32 = 8.0;
/// Gap between a side-docked sidebar edge and the tooltip bubble.
const SIDE_GAP: f32 = 12.0;

/// Something worth pointing out. Listed in priority order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Nudge {
    /// A scroll casts this global spell for 0 Mana.
    FreeSpell(Spell),
    /// The player has enough Mana to cast a global spell.
    MagicReady,
    /// Player owns an active 2:1 Market on `r` and can exchange it.
    MarketDeal(Resource),
    /// Enough of one resource to trade with the bank, and no other meaningful actions.
    BankTrade(Resource),
    /// Authoritative engine query confirms no meaningful actions remain this turn.
    NothingLeft,
}

/// Where a tip points.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Anchor {
    /// The Trade / Commerce button.
    Trade = 0,
    /// The Spells button.
    Spells = 1,
    /// The End turn button.
    EndTurn = 2,
}

impl Anchor {
    pub const ALL: [Anchor; 3] = [Anchor::Trade, Anchor::Spells, Anchor::EndTurn];
}

/// A handle on each element a tip can point at, used to measure its exact
/// screen-space bounds via `ElementRef::measure()`.
#[derive(Copy, Clone)]
pub struct Anchors {
    trade: ElementRef,
    spells: ElementRef,
    end_turn: ElementRef,
}

impl Anchors {
    pub fn new() -> Self {
        Anchors { trade: element_ref(), spells: element_ref(), end_turn: element_ref() }
    }

    pub fn get(&self, anchor: Anchor) -> ElementRef {
        match anchor {
            Anchor::Trade => self.trade,
            Anchor::Spells => self.spells,
            Anchor::EndTurn => self.end_turn,
        }
    }
}

/// A rectangle in root-view (screen) point coordinates.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    fn close_to(self, other: Self) -> bool {
        (self.x - other.x).abs() < 0.5
            && (self.y - other.y).abs() < 0.5
            && (self.w - other.w).abs() < 0.5
            && (self.h - other.h).abs() < 0.5
    }
}

/// The tip currently allowed to show on screen: hidden while dragging the dock,
/// while spectating, while in an active board targeting mode, or while any
/// modal/sheet/popup covers the play area.
pub fn shown(app: AppState) -> Option<Nudge> {
    let nudge = app.nudge.get()?;
    if app.is_spectating()
        || app.dock_drag.get().is_some()
        || app.mode.get() != Mode::Idle
        || app.menu.get() != Menu::Closed
        || app.rules_open.get()
        || app.spellbook_open.get()
        || app.economy_open.get()
        || app.trade_open.get()
        || app.mage_upgrade.get().is_some()
        || app.history_open.get()
        || app.players_open.get()
        || app.reactions_open.get()
    {
        return None;
    }
    let active = app.view.with(|v| {
        let mv = v.as_ref()?;
        let g = mv.game.as_ref()?;
        Some(
            !mv.ended
                && matches!(g.phase, Phase::Playing)
                && g.is_active(mv.seat)
                && g.trade.is_none()
                && g.pending_recurring_trade.is_none(),
        )
    })?;
    active.then_some(nudge)
}

/// A gold ring around `anchor` while the tip shows it: put it inside the
/// anchor, so it moves with it.
pub fn ring(app: AppState, anchor: Anchor) -> impl IntoElement {
    let active = move || shown(app).map(Nudge::anchor) == Some(anchor);
    view()
        .absolute()
        .top(px(-RING_GAP))
        .left(px(-RING_GAP))
        .right(px(-RING_GAP))
        .bottom(px(-RING_GAP))
        .rounded(px(16.0))
        .border_2()
        .border_color(hex(palette::GOLD))
        .opacity(move || if active() { 1.0_f32 } else { 0.0 })
        .pointer_events(PointerEvents::None)
}

/// Exact screen-space rectangles of each mounted anchor, measured directly
/// from the layout engine via `ElementRef::measure()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spots {
    rects: [Option<Rect>; 3],
}

impl Spots {
    pub fn rect(&self, anchor: Anchor) -> Option<Rect> {
        self.rects[anchor as usize]
    }

    pub fn screen_center(&self, anchor: Anchor) -> Option<(f32, f32)> {
        self.rect(anchor).map(|r| (r.cx(), r.cy()))
    }

    fn set(&mut self, anchor: Anchor, next: Option<Rect>) -> bool {
        let slot = &mut self.rects[anchor as usize];
        let same = match (*slot, next) {
            (Some(a), Some(b)) => a.close_to(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return false;
        }
        *slot = next;
        true
    }
}

/// Measures `anchor`'s exact screen-space bounds and stores them in `app.spots`.
pub fn measure(app: AppState, anchor: Anchor) {
    let side = app.dock_side.get_untracked();
    let handle = app.anchors.get(anchor);
    app.root.run(|| {
        spawn(async move {
            let m = handle.measure().await;
            if app.dock_side.get_untracked() != side {
                return;
            }
            let rect = m.filter(|m| m.frame.size.width.0 > 0.0 && m.frame.size.height.0 > 0.0).map(|m| Rect {
                x: m.page.x.0,
                y: m.page.y.0,
                w: m.frame.size.width.0,
                h: m.frame.size.height.0,
            });
            change(app, |s| s.set(anchor, rect));
        });
    });
}

/// Re-measures every anchor's exact screen-space bounds.
pub fn measure_all(app: AppState) {
    for anchor in Anchor::ALL {
        measure(app, anchor);
    }
}

fn change(app: AppState, edit: impl FnOnce(&mut Spots) -> bool) {
    let updated = app.spots.with_untracked(|cur| {
        let mut next = cur.clone();
        edit(&mut next).then_some(next)
    });
    if let Some(spots) = updated {
        app.spots.set(spots);
    }
}

impl Nudge {
    pub fn anchor(self) -> Anchor {
        match self {
            Nudge::FreeSpell(_) | Nudge::MagicReady => Anchor::Spells,
            Nudge::MarketDeal(_) | Nudge::BankTrade(_) => Anchor::Trade,
            Nudge::NothingLeft => Anchor::EndTurn,
        }
    }

    pub fn text(self, g: &Game, seat: PlayerId) -> String {
        match self {
            Nudge::FreeSpell(spell) => format!("Free spell: {}", crate::rules::spell_title(spell)),
            Nudge::MagicReady => "Spells ready!".to_owned(),
            Nudge::MarketDeal(r) => {
                let rate = g.bank_rate(seat, r).unwrap_or(balance::MARKET_TRADE_RATE);
                format!("Market: {rate} {} → 1 of anything", r.name())
            }
            Nudge::BankTrade(r) => {
                let rate = g.bank_rate(seat, r).unwrap_or(balance::BANK_TRADE_RATE);
                format!("Trade {rate} {} with the bank", r.name())
            }
            Nudge::NothingLeft => "Nothing left: end your turn".to_owned(),
        }
    }

    pub fn queues(self) -> bool {
        matches!(self, Nudge::FreeSpell(_) | Nudge::MagicReady)
    }
}

/// Every tip on offer to `seat` now, highest priority first, sourced strictly
/// from authoritative engine queries (`hud_summary` & `global_spell_options`).
pub fn available(g: &Game, seat: PlayerId) -> Vec<Nudge> {
    let mut out = Vec::new();
    if !g.is_active(seat) || !matches!(g.phase, Phase::Playing) {
        return out;
    }
    let summary = g.hud_summary(seat);
    let spell_opts = g.global_spell_options(seat);
    let mut has_mana_spell = false;
    for opt in &spell_opts {
        if opt.available {
            if opt.has_scroll {
                out.push(Nudge::FreeSpell(opt.spell));
            } else {
                has_mana_spell = true;
            }
        }
    }
    if has_mana_spell {
        out.push(Nudge::MagicReady);
    }

    let me = &g.players[seat.index()];
    let can_bank = |give: Resource| {
        Resource::TRADEABLE.iter().any(|&get| get != give && g.can_trade_with_bank(seat, give, get).is_ok())
    };
    if !summary.has_meaningful_actions {
        // Prefer active Market 2:1 deal if available, else any standard bank trade.
        let market_res = summary
            .bank_rates
            .iter()
            .copied()
            .find(|&(r, rate)| rate == balance::MARKET_TRADE_RATE && me.resources.get(r) >= rate && can_bank(r))
            .map(|(r, _)| r);
        if let Some(r) = market_res {
            out.push(Nudge::MarketDeal(r));
        } else if let Some(r) = summary
            .bank_rates
            .iter()
            .copied()
            .filter(|&(r, rate)| me.resources.get(r) >= rate && can_bank(r))
            .max_by_key(|&(r, _)| me.resources.get(r))
            .map(|(r, _)| r)
        {
            out.push(Nudge::BankTrade(r));
        } else {
            out.push(Nudge::NothingLeft);
        }
    }
    out
}

/// The tips to show now that the game went from `before` to `after`.
pub fn fresh(before: &Game, after: &Game, seat: PlayerId, on_offer: &[Nudge], seen: &[Nudge]) -> Vec<Nudge> {
    let was = available(before, seat);
    let (b, a) = (&before.players[seat.index()], &after.players[seat.index()]);
    on_offer
        .iter()
        .copied()
        .filter(|n| !was.contains(n) && !seen.contains(n))
        .filter(|n| match n {
            Nudge::FreeSpell(s) => {
                a.scrolls.iter().filter(|x| *x == s).count() > b.scrolls.iter().filter(|x| *x == s).count()
                    || before.current != seat
            }
            Nudge::MagicReady => a.resources.mana > b.resources.mana || before.current != seat,
            _ => true,
        })
        .collect()
}

/// Computed screen-space geometry for a tooltip bubble and its gold connector.
#[derive(Copy, Clone, Debug)]
struct TipLayout {
    bubble_x: f32,
    bubble_y: f32,
    segments: [Option<Rect>; 2],
}

fn max_bubble_width(side: DockSide, hud: Hud, vw: f32) -> f32 {
    match side {
        DockSide::Bottom => (vw - 2.0 * SCREEN_MARGIN).clamp(120.0, 320.0),
        DockSide::Left | DockSide::Right => (vw - hud.side_w - SIDE_GAP - SCREEN_MARGIN).clamp(120.0, 280.0),
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_layout(
    side: DockSide,
    anchor: Anchor,
    a: Rect,
    (bw, bh): (f32, f32),
    (vw, vh): (f32, f32),
    (safe_top_inset, safe_bottom_inset): (f32, f32),
    hud: Hud,
    undo: bool,
    recenter: bool,
) -> TipLayout {
    let safe_top = (hud.top + 6.0).max(safe_top_inset + 6.0);
    let safe_bottom = vh - safe_bottom_inset - SCREEN_MARGIN;

    match side {
        DockSide::Bottom => {
            let ring_top = a.y - RING_GAP;
            let strip_top = vh - hud.dock - hud.strip;
            let pills = undo || recenter;
            let clearance = if pills { 48.0 } else { 10.0 };
            let desired_bottom = strip_top - clearance;
            let max_y = (ring_top - bh - 6.0).max(safe_top);
            let bubble_y = (desired_bottom - bh).clamp(safe_top, max_y);
            let bubble_bottom = bubble_y + bh;
            let bubble_x = (a.cx() - bw * 0.5).clamp(SCREEN_MARGIN, (vw - SCREEN_MARGIN - bw).max(SCREEN_MARGIN));
            let line_h = (ring_top - bubble_bottom).max(0.0);
            let seg0 = (line_h > 0.5).then_some(Rect {
                x: a.cx() - LINE_W * 0.5,
                y: bubble_bottom,
                w: LINE_W,
                h: line_h,
            });
            TipLayout { bubble_x, bubble_y, segments: [seg0, None] }
        }
        DockSide::Right => {
            let sidebar_left = vw - hud.side_w;
            let bubble_right = (sidebar_left - SIDE_GAP).max(SCREEN_MARGIN + bw);
            let bubble_x = (bubble_right - bw).max(SCREEN_MARGIN);
            let actual_right = bubble_x + bw;
            let narrow_map = sidebar_left < 380.0;
            let edge_adjacent = matches!(anchor, Anchor::Trade | Anchor::EndTurn);

            if edge_adjacent {
                let ring_left = a.x - RING_GAP;
                let target_y = a.cy();
                let max_bottom = if anchor == Anchor::EndTurn && undo && narrow_map {
                    (vh - hud.strip - safe_bottom_inset - 56.0).min(safe_bottom)
                } else {
                    safe_bottom
                };
                let bubble_y = (target_y - bh * 0.5).clamp(safe_top, (max_bottom - bh).max(safe_top));
                let segs = side_edge_connector(actual_right, ring_left, target_y, bubble_y, bh, true);
                TipLayout { bubble_x, bubble_y, segments: segs }
            } else {
                let ring_bottom = a.bottom() + RING_GAP;
                let gutter_y = ring_bottom + 2.0;
                let bubble_y = (gutter_y - bh * 0.5).clamp(safe_top, (safe_bottom - bh).max(safe_top));
                let cx = a.cx();
                let horiz_w = (cx + LINE_W * 0.5 - actual_right).max(0.0);
                let seg0 = (horiz_w > 0.5).then_some(Rect {
                    x: actual_right,
                    y: gutter_y - LINE_W * 0.5,
                    w: horiz_w,
                    h: LINE_W,
                });
                let stub_h = (gutter_y + LINE_W * 0.5 - ring_bottom).max(0.0);
                let seg1 = (stub_h > 0.5).then_some(Rect {
                    x: cx - LINE_W * 0.5,
                    y: ring_bottom,
                    w: LINE_W,
                    h: stub_h,
                });
                TipLayout { bubble_x, bubble_y, segments: [seg0, seg1] }
            }
        }
        DockSide::Left => {
            let sidebar_right = hud.side_w;
            let bubble_x = (sidebar_right + SIDE_GAP).min((vw - SCREEN_MARGIN - bw).max(SCREEN_MARGIN));
            let narrow_map = vw - sidebar_right < 380.0;
            let edge_adjacent = matches!(anchor, Anchor::Spells | Anchor::EndTurn);

            if edge_adjacent {
                let ring_right = a.right() + RING_GAP;
                let target_y = a.cy();
                let max_bottom = if anchor == Anchor::EndTurn && recenter && narrow_map {
                    (vh - hud.strip - safe_bottom_inset - 56.0).min(safe_bottom)
                } else {
                    safe_bottom
                };
                let bubble_y = (target_y - bh * 0.5).clamp(safe_top, (max_bottom - bh).max(safe_top));
                let segs = side_edge_connector(ring_right, bubble_x, target_y, bubble_y, bh, false);
                TipLayout { bubble_x, bubble_y, segments: segs }
            } else {
                let ring_bottom = a.bottom() + RING_GAP;
                let gutter_y = ring_bottom + 2.0;
                let bubble_y = (gutter_y - bh * 0.5).clamp(safe_top, (safe_bottom - bh).max(safe_top));
                let cx = a.cx();
                let horiz_x = cx - LINE_W * 0.5;
                let horiz_w = (bubble_x - horiz_x).max(0.0);
                let seg0 = (horiz_w > 0.5).then_some(Rect {
                    x: horiz_x,
                    y: gutter_y - LINE_W * 0.5,
                    w: horiz_w,
                    h: LINE_W,
                });
                let stub_h = (gutter_y + LINE_W * 0.5 - ring_bottom).max(0.0);
                let seg1 = (stub_h > 0.5).then_some(Rect {
                    x: cx - LINE_W * 0.5,
                    y: ring_bottom,
                    w: LINE_W,
                    h: stub_h,
                });
                TipLayout { bubble_x, bubble_y, segments: [seg0, seg1] }
            }
        }
    }
}

fn side_edge_connector(
    x_left: f32,
    x_right: f32,
    target_y: f32,
    bubble_y: f32,
    bh: f32,
    bubble_on_left: bool,
) -> [Option<Rect>; 2] {
    let span = (x_right - x_left).max(0.0);
    if target_y >= bubble_y + 6.0 && target_y <= bubble_y + bh - 6.0 {
        let seg0 = (span > 0.5).then_some(Rect {
            x: x_left,
            y: target_y - LINE_W * 0.5,
            w: span,
            h: LINE_W,
        });
        [seg0, None]
    } else {
        let elbow_x = if bubble_on_left { (x_left - 12.0).max(SCREEN_MARGIN) } else { x_right + 12.0 };
        let (vert_top, vert_bot) = if target_y > bubble_y + bh {
            (bubble_y + bh, target_y + LINE_W * 0.5)
        } else {
            (target_y - LINE_W * 0.5, bubble_y)
        };
        let seg0 = (vert_bot - vert_top > 0.5).then_some(Rect {
            x: elbow_x - LINE_W * 0.5,
            y: vert_top,
            w: LINE_W,
            h: vert_bot - vert_top,
        });
        let (hx0, hx1) = if bubble_on_left { (elbow_x - LINE_W * 0.5, x_right) } else { (x_left, elbow_x + LINE_W * 0.5) };
        let seg1 = (hx1 - hx0 > 0.5).then_some(Rect {
            x: hx0,
            y: target_y - LINE_W * 0.5,
            w: hx1 - hx0,
            h: LINE_W,
        });
        [seg0, seg1]
    }
}

fn line_segment(r: Rect) -> View {
    view()
        .absolute()
        .left(px(r.x))
        .top(px(r.y))
        .w(px(r.w))
        .h(px(r.h))
        .bg(hex(palette::GOLD))
        .pointer_events(PointerEvents::None)
}

pub fn layer(app: AppState) -> impl IntoElement {
    effect(move || {
        let _ = window();
        let _ = app.dock_side.get();
        let _ = app.hud.get();
        let _ = app.nudge.get();
        untracked(move || measure_all(app));
    });

    let drawn = stored(None::<Nudge>);
    let bubble_size = signal(None::<(Nudge, String, DockSide, i32, f32, f32)>);

    dynamic(move || {
        let Some(nudge) = shown(app) else {
            drawn.replace(None);
            return None;
        };
        let text = app.view.with(|v| {
            let mv = v.as_ref()?;
            mv.game.as_ref().map(|g| nudge.text(g, mv.seat))
        })?;
        let anchor = nudge.anchor();
        let side = app.dock_side.get();
        let hud = app.hud.get();
        if !hud.measured(side) || (side == DockSide::Bottom && hud.strip <= 0.0) {
            return None;
        }
        let Some(a) = app.spots.get().rect(anchor) else {
            measure(app, anchor);
            return None;
        };

        let win = window();
        let (vw, vh) = (win.width.0, win.height.0);
        if vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let max_bw = max_bubble_width(side, hud, vw);
        let max_bw_key = max_bw.round() as i32;
        let text_for_layout = text.clone();
        let on_bubble_layout = move |f: &Bounds<Points>| {
            let (w, h) = (f.size.width.0, f.size.height.0);
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let same = bubble_size.with_untracked(|cur| {
                cur.as_ref().is_some_and(|(cn, ct, cs, cm, cw, ch)| {
                    *cn == nudge
                        && *ct == text_for_layout
                        && *cs == side
                        && *cm == max_bw_key
                        && (*cw - w).abs() < 0.5
                        && (*ch - h).abs() < 0.5
                })
            });
            if !same {
                bubble_size.set(Some((nudge, text_for_layout.clone(), side, max_bw_key, w, h)));
            }
        };

        let measured = bubble_size.with(|cur| {
            cur.as_ref().and_then(|(cn, ct, cs, cm, cw, ch)| {
                (*cn == nudge && *ct == text && *cs == side && *cm == max_bw_key).then_some((*cw, *ch))
            })
        });

        let make_bubble = |text: String| {
            view()
                .max_w(px(max_bw))
                .px(px(12.0))
                .py(px(7.0))
                .rounded(px(16.0))
                .bg(hexa(0x000000, 0.82))
                .border_1()
                .border_color(hexa(palette::GOLD, 0.65))
                .shadow_md()
                .pointer_events(PointerEvents::None)
                .child(bold(text, 13.0, 0xffffff))
        };

        let Some((bw, bh)) = measured else {
            return Some(
                view()
                    .absolute()
                    .inset_0()
                    .pointer_events(PointerEvents::BoxNone)
                    .child(
                        make_bubble(text)
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .opacity(0.0)
                            .on_layout(on_bubble_layout),
                    ),
            );
        };

        let sa = safe_area();
        let undo = undo_shown(app);
        let recenter = app.focus.with(Option::is_some);
        let layout = compute_layout(side, anchor, a, (bw, bh), (vw, vh), (sa.top.0, sa.bottom.0), hud, undo, recenter);

        let pop = drawn.replace(Some(nudge)) != Some(nudge);
        let bubble = make_bubble(text)
            .absolute()
            .left(px(layout.bubble_x))
            .top(px(layout.bubble_y))
            .on_layout(on_bubble_layout);
        let bubble = if pop { bubble.bind_motion(&motion().entering(MotionPreset::PopIn)) } else { bubble };

        Some(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::BoxNone)
                .child(layout.segments[0].map(line_segment))
                .child(layout.segments[1].map(line_segment))
                .child(bubble)
                .child(overlay().size(px(0.0)).on_press_outside(move |_: &Point<Points>| app.hide_nudge())),
        )
    })
}
