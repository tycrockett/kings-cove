//! Tips: a small bubble near the dock that points at what the player can
//! do right now (deploy a knight, cast a spell, trade, or end the turn).
//! The rules for when one is on offer live here; when one shows and hides
//! is decided in `AppState`.

use kings_cove_engine::{Game, Phase, PlayerId, Resource, Spell, balance};
use nsh_core::prelude::*;

use crate::{
    hud::{bold, item_blocker, spell_blocker, undo_shown},
    palette::{self, hex, hexa},
    rules::Item,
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
    /// A knight token is held and a tile can take it.
    DeployKnight,
    /// The mana has refilled and a spell can be cast.
    MagicReady,
    /// A scroll casts this spell free.
    FreeSpell(Spell),
    /// The first castle was built: spells cost nothing now.
    FreeCastSpells,
    /// The round's hot resource sells at the market's best rate.
    MarketDeal(Resource),
    /// Enough of one resource to trade with the bank, and nothing to build.
    BankTrade(Resource),
    /// Nothing is left to do this turn.
    NothingLeft,
}

/// Where a tip points.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Anchor {
    /// The trade button.
    Trade = 0,
    /// The knight chip.
    Knight = 1,
    /// The Spells chip.
    Spells = 2,
    /// The End turn button.
    EndTurn = 3,
}

impl Anchor {
    pub const ALL: [Anchor; 4] = [Anchor::Trade, Anchor::Knight, Anchor::Spells, Anchor::EndTurn];
}

/// A handle on each element a tip can point at, used to measure its exact
/// screen-space bounds via `ElementRef::measure()`.
#[derive(Copy, Clone)]
pub struct Anchors {
    trade: ElementRef,
    knight: ElementRef,
    spells: ElementRef,
    end_turn: ElementRef,
}

impl Anchors {
    pub fn new() -> Self {
        Anchors { trade: element_ref(), knight: element_ref(), spells: element_ref(), end_turn: element_ref() }
    }

    pub fn get(&self, anchor: Anchor) -> ElementRef {
        match anchor {
            Anchor::Trade => self.trade,
            Anchor::Knight => self.knight,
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

/// The tip currently allowed to show on screen: hidden while dice roll,
/// while dragging the dock, while spectating, while in an active board
/// targeting mode, or while any modal/sheet/popup covers the play area.
pub fn shown(app: AppState) -> Option<Nudge> {
    let nudge = app.nudge.get()?;
    if app.dice_hidden.get()
        || app.is_spectating()
        || app.dock_drag.get().is_some()
        || app.mode.get() != Mode::Idle
        || app.menu.get() != Menu::Closed
        || app.rules_open.get()
        || app.spellbook_open.get()
        || app.item_card.get().is_some()
        || app.trade_open.get()
        || app.confirm_attack.get().is_some()
        || app.history_open.get()
        || app.players_open.get()
        || app.reactions_open.get()
    {
        return None;
    }
    let active = app.view.with(|v| {
        let mv = v.as_ref()?;
        let g = mv.game.as_ref()?;
        Some(!mv.ended && matches!(g.phase, Phase::Playing) && g.is_active(mv.seat) && g.trade.is_none())
    })?;
    active.then_some(nudge)
}

/// A gold ring around `anchor` while the tip shows it: put it inside the
/// anchor, so it moves with it.
pub fn ring(app: AppState, anchor: Anchor) -> impl IntoElement {
    // Always there and only faded in, so it keeps its place as the anchor's
    // first child: under the anchor's icons and badges.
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
    rects: [Option<Rect>; 4],
}

impl Spots {
    /// Screen-space rectangle of `anchor`, if currently mounted and measured.
    pub fn rect(&self, anchor: Anchor) -> Option<Rect> {
        self.rects[anchor as usize]
    }

    /// Screen-space center `(x, y)` of `anchor`.
    pub fn screen_center(&self, anchor: Anchor) -> Option<(f32, f32)> {
        self.rect(anchor).map(|r| (r.cx(), r.cy()))
    }

    /// Updates `anchor`'s rect, returning `true` only if it meaningfully changed.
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

/// Edits the spots, notifying readers only when something moved.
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
    /// What the tip points at.
    pub fn anchor(self) -> Anchor {
        match self {
            Nudge::DeployKnight => Anchor::Knight,
            Nudge::MagicReady | Nudge::FreeSpell(_) | Nudge::FreeCastSpells => Anchor::Spells,
            Nudge::MarketDeal(_) | Nudge::BankTrade(_) => Anchor::Trade,
            Nudge::NothingLeft => Anchor::EndTurn,
        }
    }

    /// What the tip says.
    pub fn text(self, g: &Game) -> String {
        match self {
            Nudge::DeployKnight => "Deploy Knight".to_owned(),
            Nudge::MagicReady => "Magic is ready!".to_owned(),
            Nudge::FreeSpell(spell) => {
                let name = spell.name();
                let mut chars = name.chars();
                let head = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
                format!("Free spell: {head}{}", chars.as_str())
            }
            Nudge::FreeCastSpells => "Spells are free now!".to_owned(),
            Nudge::MarketDeal(r) => format!("Market: {} {} → 1 of anything", g.bank_rate(r), r.name()),
            Nudge::BankTrade(r) => format!("Trade {} {} with the bank", g.bank_rate(r), r.name()),
            Nudge::NothingLeft => "Nothing left: end your turn".to_owned(),
        }
    }

    /// Tips about something that just happened wait their turn when another
    /// tip is showing; the rest only show when nothing else is.
    pub fn queues(self) -> bool {
        matches!(self, Nudge::DeployKnight | Nudge::MagicReady | Nudge::FreeSpell(_) | Nudge::FreeCastSpells)
    }
}

/// Every tip on offer to `seat` now, highest priority first. Only on their
/// own turn, after the roll.
pub fn available(g: &Game, seat: PlayerId) -> Vec<Nudge> {
    let mut out = Vec::new();
    if !g.is_active(seat) || !matches!(g.phase, Phase::Playing) || g.dice.is_none() {
        return out;
    }
    let me = &g.players[seat.index()];
    let knight = g.has_deploy_spot(seat);
    let castable: Vec<Spell> = Spell::ALL.into_iter().filter(|&s| spell_blocker(g, seat, s).is_none()).collect();
    if knight {
        out.push(Nudge::DeployKnight);
    }
    if me.mana_ready_round <= g.round && !castable.is_empty() {
        out.push(Nudge::MagicReady);
    }
    for &spell in &castable {
        if me.scrolls.contains(&spell) {
            out.push(Nudge::FreeSpell(spell));
        }
    }
    if g.has_city(seat) && !castable.is_empty() {
        out.push(Nudge::FreeCastSpells);
    }
    let can_bank =
        |give: Resource| Resource::ALL.iter().any(|&get| get != give && g.can_trade_with_bank(seat, give, get).is_ok());
    let nothing_to_build = Item::ALL.into_iter().all(|item| item_blocker(g, seat, item).is_some());
    let hot = g.market.map(|m| m.hot);
    if nothing_to_build {
        if let Some(r) = hot.filter(|&r| me.resources.get(r) >= g.bank_rate(r) && can_bank(r)) {
            out.push(Nudge::MarketDeal(r));
        }
        let plenty = Resource::ALL
            .into_iter()
            .filter(|&r| Some(r) != hot && me.resources.get(r) >= balance::BANK_TRADE_RATE && can_bank(r))
            .max_by_key(|&r| me.resources.get(r));
        if let Some(r) = plenty {
            out.push(Nudge::BankTrade(r));
        }
        if !knight && castable.is_empty() && !Resource::ALL.into_iter().any(can_bank) {
            out.push(Nudge::NothingLeft);
        }
    }
    out
}

/// The tips to show now that the game went from `before` to `after`,
/// highest priority first: those that just became available and were not
/// shown this turn (`seen`). A few are held back to the moment they
/// matter: magic on the player's first turn with the mana refilled, a free
/// spell when its scroll arrives, free casting when the first castle is built.
/// A new knight token (bought or found) brings Deploy Knight back, even when
/// tokens were already held or it already showed this turn.
pub fn fresh(before: &Game, after: &Game, seat: PlayerId, on_offer: &[Nudge], seen: &[Nudge]) -> Vec<Nudge> {
    let was = available(before, seat);
    let (b, a) = (&before.players[seat.index()], &after.players[seat.index()]);
    let new_token = a.cards.knights > b.cards.knights;
    on_offer
        .iter()
        .copied()
        .filter(|n| (*n == Nudge::DeployKnight && new_token) || (!was.contains(n) && !seen.contains(n)))
        .filter(|n| match n {
            // Rounds count one turn each, so this is the first turn it is ready.
            Nudge::MagicReady => a.mana_ready_round > 0 && after.round == a.mana_ready_round,
            Nudge::FreeSpell(s) => {
                a.scrolls.iter().filter(|x| *x == s).count() > b.scrolls.iter().filter(|x| *x == s).count()
            }
            Nudge::FreeCastSpells => !before.has_city(seat),
            _ => true,
        })
        .collect()
}

/// Computed screen-space geometry for a tooltip bubble and its gold connector.
#[derive(Copy, Clone, Debug)]
struct TipLayout {
    bubble_x: f32,
    bubble_y: f32,
    /// Up to 2 axis-aligned gold line segments connecting bubble to anchor ring.
    segments: [Option<Rect>; 2],
}

/// Maximum bubble width for the current dock side and viewport width.
fn max_bubble_width(side: DockSide, hud: Hud, vw: f32) -> f32 {
    match side {
        DockSide::Bottom => (vw - 2.0 * SCREEN_MARGIN).clamp(120.0, 320.0),
        DockSide::Left | DockSide::Right => (vw - hud.side_w - SIDE_GAP - SCREEN_MARGIN).clamp(120.0, 280.0),
    }
}

/// Places the tooltip bubble and connector line cleanly in screen coordinates
/// so the bubble never covers the dock/sidebar or clips off-screen, and the
/// gold connector always meets the anchor's ring dead-on.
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
                // Knight / Spells sit further right inside the sidebar: run the
                // horizontal line cleanly through the empty gutter between the
                // inventory row and the build tray, then turn up into the ring.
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
                // Trade / Knight sit further left inside the sidebar: run the
                // horizontal line cleanly through the empty gutter below the
                // inventory row, then turn up into the anchor's ring.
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

/// Connects a bubble beside a sidebar (`x_left` to `x_right`) to an
/// edge-adjacent anchor's ring at `target_y`. Draws a straight horizontal
/// line when `target_y` lies inside the bubble's side edge, or a clean elbow
/// when vertical clamping shifted the bubble away from `target_y`.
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
        // Bubble was clamped vertically above/below `target_y`: drop a short
        // vertical elbow just outside the bubble, then run horizontally into
        // the anchor's ring.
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

/// The tip layer: a dark bubble positioned cleanly in screen space with a
/// gold connector line to its anchor's ring. Rendered in the HUD layer stack
/// (below modal sheets, above the dock) so it never floats over sheets or
/// jumps when buttons rebuild. Stays until the next press anywhere, which
/// still performs whatever was pressed.
pub fn layer(app: AppState) -> impl IntoElement {
    // Re-measure all anchors whenever the viewport, dock edge, HUD sizes, or
    // active nudge changes (without tracking `app.spots`, avoiding loops).
    effect(move || {
        let _ = window();
        let _ = app.dock_side.get();
        let _ = app.hud.get();
        let _ = app.nudge.get();
        untracked(move || measure_all(app));
    });

    // The tip last drawn visibly: it pops in once, not again on resize/reflow.
    let drawn = stored(None::<Nudge>);
    // Measured bubble size `(nudge, text, side, max_bw_px, width, height)` from `on_layout`.
    let bubble_size = signal(None::<(Nudge, String, DockSide, i32, f32, f32)>);

    dynamic(move || {
        let Some(nudge) = shown(app) else {
            drawn.replace(None);
            return None;
        };
        let text = app.view.with(|v| v.as_ref()?.game.as_ref().map(|g| nudge.text(g)))?;
        let anchor = nudge.anchor();
        let side = app.dock_side.get();
        let hud = app.hud.get();
        if !hud.measured(side) || (side == DockSide::Bottom && hud.strip <= 0.0) {
            return None;
        }
        let Some(a) = app.spots.get().rect(anchor) else {
            // Anchor hasn't reported its screen-space rect yet: ask for it now.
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
            // First pass: measure the bubble's natural wrapped size invisibly at
            // (0, 0) so Taffy never squeezes it against the right edge.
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
                // An empty overlay hears every press, on the bubble too,
                // without taking it from what was pressed.
                .child(overlay().size(px(0.0)).on_press_outside(move |_: &Point<Points>| app.hide_nudge())),
        )
    })
}
