//! The board: where pieces sit on screen, what a tap there means, how it is
//! drawn, and the pinch, pan and tap gestures over it.

use std::cell::RefCell;
use std::f32::consts::{PI, TAU};
use std::time::Duration;

use kings_cove_engine::{
    Action, Blockade, BuildingKind, CombatPreview, EdgeId, Enchantment, Event, Game, InactiveReason, ItemKind,
    MageSpellTarget, Phase, PlayerId, RepairTarget, Resource, Resources, RobberId, ScenarioHintTarget,
    SeasonalEvent, SetupPlacing, Spell, StructureKind, Target, TileBuildingKind, TileId, UnitId, UnitKind, VertexId,
    balance,
};
use kings_cove_protocol::{ActivityKind, TurnActivity};
use nsh_core::{
    TouchPhase,
    canvas::{CanvasGradient, LineCap, LineJoin},
    element::TouchEvent,
    prelude::*,
};

use crate::{
    art::{
        self, circle, ease_in, ease_in_out, ease_in_out_sine, ease_out, ease_out_back, hash01, lerp, phase, poly,
        text_at,
    },
    palette::{self, hex, hexa},
    sprites,
    state::{AppState, DockSide, Hud, Inspect, Mode},
};

/// A hex's corner radius, in world units.
pub const S: f32 = 50.0;
/// Vertical scale of the hex ground plane (`1.0` = regular un-squashed hexes).
const PERSP_Y: f32 = 1.0;
const HALF_SQRT3: f32 = 0.866_025_4;
/// Space the HUD covers at the top, bottom, or side, kept clear when fitting
/// before it is measured.
const FIT_TOP: f32 = 118.0;
const FIT_BOTTOM: f32 = 218.0;
const FIT_SIDE: f32 = 244.0;
/// Room kept between the board's fit and the measured HUD.
const FIT_MARGIN: f32 = 8.0;
/// How long the camera takes to fly to a tile or back to the whole island.
const FLY_MS: f64 = 300.0;
/// The farthest the camera zooms out: a tile's corner radius never drawn
/// smaller than this many points, allowing full-island strategic overview.
const MIN_TILE_PT: f32 = 18.0;
const MIN_SCALE: f32 = MIN_TILE_PT / S;
/// Comfortable default playable tile radius (in points): ~3.5–4 lush tiles
/// across on mobile so every miniature building, grove & unit has generous
/// breathing room (Northgard diorama feel), while players can pan freely or
/// pinch out for full-island overview.
const DEFAULT_TILE_PT: f32 = 58.0;
const DEFAULT_SCALE: f32 = DEFAULT_TILE_PT / S;
/// How far the board's layers reach past each side of the viewport, as a
/// fraction of its size. A pan or pinch moves the layers as drawn, and
/// draws them again only once they no longer cover the view. Kept modest so
/// high-DPI mobile GPUs (e.g. iOS Safari 3× Retina) stay well within canvas
/// backing-store limits.
const OVERSCAN: f32 = 0.06;
/// The most a pinch stretches the layers as drawn before they are drawn
/// again, sharp, at the new zoom.
const MAX_STRETCH: f32 = 1.5;
/// How long after its last event a wheel or trackpad scroll counts as over.
const WHEEL_SETTLE_MS: u64 = 150;
/// Duration of the subtle transition when entering or exiting any board action mode (ms).
pub const ACTION_HIGHLIGHT_TRANSITION_MS: f64 = 150.0;
/// Neutral black overlay alpha applied to non-target tiles during any board action (~30%).
const ACTION_NON_TARGET_DIM_ALPHA: f32 = 0.30;
/// Tile highlight outline thickness in screen points (~2× the legacy `3.8 * px1` tile outline).
const ACTION_OUTLINE_WIDTH_PX: f32 = 7.6;

/// Four-tone high-contrast glowing outline palette for a board action category.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct ActionStyle {
    /// Bright, saturated primary outline color.
    outline: u32,
    /// Saturated outer glow shadow color.
    glow: u32,
    /// Crisp dark contrast casing behind the outline so it reads clearly across
    /// bright golden Food tiles, warm Clay/Iron tiles, and snowy Winter tiles.
    casing: u32,
    /// Bright sunlit specular gleam running along the center of the outline.
    highlight: u32,
}

const fn action_style(kind: OptKind) -> ActionStyle {
    match kind {
        // Gold: unit movement, setup placement, road & outpost construction.
        OptKind::Move => ActionStyle {
            outline: 0xffd014,
            glow: 0xffc800,
            casing: 0x2a1804,
            highlight: 0xfff29c,
        },
        // Red: combat attacks and enemy ward entry hazards.
        OptKind::Attack => ActionStyle {
            outline: 0xff3838,
            glow: 0xff2222,
            casing: 0x2e0606,
            highlight: 0xffc2c2,
        },
        // Purple: mage spells and global spells.
        OptKind::Spell => ActionStyle {
            outline: palette::SPELL,
            glow: 0xa42bff,
            casing: 0x210836,
            highlight: 0xebd0ff,
        },
        // Teal: friendly structure, settlement, and road repair.
        OptKind::Repair => ActionStyle {
            outline: 0x20e0c4,
            glow: 0x14ccb2,
            casing: 0x052622,
            highlight: 0xc4fff6,
        },
        // Blue: unit recruitment spawn targets.
        OptKind::Recruit => ActionStyle {
            outline: palette::RECRUIT,
            glow: 0x1e8cff,
            casing: 0x071d36,
            highlight: 0xc8e8ff,
        },
    }
}

/// How far the layers reach past each side of a `(w, h)` viewport.
fn overscan((w, h): (f32, f32)) -> (f32, f32) {
    (w * OVERSCAN, h * OVERSCAN)
}

// ----- Geometry -----

/// The corners of a pointy-top hexagon projected onto the 2.5D oblique ground plane.
fn hex_points((cx, cy): (f32, f32), r: f32) -> [(f32, f32); 6] {
    std::array::from_fn(|i| {
        let a = -PI / 2.0 + i as f32 * PI / 3.0;
        (cx + r * a.cos(), cy + r * a.sin() * PERSP_Y)
    })
}

fn lattice(x: i32, y: i32) -> (f32, f32) {
    (x as f32 * HALF_SQRT3 * S, y as f32 * 0.5 * S * PERSP_Y)
}

#[derive(Clone)]
struct CrackAnimOverride {
    crack_id: u32,
    edges: Vec<EdgeId>,
    openness: f32,
}

thread_local! {
    static CRACK_ANIM_OVERRIDES: RefCell<Vec<CrackAnimOverride>> = const { RefCell::new(Vec::new()) };
}

/// Runs `f` with live `EarthSplit` animation openness overrides applied to `tile_pos` / `vertex_pos`
/// so the ground layer and foreground pieces split & heal in exact lockstep.
fn with_crack_anims<R>(anims: &[Anim], now: f64, f: impl FnOnce() -> R) -> R {
    let mut overrides = Vec::new();
    for a in anims {
        if a.now_or_pending(now)
            && let AnimKind::EarthSplit { crack_id, edges, from_open, to_open } = &a.kind
        {
            let t = a.t(now);
            let k = if *to_open > *from_open {
                let s = ease_out(t);
                let bounce = (t * PI).sin() * 0.14 * (1.0 - t);
                (s + bounce).clamp(0.0, 1.15)
            } else {
                ease_in_out(t)
            };
            let openness = (*from_open + (*to_open - *from_open) * k).max(0.0);
            overrides.push(CrackAnimOverride { crack_id: *crack_id, edges: edges.clone(), openness });
        }
    }
    if overrides.is_empty() {
        return f();
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            CRACK_ANIM_OVERRIDES.with(|cell| cell.borrow_mut().clear());
        }
    }
    CRACK_ANIM_OVERRIDES.with(|cell| *cell.borrow_mut() = overrides);
    let _guard = Guard;
    f()
}

fn base_tile_pos(g: &Game, t: TileId) -> (f32, f32) {
    if t.index() >= g.board.tiles.len() {
        return (0.0, 0.0);
    }
    let (x, y) = g.board.tile_center(t);
    lattice(x, y)
}

fn base_vertex_pos(g: &Game, v: VertexId) -> (f32, f32) {
    let Some(v) = g.board.vertices.get(v.index()) else {
        return (0.0, 0.0);
    };
    lattice(v.x, v.y)
}

/// Active crack chains paired with their current visual openness (`0.0..=1.15`).
fn active_crack_chains(g: &Game) -> Vec<(u32, Vec<EdgeId>, f32)> {
    let mut out: Vec<(u32, Vec<EdgeId>, f32)> = Vec::new();
    CRACK_ANIM_OVERRIDES.with(|cell| {
        let overrides = cell.borrow();
        for c in &g.earth_cracks {
            let open = overrides
                .iter()
                .rev()
                .find(|o| o.crack_id == c.id)
                .map(|o| o.openness)
                .unwrap_or_else(|| {
                    if c.total_rounds == 0 {
                        0.0
                    } else {
                        (c.rounds_remaining as f32 / c.total_rounds as f32).clamp(0.0, 1.0)
                    }
                });
            if open > 0.004 && !c.edges.is_empty() {
                out.push((c.id, c.edges.clone(), open));
            }
        }
        for o in overrides.iter() {
            if o.openness > 0.004 && !out.iter().any(|(id, _, _)| *id == o.crack_id) && !o.edges.is_empty() {
                out.push((o.crack_id, o.edges.clone(), o.openness));
            }
        }
    });
    out
}

/// Current visual openness (`0.0..=1.15`) of `edge` across active cracks & live animations.
fn edge_visual_crack_openness(g: &Game, edge: EdgeId) -> f32 {
    active_crack_chains(g)
        .into_iter()
        .filter(|(_, edges, _)| edges.contains(&edge))
        .map(|(_, _, open)| open)
        .fold(0.0_f32, f32::max)
}

/// Number of visually cracked edges incident to `v`.
fn vertex_visual_crack_degree(g: &Game, v: VertexId) -> usize {
    let Some(vertex) = g.board.vertices.get(v.index()) else {
        return 0;
    };
    vertex.edges.iter().filter(|&&e| edge_visual_crack_openness(g, e) > 0.004).count()
}

/// Exact pulled corners (`6` points) of tile `t` at hex radius `r`, keeping all uncracked
/// edges 100% flush with their neighbors while pulling cracked edges cleanly inward.
fn tile_cracked_corners(g: &Game, t: TileId, r: f32) -> [(f32, f32); 6] {
    let c = base_tile_pos(g, t);
    let base = hex_points(c, r);
    if active_crack_chains(g).is_empty() || t.index() >= g.board.tiles.len() {
        return base;
    }
    let tile = g.board.tile(t);
    std::array::from_fn(|i| {
        let e_prev = tile.edges[(i + 5) % 6];
        let e_next = tile.edges[i];
        let o_prev = edge_visual_crack_openness(g, e_prev);
        let o_next = edge_visual_crack_openness(g, e_next);
        if o_prev <= 0.004 && o_next <= 0.004 {
            return base[i];
        }
        let v = tile.vertices[i];
        let deg = vertex_visual_crack_degree(g, v);
        if o_prev > 0.004 && o_next > 0.004 {
            // Concave interior bend corner: pull cleanly inward toward tile center.
            let open = o_prev.max(o_next);
            let dx = c.0 - base[i].0;
            let dy = c.1 - base[i].1;
            let len = (dx * dx + dy * dy).sqrt().max(1e-4);
            let pull = 0.21 * S * open;
            (base[i].0 + dx / len * pull, base[i].1 + dy / len * pull)
        } else if deg >= 2 {
            // Convex side of an interior bend: pull along the shared uncracked edge so both
            // adjacent tiles on this side stay 100% flush with zero water leak!
            let open = o_prev.max(o_next);
            let other = if o_prev <= 0.004 { base[(i + 5) % 6] } else { base[(i + 1) % 6] };
            let dx = other.0 - base[i].0;
            let dy = other.1 - base[i].1;
            let len = (dx * dx + dy * dy).sqrt().max(1e-4);
            let pull = 0.155 * S * open;
            (base[i].0 + dx / len * pull, base[i].1 + dy / len * pull)
        } else {
            // Crack tip vertex: stay pinned so the crack tapers cleanly to a sharp V-point.
            base[i]
        }
    })
}

/// Exact fractured rim polyline (from corner `k` to corner `(k + 1) % 6`) along one side of tile `t`.
/// Uncracked sides return `[p0, p1]`; cracked sides bow cleanly inward with subtle rock jags.
fn tile_edge_rim(g: &Game, t: TileId, k: usize, r: f32) -> Vec<(f32, f32)> {
    let corners = tile_cracked_corners(g, t, r);
    let p0 = corners[k];
    let p1 = corners[(k + 1) % 6];
    let tile = g.board.tile(t);
    let edge = tile.edges[k];
    let open = edge_visual_crack_openness(g, edge);
    if open <= 0.004 {
        return vec![p0, p1];
    }
    let c = base_tile_pos(g, t);
    let base = hex_points(c, r);
    let b0 = base[k];
    let b1 = base[(k + 1) % 6];
    let mid_b = ((b0.0 + b1.0) * 0.5, (b0.1 + b1.1) * 0.5);
    let in_dx = c.0 - mid_b.0;
    let in_dy = c.1 - mid_b.1;
    let in_len = (in_dx * in_dx + in_dy * in_dy).sqrt().max(1e-4);
    let (nx, ny) = (in_dx / in_len, in_dy / in_len);

    // Check whether each endpoint is already pulled (interior bend) or pinned (tip).
    let pulled0 = dist(p0, b0) > 0.02 * S;
    let pulled1 = dist(p1, b1) > 0.02 * S;
    let seed = (edge.0 as u32).wrapping_mul(73) ^ (t.0 as u32).wrapping_mul(19);

    let mut pts = Vec::with_capacity(5);
    pts.push(p0);
    for step in 1..4 {
        let frac = step as f32 / 4.0;
        let chord = lerp(p0, p1, frac);
        // Add smooth inward bow whenever at least one end is pinned at a tip so the chasm
        // opens wide immediately past the tip and stays uniform along the middle.
        let end_blend = (1.0 - frac) * if pulled0 { 0.0 } else { 1.0 } + frac * if pulled1 { 0.0 } else { 1.0 };
        let bow = (frac * PI).sin() * 0.145 * S * open * end_blend.max(0.18);
        let jag = (hash01(seed ^ (step as u32 * 97)) - 0.5) * 0.042 * S * open.min(1.0);
        let push = bow + jag;
        pts.push((chord.0 + nx * push, chord.1 + ny * push));
    }
    pts.push(p1);
    pts
}

/// Complete tile ground polygon (6 points for normal tiles; subdivided along cracked sides).
fn tile_hex_outline(g: &Game, t: TileId, r: f32) -> Vec<(f32, f32)> {
    let c = base_tile_pos(g, t);
    if active_crack_chains(g).is_empty() || t.index() >= g.board.tiles.len() {
        return hex_points(c, r).to_vec();
    }
    let tile = g.board.tile(t);
    if !tile.edges.iter().any(|&e| edge_visual_crack_openness(g, e) > 0.004) {
        return hex_points(c, r).to_vec();
    }
    let mut out = Vec::with_capacity(18);
    for k in 0..6 {
        let rim = tile_edge_rim(g, t, k, r);
        out.extend_from_slice(&rim[..rim.len() - 1]);
    }
    out
}

pub fn tile_pos(g: &Game, t: TileId) -> (f32, f32) {
    base_tile_pos(g, t)
}

pub fn vertex_pos(g: &Game, v: VertexId) -> (f32, f32) {
    base_vertex_pos(g, v)
}

pub fn edge_ends(g: &Game, e: EdgeId) -> ((f32, f32), (f32, f32)) {
    let Some(edge) = g.board.edges.get(e.index()) else {
        return ((0.0, 0.0), (0.0, 0.0));
    };
    let [a, b] = edge.vertices;
    (vertex_pos(g, a), vertex_pos(g, b))
}

pub fn edge_mid(g: &Game, e: EdgeId) -> (f32, f32) {
    let (a, b) = edge_ends(g, e);
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// Where a unit or robber stands on its tile: cleanly in the open lower meadow.
pub fn piece_pos(g: &Game, t: TileId) -> (f32, f32) {
    let (x, y) = tile_pos(g, t);
    (x, y + 0.34 * S * PERSP_Y)
}

/// Visual position and scale `(pos, scale)` of unit `id` on its tile,
/// fanning out cleanly across the open meadow when 2 or 3 friendly units share a tile.
pub fn unit_slot(g: &Game, id: UnitId) -> Option<((f32, f32), f32)> {
    let u = g.unit(id)?;
    let tile = u.tile;
    let mut units_on_tile: Vec<UnitId> = g.units.iter().filter(|other| other.tile == tile).map(|other| other.id).collect();
    let total = units_on_tile.len();
    // On crowded 6-7 unit tiles (e.g. Necromancer + 5-6 Skeletons), place any Necromancer in slot 0 (center).
    if total >= 6 {
        units_on_tile.sort_by_key(|&uid| {
            let is_necro = g.unit(uid).is_some_and(|x| x.kind == UnitKind::Necromancer);
            (!is_necro, uid.0)
        });
    }
    let has_center_necro = total >= 6 && g.unit(units_on_tile[0]).is_some_and(|x| x.kind == UnitKind::Necromancer);
    let slot = units_on_tile.iter().position(|&uid| uid == id).unwrap_or(0);
    let (x, y) = tile_pos(g, tile);
    let (pos, scale) = match total {
        0 | 1 => ((x, y + 0.32 * S * PERSP_Y), 1.0),
        2 => {
            let dx = if slot == 0 { -0.29 * S } else { 0.29 * S };
            ((x + dx, y + 0.30 * S * PERSP_Y), 0.80)
        }
        3 => {
            let (dx, dy) = match slot {
                0 => (-0.38 * S, 0.24 * S * PERSP_Y),
                1 => (0.0, 0.46 * S * PERSP_Y),
                _ => (0.38 * S, 0.24 * S * PERSP_Y),
            };
            ((x + dx, y + dy), 0.72)
        }
        4 => {
            let (dx, dy) = match slot {
                0 => (-0.32 * S, 0.14 * S * PERSP_Y),
                1 => (0.32 * S, 0.14 * S * PERSP_Y),
                2 => (-0.28 * S, 0.48 * S * PERSP_Y),
                _ => (0.28 * S, 0.48 * S * PERSP_Y),
            };
            ((x + dx, y + dy), 0.66)
        }
        5 => {
            let (dx, dy) = match slot {
                0 => (-0.26 * S, 0.10 * S * PERSP_Y),
                1 => (0.26 * S, 0.10 * S * PERSP_Y),
                2 => (-0.42 * S, 0.42 * S * PERSP_Y),
                3 => (0.0, 0.54 * S * PERSP_Y),
                _ => (0.42 * S, 0.42 * S * PERSP_Y),
            };
            ((x + dx, y + dy), 0.62)
        }
        6 if has_center_necro => {
            // Heroic Necromancer centered with 5 Skeletons fanned around the rim (clear ground below Necro's HP bar).
            let (dx, dy, sc) = match slot {
                0 => (0.0, 0.24 * S * PERSP_Y, 0.66),
                1 => (-0.34 * S, -0.06 * S * PERSP_Y, 0.52),
                2 => (0.34 * S, -0.06 * S * PERSP_Y, 0.52),
                3 => (-0.50 * S, 0.28 * S * PERSP_Y, 0.52),
                4 => (0.50 * S, 0.28 * S * PERSP_Y, 0.52),
                _ => (-0.34 * S, 0.56 * S * PERSP_Y, 0.52),
            };
            ((x + dx, y + dy), sc)
        }
        6 => {
            let (dx, dy) = match slot {
                0 => (-0.38 * S, 0.10 * S * PERSP_Y),
                1 => (0.0, 0.06 * S * PERSP_Y),
                2 => (0.38 * S, 0.10 * S * PERSP_Y),
                3 => (-0.38 * S, 0.46 * S * PERSP_Y),
                4 => (0.0, 0.52 * S * PERSP_Y),
                _ => (0.38 * S, 0.46 * S * PERSP_Y),
            };
            ((x + dx, y + dy), 0.58)
        }
        _ => {
            // Center Necromancer (larger) flanked by 6 Skeletons in a symmetric ring with NO unit beneath x=0
            // so the Necromancer's HP bar is always 100% unobstructed.
            let (dx, dy, sc) = match slot {
                0 => (0.0, 0.24 * S * PERSP_Y, if has_center_necro { 0.66 } else { 0.56 }),
                1 => (-0.30 * S, -0.06 * S * PERSP_Y, 0.50),
                2 => (0.30 * S, -0.06 * S * PERSP_Y, 0.50),
                3 => (-0.52 * S, 0.24 * S * PERSP_Y, 0.50),
                4 => (0.52 * S, 0.24 * S * PERSP_Y, 0.50),
                5 => (-0.34 * S, 0.56 * S * PERSP_Y, 0.50),
                _ => (0.34 * S, 0.56 * S * PERSP_Y, 0.50),
            };
            ((x + dx, y + dy), sc)
        }
    };
    Some((pos, scale))
}

/// World position of unit `id` on its tile (accounting for stacked unit slots).
pub fn unit_pos(g: &Game, id: UnitId) -> Option<(f32, f32)> {
    unit_slot(g, id).map(|(pos, _)| pos)
}

/// Where a structure stands on its tile: centered in the sunlit clearing above units.
pub fn structure_pos(g: &Game, t: TileId) -> (f32, f32) {
    let (x, y) = tile_pos(g, t);
    (x, y - 0.14 * S * PERSP_Y)
}

/// Where a specialist tile building (Armory, Archery Range, Market, Arcanum, Siegeworks)
/// stands on its tile: above the unit/bandit meadow spot.
pub fn tile_building_pos(g: &Game, t: TileId) -> (f32, f32) {
    let (x, y) = tile_pos(g, t);
    (x, y - 0.16 * S * PERSP_Y)
}

fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// Distance in un-foreshortened hex-plane coordinates so tapping inside a
/// 2.5D oblique hex is equally accurate horizontally and vertically.
fn hex_dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = a.0 - b.0;
    let dy = (a.1 - b.1) / PERSP_Y;
    (dx * dx + dy * dy).sqrt()
}

/// Screen = world × scale + offset.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// The scale that fits the board, for zoom limits.
    pub fit: f32,
}

impl Camera {
    pub fn to_world(self, sx: f32, sy: f32) -> (f32, f32) {
        ((sx - self.x) / self.scale, (sy - self.y) / self.scale)
    }

    /// Fits the board into the rectangle `(left, top, width, height)` the HUD
    /// leaves clear; `fit` stores the full-island strategic overview scale so
    /// players can always pinch out to view the entire map.
    pub fn fit(g: &Game, (left, top, usable_w, usable_h): (f32, f32, f32, f32)) -> Camera {
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for v in &g.board.vertices {
            let (x, y) = lattice(v.x, v.y);
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        min_x -= S * 0.4;
        max_x += S * 0.4;
        min_y -= S * 0.4;
        max_y += S * 0.4;
        let fit = ((usable_w - 16.0).max(40.0) / (max_x - min_x)).min(usable_h / (max_y - min_y)).max(MIN_SCALE);
        Camera {
            x: left + usable_w / 2.0 - (min_x + max_x) / 2.0 * fit,
            y: top + usable_h / 2.0 - (min_y + max_y) / 2.0 * fit,
            scale: fit,
            fit,
        }
    }

    /// Default Northgard-style playable view: zoomed comfortably into a
    /// miniature-world scale (~58pt tile radius) centered on `seat`'s territory
    /// (falling back to the island center when `seat` has no pieces yet), while
    /// preserving `fit` so players can pinch out for full-island overview.
    pub fn home(g: &Game, seat: Option<PlayerId>, rect: (f32, f32, f32, f32)) -> Camera {
        let base = Camera::fit(g, rect);
        if matches!(g.phase, Phase::Setup { .. }) {
            return base;
        }
        let (left, top, usable_w, usable_h) = rect;
        let max_scale = (base.fit * 4.5).max(3.2);
        let scale = base.fit.max(DEFAULT_SCALE).min(max_scale);
        let mut sx = 0.0_f32;
        let mut sy = 0.0_f32;
        let mut count = 0u32;
        if let Some(p) = seat {
            for (i, b) in g.buildings.iter().enumerate() {
                if b.as_ref().is_some_and(|b| b.owner == p) {
                    let (vx, vy) = vertex_pos(g, VertexId(i as u16));
                    let w = match b.as_ref().unwrap().kind {
                        BuildingKind::City => 3,
                        BuildingKind::Town => 2,
                        BuildingKind::Outpost => 1,
                    };
                    sx += vx * w as f32;
                    sy += vy * w as f32;
                    count += w;
                }
            }
            if count == 0 {
                for u in &g.units {
                    if u.owner == p {
                        let (ux, uy) = tile_pos(g, u.tile);
                        sx += ux;
                        sy += uy;
                        count += 1;
                    }
                }
            }
        }
        let (cx, cy) = if count > 0 {
            (sx / count as f32, sy / count as f32)
        } else {
            ((left + usable_w / 2.0 - base.x) / base.scale, (top + usable_h / 2.0 - base.y) / base.scale)
        };
        Camera {
            x: left + usable_w / 2.0 - cx * scale,
            y: top + usable_h / 2.0 - cy * scale,
            scale,
            fit: base.fit,
        }
    }

    /// Close on tile `t` in the rectangle `(left, top, width, height)` the
    /// HUD leaves clear: frames the selected tile and all adjacent tiles fully
    /// while barely peeking into the next ring beyond them.
    pub fn focus(g: &Game, t: TileId, rect: (f32, f32, f32, f32)) -> Camera {
        let fit = Camera::fit(g, rect).fit;
        let (left, top, usable_w, usable_h) = rect;
        let max_scale = (fit * 4.5).max(3.2);
        let (half_w, half_h) = (3.8 * HALF_SQRT3 * S, 3.2 * S * PERSP_Y);
        let min_focus_scale = (fit * 1.25).min(max_scale);
        let scale = ((usable_w - 16.0).max(40.0) / (2.0 * half_w))
            .min(usable_h / (2.0 * half_h))
            .clamp(min_focus_scale, max_scale);
        let (cx, cy) = tile_pos(g, t);
        Camera { x: left + usable_w / 2.0 - cx * scale, y: top + usable_h / 2.0 - cy * scale, scale, fit }
    }

    /// The camera `k` (0..1) of the way to `to`, zooming about the one
    /// screen point both leave in place, so nothing swings sideways; with
    /// no change of scale, a straight pan. The scale changes evenly.
    fn toward(self, to: Camera, k: f32) -> Camera {
        let r = to.scale / self.scale;
        let f = r.powf(k);
        let scale = self.scale * f;
        if (r - 1.0).abs() < 1e-3 {
            let (x, y) = lerp((self.x, self.y), (to.x, to.y), k);
            return Camera { x, y, scale, fit: to.fit };
        }
        let still = ((to.x - r * self.x) / (1.0 - r), (to.y - r * self.y) / (1.0 - r));
        Camera { x: still.0 - (still.0 - self.x) * f, y: still.1 - (still.1 - self.y) * f, scale, fit: to.fit }
    }

    /// Zooms by `factor` keeping the screen point `(sx, sy)` still.
    pub fn zoom(&mut self, factor: f32, sx: f32, sy: f32) {
        if !factor.is_finite() || factor <= 0.0 || !sx.is_finite() || !sy.is_finite() {
            return;
        }
        let max_scale = (self.fit * 4.5).max(3.2);
        let next = (self.scale * factor).clamp((self.fit * 0.72).max(MIN_SCALE), max_scale);
        let f = next / self.scale;
        self.x = sx - (sx - self.x) * f;
        self.y = sy - (sy - self.y) * f;
        self.scale = next;
    }

    /// Whether the camera is zoomed in at all past the full-island fit scale.
    #[cfg(test)]
    pub fn is_zoomed_in(self) -> bool {
        self.scale > self.fit * 1.0001
    }

    /// Whether layers drawn with this camera, reaching `pad` past each side
    /// of a `size` viewport, still cover what `live` shows there without
    /// stretching past [`MAX_STRETCH`].
    fn covers(self, live: Camera, (w, h): (f32, f32), (pad_x, pad_y): (f32, f32)) -> bool {
        let (from, to) = (self.to_world(-pad_x, -pad_y), self.to_world(w + pad_x, h + pad_y));
        let (a, b) = (live.to_world(0.0, 0.0), live.to_world(w, h));
        live.scale / self.scale <= MAX_STRETCH && a.0 >= from.0 && a.1 >= from.1 && b.0 <= to.0 && b.1 <= to.1
    }
}

/// The rectangle `(left, top, width, height)` of a `(w, h)` viewport the HUD
/// leaves clear, a little apart from it. Before the HUD is measured, a guess.
fn clear_rect((w, h): (f32, f32), hud: Hud, side: DockSide) -> (f32, f32, f32, f32) {
    let measured = hud.measured(side);
    let above = if hud.top > 0.0 { hud.top + FIT_MARGIN } else { FIT_TOP };
    let below = match side {
        DockSide::Bottom if measured => hud.strip + hud.dock + FIT_MARGIN,
        DockSide::Bottom => FIT_BOTTOM,
        DockSide::Left | DockSide::Right if hud.strip > 0.0 => hud.strip + 8.0 + FIT_MARGIN,
        DockSide::Left | DockSide::Right => 64.0,
    };
    let usable_h = (h - above - below).max(h * 0.4);
    let top = if h - above - below >= h * 0.4 { above } else { (h - usable_h) / 2.0 };
    let side_inset = if side.is_side() { if measured { hud.side_w + FIT_MARGIN } else { FIT_SIDE } } else { 0.0 };
    let usable_w = (w - side_inset).max(w * 0.4);
    let left = match side {
        DockSide::Left if w - side_inset >= w * 0.4 => side_inset,
        DockSide::Left => (w - usable_w) / 2.0,
        DockSide::Bottom | DockSide::Right => 0.0,
    };
    (left, top, usable_w, usable_h)
}

/// The tile under the world point `p`, if it is on the island.
fn tile_under(g: &Game, p: (f32, f32)) -> Option<TileId> {
    g.board
        .tile_ids()
        .map(|t| (hex_dist(tile_pos(g, t), p), t))
        .filter(|(d, _)| *d <= S)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

// ----- What a tap can do -----

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Vertex(VertexId),
    Edge(EdgeId),
    Tile(TileId),
}

/// What tapping a highlighted place does.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// Sends the action to the server.
    Send(Action),
    /// Sends a sequential batch of actions (e.g. moving or attacking with a
    /// multi-selected group of units stacked on a tile).
    SendMany(Vec<Action>),
    /// Picks this place and goes on choosing (a two-tile spell's first tile,
    /// or inline 2-tap attack / ward-move confirmation).
    Pick(Mode),
}

/// Visual highlight category for a legal board target.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OptKind {
    /// Gold: construction, movement, and setup placement.
    Move,
    /// Red: combat attack and ward entry hazard.
    Attack,
    /// Purple: mage and global spell target.
    Spell,
    /// Teal: repair target.
    Repair,
    /// Blue: unit recruitment spawn tile.
    Recruit,
}

/// A highlighted place and what a tap on it does.
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub spot: Spot,
    pub then: Then,
    pub kind: OptKind,
    /// True when this spot is currently armed for 2nd-tap inline confirmation.
    pub confirming: bool,
}

fn target_spot(g: &Game, target: Target) -> Option<Spot> {
    Some(match target {
        Target::Robber(r) => Spot::Tile(g.robber(r)?.tile),
        Target::Unit(u) => Spot::Tile(g.unit(u)?.tile),
        Target::Building(v) => Spot::Vertex(v),
        Target::Road(e) => Spot::Edge(e),
        Target::TileBuilding(t) | Target::SpiderWeb(t) => Spot::Tile(t),
    })
}

fn target_world_pos(g: &Game, target: Target) -> Option<(f32, f32)> {
    Some(match target {
        Target::Robber(r) => piece_pos(g, g.robber(r)?.tile),
        Target::Unit(u) => unit_pos(g, u)?,
        Target::Building(v) => vertex_pos(g, v),
        Target::Road(e) => edge_mid(g, e),
        Target::TileBuilding(t) => tile_building_pos(g, t),
        Target::SpiderWeb(t) => tile_pos(g, t),
    })
}

fn unit_options(
    g: &Game,
    seat: PlayerId,
    unit: UnitId,
    confirm_attack: Option<Target>,
    confirm_ward: Option<TileId>,
) -> Vec<Opt> {
    let Some(ctx) = g.unit_context(seat, unit) else {
        return Vec::new();
    };
    let moves = ctx.move_targets.into_iter().map(|t| {
        let warded = g.warded_against(t, seat);
        let confirming = warded && confirm_ward == Some(t);
        let then = if warded && !confirming {
            Then::Pick(Mode::ConfirmWardMove(unit, t))
        } else {
            Then::Send(Action::MoveUnit { unit, to: t })
        };
        Opt {
            spot: Spot::Tile(t),
            then,
            kind: if warded { OptKind::Attack } else { OptKind::Move },
            confirming,
        }
    });
    let repairs = ctx.repair_targets.into_iter().map(|target| {
        let spot = match target {
            RepairTarget::Building(v) => Spot::Vertex(v),
            RepairTarget::Road(e) => Spot::Edge(e),
            RepairTarget::TileBuilding(t) => Spot::Tile(t),
        };
        Opt { spot, then: Then::Send(Action::Repair { unit, target }), kind: OptKind::Repair, confirming: false }
    });
    let attacks = ctx.attack_previews.into_iter().filter_map(|preview| {
        let spot = target_spot(g, preview.target)?;
        let confirming = confirm_attack == Some(preview.target);
        let then = if confirming {
            Then::Send(Action::Attack { unit, target: preview.target })
        } else {
            Then::Pick(Mode::ConfirmAttack(unit, preview.target))
        };
        Some(Opt { spot, then, kind: OptKind::Attack, confirming })
    });
    moves.chain(repairs).chain(attacks).collect()
}

/// Maps our local `(Mode, Option<Inspect>)` to the wire `ActivityKind`
/// broadcast to other players during our turn.
pub fn local_activity_kind(mode: Mode, inspect: Option<Inspect>) -> ActivityKind {
    match mode {
        Mode::Road => ActivityKind::Road,
        Mode::Outpost => ActivityKind::Outpost,
        Mode::Cast(spell, first) => ActivityKind::Cast { spell, first },
        Mode::MageSpell(unit, spell) => ActivityKind::MageSpell { unit, spell },
        Mode::Unit(unit) => ActivityKind::Unit(unit),
        Mode::ConfirmAttack(unit, target) => ActivityKind::ConfirmAttack { unit, target },
        Mode::ConfirmWardMove(unit, tile) => ActivityKind::ConfirmWardMove { unit, tile },
        Mode::TileUnits(tile, _)
        | Mode::ConfirmGroupAttack(tile, _, _)
        | Mode::ConfirmGroupWardMove(tile, _, _) => ActivityKind::InspectTile(tile),
        Mode::Idle => match inspect {
            Some(Inspect::Tile(t)) => ActivityKind::InspectTile(t),
            Some(Inspect::Vertex(v)) => ActivityKind::InspectVertex(v),
            Some(Inspect::Edge(e)) => ActivityKind::InspectEdge(e),
            None => ActivityKind::Idle,
        },
    }
}

/// Resolves the remote active player's selection/highlights to display when
/// Spectator mode is enabled and another player is taking their turn.
pub fn spectator_overlay(
    g: &Game,
    seat: PlayerId,
    spectating: bool,
    spectator_on: bool,
    activity: Option<&TurnActivity>,
) -> Option<(PlayerId, Mode, Option<Inspect>)> {
    if !spectator_on {
        return None;
    }
    let act = activity?;
    if !g.is_active(act.seat) || (!spectating && act.seat == seat) {
        return None;
    }
    let (mode, inspect) = match act.kind {
        ActivityKind::Idle => (Mode::Idle, None),
        ActivityKind::Road => (Mode::Road, None),
        ActivityKind::Outpost => (Mode::Outpost, None),
        ActivityKind::Cast { spell, first } => (Mode::Cast(spell, first), None),
        ActivityKind::MageSpell { unit, spell } => (Mode::MageSpell(unit, spell), None),
        ActivityKind::Unit(u) => (Mode::Unit(u), None),
        ActivityKind::ConfirmAttack { unit, target } => (Mode::ConfirmAttack(unit, target), None),
        ActivityKind::ConfirmWardMove { unit, tile } => (Mode::ConfirmWardMove(unit, tile), None),
        ActivityKind::InspectTile(t) => (Mode::Idle, Some(Inspect::Tile(t))),
        ActivityKind::InspectVertex(v) => (Mode::Idle, Some(Inspect::Vertex(v))),
        ActivityKind::InspectEdge(e) => (Mode::Idle, Some(Inspect::Edge(e))),
    };
    Some((act.seat, mode, inspect))
}

/// The tile the camera should pan toward for a remote player's live `TurnActivity`.
pub fn activity_focus_tile(g: &Game, act: &TurnActivity) -> Option<TileId> {
    if matches!(act.kind, ActivityKind::Idle) {
        return None;
    }
    let from_kind = match act.kind {
        ActivityKind::Unit(u)
        | ActivityKind::MageSpell { unit: u, .. }
        | ActivityKind::ConfirmAttack { unit: u, .. } => g.unit(u).map(|u| u.tile),
        ActivityKind::ConfirmWardMove { tile, .. } | ActivityKind::InspectTile(tile) => {
            (tile.index() < g.board.tiles.len()).then_some(tile)
        }
        ActivityKind::Cast { first: Some(tile), .. } => (tile.index() < g.board.tiles.len()).then_some(tile),
        ActivityKind::InspectVertex(v) => g.board.vertices.get(v.index()).and_then(|v| v.tiles.first().copied()),
        ActivityKind::InspectEdge(e) => g.board.edges.get(e.index()).and_then(|e| e.tiles.first().copied()),
        _ => None,
    };
    from_kind.or_else(|| act.focus.filter(|t| t.index() < g.board.tiles.len()))
}

/// World-space tap point and ripple radius for a remote player's live `TurnActivity`.
pub fn activity_world_pos(g: &Game, act: &TurnActivity) -> Option<((f32, f32), f32)> {
    if matches!(act.kind, ActivityKind::Idle) {
        return None;
    }
    match act.kind {
        ActivityKind::ConfirmAttack { target, .. } => target_world_pos(g, target).map(|p| (p, 0.48 * S)),
        ActivityKind::ConfirmWardMove { tile, .. } => Some((piece_pos(g, tile), 0.55 * S)),
        ActivityKind::Unit(u) | ActivityKind::MageSpell { unit: u, .. } => unit_pos(g, u).map(|p| (p, 0.48 * S)),
        ActivityKind::InspectVertex(v) => (v.index() < g.board.vertices.len()).then(|| (vertex_pos(g, v), 0.44 * S)),
        ActivityKind::InspectEdge(e) => (e.index() < g.board.edges.len()).then(|| (edge_mid(g, e), 0.36 * S)),
        ActivityKind::InspectTile(t) => (t.index() < g.board.tiles.len()).then(|| (tile_pos(g, t), 0.72 * S)),
        ActivityKind::Cast { first: Some(t), .. } => {
            (t.index() < g.board.tiles.len()).then(|| (tile_pos(g, t), 0.72 * S))
        }
        _ => act.focus.filter(|t| t.index() < g.board.tiles.len()).map(|t| (tile_pos(g, t), 0.68 * S)),
    }
}

/// All interactive friendly units currently stacked on `tile` (including Villagers).
pub fn tile_interactive_units(g: &Game, seat: PlayerId, tile: TileId) -> Vec<UnitId> {
    g.units_at(tile)
        .filter(|u| u.owner == seat && g.unit_context(seat, u.id).is_some_and(|ctx| ctx.can_interact()))
        .map(|u| u.id)
        .collect()
}

/// Interactive friendly units included in multi-unit group selection on `tile`.
/// Civilians (Villagers / Thralls) are excluded so group commands never drag them into marches or combat.
pub fn tile_group_units(g: &Game, seat: PlayerId, tile: TileId) -> Vec<UnitId> {
    tile_group_units_filtered(g, seat, tile, None)
}

/// Interactive friendly units on `tile` matching optional `filter` (`None` = all combat units,
/// `Some(kind)` = all interactive units of `kind`).
///
/// When `filter` is `None` and an interactive friendly Necromancer stands on `tile`, friendly
/// Skeletons on `tile` (up to `necro_count * necro_retinue_max`) are included as part of the
/// warband so Tap 1 selects and moves the Necromancer(s) together with their Skeletons.
pub fn tile_group_units_filtered(g: &Game, seat: PlayerId, tile: TileId, filter: Option<UnitKind>) -> Vec<UnitId> {
    let interactive_necros = g
        .units_at(tile)
        .filter(|u| {
            u.owner == seat
                && u.kind == UnitKind::Necromancer
                && g.unit_context(seat, u.id).is_some_and(|ctx| ctx.can_interact())
        })
        .count();
    let max_warband_skels = interactive_necros * g.necro_retinue_max() as usize;
    let mut skels_added = 0usize;
    g.units_at(tile)
        .filter(|u| {
            if u.owner != seat || u.kind.can_repair() || !filter.is_none_or(|k| u.kind == k) {
                return false;
            }
            if filter.is_none() && u.kind == UnitKind::Skeleton && interactive_necros > 0 {
                if skels_added < max_warband_skels {
                    skels_added += 1;
                    return true;
                }
                return false;
            }
            g.unit_context(seat, u.id).is_some_and(|ctx| ctx.can_interact())
        })
        .map(|u| u.id)
        .collect()
}

fn kind_cycle_rank(kind: UnitKind) -> u8 {
    match kind {
        UnitKind::Knight => 0,
        UnitKind::Skeleton => 1,
        UnitKind::Archer => 2,
        UnitKind::BoneSlinger => 3,
        UnitKind::Mage => 4,
        UnitKind::Necromancer => 5,
        UnitKind::BatteringRam => 6,
        UnitKind::BoneCatapult => 7,
        UnitKind::Giant => 8,
        UnitKind::SeaColossus => 9,
        UnitKind::Wolf => 10,
        UnitKind::RisenCrewman => 11,
        UnitKind::Scout => 12,
        UnitKind::LanternShade => 13,
        UnitKind::Villager => 14,
        UnitKind::Thrall => 15,
    }
}

/// Distinct interactive combat `UnitKind`s stacked on `tile`, ordered deterministically for tap cycling.
pub fn tile_group_kinds(g: &Game, seat: PlayerId, tile: TileId) -> Vec<UnitKind> {
    let mut kinds: Vec<UnitKind> = tile_group_units(g, seat, tile)
        .into_iter()
        .filter_map(|uid| g.unit(uid).map(|u| u.kind))
        .collect();
    kinds.sort_by_key(|&k| kind_cycle_rank(k));
    kinds.dedup();
    kinds
}

fn select_tile_kind(g: &Game, seat: PlayerId, tile: TileId, kind: UnitKind) -> Mode {
    let matching = tile_group_units_filtered(g, seat, tile, Some(kind));
    if matching.len() == 1 {
        Mode::Unit(matching[0])
    } else {
        Mode::TileUnits(tile, Some(kind))
    }
}

/// Cycles selection on a stacked tile `tile`:
/// - On a Necromancer + Skeletons warband tile: `All (Warband)` → `Solo Necromancer 1` → `Solo Necromancer 2` → ... → `Tile / Building` → `All`.
/// - On mixed tiles: `All` → `All of Type 1` (or solo if 1 of that type) → ... (individual Necromancers) → `Tile / Building` → `All`.
/// - When every unit on the tile shares one type: `All` → `Unit 1` → `Unit 2` → ... → `Tile / Building` → `All`.
fn cycle_tile_selection(g: &Game, seat: PlayerId, tile: TileId, current: Mode) -> Tap {
    let group = tile_group_units(g, seat, tile);
    if group.len() < 2 {
        return group.first().copied().map_or(Tap::Inspect(Some(Inspect::Tile(tile))), |u| Tap::Select(Mode::Unit(u)));
    }
    let necros: Vec<UnitId> = group
        .iter()
        .copied()
        .filter(|&uid| g.unit(uid).is_some_and(|u| u.kind == UnitKind::Necromancer))
        .collect();
    let has_skels = group.iter().any(|&uid| g.unit(uid).is_some_and(|u| u.kind == UnitKind::Skeleton));
    let other_kinds: Vec<UnitKind> = tile_group_kinds(g, seat, tile)
        .into_iter()
        .filter(|&k| k != UnitKind::Necromancer && k != UnitKind::Skeleton)
        .collect();

    // Pure Necromancer(s) + Skeletons warband tile:
    // Tap 1 = Warband (All), Tap 2.. = each individual Necromancer solo (moves without Skeletons), then Tile Inspect!
    if !necros.is_empty() && has_skels && other_kinds.is_empty() {
        return match current {
            Mode::TileUnits(t, None)
            | Mode::ConfirmGroupAttack(t, None, _)
            | Mode::ConfirmGroupWardMove(t, None, _)
                if t == tile =>
            {
                Tap::Select(Mode::Unit(necros[0]))
            }
            Mode::Unit(cur_id)
            | Mode::MageSpell(cur_id, _)
            | Mode::ConfirmAttack(cur_id, _)
            | Mode::ConfirmWardMove(cur_id, _) => match necros.iter().position(|&id| id == cur_id) {
                Some(idx) if idx + 1 < necros.len() => Tap::Select(Mode::Unit(necros[idx + 1])),
                Some(_) => Tap::Inspect(Some(Inspect::Tile(tile))),
                None => Tap::Select(Mode::TileUnits(tile, None)),
            },
            _ => Tap::Select(Mode::TileUnits(tile, None)),
        };
    }

    let kinds = tile_group_kinds(g, seat, tile);
    if kinds.len() >= 2 {
        // On mixed tiles that include Necromancer(s) + Skeletons alongside other units, skip the
        // non-movable Skeleton-only step and allow stepping through each individual Necromancer.
        let cycle_kinds: Vec<UnitKind> = if !necros.is_empty() && has_skels {
            kinds.into_iter().filter(|&k| k != UnitKind::Skeleton).collect()
        } else {
            kinds
        };
        match current {
            Mode::TileUnits(t, None)
            | Mode::ConfirmGroupAttack(t, None, _)
            | Mode::ConfirmGroupWardMove(t, None, _)
                if t == tile =>
            {
                if cycle_kinds[0] == UnitKind::Necromancer && !necros.is_empty() {
                    Tap::Select(Mode::Unit(necros[0]))
                } else {
                    Tap::Select(select_tile_kind(g, seat, tile, cycle_kinds[0]))
                }
            }
            Mode::TileUnits(t, Some(cur_k))
            | Mode::ConfirmGroupAttack(t, Some(cur_k), _)
            | Mode::ConfirmGroupWardMove(t, Some(cur_k), _)
                if t == tile =>
            {
                match cycle_kinds.iter().position(|&k| k == cur_k) {
                    Some(idx) if idx + 1 < cycle_kinds.len() => {
                        let next_k = cycle_kinds[idx + 1];
                        if next_k == UnitKind::Necromancer && !necros.is_empty() {
                            Tap::Select(Mode::Unit(necros[0]))
                        } else {
                            Tap::Select(select_tile_kind(g, seat, tile, next_k))
                        }
                    }
                    _ => Tap::Inspect(Some(Inspect::Tile(tile))),
                }
            }
            Mode::Unit(cur_id)
            | Mode::MageSpell(cur_id, _)
            | Mode::ConfirmAttack(cur_id, _)
            | Mode::ConfirmWardMove(cur_id, _) => {
                let Some(u) = g.unit(cur_id) else { return Tap::Select(Mode::TileUnits(tile, None)) };
                if u.tile != tile {
                    return Tap::Select(Mode::TileUnits(tile, None));
                }
                if u.kind.can_repair() {
                    return Tap::Inspect(Some(Inspect::Tile(tile)));
                }
                if u.kind == UnitKind::Necromancer
                    && let Some(n_idx) = necros.iter().position(|&id| id == cur_id)
                    && n_idx + 1 < necros.len()
                {
                    return Tap::Select(Mode::Unit(necros[n_idx + 1]));
                }
                match cycle_kinds.iter().position(|&k| k == u.kind) {
                    Some(idx) if idx + 1 < cycle_kinds.len() => {
                        let next_k = cycle_kinds[idx + 1];
                        if next_k == UnitKind::Necromancer && !necros.is_empty() {
                            Tap::Select(Mode::Unit(necros[0]))
                        } else {
                            Tap::Select(select_tile_kind(g, seat, tile, next_k))
                        }
                    }
                    _ => Tap::Inspect(Some(Inspect::Tile(tile))),
                }
            }
            _ => Tap::Select(Mode::TileUnits(tile, None)),
        }
    } else {
        match current {
            Mode::TileUnits(t, _)
            | Mode::ConfirmGroupAttack(t, _, _)
            | Mode::ConfirmGroupWardMove(t, _, _)
                if t == tile =>
            {
                Tap::Select(Mode::Unit(group[0]))
            }
            Mode::Unit(cur_id)
            | Mode::MageSpell(cur_id, _)
            | Mode::ConfirmAttack(cur_id, _)
            | Mode::ConfirmWardMove(cur_id, _) => match group.iter().position(|&id| id == cur_id) {
                Some(idx) if idx + 1 < group.len() => Tap::Select(Mode::Unit(group[idx + 1])),
                _ => Tap::Inspect(Some(Inspect::Tile(tile))),
            },
            _ => Tap::Select(Mode::TileUnits(tile, None)),
        }
    }
}

/// If `tile` holds an active Pied Piper warband (exactly 1 interactive friendly Necromancer +
/// 1 or more friendly Skeletons and no other interactive combat unit kinds, with `filter == None`),
/// returns that Necromancer's `UnitId`. Tapping such a tile highlights the whole warband on the
/// board while the HUD shows the Necromancer so it can cast spells directly.
pub fn tile_warband_necro(g: &Game, seat: PlayerId, tile: TileId, filter: Option<UnitKind>) -> Option<UnitId> {
    if filter.is_some() {
        return None;
    }
    let mut necro = None;
    let mut necro_count = 0usize;
    let mut skel_count = 0usize;
    for uid in tile_group_units_filtered(g, seat, tile, None) {
        let Some(u) = g.unit(uid) else { continue };
        match u.kind {
            UnitKind::Necromancer => {
                necro = Some(u.id);
                necro_count += 1;
            }
            UnitKind::Skeleton => skel_count += 1,
            _ => return None,
        }
    }
    if necro_count == 1 && skel_count > 0 { necro } else { None }
}

/// All selected interactive units on `from` (matching `filter`) that can legally move
/// atomically together to `to` via `Action::MoveUnits` (including Skeletons riding with Necromancers).
pub fn plan_group_move_units(
    g: &Game,
    seat: PlayerId,
    from: TileId,
    filter: Option<UnitKind>,
    to: TileId,
) -> Vec<UnitId> {
    if from == to || to.index() >= g.board.tiles.len() {
        return Vec::new();
    }
    let units = tile_group_units_filtered(g, seat, from, filter);
    if units.is_empty() {
        return Vec::new();
    }
    if g.can_move_group(seat, &units, to).is_ok() {
        units
    } else {
        Vec::new()
    }
}

/// Plans a single atomic move action (`Action::MoveUnit` for 1 unit or
/// `Action::MoveUnits` for 2+ units) for all eligible units on `from` matching `filter`
/// moving to `to`, so group moves apply and undo together.
pub fn plan_group_move(
    g: &Game,
    seat: PlayerId,
    from: TileId,
    filter: Option<UnitKind>,
    to: TileId,
) -> Option<Action> {
    let units = plan_group_move_units(g, seat, from, filter, to);
    match units.as_slice() {
        [] => None,
        [unit] => Some(Action::MoveUnit { unit: *unit, to }),
        _ => Some(Action::MoveUnits { units, to }),
    }
}

/// Summary & exact action batch for a multi-unit attack from `from` onto `target`.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupAttackPlan {
    pub actions: Vec<Action>,
    pub attackers: usize,
    pub total_damage: u32,
    pub hp_before: u32,
    pub hp_after: u32,
    pub kills: bool,
    pub eliminates_player: Option<PlayerId>,
}

/// Dry-runs eligible units on `from` (matching `filter`) attacking `target` in priority order,
/// stopping automatically as soon as `target` is destroyed so no unit wastes its action.
pub fn plan_group_attack(
    g: &Game,
    seat: PlayerId,
    from: TileId,
    filter: Option<UnitKind>,
    target: Target,
) -> Option<GroupAttackPlan> {
    let mut candidates: Vec<UnitId> = tile_group_units_filtered(g, seat, from, filter)
        .into_iter()
        .filter(|&uid| g.combat_preview(uid, target).is_ok())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|&uid| {
        let primary = g.combat_preview(uid, target).map_or(0, |p| p.damage);
        let range = g.unit(uid).map_or(0, |u| u.kind.attack_range());
        (std::cmp::Reverse(primary), std::cmp::Reverse(range), uid.0)
    });

    let mut sim = g.clone();
    let mut rng = kings_cove_engine::Rng::new(0);
    let mut actions = Vec::new();
    let mut total_damage = 0u32;
    let mut hp_before = 0u32;
    let mut hp_after = 0u32;
    let mut kills = false;
    let mut eliminates_player = None;

    for uid in candidates {
        let Ok(preview) = sim.combat_preview(uid, target) else {
            break;
        };
        if actions.is_empty() {
            hp_before = preview.target_hp_before;
        }
        total_damage += preview.damage;
        hp_after = preview.target_hp_after;
        kills = preview.destroys_target;
        if preview.eliminates_player.is_some() {
            eliminates_player = preview.eliminates_player;
        }
        let act = Action::Attack { unit: uid, target };
        if sim.apply(seat, act.clone(), &mut rng).is_err() {
            break;
        }
        actions.push(act);
        if kills {
            break;
        }
    }

    if actions.is_empty() {
        return None;
    }
    let attackers = actions.len();
    Some(GroupAttackPlan { actions, attackers, total_damage, hp_before, hp_after, kills, eliminates_player })
}

/// Deduplicated attack targets reachable by at least one interactive unit on `tile` matching `filter`.
pub fn tile_group_attack_targets(
    g: &Game,
    seat: PlayerId,
    tile: TileId,
    filter: Option<UnitKind>,
) -> Vec<(Target, GroupAttackPlan)> {
    let mut targets: Vec<Target> = Vec::new();
    for uid in tile_group_units_filtered(g, seat, tile, filter) {
        if let Some(ctx) = g.unit_context(seat, uid) {
            for p in ctx.attack_previews {
                if !targets.contains(&p.target) {
                    targets.push(p.target);
                }
            }
        }
    }
    targets
        .into_iter()
        .filter_map(|t| plan_group_attack(g, seat, tile, filter, t).map(|plan| (t, plan)))
        .collect()
}

fn tile_group_options(
    g: &Game,
    seat: PlayerId,
    tile: TileId,
    filter: Option<UnitKind>,
    confirm_attack: Option<Target>,
    confirm_ward: Option<TileId>,
) -> Vec<Opt> {
    let units = tile_group_units_filtered(g, seat, tile, filter);
    if units.is_empty() {
        return Vec::new();
    }
    let move_tiles = g.group_move_targets(seat, &units);
    let mut repair_opts: Vec<(RepairTarget, UnitId)> = Vec::new();
    for &uid in &units {
        if let Some(ctx) = g.unit_context(seat, uid) {
            for rt in ctx.repair_targets {
                if !repair_opts.iter().any(|(existing, _)| *existing == rt) {
                    repair_opts.push((rt, uid));
                }
            }
        }
    }

    let moves = move_tiles.into_iter().filter_map(|to| {
        let action = plan_group_move(g, seat, tile, filter, to)?;
        let warded = g.warded_against(to, seat);
        let confirming = warded && confirm_ward == Some(to);
        let then = if warded && !confirming {
            Then::Pick(Mode::ConfirmGroupWardMove(tile, filter, to))
        } else {
            Then::Send(action)
        };
        Some(Opt {
            spot: Spot::Tile(to),
            then,
            kind: if warded { OptKind::Attack } else { OptKind::Move },
            confirming,
        })
    });

    let repairs = repair_opts.into_iter().map(|(target, unit)| {
        let spot = match target {
            RepairTarget::Building(v) => Spot::Vertex(v),
            RepairTarget::Road(e) => Spot::Edge(e),
            RepairTarget::TileBuilding(t) => Spot::Tile(t),
        };
        Opt { spot, then: Then::Send(Action::Repair { unit, target }), kind: OptKind::Repair, confirming: false }
    });

    let attacks = tile_group_attack_targets(g, seat, tile, filter).into_iter().filter_map(|(target, plan)| {
        let spot = target_spot(g, target)?;
        let confirming = confirm_attack == Some(target);
        let then = if confirming {
            Then::SendMany(plan.actions)
        } else {
            Then::Pick(Mode::ConfirmGroupAttack(tile, filter, target))
        };
        Some(Opt { spot, then, kind: OptKind::Attack, confirming })
    });

    moves.chain(repairs).chain(attacks).collect()
}

/// Legal targets for the seat in the current mode, driven strictly by engine queries.
pub fn options(g: &Game, seat: PlayerId, mode: Mode) -> Vec<Opt> {
    let opt = |spot, action, kind| Opt { spot, then: Then::Send(action), kind, confirming: false };
    if let Phase::Setup { placing, .. } = g.phase {
        return match placing {
            SetupPlacing::Building => g
                .setup_vertices(seat)
                .into_iter()
                .map(|v| opt(Spot::Vertex(v), Action::SetupBuilding(v), OptKind::Move))
                .collect(),
            SetupPlacing::Road { .. } => g
                .setup_edges(seat)
                .into_iter()
                .map(|e| opt(Spot::Edge(e), Action::SetupRoad(e), OptKind::Move))
                .collect(),
        };
    }
    if !g.is_active(seat) {
        return Vec::new();
    }
    match mode {
        Mode::Idle => Vec::new(),
        Mode::Road => g
            .board
            .edges
            .iter()
            .filter(|e| g.can_build_road(seat, e.id).is_ok())
            .map(|e| opt(Spot::Edge(e.id), Action::BuildRoad(e.id), OptKind::Move))
            .collect(),
        Mode::Outpost => g
            .board
            .vertices
            .iter()
            .filter(|v| g.can_build_outpost(seat, v.id).is_ok())
            .map(|v| opt(Spot::Vertex(v.id), Action::BuildOutpost(v.id), OptKind::Move))
            .collect(),
        Mode::Cast(spell, first) => {
            let tiles = || g.board.tile_ids();
            let cast = |picked: Vec<TileId>| Action::CastSpell { spell, tiles: picked };
            match (spell.targets(), first) {
                (1, _) => tiles()
                    .filter(|&t| g.can_cast(seat, spell, &[t]).is_ok())
                    .map(|t| opt(Spot::Tile(t), cast(vec![t]), OptKind::Spell))
                    .collect(),
                (2, None) => {
                    if !g.has_spell_target(seat, spell) {
                        return Vec::new();
                    }
                    let pick = |a| Opt {
                        spot: Spot::Tile(a),
                        then: Then::Pick(Mode::Cast(spell, Some(a))),
                        kind: OptKind::Spell,
                        confirming: false,
                    };
                    match spell {
                        Spell::Lure => g
                            .robbers
                            .iter()
                            .filter(|r| r.kind.affected_by_lure_and_press_gang())
                            .map(|r| pick(r.tile))
                            .collect(),
                        _ => Vec::new(),
                    }
                }
                (2, Some(a)) => tiles()
                    .filter(|&b| g.can_cast(seat, spell, &[a, b]).is_ok())
                    .map(|b| opt(Spot::Tile(b), cast(vec![a, b]), OptKind::Spell))
                    .collect(),
                _ => Vec::new(),
            }
        }
        Mode::MageSpell(unit, spell) => g
            .mage_spell_targets(seat, unit, spell)
            .into_iter()
            .map(|target| {
                let spot = match target {
                    MageSpellTarget::Tile(t) => Spot::Tile(t),
                    MageSpellTarget::Building(v) => Spot::Vertex(v),
                    MageSpellTarget::Road(e) => Spot::Edge(e),
                };
                Opt {
                    spot,
                    then: Then::Send(Action::CastMageSpell { unit, spell, target }),
                    kind: OptKind::Spell,
                    confirming: false,
                }
            })
            .collect(),
        Mode::Unit(unit) => unit_options(g, seat, unit, None, None),
        Mode::ConfirmAttack(unit, target) => unit_options(g, seat, unit, Some(target), None),
        Mode::ConfirmWardMove(unit, tile) => unit_options(g, seat, unit, None, Some(tile)),
        Mode::TileUnits(tile, filter) => tile_group_options(g, seat, tile, filter, None, None),
        Mode::ConfirmGroupAttack(tile, filter, target) => tile_group_options(g, seat, tile, filter, Some(target), None),
        Mode::ConfirmGroupWardMove(tile, filter, to) => tile_group_options(g, seat, tile, filter, None, Some(to)),
    }
}

#[derive(Debug)]
pub enum Tap {
    Act(Action, Mode),
    ActMany(Vec<Action>, Mode),
    Select(Mode),
    Inspect(Option<Inspect>),
}

/// Normalized elliptical distance (`<= 1.0` inside) from world point `p` to a
/// rendered corner settlement on vertex `v`.
fn building_hit_norm(g: &Game, v: VertexId, kind: BuildingKind, p: (f32, f32)) -> f32 {
    let (vx, vy) = vertex_pos(g, v);
    let (cy_off, rx, ry) = match kind {
        BuildingKind::City => (-0.14 * S, 0.50 * S, 0.48 * S),
        BuildingKind::Town => (-0.10 * S, 0.42 * S, 0.44 * S),
        BuildingKind::Outpost => (-0.11 * S, 0.40 * S, 0.44 * S),
    };
    let dx = (p.0 - vx) / rx;
    let dy = (p.1 - (vy + cy_off)) / ry;
    (dx * dx + dy * dy).sqrt()
}

/// Closest built corner settlement whose visual hitbox contains world point `p`.
fn built_vertex_at(g: &Game, p: (f32, f32)) -> Option<VertexId> {
    g.board
        .vertices
        .iter()
        .filter_map(|v| {
            let b = g.building(v.id)?;
            let norm = building_hit_norm(g, v.id, b.kind, p).min(dist(vertex_pos(g, v.id), p) / (0.32 * S));
            (norm <= 1.0).then_some((norm, v.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, v)| v)
}

/// Distance from world point `p` to the vertical visual body of unit `id`
/// (spanning feet to helmet so clicking a sprite's head registers reliably).
fn unit_hit_dist(g: &Game, id: UnitId, p: (f32, f32)) -> Option<f32> {
    let (pos, scale) = unit_slot(g, id)?;
    let top_y = pos.1 - 0.16 * scale * S;
    let bot_y = pos.1 + 0.08 * scale * S;
    Some(dist((pos.0, p.1.clamp(top_y, bot_y)), p))
}

fn spot_distance(g: &Game, spot: Spot, p: (f32, f32)) -> f32 {
    match spot {
        Spot::Vertex(v) => {
            let base = dist(vertex_pos(g, v), p) / (0.42 * S);
            g.building(v).map_or(base, |b| base.min(building_hit_norm(g, v, b.kind, p)))
        }
        Spot::Edge(e) => dist(edge_mid(g, e), p) / (0.40 * S),
        Spot::Tile(t) => {
            if tile_under(g, p) == Some(t) {
                (hex_dist(tile_pos(g, t), p) / S).min(1.0)
            } else {
                f32::INFINITY
            }
        }
    }
}

fn opt_attack_target(opt: &Opt) -> Option<Target> {
    match &opt.then {
        Then::Pick(Mode::ConfirmAttack(_, target) | Mode::ConfirmGroupAttack(_, _, target)) => Some(*target),
        Then::Send(Action::Attack { target, .. }) => Some(*target),
        Then::SendMany(actions) => match actions.first() {
            Some(Action::Attack { target, .. }) => Some(*target),
            _ => None,
        },
        _ => None,
    }
}

pub fn resolve_tap(g: &Game, seat: PlayerId, mode: Mode, p: (f32, f32)) -> Tap {
    let opts = options(g, seat, mode);
    let best = opts
        .iter()
        .map(|o| {
            let primary = spot_distance(g, o.spot, p);
            let attack_target = opt_attack_target(o);
            // On a tile that has both an attackable enemy building and a move option,
            // prefer the attack so tapping a red-highlighted tile attacks as shown.
            let rank: u8 = if attack_target.is_some() { 0 } else { 1 };
            // When multiple attack targets share one tile (e.g., an enemy unit at
            // `piece_pos` and an enemy tile building at `tile_building_pos`), pick
            // whichever target the tap landed closer to.
            let secondary = attack_target.and_then(|t| target_world_pos(g, t)).map_or(0.0, |pos| dist(pos, p));
            ((primary, rank, secondary), o)
        })
        .filter(|((d, _, _), _)| *d <= 1.0)
        .min_by(|a, b| a.0.0.total_cmp(&b.0.0).then_with(|| a.0.1.cmp(&b.0.1)).then_with(|| a.0.2.total_cmp(&b.0.2)));
    if let Some((_, o)) = best {
        return match &o.then {
            Then::Pick(next) => Tap::Select(*next),
            Then::Send(action) => {
                let next_mode = match mode {
                    Mode::Road => Mode::Road,
                    Mode::Outpost => Mode::Outpost,
                    _ => Mode::Idle,
                };
                Tap::Act(action.clone(), next_mode)
            }
            Then::SendMany(actions) => Tap::ActMany(actions.clone(), Mode::Idle),
        };
    }
    let my_move = g.is_active(seat) && matches!(g.phase, Phase::Playing);
    let tile = tile_under(g, p);
    let on_built_vertex = built_vertex_at(g, p);
    if let Some(t) = tile
        && my_move
    {
        let all = tile_interactive_units(g, seat, t);
        let group = tile_group_units(g, seat, t);
        // When the click lands directly on a corner settlement (e.g. a Castle's
        // towers/roof) and not directly on a unit body, inspect the settlement
        // rather than letting units on an adjacent tile steal the tap.
        let hit_unit_directly = all.iter().any(|&uid| unit_hit_dist(g, uid, p).is_some_and(|d| d <= 0.30 * S));
        if on_built_vertex.is_some() && !hit_unit_directly {
            return Tap::Inspect(inspect_at(g, Some(seat), p));
        }
        if group.len() >= 2 {
            // Tapping directly on an excluded civilian (Villager / Thrall) selects it solo
            // when already inspecting/cycling this tile.
            let already_on_tile = matches!(
                mode,
                Mode::TileUnits(cur_t, _)
                    | Mode::ConfirmGroupAttack(cur_t, _, _)
                    | Mode::ConfirmGroupWardMove(cur_t, _, _)
                    if cur_t == t
            ) || matches!(
                mode,
                Mode::Unit(cur) | Mode::MageSpell(cur, _) | Mode::ConfirmAttack(cur, _) | Mode::ConfirmWardMove(cur, _)
                    if all.contains(&cur)
            );
            if already_on_tile {
                let picked_civ = all
                    .iter()
                    .copied()
                    .filter(|&uid| g.unit(uid).is_some_and(|u| u.kind.can_repair()))
                    .filter_map(|uid| {
                        let d = unit_hit_dist(g, uid, p)?;
                        (d <= 0.30 * S).then_some((d, uid))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, id)| id);
                if let Some(civ_id) = picked_civ {
                    let same_civ = matches!(mode, Mode::Unit(cur) if cur == civ_id);
                    if !same_civ {
                        return Tap::Select(Mode::Unit(civ_id));
                    }
                }
                return cycle_tile_selection(g, seat, t, mode);
            }
            // First tap on a tile with 2+ combat units selects ALL of them (excluding civilians).
            return Tap::Select(Mode::TileUnits(t, None));
        }
        if !all.is_empty() {
            // If we already have a unit on `t` selected, tapping `t` again cycles through
            // any remaining units on `t` and then into `Inspect::Tile(t)` so players can
            // always reach the tile (to build) or tile building (to trade/pause) underneath!
            if let Mode::Unit(cur) | Mode::MageSpell(cur, _) | Mode::ConfirmAttack(cur, _) | Mode::ConfirmWardMove(cur, _) =
                mode
                && let Some(idx) = all.iter().position(|&id| id == cur)
            {
                if idx + 1 < all.len() {
                    return Tap::Select(Mode::Unit(all[idx + 1]));
                }
                return Tap::Inspect(Some(Inspect::Tile(t)));
            }
            let picked = all
                .iter()
                .copied()
                .filter_map(|uid| {
                    let d = unit_hit_dist(g, uid, p)?;
                    (d <= 0.45 * S).then_some((d, uid))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, id)| id)
                .or_else(|| {
                    // On crowded tiles (e.g., 6-7 Undead units where the lone ready Bone Slinger sits
                    // on the outer rim), tapping the tile body should still select the closest ready
                    // unit unless the tap targeted a buildable corner or road edge.
                    matches!(inspect_at(g, Some(seat), p), Some(Inspect::Tile(it)) if it == t).then(|| {
                        all.iter()
                            .copied()
                            .filter_map(|uid| unit_hit_dist(g, uid, p).map(|d| (d, uid)))
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .map_or(all[0], |(_, id)| id)
                    })
                });
            if let Some(uid) = picked {
                return Tap::Select(Mode::Unit(uid));
            }
        }
    }
    Tap::Inspect(inspect_at(g, Some(seat), p))
}

/// What lies under world point `p` for board-first inspection / contextual actions.
/// When `seat` is active in `Phase::Playing`, empty connected corners and empty
/// connected edges are also selectable so players can build Outposts or Roads
/// directly from the board.
pub fn inspect_at(g: &Game, seat: Option<PlayerId>, p: (f32, f32)) -> Option<Inspect> {
    let active_seat = seat.filter(|&s| g.is_active(s) && matches!(g.phase, Phase::Playing));
    // Prefer built vertices first, then empty connected vertices for the active player.
    if let Some(v) = built_vertex_at(g, p) {
        return Some(Inspect::Vertex(v));
    }
    if let Some(s) = active_seat {
        let empty_vertex = g
            .board
            .vertices
            .iter()
            .map(|v| v.id)
            .filter(|&v| g.building(v).is_none() && g.is_connected_to_settlement(s, v))
            .map(|v| (dist(vertex_pos(g, v), p), v))
            .filter(|(d, _)| *d <= 0.30 * S)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, v)| v);
        if let Some(v) = empty_vertex {
            return Some(Inspect::Vertex(v));
        }
    }
    // Prefer built roads first, then empty connected edges for the active player.
    let built_edge = g
        .board
        .edges
        .iter()
        .map(|e| e.id)
        .filter(|&e| g.road(e).is_some())
        .map(|e| (dist(edge_mid(g, e), p), e))
        .filter(|(d, _)| *d <= 0.24 * S)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, e)| e);
    if let Some(e) = built_edge {
        return Some(Inspect::Edge(e));
    }
    if let Some(s) = active_seat {
        let empty_edge = g
            .board
            .edges
            .iter()
            .map(|e| e.id)
            .filter(|&e| g.road(e).is_none() && g.road_connects(s, e))
            .map(|e| (dist(edge_mid(g, e), p), e))
            .filter(|(d, _)| *d <= 0.24 * S)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, e)| e);
        if let Some(e) = empty_edge {
            return Some(Inspect::Edge(e));
        }
    }
    tile_under(g, p).map(Inspect::Tile)
}

// ----- Animations -----

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Unit(UnitId),
    Robber(RobberId),
}

/// How a tile whose number came up takes it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mood {
    /// Produces: swells and wobbles.
    Normal,
    /// A robber stands on it: shakes no, in red.
    Blocked,
    /// A spell stops it: shivers in the spell's colour.
    Stopped(Spell),
    /// A spell doubles it: swells big in the spell's colour.
    Doubled(Spell),
}

#[derive(Clone, Debug, PartialEq)]
pub enum AnimKind {
    /// A tile whose number came up, wobbling as its mood says.
    Jelly { tile: TileId, mood: Mood },
    /// A spell landing on a tile.
    Cast { tile: TileId, spell: Spell },
    /// Collected resources: a badge with the amount rising from the tile,
    /// `slot` of `of` badges side by side.
    Gain { tile: TileId, resource: Resource, amount: u32, color: u32, mine: bool, slot: u32, of: u32 },
    /// A label rising and fading.
    Float { at: (f32, f32), color: u32, label: String },
    /// A ring swelling out with sparks: something built or placed.
    Pop { at: (f32, f32), color: u32 },
    /// A burst: combat or demolition (`heavy` adds crackling fire & rubble).
    Burst { at: (f32, f32), heavy: bool },
    /// A piece sliding from `from` to `to` (each leg of a multi-step move slides in order).
    Slide { piece: Piece, from: (f32, f32), to: (f32, f32) },
    /// Holds back rendering a newly spawned/summoned unit until its spawn animation starts.
    UnitAppear { unit: UnitId },
    /// Crisp expanding ripple ring showing where another player or bot tapped/acted.
    SpectatorFocus { at: (f32, f32), color: u32, radius: f32 },
    /// A ringed tile with a castle just completed: a magic flash races around
    /// the hex underneath the roads from `castle_corner`, then a beam of light
    /// shoots into the sky from the tile with a thicker beam over the castle.
    RingComplete { tile: TileId, castle_corner: usize, color: u32 },
    /// A resource tile rumbling before firing an arc of magic for an item pickup.
    TileRumble { tile: TileId, resource: Resource },
    /// An arc of magic flying from a rumbling resource tile into the knight.
    MagicArc { from: TileId, to: TileId, resource: Resource },
    /// A bandit's dramatic entrance (used when a Bandit's Hoard spawns a bandit).
    BanditAmbush { robber: RobberId, tile: TileId },
    /// Windfall cast: a wave of light rippling under the island, visible only
    /// along the edges between tiles.
    WindfallWave,
    /// Windfall payout: mini resource icons swirling up from the caster's holdings.
    WindfallSwirl { player: PlayerId, gained: Resources },
    /// Lure cast: a glowing bait line & hook shoots to the bandit and reels it in.
    LureHook { from: TileId, to: TileId },
    /// Ward struck: an arcane lightning bolt zapping from the ward's center.
    WardZap { from: TileId, to: TileId, color: u32 },
    /// Melee/siege combat: attacker lunges with unit-specific Tiny Swords slash/smash & impact recoil.
    Clash {
        attacker: Option<UnitId>,
        attacker_kind: UnitKind,
        from: (f32, f32),
        to: (f32, f32),
        target_tile: Option<TileId>,
        attacker_color: u32,
        defender_color: Option<u32>,
    },
    /// Blockade palisade stakes popping up in a domino ring or sinking into dust.
    BlockadeAnim { tile: TileId, color: u32, raising: bool },
    /// Lumber mill saw blade spinning with flying woodchips on payout.
    MillSpin { tile: TileId },
    /// Mine pickaxe sparks flashing inside the tunnel mouth on payout.
    MineSpark { tile: TileId },
    /// Shrine flame flaring tall when taken, or snuffing to dark smoke when seized.
    ShrineFlare { tile: TileId, color: u32, snuffed: bool },
    /// Road zip-laying from its connected end to its far end.
    RoadBuild { edge: EdgeId, from_vertex: VertexId, color: u32 },
    /// Tectonic earth fracture opening on Stone Giant stomp or gradually closing each round.
    EarthSplit { crack_id: u32, edges: Vec<EdgeId>, from_open: f32, to_open: f32 },
    /// Building squash-and-stretch drop-in with Tiny Swords dust puffs.
    BuildDrop { vertex: VertexId, kind: BuildingKind, color: u32 },
    /// Specialist tile building construction dust cloud (`FX_DUST2` + `FX_DUST1`).
    BuildDust { at: (f32, f32), color: u32 },
    /// Bandit snatching a chest in a puff of smoke & stray coins.
    ItemHeist { tile: TileId },
    /// Unclaimed chest dissolving upward into drifting golden fireflies.
    ItemFade { tile: TileId },
    /// Ranged Tiny Swords arrow volley arcing from `from` into `to` with bow draw & embedded wobble.
    ArrowShot {
        attacker: Option<UnitId>,
        from: (f32, f32),
        to: (f32, f32),
        target_tile: Option<TileId>,
        color: u32,
        volley: u8,
    },
    /// Two-stage Tiny Swords mage spell channel: rune circle + staff charge + projectile/beam to `to`.
    MageCast {
        caster: Option<UnitId>,
        from: (f32, f32),
        to: (f32, f32),
        spell: Spell,
        color: u32,
    },
    /// Tiny Swords Monk-inspired restoration aura (`FX_HEAL`) with rising `+` glints.
    Heal { at: (f32, f32) },
    /// Tiny Swords Pawn-inspired hammer repair burst (`FX_DUST1` + `FX_HEAL` + golden sparks).
    Repair { at: (f32, f32), color: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anim {
    pub start: f64,
    pub dur: f64,
    pub kind: AnimKind,
}

impl Anim {
    pub fn end(&self) -> f64 {
        self.start + self.dur
    }

    /// Progress 0..=1 (0 before it starts).
    fn t(&self, now: f64) -> f32 {
        ((now - self.start) / self.dur).clamp(0.0, 1.0) as f32
    }

    fn running(&self, now: f64) -> bool {
        now >= self.start && now < self.end()
    }

    /// Started or about to: a slide holds its piece at the start until it runs.
    fn now_or_pending(&self, now: f64) -> bool {
        now < self.end()
    }
}

pub const JELLY_MS: f64 = 650.0;
pub const GAIN_MS: f64 = 1250.0;
pub const RING_COMPLETE_MS: f64 = 1400.0;
pub const RUMBLE_MS: f64 = 380.0;
pub const ARC_MS: f64 = 360.0;
pub const AMBUSH_MS: f64 = 850.0;
pub const WINDFALL_WAVE_MS: f64 = 950.0;
pub const WINDFALL_SWIRL_MS: f64 = 1050.0;
pub const LURE_HOOK_MS: f64 = 550.0;
pub const WARD_ZAP_MS: f64 = 450.0;
pub const CLASH_MS: f64 = 460.0;
pub const CLASH_IMPACT_FRAC: f64 = 0.46;
pub const BLOCKADE_ANIM_MS: f64 = 480.0;
pub const MILL_SPIN_MS: f64 = 650.0;
pub const MINE_SPARK_MS: f64 = 620.0;
pub const SHRINE_FLARE_MS: f64 = 680.0;
pub const ROAD_BUILD_MS: f64 = 240.0;
pub const BUILD_DROP_MS: f64 = 360.0;
pub const ITEM_HEIST_MS: f64 = 600.0;
pub const ITEM_FADE_MS: f64 = 650.0;
pub const ARROW_SHOT_MS: f64 = 520.0;
pub const ARROW_IMPACT_FRAC: f64 = 0.64;
pub const MAGE_CAST_MS: f64 = 640.0;
pub const MAGE_CAST_IMPACT_MS: f64 = 360.0;
pub const HEAL_ANIM_MS: f64 = 720.0;
pub const REPAIR_ANIM_MS: f64 = 680.0;

/// Nearest non-barren tile producing `resource` to `from` (preferring another
/// tile so the magic arc travels visibly, falling back to `from` if needed).
pub fn nearest_resource_tile(g: &Game, from: TileId, resource: Resource) -> Option<TileId> {
    let origin = tile_pos(g, from);
    let best = |allow_same: bool| {
        g.board
            .tiles
            .iter()
            .filter(|t| {
                t.is_productive()
                    && t.resource == resource
                    && g.structure_at(t.id).is_none()
                    && (allow_same || t.id != from)
            })
            .min_by(|a, b| dist(tile_pos(g, a.id), origin).total_cmp(&dist(tile_pos(g, b.id), origin)))
            .map(|t| t.id)
    };
    best(false).or_else(|| best(true))
}

/// The animations an event other than a roll's starts at `start`.
pub fn anims_for(g: &Game, event: &Event, start: f64) -> Vec<Anim> {
    let a = |dur, kind| Anim { start, dur, kind };
    let color = |p| palette::player_in(g, p);
    match *event {
        Event::Built { player, vertex, kind } => {
            vec![a(BUILD_DROP_MS, AnimKind::BuildDrop { vertex, kind, color: color(player) })]
        }
        Event::Upgraded { player, vertex, to } => vec![
            a(BUILD_DROP_MS, AnimKind::BuildDrop { vertex, kind: to, color: color(player) }),
        ],
        Event::BuiltRoad { player, edge } => {
            let [va, vb] = g.board.edge(edge).vertices;
            let connected = |v: VertexId| {
                g.building(v).is_some_and(|b| b.owner == player)
                    || g.board.vertex(v).edges.iter().any(|&e| e != edge && g.road_owner(e) == Some(player))
            };
            let from_vertex = if connected(va) { va } else { vb };
            vec![a(ROAD_BUILD_MS, AnimKind::RoadBuild { edge, from_vertex, color: color(player) })]
        }
        Event::TileBuildingBuilt { player, tile, kind } => vec![
            a(680.0, AnimKind::BuildDust { at: tile_building_pos(g, tile), color: color(player) }),
            a(
                1300.0,
                AnimKind::Float {
                    at: tile_pos(g, tile),
                    color: color(player),
                    label: format!("{} built!", crate::rules::tile_building_title(kind)),
                },
            ),
        ],
        Event::UnitSpawned { owner, kind, tile, .. } => vec![
            a(480.0, AnimKind::Pop { at: piece_pos(g, tile), color: color(owner) }),
            a(
                1000.0,
                AnimKind::Float {
                    at: piece_pos(g, tile),
                    color: color(owner),
                    label: format!("{} spawned!", crate::rules::unit_title(kind)),
                },
            ),
        ],
        Event::UnitPromoted { unit, level, .. } => {
            let at = g.unit(unit).map_or((0.0, 0.0), |u| piece_pos(g, u.tile));
            vec![
                a(550.0, AnimKind::Pop { at, color: palette::GOLD }),
                a(1150.0, AnimKind::Float { at, color: palette::GOLD, label: format!("Lv {level}!") }),
            ]
        }
        Event::TileBuildingPauseChanged { tile, kind, paused, resume_pending, .. } => {
            let label = if paused {
                format!("{} paused", crate::rules::tile_building_title(kind))
            } else if resume_pending {
                format!("{} resumes next turn", crate::rules::tile_building_title(kind))
            } else {
                format!("{} active!", crate::rules::tile_building_title(kind))
            };
            vec![a(1050.0, AnimKind::Float { at: tile_pos(g, tile), color: palette::MUTED, label })]
        }
        Event::ManaGenerated { player, amount, .. } if amount > 0 => {
            let at = g
                .buildings
                .iter()
                .enumerate()
                .filter_map(|(i, b)| b.filter(|b| b.owner == player).map(|b| (i, b.kind)))
                .max_by_key(|(_, k)| match k {
                    BuildingKind::City => 3,
                    BuildingKind::Town => 2,
                    BuildingKind::Outpost => 1,
                })
                .map(|(i, _)| vertex_pos(g, VertexId(i as u16)))
                .unwrap_or((0.0, 0.0));
            vec![a(1300.0, AnimKind::Float { at, color: palette::MANA, label: format!("+{amount} Mana") })]
        }
        Event::UpkeepPaid { .. } => Vec::new(),
        Event::TileBuildingStatusChanged { tile, kind, inactive, .. } => {
            let (col, label) = match inactive {
                Some(reason) => (
                    palette::WARM,
                    format!(
                        "{} inactive ({})",
                        crate::rules::tile_building_title(kind),
                        crate::rules::inactive_label(reason)
                    ),
                ),
                None => (palette::GO, format!("{} active!", crate::rules::tile_building_title(kind))),
            };
            vec![a(1400.0, AnimKind::Float { at: tile_pos(g, tile), color: col, label })]
        }
        Event::TileBuildingDecayed { tile, kind, damage, destroyed, .. } => {
            let at = tile_pos(g, tile);
            if destroyed {
                vec![
                    a(550.0, AnimKind::Pop { at, color: palette::DANGER }),
                    a(
                        1500.0,
                        AnimKind::Float {
                            at,
                            color: palette::DANGER,
                            label: format!("{} collapsed!", crate::rules::tile_building_title(kind)),
                        },
                    ),
                ]
            } else {
                vec![a(
                    1400.0,
                    AnimKind::Float {
                        at,
                        color: palette::DANGER,
                        label: format!("-{damage} HP · Decay"),
                    },
                )]
            }
        }
        Event::UnitUpkeepDeficit { unit, deficit, damage, .. } => {
            let Some(u) = g.unit(unit) else { return Vec::new() };
            let label = if damage > 0 {
                format!("-{damage} HP · {}", crate::rules::deficit_label(deficit))
            } else {
                crate::rules::deficit_label(deficit)
            };
            vec![a(1400.0, AnimKind::Float { at: piece_pos(g, u.tile), color: palette::DANGER, label })]
        }
        Event::FinalStandActivated { vertex, bonus_hp, .. } => {
            let at = vertex_pos(g, vertex);
            vec![
                a(750.0, AnimKind::Pop { at, color: palette::GOLD }),
                a(1500.0, AnimKind::Float { at, color: palette::GOLD, label: format!("Final Stand! +{bonus_hp} HP") }),
            ]
        }
        Event::PlayerEliminated { player, .. } => vec![a(
            1800.0,
            AnimKind::Float {
                at: (0.0, 0.0),
                color: palette::DANGER,
                label: format!("Player {} eliminated!", player.0 + 1),
            },
        )],
        Event::RecurringTradeEstablished { .. } => vec![a(
            1400.0,
            AnimKind::Float { at: (0.0, 0.0), color: palette::GO, label: "Recurring trade set!".to_owned() },
        )],
        Event::RecurringTradeSettled { .. } => vec![a(
            1300.0,
            AnimKind::Float { at: (0.0, 0.0), color: palette::GOLD, label: "Recurring trade settled".to_owned() },
        )],
        Event::RecurringTradeSkipped { reason, .. } => vec![a(
            1300.0,
            AnimKind::Float {
                at: (0.0, 0.0),
                color: palette::WARM,
                label: format!("Trade skipped ({})", crate::rules::recurring_skip_label(reason)),
            },
        )],
        Event::RecurringTradeCancelled { .. } => vec![a(
            1200.0,
            AnimKind::Float { at: (0.0, 0.0), color: palette::MUTED, label: "Recurring trade cancelled".to_owned() },
        )],
        Event::MageUpgraded { player, unit, branch, level } => {
            let at = g.unit(unit).map_or((0.0, 0.0), |u| piece_pos(g, u.tile));
            vec![
                a(750.0, AnimKind::Pop { at, color: 0x7a3fb8 }),
                a(1400.0, AnimKind::Float { at, color: color(player), label: format!("{} Lv {level}!", branch.name()) }),
            ]
        }
        Event::Summoned { player, kind, tile, .. } => vec![
            a(750.0, AnimKind::Pop { at: piece_pos(g, tile), color: 0x7a3fb8 }),
            a(1300.0, AnimKind::Float { at: piece_pos(g, tile), color: color(player), label: format!("{}!", kind.name()) }),
        ],
        Event::RobberSpawned { tile, .. } => vec![a(800.0, AnimKind::Pop { at: piece_pos(g, tile), color: 0x222222 })],
        Event::SpiderWebSpun { tile, .. } => vec![
            a(650.0, AnimKind::Pop { at: tile_pos(g, tile), color: 0xe8eef8 }),
            a(1150.0, AnimKind::Float { at: tile_pos(g, tile), color: 0x6b4c9a, label: "Web spun!".to_owned() }),
        ],
        Event::SpiderWebDamaged { tile, damage, .. } => vec![
            a(450.0, AnimKind::Burst { at: tile_pos(g, tile), heavy: false }),
            a(1000.0, AnimKind::Float { at: tile_pos(g, tile), color: palette::DANGER, label: format!("-{damage} HP") }),
        ],
        Event::SpiderWebDestroyed { tile, .. } => vec![
            a(620.0, AnimKind::Burst { at: tile_pos(g, tile), heavy: false }),
            a(1150.0, AnimKind::Float { at: tile_pos(g, tile), color: palette::GO, label: "Web cleared!".to_owned() }),
        ],
        Event::SpiderWebFaded { tile } => vec![a(550.0, AnimKind::Pop { at: tile_pos(g, tile), color: 0xdce6f5 })],
        Event::UnitWebbed { tile, turns, .. } => vec![
            a(700.0, AnimKind::Pop { at: piece_pos(g, tile), color: 0x6b4c9a }),
            a(
                1250.0,
                AnimKind::Float {
                    at: piece_pos(g, tile),
                    color: 0x5c3c8a,
                    label: format!("Webbed ({turns}t)!"),
                },
            ),
        ],
        Event::UnitFreedFromWeb { tile, .. } => vec![
            a(600.0, AnimKind::Pop { at: piece_pos(g, tile), color: palette::GO }),
            a(1100.0, AnimKind::Float { at: piece_pos(g, tile), color: palette::GO, label: "Freed!".to_owned() }),
        ],
        Event::StoneGiantStomped { tile, crack_id, ref edges, .. } => {
            let mut v = vec![
                a(
                    760.0,
                    AnimKind::EarthSplit { crack_id, edges: edges.clone(), from_open: 0.0, to_open: 1.0 },
                ),
                a(800.0, AnimKind::Burst { at: piece_pos(g, tile), heavy: true }),
                a(
                    1350.0,
                    AnimKind::Float {
                        at: tile_pos(g, tile),
                        color: 0xb45309,
                        label: "Earth Split!".to_owned(),
                    },
                ),
            ];
            for &e in edges {
                v.push(a(620.0, AnimKind::Burst { at: edge_mid(g, e), heavy: false }));
            }
            v
        }
        Event::EarthCrackShrunk { crack_id, ref edges, rounds_remaining, total_rounds } => {
            let total = total_rounds.max(1) as f32;
            let from_open = ((rounds_remaining + 1) as f32 / total).clamp(0.0, 1.0);
            let to_open = (rounds_remaining as f32 / total).clamp(0.0, 1.0);
            vec![a(600.0, AnimKind::EarthSplit { crack_id, edges: edges.clone(), from_open, to_open })]
        }
        Event::EarthCrackSealed { crack_id, ref edges } => {
            let from_open = 1.0 / balance::EARTH_CRACK_DURATION_ROUNDS.max(1) as f32;
            let mut v = vec![a(650.0, AnimKind::EarthSplit { crack_id, edges: edges.clone(), from_open, to_open: 0.0 })];
            if let Some(&e) = edges.first() {
                v.push(a(
                    1050.0,
                    AnimKind::Float { at: edge_mid(g, e), color: palette::MUTED, label: "Crack sealed".to_owned() },
                ));
            }
            v
        }
        Event::UnitMoved { unit, from, to, .. } => {
            // Follow the actual shortest crack-respecting hex path so multi-step detours
            // visibly walk around seismic cracks instead of sliding straight over them.
            let path = crack_respecting_tile_path(g, from, to);
            if path.len() <= 2 {
                vec![a(
                    200.0,
                    AnimKind::Slide { piece: Piece::Unit(unit), from: piece_pos(g, from), to: piece_pos(g, to) },
                )]
            } else {
                let leg_ms = 165.0;
                path.windows(2)
                    .enumerate()
                    .map(|(idx, w)| Anim {
                        start: start + idx as f64 * leg_ms,
                        dur: leg_ms,
                        kind: AnimKind::Slide {
                            piece: Piece::Unit(unit),
                            from: piece_pos(g, w[0]),
                            to: piece_pos(g, w[1]),
                        },
                    })
                    .collect()
            }
        }
        Event::RobberWandered { robber, from, to } | Event::RobberRelocated { robber, from, to, .. } => {
            vec![a(
                280.0,
                AnimKind::Slide { piece: Piece::Robber(robber), from: piece_pos(g, from), to: piece_pos(g, to) },
            )]
        }
        Event::UnitDied { tile, .. } | Event::RobberKilled { tile, .. } => {
            vec![a(650.0, AnimKind::Burst { at: piece_pos(g, tile), heavy: false })]
        }
        Event::BuildingDamaged { vertex, damage, .. } => vec![
            a(500.0, AnimKind::Burst { at: vertex_pos(g, vertex), heavy: false }),
            a(1100.0, AnimKind::Float { at: vertex_pos(g, vertex), color: palette::DANGER, label: format!("-{damage} HP") }),
        ],
        Event::BuildingDestroyed { vertex, kind, .. } => vec![
            a(850.0, AnimKind::Burst { at: vertex_pos(g, vertex), heavy: true }),
            a(
                1400.0,
                AnimKind::Float {
                    at: vertex_pos(g, vertex),
                    color: palette::DANGER,
                    label: format!("{} razed!", crate::rules::building_title(kind)),
                },
            ),
        ],
        Event::RoadDamaged { edge, damage, .. } => vec![
            a(420.0, AnimKind::Burst { at: edge_mid(g, edge), heavy: false }),
            a(1000.0, AnimKind::Float { at: edge_mid(g, edge), color: palette::DANGER, label: format!("-{damage} HP") }),
        ],
        Event::RoadDestroyed { edge, .. } => vec![
            a(680.0, AnimKind::Burst { at: edge_mid(g, edge), heavy: true }),
        ],
        Event::TileBuildingDamaged { tile, damage, .. } => vec![
            a(500.0, AnimKind::Burst { at: tile_pos(g, tile), heavy: false }),
            a(1100.0, AnimKind::Float { at: tile_pos(g, tile), color: palette::DANGER, label: format!("-{damage} HP") }),
        ],
        Event::TileBuildingDestroyed { tile, kind, .. } => vec![
            a(850.0, AnimKind::Burst { at: tile_pos(g, tile), heavy: true }),
            a(
                1300.0,
                AnimKind::Float {
                    at: tile_pos(g, tile),
                    color: palette::DANGER,
                    label: format!("{} destroyed!", crate::rules::tile_building_title(kind)),
                },
            ),
        ],
        Event::Repaired { player, target, .. } => {
            let at = match target {
                RepairTarget::Building(v) => vertex_pos(g, v),
                RepairTarget::Road(e) => edge_mid(g, e),
                RepairTarget::TileBuilding(t) => tile_pos(g, t),
            };
            vec![
                a(REPAIR_ANIM_MS, AnimKind::Repair { at, color: color(player) }),
                a(
                    1100.0,
                    AnimKind::Float { at, color: palette::REPAIR, label: format!("+{} HP", balance::REPAIR_AMOUNT) },
                ),
            ]
        }
        Event::UnitHealed { tile, .. } => vec![
            a(HEAL_ANIM_MS, AnimKind::Heal { at: piece_pos(g, tile) }),
            a(
                1100.0,
                AnimKind::Float {
                    at: piece_pos(g, tile),
                    color: palette::REPAIR,
                    label: format!("+{} HP", balance::MEND_HEAL),
                },
            ),
        ],
        Event::MageSpellCast { player, unit, spell, target } => {
            let (_, deep, _) = art::spell_colors(spell);
            let label = format!("{}!", crate::rules::spell_title(spell));
            let target_pos = match target {
                MageSpellTarget::Tile(tile) => tile_pos(g, tile),
                MageSpellTarget::Building(v) => vertex_pos(g, v),
                MageSpellTarget::Road(e) => edge_mid(g, e),
            };
            let caster_pos = unit_pos(g, unit);
            let impact_at = if caster_pos.is_some() { start + MAGE_CAST_IMPACT_MS } else { start };
            let mut v = Vec::new();
            if let Some(from) = caster_pos {
                v.push(a(
                    MAGE_CAST_MS,
                    AnimKind::MageCast { caster: Some(unit), from, to: target_pos, spell, color: color(player) },
                ));
            }
            match target {
                MageSpellTarget::Tile(tile) => {
                    v.push(Anim { start: impact_at, dur: 1100.0, kind: AnimKind::Cast { tile, spell } });
                    v.push(Anim {
                        start: impact_at + 180.0,
                        dur: 1200.0,
                        kind: AnimKind::Float { at: tile_pos(g, tile), color: deep, label },
                    });
                }
                MageSpellTarget::Building(vertex) => {
                    if caster_pos.is_none() {
                        v.push(a(650.0, AnimKind::Pop { at: vertex_pos(g, vertex), color: deep }));
                    }
                    v.push(Anim {
                        start: impact_at + 120.0,
                        dur: 1200.0,
                        kind: AnimKind::Float { at: vertex_pos(g, vertex), color: deep, label },
                    });
                }
                MageSpellTarget::Road(edge) => {
                    if caster_pos.is_none() {
                        v.push(a(650.0, AnimKind::Pop { at: edge_mid(g, edge), color: deep }));
                    }
                    v.push(Anim {
                        start: impact_at + 120.0,
                        dur: 1200.0,
                        kind: AnimKind::Float { at: edge_mid(g, edge), color: deep, label },
                    });
                }
            }
            v
        }
        Event::SpellCast { spell, ref tiles, .. } => {
            let (_, deep, _) = art::spell_colors(spell);
            let label = format!("{}!", crate::rules::spell_title(spell));
            match spell {
                Spell::Windfall | Spell::TideReap => vec![
                    a(WINDFALL_WAVE_MS, AnimKind::WindfallWave),
                    Anim { start: start + 250.0, dur: 1300.0, kind: AnimKind::Float { at: (0.0, 0.0), color: deep, label } },
                ],
                Spell::Lure if tiles.len() >= 2 => {
                    let (from, to) = (tiles[0], tiles[1]);
                    vec![
                        a(LURE_HOOK_MS, AnimKind::LureHook { from, to }),
                        Anim {
                            start: start + 350.0,
                            dur: 1300.0,
                            kind: AnimKind::Float { at: tile_pos(g, to), color: deep, label },
                        },
                    ]
                }
                _ => {
                    let at = tiles.first().map_or((0.0, 0.0), |&t| tile_pos(g, t));
                    let mut v: Vec<Anim> =
                        tiles.iter().copied().map(|tile| a(1200.0, AnimKind::Cast { tile, spell })).collect();
                    v.push(Anim { start: start + 350.0, dur: 1400.0, kind: AnimKind::Float { at, color: deep, label } });
                    v
                }
            }
        }
        Event::ItemAppeared { tile } => {
            vec![a(800.0, AnimKind::Pop { at: piece_pos(g, tile), color: palette::GOLD })]
        }
        Event::ItemFound { player, tile, kind, .. } => {
            let at = piece_pos(g, tile);
            let mut v = vec![a(700.0, AnimKind::Pop { at, color: color(player) })];
            if kind == ItemKind::Trap {
                v.push(a(650.0, AnimKind::Burst { at, heavy: false }));
            }
            v
        }
        Event::ItemVanished { tile } => vec![a(ITEM_FADE_MS, AnimKind::ItemFade { tile })],
        Event::ItemStolen { tile } => vec![
            a(ITEM_HEIST_MS, AnimKind::ItemHeist { tile }),
            a(1300.0, AnimKind::Float { at: piece_pos(g, tile), color: 0x2b2b2e, label: "Stolen by a bandit!".to_owned() }),
        ],
        Event::BlockadeLaid { player, tile, .. } => vec![
            a(BLOCKADE_ANIM_MS, AnimKind::BlockadeAnim { tile, color: color(player), raising: true }),
            a(1300.0, AnimKind::Float { at: piece_pos(g, tile), color: color(player), label: "Blockade!".to_owned() }),
        ],
        Event::BlockadeLifting { player, tile, .. } => vec![
            a(700.0, AnimKind::Pop { at: piece_pos(g, tile), color: color(player) }),
            a(1300.0, AnimKind::Float { at: piece_pos(g, tile), color: color(player), label: "Packing up".to_owned() }),
        ],
        Event::BlockadeEnded { player, tile, .. } => vec![
            a(BLOCKADE_ANIM_MS, AnimKind::BlockadeAnim { tile, color: color(player), raising: false }),
        ],
        Event::StructureTaken { player, tile, kind, .. } => {
            let at = structure_pos(g, tile);
            let mut v = vec![a(700.0, AnimKind::Pop { at, color: color(player) })];
            let later = |dur, kind| Anim { start: start + 200.0, dur, kind };
            if kind == StructureKind::Shrine {
                v.push(a(SHRINE_FLARE_MS, AnimKind::ShrineFlare { tile, color: color(player), snuffed: false }));
            }
            let label = format!("{} taken!", crate::rules::structure_title(kind));
            v.push(later(1300.0, AnimKind::Float { at, color: color(player), label }));
            v
        }
        Event::StructureSeized { tile, kind, .. } => {
            let at = structure_pos(g, tile);
            let label = format!("{} seized!", crate::rules::structure_title(kind));
            let mut v = vec![
                a(700.0, AnimKind::Pop { at, color: 0x222222 }),
                a(1300.0, AnimKind::Float { at, color: 0x2b2b2e, label }),
            ];
            if kind == StructureKind::Shrine {
                v.push(a(SHRINE_FLARE_MS, AnimKind::ShrineFlare { tile, color: 0x2b2b2e, snuffed: true }));
            }
            v
        }
        Event::WardStruck { caster, tile, .. } => {
            let at = piece_pos(g, tile);
            let (_, deep, _) = art::spell_colors(Spell::Ward);
            vec![
                a(WARD_ZAP_MS, AnimKind::WardZap { from: tile, to: tile, color: color(caster) }),
                a(1300.0, AnimKind::Float { at, color: deep, label: "Warded!".to_owned() }),
            ]
        }
        Event::SoulTollHarvested { tile, mana, .. } => {
            let at = piece_pos(g, tile);
            vec![Anim {
                start: start + 220.0,
                dur: 1200.0,
                kind: AnimKind::Float { at, color: 0x0f766e, label: format!("+{mana} Mana") },
            }]
        }
        Event::TideOfferingPaid { player, mana, .. } => {
            let at = g
                .tile_buildings
                .iter()
                .enumerate()
                .find_map(|(i, tb)| {
                    tb.filter(|tb| tb.owner == player && tb.kind == TileBuildingKind::Tollhouse)
                        .map(|_| tile_pos(g, TileId(i as u16)))
                })
                .unwrap_or((0.0, 0.0));
            vec![a(1200.0, AnimKind::Float { at, color: 0x0f766e, label: format!("+{mana} Mana") })]
        }
        Event::MireCurseStruck { tile, damage, .. } => {
            let at = piece_pos(g, tile);
            vec![a(1200.0, AnimKind::Float { at, color: 0x1e607a, label: format!("Mist -{damage}") })]
        }
        Event::FeralBite { to, friendly_fire, .. } => {
            let at = piece_pos(g, to);
            let label = if friendly_fire { "Feral gnaw!" } else { "Feral bite!" };
            let color = if friendly_fire { 0xd97706 } else { 0xb91c1c };
            vec![a(1150.0, AnimKind::Float { at, color, label: label.to_owned() })]
        }
        Event::BonePileRaised { tile, .. } => {
            let at = piece_pos(g, tile);
            vec![a(1300.0, AnimKind::Float { at, color: 0x0f766e, label: "Risen!".to_owned() })]
        }
        Event::TileDiseased { tile, .. } => {
            let at = piece_pos(g, tile);
            vec![a(1350.0, AnimKind::Float { at, color: 0x65a30d, label: "Diseased!".to_owned() })]
        }
        Event::DiseaseStruck { tile, damage, destroyed, .. } => {
            let at = piece_pos(g, tile);
            let label = if destroyed { "Plague!".to_owned() } else { format!("Disease -{damage}") };
            vec![a(1200.0, AnimKind::Float { at, color: 0x65a30d, label })]
        }
        Event::BonePileCleared { tile, .. } => {
            let at = piece_pos(g, tile);
            vec![a(1000.0, AnimKind::Float { at, color: 0x64748b, label: "Bones cleared".to_owned() })]
        }
        _ => Vec::new(),
    }
}

// ----- Drawing -----

pub struct Scene<'a> {
    pub game: &'a Game,
    pub seat: PlayerId,
    pub cam: Camera,
    /// The viewport.
    pub size: (f32, f32),
    /// How far the canvas reaches past each side of the viewport.
    pub pad: (f32, f32),
    pub mode: Mode,
    pub inspect: Option<Inspect>,
    pub anims: &'a [Anim],
    pub now: f64,
    pub spectating: bool,
    /// When Spectator mode is displaying the active player's live selection/highlights.
    pub spectator_actor: Option<PlayerId>,
    pub theme: palette::SeasonTheme,
    /// Optional precomputed buildable-territory perimeter loops so `draw_spells`
    /// does not rebuild hex boundary topology on every animation frame.
    pub perimeter: Option<&'a [Vec<(f32, f32)>]>,
    /// Active (or fading-out) board action highlight state.
    pub action_highlight: Option<&'a ActionHighlight>,
    /// Optional cached group-attack plan so `draw_pieces` never clones `Game` per frame.
    pub group_attack_plan: Option<&'a GroupAttackPlan>,
}

impl<'a> Scene<'a> {
    /// The board alone: nothing highlighted, chosen or animating.
    fn bare(game: &'a Game, seat: PlayerId, cam: Camera, size: (f32, f32)) -> Scene<'a> {
        let theme = palette::SeasonTheme::for_season(game.season.current);
        Scene {
            game,
            seat,
            cam,
            size,
            pad: overscan(size),
            mode: Mode::Idle,
            inspect: None,
            anims: &[],
            now: 0.0,
            spectating: false,
            spectator_actor: None,
            theme,
            perimeter: None,
            action_highlight: None,
            group_attack_plan: None,
        }
    }
}

/// Deduplicated, prioritized tile target for board action highlighting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TileHighlight {
    pub tile: TileId,
    pub kind: OptKind,
    pub confirming: bool,
}

/// Deduplicated, prioritized edge target for board action highlighting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct EdgeHighlight {
    pub edge: EdgeId,
    pub kind: OptKind,
    pub confirming: bool,
}

/// Deduplicated, prioritized vertex target for board action highlighting.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct VertexHighlight {
    pub vertex: VertexId,
    pub kind: OptKind,
    pub confirming: bool,
}

/// Non-darkened tiles and color-coded board action targets derived strictly
/// from the existing legal options (`options()`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionHighlights {
    /// Sorted tiles kept at full brightness: every target tile, tiles touching
    /// target edges/vertices, plus the active unit/group/spell-origin tile.
    /// Every other tile on the board is darkened by ~30%.
    pub bright_tiles: Vec<TileId>,
    /// Tile targets framed with a bright saturated ~2× outline and outer glow
    /// in their semantic action color (with zero surface fill tint).
    pub tile_outlines: Vec<TileHighlight>,
    /// Edge targets framed with a glowing, contrast-cased colored stroke.
    pub edge_outlines: Vec<EdgeHighlight>,
    /// Vertex targets framed with a glowing, contrast-cased colored ring or dot.
    pub vertex_outlines: Vec<VertexHighlight>,
}

/// Live board-action highlight snapshot passed into `draw_spells` and `draw_pieces`.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionHighlight {
    pub targets: ActionHighlights,
    /// Transition progress in `(0.0, 1.0]`.
    pub strength: f32,
}

/// Smooth 150ms enter/exit transition state for board action highlighting.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionHighlightAnim {
    from: f32,
    to: f32,
    start_ms: f64,
    duration_ms: f64,
    targets: Option<ActionHighlights>,
}

impl ActionHighlightAnim {
    /// Eased transition strength in `0.0..=1.0` at `now_ms`.
    pub fn strength_at(&self, now_ms: f64) -> f32 {
        if self.duration_ms <= 0.0 || now_ms >= self.start_ms + self.duration_ms {
            return self.to;
        }
        let u = ((now_ms - self.start_ms) / self.duration_ms).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * ease_out(u)
    }

    /// True while a fade-in or fade-out is still running at `now_ms`.
    pub fn is_animating(&self, now_ms: f64) -> bool {
        self.duration_ms > 0.0 && now_ms < self.start_ms + self.duration_ms
    }

    /// Updates the desired action highlight at `now_ms` and returns whether a
    /// transition animation needs to keep ticking.
    pub fn set_target(&mut self, next: Option<ActionHighlights>, now_ms: f64) -> bool {
        let cur = self.strength_at(now_ms);
        match next {
            Some(targets) => {
                self.targets = Some(targets);
                if (self.to - 1.0).abs() > 1e-4 {
                    self.from = cur;
                    self.to = 1.0;
                    self.start_ms = now_ms;
                    self.duration_ms = ACTION_HIGHLIGHT_TRANSITION_MS * (1.0 - cur).clamp(0.0, 1.0) as f64;
                }
            }
            None => {
                if self.targets.is_none() || cur <= 1e-4 {
                    *self = Self::default();
                } else if self.to > 1e-4 {
                    self.from = cur;
                    self.to = 0.0;
                    self.start_ms = now_ms;
                    self.duration_ms = ACTION_HIGHLIGHT_TRANSITION_MS * cur.clamp(0.0, 1.0) as f64;
                }
            }
        }
        self.is_animating(now_ms)
    }

    /// Immediately clears all state (e.g. when leaving or switching matches).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Samples the active highlight at `now_ms`, clearing stale fade-out targets
    /// as soon as the exit transition settles at `0.0`.
    pub fn sample(&mut self, now_ms: f64) -> Option<ActionHighlight> {
        let strength = self.strength_at(now_ms);
        if strength <= 1e-4 {
            if self.to <= 1e-4 {
                *self = Self::default();
            }
            return None;
        }
        let targets = self.targets.as_ref()?.clone();
        Some(ActionHighlight { targets, strength })
    }
}

/// Priority rank when multiple options target the same spot (higher wins).
const fn opt_kind_rank(k: OptKind) -> u8 {
    match k {
        OptKind::Attack => 4,
        OptKind::Repair => 3,
        OptKind::Spell => 2,
        OptKind::Recruit => 1,
        OptKind::Move => 0,
    }
}

/// Ascending paint order so urgent outlines (Red attack, Teal repair, Purple spell)
/// draw cleanly above movement outlines (Gold) along shared hex boundaries.
const ACTION_KIND_PAINT_ORDER: [OptKind; 5] =
    [OptKind::Move, OptKind::Recruit, OptKind::Spell, OptKind::Repair, OptKind::Attack];

fn action_origin_tile(g: &Game, mode: Mode) -> Option<TileId> {
    match mode {
        Mode::Unit(uid)
        | Mode::ConfirmAttack(uid, _)
        | Mode::ConfirmWardMove(uid, _)
        | Mode::MageSpell(uid, _) => g.unit(uid).map(|u| u.tile),
        Mode::TileUnits(tile, _)
        | Mode::ConfirmGroupAttack(tile, _, _)
        | Mode::ConfirmGroupWardMove(tile, _, _) => Some(tile),
        Mode::Cast(_, Some(first)) => Some(first),
        _ => None,
    }
}

/// Computes the non-darkened tiles and color-coded action outlines for ANY board
/// action (movement, attacks, mage & global spells, repairs, road/outpost/setup
/// placement) using the existing `opts` from `options()` as the sole source of truth.
pub fn action_highlights(g: &Game, mode: Mode, opts: &[Opt]) -> Option<ActionHighlights> {
    if opts.is_empty() {
        return None;
    }

    let mut tile_outlines: Vec<TileHighlight> = Vec::new();
    let mut edge_outlines: Vec<EdgeHighlight> = Vec::new();
    let mut vertex_outlines: Vec<VertexHighlight> = Vec::new();

    for o in opts {
        match o.spot {
            Spot::Tile(t) if t.index() < g.board.tiles.len() => {
                if let Some(slot) = tile_outlines.iter_mut().find(|h| h.tile == t) {
                    if (o.confirming, opt_kind_rank(o.kind)) > (slot.confirming, opt_kind_rank(slot.kind)) {
                        slot.kind = o.kind;
                        slot.confirming = o.confirming;
                    }
                } else {
                    tile_outlines.push(TileHighlight { tile: t, kind: o.kind, confirming: o.confirming });
                }
            }
            Spot::Edge(e) if e.index() < g.board.edges.len() => {
                if let Some(slot) = edge_outlines.iter_mut().find(|h| h.edge == e) {
                    if (o.confirming, opt_kind_rank(o.kind)) > (slot.confirming, opt_kind_rank(slot.kind)) {
                        slot.kind = o.kind;
                        slot.confirming = o.confirming;
                    }
                } else {
                    edge_outlines.push(EdgeHighlight { edge: e, kind: o.kind, confirming: o.confirming });
                }
            }
            Spot::Vertex(v) if v.index() < g.board.vertices.len() => {
                if let Some(slot) = vertex_outlines.iter_mut().find(|h| h.vertex == v) {
                    if (o.confirming, opt_kind_rank(o.kind)) > (slot.confirming, opt_kind_rank(slot.kind)) {
                        slot.kind = o.kind;
                        slot.confirming = o.confirming;
                    }
                } else {
                    vertex_outlines.push(VertexHighlight { vertex: v, kind: o.kind, confirming: o.confirming });
                }
            }
            _ => {}
        }
    }

    if tile_outlines.is_empty() && edge_outlines.is_empty() && vertex_outlines.is_empty() {
        return None;
    }

    let mut bright_tiles: Vec<TileId> = Vec::new();
    for th in &tile_outlines {
        bright_tiles.push(th.tile);
    }
    for eh in &edge_outlines {
        bright_tiles.extend_from_slice(&g.board.edges[eh.edge.index()].tiles);
    }
    for vh in &vertex_outlines {
        bright_tiles.extend_from_slice(&g.board.vertices[vh.vertex.index()].tiles);
    }
    if let Some(origin) = action_origin_tile(g, mode)
        && origin.index() < g.board.tiles.len()
    {
        bright_tiles.push(origin);
    }

    bright_tiles.sort_unstable();
    bright_tiles.dedup();
    tile_outlines.sort_unstable_by_key(|h| h.tile);
    edge_outlines.sort_unstable_by_key(|h| h.edge);
    vertex_outlines.sort_unstable_by_key(|h| h.vertex);

    Some(ActionHighlights { bright_tiles, tile_outlines, edge_outlines, vertex_outlines })
}

/// Converts a wall-clock millisecond timestamp into bounded animation seconds
/// so casting to `f32` keeps sub-millisecond precision instead of quantizing
/// to 128-second ULPs around `1.8e9`.
fn anim_secs(now_ms: f64) -> f32 {
    (now_ms.rem_euclid(600_000.0) / 1000.0) as f32
}

/// Tiles smaller on screen than this radius (points) draw simpler scenery.
const DETAIL_RADIUS: f32 = 30.0;
/// Idle sprite animation cadence (12 FPS = ~83 ms per beat, matching `SHIMMER_MS`).
const AMBIENT_FPS: f32 = 12.0;

/// Whether the world point `at` is within `margin` world units of the canvas.
fn on_screen(s: &Scene, at: (f32, f32), margin: f32) -> bool {
    let ((w, h), (pad_x, pad_y)) = (s.size, s.pad);
    let (x, y) = (s.cam.x + at.0 * s.cam.scale, s.cam.y + at.1 * s.cam.scale);
    let m = margin * s.cam.scale;
    x > -pad_x - m && x < w + pad_x + m && y > -pad_y - m && y < h + pad_y + m
}

/// `p` moved into world space.
fn world(s: &Scene, p: Painter) -> Painter {
    p.save()
        .translate(s.cam.x + s.pad.0, s.cam.y + s.pad.1)
        .scale(s.cam.scale, s.cam.scale)
        .line_join(LineJoin::Round)
        .line_cap(LineCap::Round)
}

/// The tiles some animation wobbles or rumbles, now or soon: the spells layer
/// draws them, the ground leaves them out.
pub fn jelly_tiles(anims: &[Anim]) -> Vec<TileId> {
    let mut tiles: Vec<TileId> = anims
        .iter()
        .filter_map(|a| match a.kind {
            AnimKind::Jelly { tile, .. } | AnimKind::TileRumble { tile, .. } => Some(tile),
            _ => None,
        })
        .collect();
    tiles.sort_unstable_by_key(|t| t.0);
    tiles.dedup();
    tiles
}

/// Edges currently animating in via `RoadBuild` so `draw_ground` doesn't snap
/// the finished road into place before the build animation finishes.
fn road_build_edges(anims: &[Anim]) -> Vec<EdgeId> {
    let mut edges: Vec<EdgeId> = anims
        .iter()
        .filter_map(|a| match a.kind {
            AnimKind::RoadBuild { edge, .. } => Some(edge),
            _ => None,
        })
        .collect();
    edges.sort_unstable_by_key(|e| e.0);
    edges.dedup();
    edges
}

/// Draws a set of completed road edges in 3 passes (ink foundation -> player bed
/// -> chunky flagstones) so adjacent segments merge seamlessly at corners.
fn draw_road_segments(
    mut p: Painter,
    s: &Scene,
    roads: impl IntoIterator<Item = (EdgeId, u32, u32)>,
) -> Painter {
    struct Seg {
        seed: u32,
        color: u32,
        a: (f32, f32),
        b: (f32, f32),
        mid: (f32, f32),
        hp: u32,
    }
    let g = s.game;
    let road_w = 0.142 * S;
    let segs: Vec<Seg> = roads
        .into_iter()
        .filter_map(|(edge, color, hp)| {
            let (a, b) = edge_ends(g, edge);
            let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            on_screen(s, mid, 0.75 * S).then_some(Seg { seed: edge.0 as u32, color, a, b, mid, hp })
        })
        .collect();
    for seg in &segs {
        p = art::road_layer_outline(p, seg.a, seg.b, road_w);
    }
    for seg in &segs {
        p = art::road_layer_sides(p, seg.a, seg.b, seg.color, road_w);
    }
    for seg in &segs {
        p = art::road_layer_stones(p, seg.a, seg.b, seg.seed, road_w, 1.0, false);
        if seg.hp < balance::ROAD_HP {
            p = art::hp_bar(p, seg.mid, seg.hp, balance::ROAD_HP, 0.26 * S, 0.060 * S);
        }
    }
    p
}

/// Shortest hex tile path from `from` to `to` avoiding active seismic cracks (used to chain
/// multi-hop `AnimKind::Slide` legs so units visibly detour around cracks).
fn crack_respecting_tile_path(g: &Game, from: TileId, to: TileId) -> Vec<TileId> {
    if from == to || from.index() >= g.board.tiles.len() || to.index() >= g.board.tiles.len() {
        return vec![from, to];
    }
    if g.board.are_adjacent(from, to) && !g.are_tiles_separated_by_crack(from, to) {
        return vec![from, to];
    }
    let mut prev: Vec<Option<TileId>> = vec![None; g.board.tiles.len()];
    let mut visited = vec![false; g.board.tiles.len()];
    let mut queue = std::collections::VecDeque::new();
    visited[from.index()] = true;
    queue.push_back(from);
    while let Some(cur) = queue.pop_front() {
        if cur == to {
            break;
        }
        for &nb in &g.board.tile(cur).neighbors {
            if visited[nb.index()] || g.are_tiles_separated_by_crack(cur, nb) {
                continue;
            }
            // Prefer unoccupied tiles along intermediate steps when possible.
            if nb != to && g.robber_at(nb).is_some() {
                continue;
            }
            visited[nb.index()] = true;
            prev[nb.index()] = Some(cur);
            queue.push_back(nb);
        }
    }
    if !visited[to.index()] {
        return vec![from, to];
    }
    let mut path = vec![to];
    let mut cur = to;
    while let Some(p) = prev[cur.index()] {
        path.push(p);
        cur = p;
        if cur == from {
            break;
        }
    }
    path.reverse();
    path
}

/// Renders deep 2.5D Stone Giant earth fractures strictly inside the exact separated rims
/// between cracked tiles — zero water leaks on uncracked neighbors, seamless mitered bends,
/// extruded 2.5D rock cliff walls, and glowing amber seismic energy when freshly split.
fn draw_earth_cracks(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;
    let chains = active_crack_chains(g);
    if chains.is_empty() {
        return p;
    }
    let cliff_col = palette::mix(0x8c5530, 0x6f8394, s.theme.snow);
    let cliff_dark = palette::shade(cliff_col, 0.62);
    let wall_lip = palette::shade(cliff_col, 0.42);
    let r_hex = S * 0.96;

    for (crack_id, edges, open) in chains {
        let open_clamped = open.clamp(0.0, 1.15);

        struct EdgeSeg {
            edge: EdgeId,
            top_lip: Vec<(f32, f32)>,
            bot_lip: Vec<(f32, f32)>,
            seed: u32,
        }

        let mut segs: Vec<EdgeSeg> = Vec::with_capacity(edges.len());
        for (ei, &e) in edges.iter().enumerate() {
            let Some(edge) = g.board.edges.get(e.index()) else { continue };
            if edge.tiles.len() < 2 {
                continue;
            }
            let (ta, tb) = (edge.tiles[0], edge.tiles[1]);
            let mid = lerp(base_tile_pos(g, ta), base_tile_pos(g, tb), 0.5);
            if !on_screen(s, mid, 1.4 * S) {
                continue;
            }
            let Some(ka) = g.board.tile(ta).edges.iter().position(|&x| x == e) else { continue };
            let Some(kb) = g.board.tile(tb).edges.iter().position(|&x| x == e) else { continue };

            let lip_a = tile_edge_rim(g, ta, ka, r_hex);
            let mut lip_b = tile_edge_rim(g, tb, kb, r_hex);
            if dist(lip_a[0], lip_b[0]) > dist(lip_a[0], *lip_b.last().unwrap()) {
                lip_b.reverse();
            }

            let a_avg_y = lip_a.iter().map(|pt| pt.1).sum::<f32>() / lip_a.len() as f32;
            let b_avg_y = lip_b.iter().map(|pt| pt.1).sum::<f32>() / lip_b.len() as f32;
            let (top_lip, bot_lip) = if a_avg_y <= b_avg_y { (lip_a, lip_b) } else { (lip_b, lip_a) };
            let seed = crack_id.wrapping_mul(31) ^ (ei as u32).wrapping_mul(17) ^ e.0 as u32;
            segs.push(EdgeSeg { edge: e, top_lip, bot_lip, seed });
        }

        // Collect miter corner triangles for interior bend vertices where 2 cracked edges meet.
        let mut bend_tris: Vec<[(f32, f32); 3]> = Vec::new();
        let mut seen_bends: Vec<VertexId> = Vec::new();
        for seg in &segs {
            let Some(edge) = g.board.edges.get(seg.edge.index()) else { continue };
            for &v in &edge.vertices {
                if seen_bends.contains(&v) {
                    continue;
                }
                let incident_cracked = edges
                    .iter()
                    .filter(|&&ce| g.board.edges.get(ce.index()).is_some_and(|ed| ed.vertices.contains(&v)))
                    .count();
                if incident_cracked >= 2 {
                    seen_bends.push(v);
                    if let Some(vertex) = g.board.vertices.get(v.index()) {
                        let pts: Vec<(f32, f32)> = vertex
                            .tiles
                            .iter()
                            .filter_map(|&t| {
                                let ci = g.board.tile(t).vertices.iter().position(|&tv| tv == v)?;
                                Some(tile_cracked_corners(g, t, r_hex)[ci])
                            })
                            .collect();
                        if pts.len() == 3 {
                            bend_tris.push([pts[0], pts[1], pts[2]]);
                        }
                    }
                }
            }
        }

        // Pass 1: Continuous dark rocky abyssal chasm floor across all edges + mitered bend corners.
        for seg in &segs {
            let mut chasm_poly = seg.top_lip.clone();
            chasm_poly.extend(seg.bot_lip.iter().rev().copied());
            p = poly(p, &chasm_poly).fill_color(hex(0x11151d)).fill();
        }
        for tri in &bend_tris {
            p = poly(p, tri).fill_color(hex(0x11151d)).fill();
        }

        // Pass 2: Extruded 2.5D stratified rock cliff wall on the north/upper lip of every edge.
        let wall_frac = (0.46 * open_clamped.min(1.0)).clamp(0.18, 0.50);
        for seg in &segs {
            let n = seg.top_lip.len();
            let mut cliff_poly = seg.top_lip.clone();
            for i in (0..n).rev() {
                let d = lerp(seg.top_lip[i], seg.bot_lip[i], wall_frac);
                cliff_poly.push((d.0, d.1 + 0.025 * S * open_clamped.min(1.0)));
            }
            p = poly(p, &cliff_poly).fill_color(hex(cliff_col)).fill();

            let mut strata_poly = Vec::with_capacity(n * 2);
            for i in 0..n {
                strata_poly.push(lerp(seg.top_lip[i], seg.bot_lip[i], wall_frac * 0.52));
            }
            for i in (0..n).rev() {
                let d = lerp(seg.top_lip[i], seg.bot_lip[i], wall_frac);
                strata_poly.push((d.0, d.1 + 0.025 * S * open_clamped.min(1.0)));
            }
            p = poly(p, &strata_poly).fill_color(hex(cliff_dark)).fill();

            // Subtle vertical rock strata cracks on the cliff face.
            p = p
                .stroke_color(hexa(wall_lip, 0.72))
                .line_width((1.15 * px1).max(0.9))
                .begin_path();
            for i in 1..(n - 1) {
                let a = seg.top_lip[i];
                let b = lerp(seg.top_lip[i], seg.bot_lip[i], wall_frac);
                p = p.move_to(a.0, a.1).line_to(b.0, b.1);
            }
            p = p.stroke();
        }
        // Miter cliff cap on the upper corner of each bend so there is no gap between cliff walls.
        for tri in &bend_tris {
            let mut sorted = *tri;
            sorted.sort_by(|a, b| a.1.total_cmp(&b.1));
            let top = sorted[0];
            let mid_l = lerp(top, sorted[1], wall_frac);
            let mid_r = lerp(top, sorted[2], wall_frac);
            p = poly(p, &[top, mid_l, mid_r]).fill_color(hex(cliff_col)).fill();
        }

        // Pass 3: Subtle warm amber seismic fissure energy deep in the trench when freshly stomped.
        if open_clamped > 0.58 {
            let glow_a = ((open_clamped - 0.58) * 1.15).clamp(0.0, 0.48);
            for seg in &segs {
                let n = seg.top_lip.len();
                p = p
                    .stroke_color(hexa(0xffa928, glow_a))
                    .line_width((2.0 * px1).max(1.4))
                    .line_cap(LineCap::Round)
                    .line_join(LineJoin::Round)
                    .begin_path();
                for i in 0..n {
                    let c = lerp(seg.top_lip[i], seg.bot_lip[i], 0.66);
                    p = if i == 0 { p.move_to(c.0, c.1) } else { p.line_to(c.0, c.1) };
                }
                p = p.stroke();
            }
        }

        // Pass 4: Crisp dark-ink fractured rock rims + subtle angular stone splinters.
        let ink_w = (2.0 * px1).max(1.4);
        for seg in &segs {
            for lip in [&seg.top_lip, &seg.bot_lip] {
                p = p
                    .stroke_color(hex(palette::INK))
                    .line_width(ink_w)
                    .line_cap(LineCap::Round)
                    .line_join(LineJoin::Round)
                    .begin_path()
                    .move_to(lip[0].0, lip[0].1);
                for &pt in &lip[1..] {
                    p = p.line_to(pt.0, pt.1);
                }
                p = p.stroke();
            }
            // Tiny angular fractured stone chips along the fissure floor.
            for r_i in 0..2u32 {
                let idx = if r_i == 0 { 1 } else { 3 };
                let pt = lerp(seg.top_lip[idx], seg.bot_lip[idx], 0.72);
                let h = hash01(seg.seed ^ (r_i * 43 + 7));
                let sz = (0.028 + h * 0.018) * S * open_clamped.min(1.0);
                if sz > 1.0 * px1 {
                    p = poly(
                        p,
                        &[
                            (pt.0 - sz, pt.1 + sz * 0.3),
                            (pt.0 - sz * 0.2, pt.1 - sz * 0.8),
                            (pt.0 + sz, pt.1 - sz * 0.1),
                            (pt.0 + sz * 0.3, pt.1 + sz * 0.7),
                        ],
                    )
                    .fill_color(hex(cliff_dark))
                    .fill();
                }
            }
        }
    }
    p
}

/// The bottom layer, which changes only with the game and the camera: the
/// sea, the beach and every tile but those in `skip` (and roads in `skip_roads`).
pub fn draw_ground(s: &Scene, skip: &[TileId], skip_roads: &[EdgeId]) -> Painter {
    let g = s.game;
    let ((w, h), (pad_x, pad_y)) = (s.size, s.pad);
    let px1 = 1.0 / s.cam.scale; // one screen point in world units

    // The sea, brightest around the island (the world origin is its center).
    let theme = s.theme;
    let center = point(px(s.cam.x + pad_x), px(s.cam.y + pad_y));
    let sea = CanvasGradient::radial(center, px(0.0), center, px(w.max(h) * 0.9))
        .add_color_stop(percentage(0.0), hex(theme.sea_near))
        .add_color_stop(percentage(0.5), hex(theme.sea_mid))
        .add_color_stop(percentage(1.0), hex(theme.sea_far));
    let mut p = world(s, Painter::new().fill_style(sea).fill_rect(0.0, 0.0, w + 2.0 * pad_x, h + 2.0 * pad_y));
    let rings = g.board.tiles.iter().map(|t| t.q.abs().max(t.r.abs()).max((t.q + t.r).abs())).max().unwrap_or(2);
    p = waves(p, px1, rings as f32);

    // Shallows, coastal seafoam, 2.5D terracotta island cliff rim, sandy beach,
    // and one continuous lush meadow landmass (Northgard style — no heavy seams
    // chopping the island into separate board tiles).
    let visible: Vec<TileId> = g.board.tile_ids().filter(|&t| on_screen(s, tile_pos(g, t), 1.6 * S)).collect();
    let coast: Vec<TileId> = visible.iter().copied().filter(|&t| g.board.tile(t).neighbors.len() < 6).collect();
    // Bright turquoise shallow shelf.
    for &t in &coast {
        p = poly(p, &hex_points(tile_pos(g, t), S * 1.44)).fill_color(hexa(theme.shallows, 0.24)).fill();
    }
    // Crisp Tiny Swords stylized white seafoam ring around the coastline.
    for &t in &coast {
        let c = tile_pos(g, t);
        p = poly(p, &hex_points((c.0, c.1 + 0.08 * S), S * 1.25))
            .fill_color(hexa(0xf4fffd, 0.44))
            .fill();
    }
    for &t in &coast {
        let c = tile_pos(g, t);
        p = poly(p, &hex_points((c.0, c.1 + 0.08 * S), S * 1.22))
            .stroke_color(hexa(0xffffff, 0.74))
            .line_width(2.0 * px1)
            .line_join(LineJoin::Round)
            .stroke();
    }
    // Deep 2.5D extruded terracotta cliff base shifted downward so the entire
    // island rises cleanly out of the turquoise sea.
    let cliff_col = palette::mix(0x965a2c, 0x768fa0, theme.snow);
    let cliff_dark = palette::shade(cliff_col, 0.68);
    for &t in &coast {
        let c = tile_pos(g, t);
        p = poly(p, &hex_points((c.0, c.1 + 0.24 * S), S * 1.13))
            .fill_color(hex(cliff_dark))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(2.0 * px1)
            .line_join(LineJoin::Round)
            .stroke();
    }
    for &t in &coast {
        let c = tile_pos(g, t);
        p = poly(p, &hex_points((c.0, c.1 + 0.13 * S), S * 1.13))
            .fill_color(hex(cliff_col))
            .fill();
    }
    // Warm sunlit sandy shore rim.
    for &t in &coast {
        p = poly(p, &hex_points(tile_pos(g, t), S * 1.12))
            .fill_color(hex(theme.sand))
            .fill()
            .stroke_color(hexa(palette::INK, 0.50))
            .line_width(1.5 * px1)
            .line_join(LineJoin::Round)
            .stroke();
    }
    // Warm hex tile seam bed showing cleanly between adjacent tiles.
    for &t in &visible {
        p = poly(p, &hex_points(tile_pos(g, t), S * 1.04)).fill_color(hex(theme.seam)).fill();
    }
    let drawn_tiles: Vec<TileId> = visible.iter().copied().filter(|t| !skip.contains(t)).collect();
    // Pass 1: clipped painterly ground textures.
    for &t in &drawn_tiles {
        p = tile_ground(p, g, t, px1, theme);
    }
    // Pass 1b: deep 2.5D Stone Giant earth fractures carved between shifted tiles.
    p = draw_earth_cracks(p, s, px1);
    // Pass 2: static territory borders & chunky flagstone roads (strictly behind rocks, trees, buildings, units).
    // Rendered in 3 passes (ink foundation -> player-colored bed -> chunky flagstones) so
    // connected roads merge seamlessly at corners and junctions.
    p = draw_setup_home_islands(p, s, px1);
    p = draw_buildable_regions(p, s, px1);
    let visible_roads = g.roads.iter().enumerate().filter_map(|(i, road)| {
        let road = road.as_ref()?;
        let edge = EdgeId(i as u16);
        (!skip_roads.contains(&edge)).then_some((edge, palette::player_in(g, road.owner), road.hp))
    });
    p = draw_road_segments(p, s, visible_roads);
    // Pass 3: static unclipped 2.5D terrain props (stone quarry outcrops, iron ore
    // clusters, stumps, winter dead trees) — sorted north-to-south, 0 redraws/sec idle!
    let detail = S * s.cam.scale >= DETAIL_RADIUS;
    let mut static_tiles = drawn_tiles;
    static_tiles.sort_by(|&a, &b| tile_pos(g, a).1.total_cmp(&tile_pos(g, b).1));
    for &t in &static_tiles {
        p = tile_scenery_static(p, g, t, px1, detail, theme);
    }
    p.restore()
}

/// The middle layer: animated ocean clouds & foaming sea rocks, spells,
/// ground highlights/previews, and animated living nature (swaying trees,
/// grazing sheep, rustling bushes) — strictly above ground/borders/roads and
/// strictly below buildings & units.
#[cfg(test)]
pub fn draw_spells(s: &Scene) -> Painter {
    draw_spells_onto(Painter::new(), s)
}

fn draw_spells_onto(p: Painter, s: &Scene) -> Painter {
    let g = s.game;
    let px1 = 1.0 / s.cam.scale;
    let mut p = world(s, p);
    // Culled drifting ocean clouds, foaming sea rocks, wave glints & medieval caravel.
    p = ocean_ambience(p, s, px1);
    // Windfall cast: a wave of light rippling underneath the board, visible
    // only along the edges (seams) between adjacent tiles.
    for a in s.anims.iter().filter(|a| a.running(s.now)) {
        if matches!(a.kind, AnimKind::WindfallWave) {
            p = windfall_under_wave(p, g, a.t(s.now), px1);
        }
    }
    let seen = |t: TileId| t.index() < g.board.tiles.len() && on_screen(s, tile_pos(g, t), S);
    for t in jelly_tiles(s.anims).into_iter().filter(|&t| seen(t)) {
        let jelly = s.anims.iter().filter(|a| a.running(s.now)).find_map(|a| match a.kind {
            AnimKind::Jelly { tile, mood } if tile == t => Some((a.t(s.now), mood)),
            _ => None,
        });
        let rumble = s.anims.iter().filter(|a| a.running(s.now)).find_map(|a| match a.kind {
            AnimKind::TileRumble { tile, resource } if tile == t => Some((a.t(s.now), resource)),
            _ => None,
        });
        p = match (jelly, rumble) {
            (Some((k, mood)), _) => wobbling_tile(p, g, t, k, mood, px1, s.theme),
            (None, Some((k, resource))) => rumbling_tile(p, g, t, k, resource, px1, s.theme),
            (None, None) => tile_art(p, g, t, px1, true, s.theme),
        };
    }
    for tile in g.board.tiles.iter().filter(|tile| tile.is_productive() && tile.rich && g.structure_at(tile.id).is_none() && seen(tile.id)) {
        p = rich_tile_smoke(p, tile_pos(g, tile.id), tile.id.0 as u32, s.now, px1);
    }
    for (e, t) in spelled(g).filter(|&(_, t)| seen(t)) {
        p = enchanted_tile(p, g, e, t, s.now, px1);
    }
    // Ground-plane highlights, influence overlay, ward rings, structure rings & road previews
    // drawn strictly behind swaying trees, sheep, buildings, and units.
    p = draw_ground_highlights(p, s, px1);
    // Animated living 2.5D terrain props (swaying trees, grazing sheep, rustling bushes),
    // sorted north-to-south and strictly behind buildings & units.
    let anim_frame = (anim_secs(s.now) * AMBIENT_FPS).floor() as u32;
    let detail = S * s.cam.scale >= DETAIL_RADIUS;
    let skip_scenery = jelly_tiles(s.anims);
    let mut living_tiles: Vec<TileId> = g
        .board
        .tile_ids()
        .filter(|&t| !skip_scenery.contains(&t) && on_screen(s, tile_pos(g, t), 1.5 * S))
        .collect();
    living_tiles.sort_by(|&a, &b| tile_pos(g, a).1.total_cmp(&tile_pos(g, b).1));
    for &t in &living_tiles {
        p = tile_scenery_animated(p, g, t, detail, s.theme, anim_frame);
    }
    // Board-action contrast overlay (non-target tile darkening, bright saturated
    // color-coded tile & edge outlines with outer glow, and active-mode anchors)
    // rendered above terrain scenery and strictly below buildings, units, and HUD.
    p = draw_action_overlay(p, s, px1);
    // Subtle seasonal atmospheric particles (petals, autumn leaves, winter snowfall).
    p = draw_seasonal_atmosphere(p, g, s.theme, s.now, px1);
    p.restore()
}

/// Every tile under a spell.
fn spelled(g: &Game) -> impl Iterator<Item = (&Enchantment, TileId)> {
    g.enchantments.iter().map(|e| (e, e.tile))
}

/// Floating high-contrast combat preview ribbon rendered directly over a
/// target when awaiting 2-tap inline attack confirmation.
fn combat_preview_pill(p: Painter, at: (f32, f32), preview: &CombatPreview, px1: f32) -> Painter {
    let label = crate::rules::combat_preview_badge(preview);
    let y = at.1 - 0.52 * S;
    let w = (label.chars().count() as f32 * 8.2 + 24.0) * px1;
    let h = 26.0 * px1;
    let fill = if preview.eliminates_player.is_some() { 0x8f1814 } else { palette::DANGER };
    let p = art::shadow(p, 0.45, 8.0, 2.0);
    let p = art::small_ribbon_banner(p, (at.0, y), w, h, fill);
    let p = art::no_shadow(p);
    text_at(p, &label, (at.0, y - 0.5 * px1), 12.5 * px1, 0xffffff, 900, px1)
}

fn group_combat_preview_pill(p: Painter, at: (f32, f32), plan: &GroupAttackPlan, px1: f32) -> Painter {
    let label = if plan.kills {
        format!("{}× · -{} HP · KILL", plan.attackers, plan.total_damage)
    } else {
        format!("{}× · -{} HP ({}→{})", plan.attackers, plan.total_damage, plan.hp_before, plan.hp_after)
    };
    let y = at.1 - 0.52 * S;
    let w = (label.chars().count() as f32 * 8.2 + 24.0) * px1;
    let h = 26.0 * px1;
    let fill = if plan.eliminates_player.is_some() { 0x8f1814 } else { palette::DANGER };
    let p = art::shadow(p, 0.45, 8.0, 2.0);
    let p = art::small_ribbon_banner(p, (at.0, y), w, h, fill);
    let p = art::no_shadow(p);
    text_at(p, &label, (at.0, y - 0.5 * px1), 12.5 * px1, 0xffffff, 900, px1)
}

/// Floating warning ribbon over a warded tile when awaiting 2-tap ward move confirmation.
fn ward_confirm_pill(p: Painter, at: (f32, f32), px1: f32) -> Painter {
    let label = format!("Ward! -{} HP", balance::WARD_DAMAGE);
    let y = at.1 - 0.52 * S;
    let w = (label.chars().count() as f32 * 8.2 + 24.0) * px1;
    let h = 26.0 * px1;
    let p = art::shadow(p, 0.45, 8.0, 2.0);
    let p = art::small_ribbon_banner(p, (at.0, y), w, h, palette::DANGER);
    let p = art::no_shadow(p);
    text_at(p, &label, (at.0, y - 0.5 * px1), 12.5 * px1, 0xffffff, 900, px1)
}

/// All tiles inside `seat`'s Town (3-tile) and Castle (6-tile) territorial
/// influence zones during active play.
pub fn buildable_tiles(g: &Game, seat: PlayerId) -> Vec<TileId> {
    if !matches!(g.phase, Phase::Playing) || g.is_inactive_player(seat) {
        return Vec::new();
    }
    g.tile_building_zone(seat)
}

fn inward_normal(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = dx.hypot(dy);
    if len > 1e-6 { (-dy / len, dx / len) } else { (0.0, 0.0) }
}

/// Computes merged outer perimeter loops (including interior holes) for a set
/// of hex `tiles`, inset inward into the region by `inset` world units with
/// exact mitered corners. Because every hex-grid vertex has degree ≤ 3, every
/// boundary vertex has exactly one incoming and one outgoing directed edge.
pub fn region_perimeter_loops(g: &Game, tiles: &[TileId], inset: f32) -> Vec<Vec<(f32, f32)>> {
    if tiles.is_empty() {
        return Vec::new();
    }
    let mut in_region = vec![false; g.board.tiles.len()];
    for &t in tiles {
        if let Some(slot) = in_region.get_mut(t.index()) {
            *slot = true;
        }
    }
    let mut next: Vec<Option<VertexId>> = vec![None; g.board.vertices.len()];
    for &t in tiles {
        let tile = g.board.tile(t);
        for i in 0..6 {
            let e = g.board.edge(tile.edges[i]);
            let shared = e.tiles.iter().any(|&other| other != t && in_region[other.index()]);
            if !shared {
                let va = tile.vertices[i];
                let vb = tile.vertices[(i + 1) % 6];
                next[va.index()] = Some(vb);
            }
        }
    }
    let mut visited = vec![false; g.board.vertices.len()];
    let mut loops = Vec::new();
    for start in 0..next.len() {
        if visited[start] || next[start].is_none() {
            continue;
        }
        let mut verts = Vec::new();
        let mut cur = VertexId(start as u16);
        while !visited[cur.index()] {
            visited[cur.index()] = true;
            verts.push(cur);
            let Some(n) = next[cur.index()] else { break };
            cur = n;
        }
        let n = verts.len();
        if n < 3 {
            continue;
        }
        let raw: Vec<(f32, f32)> = verts.iter().map(|&v| vertex_pos(g, v)).collect();
        let mut pts = Vec::with_capacity(n);
        for i in 0..n {
            let prev = raw[(i + n - 1) % n];
            let curr = raw[i];
            let nxt = raw[(i + 1) % n];
            let (n1x, n1y) = inward_normal(prev, curr);
            let (n2x, n2y) = inward_normal(curr, nxt);
            let denom = (1.0 + n1x * n2x + n1y * n2y).max(0.25);
            let scale = inset / denom;
            pts.push((curr.0 + (n1x + n2x) * scale, curr.1 + (n1y + n2y) * scale));
        }
        loops.push(pts);
    }
    loops
}

/// Draws animated dashes of length `dash` repeating evenly around a closed
/// polygon loop `pts`, shifted smoothly forward by `offset`.
fn stroke_perimeter_stripes(
    mut p: Painter,
    pts: &[(f32, f32)],
    period: f32,
    dash: f32,
    offset: f32,
    color: Rgba,
    width: f32,
) -> Painter {
    let n = pts.len();
    if n < 3 || period <= 0.0 || dash <= 0.0 {
        return p;
    }
    let mut segs = Vec::with_capacity(n);
    let mut total = 0.0_f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let len = dist(a, b);
        segs.push((a, b, total, len));
        total += len;
    }
    if !total.is_finite() || total <= 1e-4 {
        return p;
    }
    let count = (total / period).round().max(1.0);
    if !count.is_finite() {
        return p;
    }
    let count = (count as usize).min(2048);
    let step = total / count as f32;
    let dash_len = dash.min(step * 0.65);
    let phase = offset.rem_euclid(step);

    let sample = |d: f32| -> (usize, (f32, f32)) {
        let d = d.rem_euclid(total);
        for (idx, &(a, b, start, len)) in segs.iter().enumerate() {
            if d <= start + len || idx + 1 == n {
                let t = if len > 1e-6 { ((d - start) / len).clamp(0.0, 1.0) } else { 0.0 };
                return (idx, lerp(a, b, t));
            }
        }
        (0, pts[0])
    };

    p = p.begin_path();
    for k in 0..count {
        let mut s0 = (k as f32 * step + phase).rem_euclid(total);
        if s0 >= total {
            s0 = 0.0;
        }
        let s1 = s0 + dash_len;
        let (mut seg_i, p0) = sample(s0);
        p = p.move_to(p0.0, p0.1);
        let mut cursor = s0;
        let mut remaining = dash_len;
        let mut iters = 0usize;
        while remaining > 1e-4 && iters < n + 2 {
            iters += 1;
            let (_, b, start, len) = segs[seg_i];
            let dist_to_end = ((start + len) - cursor).max(0.0);
            if remaining < dist_to_end - 1e-4 {
                let (_, end_pt) = sample(s1);
                p = p.line_to(end_pt.0, end_pt.1);
                break;
            }
            p = p.line_to(b.0, b.1);
            remaining -= dist_to_end;
            seg_i = (seg_i + 1) % n;
            cursor = segs[seg_i].2;
        }
    }
    p.stroke_color(color).line_width(width).line_cap(LineCap::Round).line_join(LineJoin::Round).stroke()
}

/// During `Phase::Setup` on [`MapShape::Isles`], outlines each player's locked
/// starting home island in their player color so everyone can immediately see
/// which island belongs to whom.
fn draw_setup_home_islands(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;
    if !matches!(g.phase, Phase::Setup { .. }) || g.home_islands.is_empty() {
        return p;
    }
    let offset = anim_secs(s.now) * 0.24 * S;
    for (idx, tiles) in g.home_islands.iter().enumerate() {
        if tiles.is_empty() {
            continue;
        }
        let owner = PlayerId(idx as u8);
        let loops = region_perimeter_loops(g, tiles, 0.025 * S);
        if loops.is_empty() {
            continue;
        }
        let is_mine = !s.spectating && owner == s.seat;
        let is_active = g.current == owner;
        let alpha = if is_mine && is_active {
            0.94
        } else if is_mine {
            0.66
        } else if is_active {
            0.55
        } else {
            0.34
        };
        let col = palette::player_in(g, owner);
        let stripe_col = if palette::ink_on(col) == palette::INK {
            palette::shade(col, 0.7)
        } else {
            palette::lighten(col, 0.58)
        };
        for pts in &loops {
            if !pts.iter().any(|&pt| on_screen(s, pt, S)) {
                continue;
            }
            p = poly(p, pts)
                .stroke_color(hexa(0x16181c, alpha * 0.72))
                .line_width((if is_mine { 6.2 } else { 4.8 }) * px1)
                .line_join(LineJoin::Round)
                .stroke();
            p = poly(p, pts)
                .stroke_color(hexa(col, alpha))
                .line_width((if is_mine { 3.9 } else { 2.8 }) * px1)
                .line_join(LineJoin::Round)
                .stroke();
            if is_mine {
                p = stroke_perimeter_stripes(
                    p,
                    pts,
                    0.44 * S,
                    0.18 * S,
                    if is_active { offset } else { 0.0 },
                    hexa(stripe_col, alpha * 0.74),
                    2.1 * px1,
                );
            }
        }
    }
    p
}

/// Outlines the outer perimeter of the local player's buildable tile regions in
/// their player color with a subtle animated marching stripe. Always visible
/// during play, dimmer off-turn and during targeting modes.
fn draw_buildable_regions(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    if s.spectating {
        return p;
    }
    let g = s.game;
    let computed_loops;
    let loops: &[Vec<(f32, f32)>] = match s.perimeter {
        Some(cached) => cached,
        None => {
            let tiles = buildable_tiles(g, s.seat);
            if tiles.is_empty() {
                return p;
            }
            computed_loops = region_perimeter_loops(g, &tiles, 0.025 * S);
            &computed_loops
        }
    };
    if loops.is_empty() {
        return p;
    }
    let active_turn = g.is_active(s.seat);
    let alpha = if !active_turn {
        0.38
    } else if !matches!(s.mode, Mode::Idle) {
        0.38
    } else {
        0.95
    };
    let col = palette::player_in(g, s.seat);
    // Lighten saturated player colors for the stripe; darken light cream so it stays legible.
    let stripe_col = if palette::ink_on(col) == palette::INK {
        palette::shade(col, 0.7)
    } else {
        palette::lighten(col, 0.58)
    };
    let offset = if active_turn { anim_secs(s.now) * 0.26 * S } else { 0.0 };
    // Sit right on the outer rim of the territory hexes so the region boundary
    // wraps cleanly outside inner Rich ("2×") / Shrine / action tile rings.
    for pts in loops {
        if !pts.iter().any(|&pt| on_screen(s, pt, S)) {
            continue;
        }
        p = poly(p, pts)
            .stroke_color(hexa(0x16181c, alpha * 0.72))
            .line_width(6.0 * px1)
            .line_join(LineJoin::Round)
            .stroke();
        p = poly(p, pts)
            .stroke_color(hexa(col, alpha))
            .line_width(3.8 * px1)
            .line_join(LineJoin::Round)
            .stroke();
        p = stroke_perimeter_stripes(
            p,
            pts,
            0.44 * S,
            0.18 * S,
            offset,
            hexa(stripe_col, alpha * 0.72),
            2.1 * px1,
        );
    }
    p
}

/// Draws the Territorial Influence Overlay (3-tile Town or 6-tile Castle zone)
/// when inspecting a settlement (`Inspect::Vertex`) or a tile (`Inspect::Tile`).
fn draw_influence_overlay(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;
    let overlay: Option<(u32, Vec<TileId>)> = match s.inspect {
        Some(Inspect::Vertex(v)) => g.building(v).filter(|b| b.kind.is_settlement()).map(|b| {
            let tiles = g.settlement_influence(v);
            (palette::player_in(g, b.owner), tiles)
        }),
        Some(Inspect::Tile(t)) => {
            let inf = g.influence_at(t, s.seat);
            let owner = inf
                .owner_tiers
                .iter()
                .find(|&&(p, _)| p == s.seat)
                .or_else(|| inf.owner_tiers.first())
                .map(|&(p, _)| p);
            owner.map(|o| {
                // Highlight the union of influence zones from `o`'s settlements touching/influencing `t`.
                let mut zone: Vec<TileId> = Vec::new();
                for (vi, b) in g.buildings.iter().enumerate() {
                    if let Some(b) = b
                        && b.owner == o
                        && b.kind.is_settlement()
                    {
                        let v_tiles = g.settlement_influence(VertexId(vi as u16));
                        if v_tiles.contains(&t) {
                            zone.extend(v_tiles);
                        }
                    }
                }
                zone.sort();
                zone.dedup();
                (palette::player_in(g, o), zone)
            })
        }
        _ => None,
    };
    if let Some((color, tiles)) = overlay {
        for t in tiles {
            let c = tile_pos(g, t);
            if !on_screen(s, c, S) {
                continue;
            }
            let hex_pts = hex_points(c, S * 0.92);
            p = poly(p, &hex_pts)
                .fill_color(hexa(color, 0.16))
                .fill()
                .stroke_color(hexa(color, 0.78))
                .line_width(3.0 * px1)
                .stroke();
            p = poly(p, &hex_points(c, S * 0.85))
                .stroke_color(hexa(0xffffff, 0.45))
                .line_width(1.2 * px1)
                .stroke();
        }
    }
    p
}

/// Ground-plane overlays (production ring borders, influence highlights, tile/edge
/// options, ward zones, structure rings, road build animation) rendered strictly
/// behind living trees, sheep, buildings, and units.
fn draw_ground_highlights(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;

    // Production Ring hex borders.
    for tile in g.board.tile_ids() {
        let Some(owner) = g.ring_owner(tile) else {
            continue;
        };
        let c = tile_pos(g, tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let col = palette::player_in(g, owner);
        p = poly(p, &hex_points(c, S * 0.91))
            .stroke_color(hexa(palette::GOLD, 0.85))
            .line_width(3.2 * px1)
            .stroke();
        p = poly(p, &hex_points(c, S * 0.84))
            .stroke_color(hexa(col, 0.55))
            .line_width(1.8 * px1)
            .stroke();
    }

    // Territorial Influence Overlay when inspecting a settlement or tile.
    p = draw_influence_overlay(p, s, px1);

    // Tile outline for the inspected tile (all action target highlights live in
    // `draw_action_overlay` above terrain scenery and non-target darkening).
    if let Some(Inspect::Tile(t)) = s.inspect {
        let outline = hex_points(tile_pos(g, t), S * 1.14);
        if let Some(actor) = s.spectator_actor {
            p = poly(p, &outline).stroke_color(hex(palette::player_in(g, actor))).line_width(6.0 * px1).stroke();
        }
        p = poly(p, &outline).stroke_color(hex(0xffffff)).line_width(3.0 * px1).stroke();
    }

    // Drowned Ground: Undead Barrow/Bonekeep territory tinted sea-slate (faded during Summer Dried Mist).
    let dried_mist = g.is_dried_mist();
    for t in g.board.tile_ids() {
        if g.drowned_ground_owner(t).is_none() {
            continue;
        }
        let c = tile_pos(g, t);
        if !on_screen(s, c, S) {
            continue;
        }
        let ring = hex_points(c, S * 0.96);
        let fill_alpha = if dried_mist { 0.08 } else { 0.19 };
        let rim_alpha = if dried_mist { 0.16 } else { 0.34 };
        p = poly(p, &ring).fill_color(hexa(0x164e63, fill_alpha)).fill();
        p = poly(p, &ring).stroke_color(hexa(0x2dd4bf, rim_alpha)).line_width(1.6 * px1).stroke();
    }

    // Temporarily Diseased tiles (from uncleared Fallen Bones): sickly olive-green haze & spores.
    let disease_t = (s.now * 0.001) as f32;
    for dt in &g.diseased_tiles {
        let c = tile_pos(g, dt.tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let ring = hex_points(c, S * 0.96);
        let pulse = 0.5 + 0.5 * (disease_t * 2.4 + dt.tile.0 as f32 * 0.7).sin();
        p = poly(p, &ring).fill_color(hexa(0x4d7c0f, 0.24 + 0.08 * pulse)).fill();
        p = poly(p, &ring).stroke_color(hexa(0xa3e635, 0.55 + 0.20 * pulse)).line_width(2.0 * px1).stroke();
        p = rising_motes(p, c, disease_t, dt.tile.0 as u32 * 13 + 7, 0xbef264);
    }

    // Selected Necromancer's auto-pull & bone-raise aura radius (1 tile).
    let aura_necro_tile = match s.mode {
        Mode::Unit(uid) | Mode::MageSpell(uid, _) | Mode::ConfirmWardMove(uid, _) => g
            .unit(uid)
            .filter(|n| n.owner == s.seat && n.kind == UnitKind::Necromancer)
            .map(|n| n.tile),
        Mode::TileUnits(t, filter)
        | Mode::ConfirmGroupAttack(t, filter, _)
        | Mode::ConfirmGroupWardMove(t, filter, _) => {
            tile_warband_necro(g, s.seat, t, filter).map(|_| t)
        }
        _ => None,
    };
    if let Some(nt) = aura_necro_tile {
        let radius = g.necro_pull_radius();
        for t in g.board.tile_ids() {
            if g.board.tile_hex_distance(nt, t) <= radius {
                let c = tile_pos(g, t);
                if !on_screen(s, c, S) {
                    continue;
                }
                let ring = hex_points(c, S * 0.92);
                p = poly(p, &ring).stroke_color(hexa(0x5ef2d6, 0.55)).line_width(2.2 * px1).stroke();
            }
        }
    }

    // Each ward's reach: single-tile for Hex Ward, 7-tile zone for Ward / Fog-Shroud.
    for e in g.enchantments.iter().filter(|e| e.spell.is_ward()) {
        let (_, deep, glow) = art::spell_colors(e.spell);
        let zone: Vec<TileId> = if e.spell.is_area_ward() {
            std::iter::once(e.tile).chain(g.board.tile(e.tile).neighbors.iter().copied()).collect()
        } else {
            vec![e.tile]
        };
        for t in zone {
            let c = tile_pos(g, t);
            if !on_screen(s, c, S) {
                continue;
            }
            let ring = hex_points(c, S * 0.93);
            p = poly(p, &ring).fill_color(hexa(glow, 0.12)).fill();
            p = poly(p, &ring).stroke_color(hexa(deep, 0.75)).line_width(2.5 * px1).stroke();
        }
    }

    // Structure ownership & capture ground rings.
    for st in &g.structures {
        let c = tile_pos(g, st.tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let holder = g.structure_holder(st.tile);
        let capturer = g.structure_capturer(st.tile);
        if let Some(owner) = holder {
            p = poly(p, &hex_points(c, S * 0.9))
                .stroke_color(hex(palette::player_in(g, owner)))
                .line_width(3.0 * px1)
                .stroke();
        }
        if let Some(cap) = capturer {
            let cap_col = palette::player_in(g, cap);
            let pulse = 0.55 + 0.45 * (anim_secs(s.now) * 4.5 + st.tile.0 as f32).sin().abs();
            let ring_scale = if holder.is_some() { 0.80 } else { 0.88 };
            p = poly(p, &hex_points(c, S * ring_scale))
                .stroke_color(hexa(cap_col, 0.45 + 0.45 * pulse))
                .line_width(2.5 * px1)
                .stroke();
        }
    }

    // Magic flash racing around a newly completed ring.
    for a in s.anims.iter().filter(|a| a.running(s.now)) {
        if let AnimKind::RingComplete { tile, castle_corner, color } = a.kind {
            p = ring_flash_under(p, g, tile, castle_corner, color, a.t(s.now), px1);
        }
    }

    // Animated road-build sweep, plus finished roads still held out of `ground`
    // while other animations/FX finish (same handoff pattern as `jelly_tiles`).
    let mut finished_roads: Vec<(EdgeId, u32, u32)> = Vec::new();
    for edge in road_build_edges(s.anims) {
        let running = s.anims.iter().rev().find_map(|a| match a.kind {
            AnimKind::RoadBuild { edge: e, from_vertex, color } if e == edge && a.running(s.now) => {
                Some((from_vertex, color, a.t(s.now)))
            }
            _ => None,
        });
        if let Some((from_vertex, color, t)) = running {
            p = road_build_anim(p, g, edge, from_vertex, color, t, px1);
        } else if s.anims.iter().any(|a| {
            s.now >= a.end() && matches!(a.kind, AnimKind::RoadBuild { edge: e, .. } if e == edge)
        }) && let Some(road) = g.roads.get(edge.index()).and_then(Option::as_ref)
        {
            finished_roads.push((edge, palette::player_in(g, road.owner), road.hp));
        }
    }
    if !finished_roads.is_empty() {
        p = draw_road_segments(p, s, finished_roads);
    }
    if let Some(Inspect::Edge(e)) = s.inspect {
        let at = edge_mid(g, e);
        if let Some(actor) = s.spectator_actor {
            p = circle(p, at, 0.26 * S + 3.0 * px1)
                .stroke_color(hex(palette::player_in(g, actor)))
                .line_width(4.5 * px1)
                .stroke();
        }
        p = draw_selection_corners(p, at, 0.68 * S, 0.68 * S, 0.28 * S, s.now);
    }
    p
}

/// Unified board-action contrast layer drawn in `draw_spells` after terrain scenery
/// and strictly below `draw_pieces` (buildings, units, selection brackets, HP bars) and HUD:
/// - Darkens all non-target tiles by ~30% using a single batched neutral black overlay.
/// - Preserves full brightness, saturation, and original terrain textures on target & origin tiles.
/// - Frames every tile target with a ~2× bright saturated color-coded outline, dark contrast
///   casing, and subtle outer glow (gold move, red attack/ward, purple spell, teal repair,
///   blue recruit) with zero surface tint.
/// - Renders edge targets (roads, attacks, repairs, spells) and active-mode origin anchors
///   crisp above darkening.
fn draw_action_overlay(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;

    if let Some(ah) = s.action_highlight
        && ah.strength > 1e-4
    {
        let k = ah.strength.clamp(0.0, 1.0);
        let targets = &ah.targets;

        // Pass 1: Neutral black ~30% darkening overlay over all non-target tiles.
        // Batched into a single path so adjacent darkened hexes merge seamlessly with
        // zero alpha double-blending and never intrude onto bright target terrain.
        let mut any_dark = false;
        let mut dark_path = p.begin_path();
        for t in g.board.tile_ids() {
            if targets.bright_tiles.binary_search(&t).is_ok() {
                continue;
            }
            let c = tile_pos(g, t);
            if !on_screen(s, c, S * 1.1) {
                continue;
            }
            let pts = hex_points(c, S * 1.005);
            dark_path = dark_path.move_to(pts[0].0, pts[0].1);
            for &(x, y) in &pts[1..] {
                dark_path = dark_path.line_to(x, y);
            }
            dark_path = dark_path.close_path();
            any_dark = true;
        }
        p = if any_dark {
            dark_path.fill_color(hexa(0x000000, ACTION_NON_TARGET_DIM_ALPHA * k)).fill()
        } else {
            dark_path
        };

        // Pass 2: Bright, saturated ~2× color-coded tile outlines with subtle outer glow
        // and crisp contrast casing (zero surface fill tint), ordered so urgent targets
        // (Attack, Repair, Spell) paint cleanly over Move along shared hex edges.
        let base_stroke_w = (ACTION_OUTLINE_WIDTH_PX * px1).min(0.20 * S);
        let casing_pad = (2.6 * px1).min(0.06 * S);
        let confirm_gold = action_style(OptKind::Move);
        for kind in ACTION_KIND_PAINT_ORDER {
            let visible: Vec<((f32, f32), bool)> = targets
                .tile_outlines
                .iter()
                .filter(|h| h.kind == kind && h.tile.index() < g.board.tiles.len())
                .map(|h| (tile_pos(g, h.tile), h.confirming))
                .filter(|&(c, _)| on_screen(s, c, S * 1.15))
                .collect();
            if visible.is_empty() {
                continue;
            }
            let style = action_style(kind);

            // 2a. Subtle colored outer glow radiating behind the border rim.
            p = p.shadow(hexa(style.glow, 0.62 * k), px(10.0), point(px(0.0), px(0.0)));
            for &(c, confirming) in &visible {
                let sw = if confirming { (base_stroke_w * 1.15).min(0.23 * S) } else { base_stroke_w };
                p = poly(p, &hex_points(c, S * 0.915))
                    .stroke_color(hexa(style.outline, 0.34 * k))
                    .line_width(sw * 0.85)
                    .line_join(LineJoin::Round)
                    .stroke();
            }
            p = art::no_shadow(p);

            // 2b. Crisp dark contrast casing for unambiguous readability across Food,
            // Clay/Iron, and snowy Winter terrain.
            for &(c, confirming) in &visible {
                let sw = if confirming { (base_stroke_w * 1.15).min(0.23 * S) } else { base_stroke_w };
                p = poly(p, &hex_points(c, S * 0.89))
                    .stroke_color(hexa(style.casing, 0.78 * k))
                    .line_width(sw + casing_pad)
                    .line_join(LineJoin::Round)
                    .stroke();
            }

            // 2c. Primary bright, saturated colored outline (~2× legacy thickness).
            for &(c, confirming) in &visible {
                let sw = if confirming { (base_stroke_w * 1.15).min(0.23 * S) } else { base_stroke_w };
                p = poly(p, &hex_points(c, S * 0.89))
                    .stroke_color(hexa(style.outline, k))
                    .line_width(sw)
                    .line_join(LineJoin::Round)
                    .stroke();
            }

            // 2d. Sunlit core gleam along the rim.
            for &(c, confirming) in &visible {
                let sw = if confirming { (base_stroke_w * 1.15).min(0.23 * S) } else { base_stroke_w };
                p = poly(p, &hex_points(c, S * 0.89))
                    .stroke_color(hexa(style.highlight, 0.52 * k))
                    .line_width(sw * 0.28)
                    .line_join(LineJoin::Round)
                    .stroke();
            }

            // 2e. Outer crisp gold confirmation ring for armed 2-tap targets.
            for &(c, confirming) in &visible {
                if !confirming {
                    continue;
                }
                let rim_w = (3.2 * px1).min(0.08 * S);
                p = poly(p, &hex_points(c, S * 0.955))
                    .stroke_color(hexa(confirm_gold.casing, 0.80 * k))
                    .line_width(rim_w + (2.0 * px1).min(0.045 * S))
                    .line_join(LineJoin::Round)
                    .stroke();
                p = poly(p, &hex_points(c, S * 0.955))
                    .stroke_color(hexa(confirm_gold.outline, k))
                    .line_width(rim_w)
                    .line_join(LineJoin::Round)
                    .stroke();
            }
        }

        // Pass 3: Glowing, contrast-cased colored edge targets (road build/setup,
        // road attack/repair, and mage spells targeting roads).
        let edge_casing_pad = (3.0 * px1).min(0.055 * S);
        for kind in ACTION_KIND_PAINT_ORDER {
            let visible: Vec<((f32, f32), (f32, f32), bool)> = targets
                .edge_outlines
                .iter()
                .filter(|h| h.kind == kind && h.edge.index() < g.board.edges.len())
                .filter_map(|h| {
                    let (a, b) = edge_ends(g, h.edge);
                    let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                    on_screen(s, mid, 0.7 * S)
                        .then_some((lerp(a, b, 0.18), lerp(a, b, 0.82), h.confirming))
                })
                .collect();
            if visible.is_empty() {
                continue;
            }
            let style = action_style(kind);

            p = p.shadow(hexa(style.glow, 0.65 * k), px(10.0), point(px(0.0), px(0.0)));
            for &(a, b, confirming) in &visible {
                let w = if confirming { 0.18 * S } else { 0.135 * S };
                p = p
                    .begin_path()
                    .move_to(a.0, a.1)
                    .line_to(b.0, b.1)
                    .stroke_color(hexa(style.outline, 0.36 * k))
                    .line_width(w * 0.9)
                    .line_cap(LineCap::Round)
                    .stroke();
            }
            p = art::no_shadow(p);

            for &(a, b, confirming) in &visible {
                let w = if confirming { 0.18 * S } else { 0.135 * S };
                p = p
                    .begin_path()
                    .move_to(a.0, a.1)
                    .line_to(b.0, b.1)
                    .stroke_color(hexa(style.casing, 0.82 * k))
                    .line_width(w + edge_casing_pad)
                    .line_cap(LineCap::Round)
                    .stroke();
            }

            for &(a, b, confirming) in &visible {
                let w = if confirming { 0.18 * S } else { 0.135 * S };
                p = p
                    .begin_path()
                    .move_to(a.0, a.1)
                    .line_to(b.0, b.1)
                    .stroke_color(hexa(style.outline, k))
                    .line_width(w)
                    .line_cap(LineCap::Round)
                    .stroke();
            }

            for &(a, b, confirming) in &visible {
                let w = if confirming { 0.18 * S } else { 0.135 * S };
                let core = if confirming { confirm_gold.outline } else { style.highlight };
                p = p
                    .begin_path()
                    .move_to(a.0, a.1)
                    .line_to(b.0, b.1)
                    .stroke_color(hexa(core, if confirming { 0.95 * k } else { 0.72 * k }))
                    .line_width(w * 0.34)
                    .line_cap(LineCap::Round)
                    .stroke();
            }
        }
    }

    // Pass 4: Active-mode origin anchors rendered crisp above non-target darkening.
    if let Mode::Cast(_, Some(t)) = s.mode {
        let style = action_style(OptKind::Spell);
        let outline = hex_points(tile_pos(g, t), S * 1.14);
        p = poly(p, &outline).stroke_color(hex(style.outline)).line_width(5.0 * px1).stroke();
        p = poly(p, &outline).stroke_color(hex(0xffffff)).line_width(2.2 * px1).stroke();
    }

    if let Mode::Unit(uid) | Mode::ConfirmAttack(uid, _) | Mode::ConfirmWardMove(uid, _) = s.mode
        && let Some(origin) = g.unit(uid).and_then(|u| u.move_anchor.map(|a| a.origin))
    {
        let c = tile_pos(g, origin);
        if on_screen(s, c, S) {
            p = poly(p, &hex_points(c, S * 0.72))
                .stroke_color(hexa(0xffffff, 0.85))
                .line_width(2.4 * px1)
                .stroke();
        }
    }

    if let Mode::TileUnits(t, _) | Mode::ConfirmGroupAttack(t, _, _) | Mode::ConfirmGroupWardMove(t, _, _) = s.mode {
        let outline = hex_points(tile_pos(g, t), S * 1.14);
        p = poly(p, &outline).stroke_color(hex(palette::GOLD)).line_width(5.0 * px1).stroke();
        p = poly(p, &outline).stroke_color(hex(0xffffff)).line_width(2.2 * px1).stroke();
    }

    p
}

/// Big chunky Tiny Swords 4-corner selection brackets framing `center` with a subtle pulse.
fn draw_selection_corners(p: Painter, center: (f32, f32), w: f32, h: f32, corner_h: f32, now: f64) -> Painter {
    let pulse = if now > 0.0 { 1.0 + 0.04 * (anim_secs(now) * 4.5).sin() } else { 1.0 };
    sprites::draw_selection_box(p, center, w * pulse, h * pulse, corner_h)
}

/// Bottom-right anchor for an unselected movable unit's boot-only indicator.
/// Matches the exact boot center inside [`movement_badge_pos`] so selecting the
/// unit expands the badge rightward to reveal the MP number without moving the boot.
fn movement_boot_pos(at: (f32, f32), ur: f32) -> (f32, f32) {
    (at.0 + 1.06 * ur, at.1 + 1.22 * ur)
}

/// Bottom-right anchor for the selected unit's compact movement badge,
/// slightly overlapping the bottom-right selection bracket while clearing the HP bar.
fn movement_badge_pos(at: (f32, f32), ur: f32) -> (f32, f32) {
    (at.0 + 1.34 * ur, at.1 + 1.22 * ur)
}

/// The top layer: badges, buildings, animated units/bandits/mines, and combat
/// overlays — lightweight and fast to repaint at ~7 FPS idle / 60 FPS active.
#[cfg(test)]
pub fn draw_pieces(s: &Scene) -> Painter {
    draw_pieces_onto(Painter::new(), s)
}

fn draw_pieces_onto(p: Painter, s: &Scene) -> Painter {
    let g = s.game;
    let px1 = 1.0 / s.cam.scale;
    let mut p = world(s, p);

    let skip_scenery = jelly_tiles(s.anims);
    for t in g.board.tile_ids().filter(|&t| !skip_scenery.contains(&t) && on_screen(s, tile_pos(g, t), 1.4 * S)) {
        p = tile_overlay(p, g, t, px1);
    }
    // Production Ring "+1" crests & Spell seals above scenery.
    for tile in g.board.tile_ids() {
        if g.ring_owner(tile).is_none() {
            continue;
        }
        let c = tile_pos(g, tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let crest = (c.0 - 0.52 * S, c.1 - 0.46 * S);
        p = circle(p, crest, 0.14 * S)
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke_color(hex(0x6e470c))
            .line_width(1.4 * px1)
            .stroke();
        p = text_at(p, "+1", (crest.0, crest.1 + 0.01 * S), 0.14 * S, palette::INK, 900, px1);
    }
    for (e, t) in spelled(g).filter(|&(_, t)| on_screen(s, tile_pos(g, t), 1.4 * S)) {
        p = spell_seal(p, g, e, t, px1);
    }

    // Selection & target circles that belong directly behind buildings/units.
    let confirm_target_ring = match s.mode {
        Mode::ConfirmAttack(_, target) | Mode::ConfirmGroupAttack(_, _, target) => {
            target_world_pos(g, target).map(|at| {
                let r = match target {
                    Target::Road(_) => 0.26 * S,
                    Target::TileBuilding(_) | Target::SpiderWeb(_) => 0.34 * S,
                    _ => 0.38 * S,
                };
                (at, r)
            })
        }
        _ => None,
    };
    if let Some((at, r)) = confirm_target_ring {
        p = circle(p, at, r + 2.0 * px1).stroke_color(hex(palette::GOLD)).line_width(3.0 * px1).stroke();
        p = circle(p, at, r).stroke_color(hex(palette::DANGER)).line_width(2.5 * px1).stroke();
    }
    if let Some(Inspect::Vertex(v)) = s.inspect {
        let at = vertex_pos(g, v);
        let (center, w, h, ch) = match g.building(v).map(|b| b.kind) {
            Some(BuildingKind::City) => ((at.0, at.1 - 0.12 * S), 0.86 * S, 0.80 * S, 0.25 * S),
            Some(BuildingKind::Town) => ((at.0, at.1 - 0.05 * S), 0.68 * S, 0.64 * S, 0.22 * S),
            Some(BuildingKind::Outpost) => ((at.0, at.1 - 0.04 * S), 0.62 * S, 0.58 * S, 0.21 * S),
            None => (at, 0.52 * S, 0.52 * S, 0.20 * S),
        };
        if let Some(actor) = s.spectator_actor {
            p = circle(p, at, 0.4 * S + 3.0 * px1)
                .stroke_color(hex(palette::player_in(g, actor)))
                .line_width(4.5 * px1)
                .stroke();
        }
        p = draw_selection_corners(p, center, w, h, ch, s.now);
    }
    // Glowing, contrast-cased rings around targeted existing buildings (behind the
    // building sprite so they never cut across roofs or battlements; zero fill tint).
    if let Some(ah) = s.action_highlight
        && ah.strength > 1e-4
    {
        let k = ah.strength.clamp(0.0, 1.0);
        let confirm_gold = action_style(OptKind::Move);
        let casing_pad = (2.6 * px1).min(0.055 * S);
        let r = 0.35 * S;
        for kind in ACTION_KIND_PAINT_ORDER {
            let visible: Vec<((f32, f32), bool)> = ah
                .targets
                .vertex_outlines
                .iter()
                .filter(|h| {
                    h.kind == kind && h.vertex.index() < g.board.vertices.len() && g.building(h.vertex).is_some()
                })
                .map(|h| (vertex_pos(g, h.vertex), h.confirming))
                .filter(|&(at, _)| on_screen(s, at, 0.65 * S))
                .collect();
            if visible.is_empty() {
                continue;
            }
            let style = action_style(kind);

            p = p.shadow(hexa(style.glow, 0.62 * k), px(10.0), point(px(0.0), px(0.0)));
            for &(at, confirming) in &visible {
                let sw = (if confirming { 6.6 } else { 5.4 } * px1).min(0.15 * S);
                p = circle(p, at, r + 0.015 * S)
                    .stroke_color(hexa(style.outline, 0.36 * k))
                    .line_width(sw * 0.85)
                    .stroke();
            }
            p = art::no_shadow(p);

            for &(at, confirming) in &visible {
                let sw = (if confirming { 6.6 } else { 5.4 } * px1).min(0.15 * S);
                p = circle(p, at, r)
                    .stroke_color(hexa(style.casing, 0.80 * k))
                    .line_width(sw + casing_pad)
                    .stroke();
            }

            for &(at, confirming) in &visible {
                let sw = (if confirming { 6.6 } else { 5.4 } * px1).min(0.15 * S);
                p = circle(p, at, r)
                    .stroke_color(hexa(style.outline, k))
                    .line_width(sw)
                    .stroke();
            }

            for &(at, confirming) in &visible {
                let sw = (if confirming { 6.6 } else { 5.4 } * px1).min(0.15 * S);
                p = circle(p, at, r)
                    .stroke_color(hexa(style.highlight, 0.55 * k))
                    .line_width(sw * 0.28)
                    .stroke();
            }

            for &(at, confirming) in &visible {
                if !confirming {
                    continue;
                }
                let rim_w = (3.0 * px1).min(0.075 * S);
                p = circle(p, at, r + 0.065 * S)
                    .stroke_color(hexa(confirm_gold.casing, 0.80 * k))
                    .line_width(rim_w + (2.0 * px1).min(0.045 * S))
                    .stroke();
                p = circle(p, at, r + 0.065 * S)
                    .stroke_color(hexa(confirm_gold.outline, k))
                    .line_width(rim_w)
                    .stroke();
            }
        }
    }

    // Structures: sorted back-to-front by Y for natural 2.5D depth.
    let fx_frame = if s.now > 0.0 { (anim_secs(s.now) * AMBIENT_FPS).floor() as u32 } else { 0 };
    let u = (0.235 * S).max(7.2 * px1);
    let mut sorted_structures: Vec<_> = g.structures.iter().collect();
    sorted_structures.sort_by(|a, b| structure_pos(g, a.tile).1.total_cmp(&structure_pos(g, b.tile).1));
    for st in sorted_structures {
        let c = tile_pos(g, st.tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let holder = g.structure_holder(st.tile);
        let capturer = g.structure_capturer(st.tile);
        let mark = match holder {
            Some(owner) => palette::player_in(g, owner),
            None if g.robber_at(st.tile).is_some() => 0x2b2b2e,
            None => palette::GOLD,
        };
        let at = structure_pos(g, st.tile);
        let st_line = 0.08 * u;
        p = match st.kind {
            StructureKind::Shrine => {
                let mut p = art::shrine(p, at, u, mark, st_line);
                // Living Tiny Swords brazier flame + warm flicker halo when not seized by a bandit.
                if g.robber_at(st.tile).is_none() {
                    let flick = 0.5 + 0.5 * (anim_secs(s.now) * (1000.0 / 210.0) + st.tile.0 as f32 * 1.7).sin();
                    p = circle(p, (at.0, at.1 - 0.08 * u), u * (0.42 + 0.14 * flick))
                        .fill_color(hexa(mark, 0.16 + 0.12 * flick))
                        .fill();
                    p = sprites::draw_grounded_frame(
                        p,
                        sprites::FX_FIRE1,
                        (at.0, at.1 + 0.34 * u),
                        0.92 * u,
                        fx_frame + st.tile.0 as u32 * 3,
                    );
                }
                p
            }
            StructureKind::Mine => art::mine(p, at, u, mark, st_line),
            StructureKind::LumberMill => art::lumber_mill(p, at, u, mark, st_line),
        };
        if let Some(cap) = capturer {
            let cap_col = palette::player_in(g, cap);
            let by = at.1 - 1.2 * u;
            let bw = 68.0 * px1;
            p = art::small_ribbon_banner(p, (at.0, by), bw, 16.0 * px1, cap_col);
            p = text_at(p, "CAPTURING", (at.0, by - 0.3 * px1), 8.2 * px1, palette::ink_on(cap_col), 900, px1);
        }
    }

    // Specialist tile buildings (Market, Armory, Archery Range, Arcanum, Siegeworks),
    // world-scaled & sorted back-to-front by Y.
    let tb_u = (0.235 * S).max(7.2 * px1);
    let mut sorted_tbs: Vec<(TileId, _)> = g
        .tile_buildings
        .iter()
        .enumerate()
        .filter_map(|(i, tb)| tb.as_ref().map(|tb| (TileId(i as u16), tb)))
        .collect();
    sorted_tbs.sort_by(|(a, _), (b, _)| tile_building_pos(g, *a).1.total_cmp(&tile_building_pos(g, *b).1));
    for (tile, tb) in sorted_tbs {
        let c = tile_pos(g, tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let at = tile_building_pos(g, tile);
        let active = tb.inactive.is_none();
        p = p.save().global_alpha(if active { 1.0 } else { 0.6 });
        let tb_line = 0.085 * tb_u;
        p = art::tile_building(p, at, tb.kind, palette::player_in(g, tb.owner), active, tb_u, tb_line);
        if s.theme.snow > 0.02 {
            p = art::tile_building_snow(p, at, tb.kind, tb_u, tb_line, s.theme.snow);
        }
        p = p.restore();
        if let Some(reason) = tb.inactive {
            let (badge_txt, badge_bg) = match reason {
                InactiveReason::NoInfluence => ("No Infl.", 0x5c574d),
                InactiveReason::Unfunded => ("Unfunded", palette::WARM),
                InactiveReason::Paused if tb.resume_pending => ("Resuming", 0x3b6ea5),
                InactiveReason::Paused => ("Paused", 0x5c574d),
            };
            let by = at.1 - 1.3 * tb_u;
            let bw = (badge_txt.chars().count() as f32 * 6.5 + 12.0) * px1;
            p = art::rrect(p, (at.0, by), bw, 16.0 * px1, 8.0 * px1)
                .fill_color(hex(badge_bg))
                .fill()
                .stroke_color(hex(0xffffff))
                .line_width(1.2 * px1)
                .stroke();
            p = text_at(p, badge_txt, (at.0, by + 0.4 * px1), 9.5 * px1, 0xffffff, 800, px1);
        }
        if tb.hp < tb.kind.max_hp() {
            // Crackling Tiny Swords siege fire on damaged tile buildings.
            p = sprites::draw_grounded_frame(
                p,
                sprites::FX_FIRE1,
                (at.0 + 0.42 * tb_u, at.1 - 0.15 * tb_u),
                0.85 * tb_u,
                fx_frame + tile.0 as u32 * 5,
            );
            p = art::hp_bar(p, (at.0, at.1 + 1.2 * tb_u), tb.hp, tb.kind.max_hp(), 0.32 * S, 0.065 * S);
        }
    }

    // Corner settlements (sorted back-to-front by Y; skip any vertex currently dropping in via `BuildDrop`).
    let bu = 0.165 * S;
    let mut sorted_buildings: Vec<(usize, VertexId, _)> = g
        .buildings
        .iter()
        .enumerate()
        .filter_map(|(i, b)| b.as_ref().map(|b| (i, VertexId(i as u16), b)))
        .collect();
    sorted_buildings.sort_by(|(_, a, _), (_, b, _)| vertex_pos(g, *a).1.total_cmp(&vertex_pos(g, *b).1));
    for (_i, v, b) in sorted_buildings {
        if s.anims.iter().any(|a| a.running(s.now) && matches!(a.kind, AnimKind::BuildDrop { vertex, .. } if vertex == v)) {
            continue;
        }
        let at = vertex_pos(g, v);
        if !on_screen(s, at, 0.9 * S) {
            continue;
        }
        let b_line = 0.115 * bu;
        p = art::building_for(p, at, b.kind, g.faction_of(b.owner), palette::player_in(g, b.owner), bu, b_line);
        if s.theme.snow > 0.02 {
            p = art::building_snow(p, at, b.kind, bu, b_line, s.theme.snow);
        }
        let max_hp = g.building_max_hp(v);
        if b.hp < max_hp {
            // Crackling siege flames on damaged settlements (extra flame if badly hurt).
            p = sprites::draw_grounded_frame(
                p,
                sprites::FX_FIRE1,
                (at.0 + 0.18 * S, at.1 - 0.14 * S),
                0.24 * S,
                fx_frame + v.0 as u32 * 3,
            );
            if b.hp * 2 <= max_hp {
                p = sprites::draw_grounded_frame(
                    p,
                    sprites::FX_FIRE1,
                    (at.0 - 0.20 * S, at.1 - 0.06 * S),
                    0.20 * S,
                    fx_frame + v.0 as u32 * 7 + 4,
                );
            }
            p = art::hp_bar(p, (at.0, at.1 + 0.28 * S), b.hp, max_hp, 0.36 * S, 0.072 * S);
        }
        // Final Stand defensive shield indicator once Final Stand fortification has activated.
        if b.final_stand_granted && g.is_final_settlement(v) {
            p = art::final_stand_shield(p, (at.0 + 0.24 * S, at.1 - 0.24 * S), 0.12 * S, 1.3 * px1);
        }
    }
    for a in s.anims.iter().filter(|a| a.running(s.now)) {
        if let AnimKind::BuildDrop { vertex, kind, color } = a.kind {
            p = build_drop_anim(p, g, vertex, kind, color, a.t(s.now), px1);
        }
    }
    // Empty-corner buildable spots (built-vertex option rings were drawn behind settlements above).
    if let Some(ah) = s.action_highlight
        && ah.strength > 1e-4
    {
        let k = ah.strength.clamp(0.0, 1.0);
        let confirm_gold = action_style(OptKind::Move);
        let casing_pad = (2.4 * px1).min(0.05 * S);
        let r = 0.145 * S;
        for kind in ACTION_KIND_PAINT_ORDER {
            let visible: Vec<((f32, f32), bool)> = ah
                .targets
                .vertex_outlines
                .iter()
                .filter(|h| {
                    h.kind == kind && h.vertex.index() < g.board.vertices.len() && g.building(h.vertex).is_none()
                })
                .map(|h| (vertex_pos(g, h.vertex), h.confirming))
                .filter(|&(at, _)| on_screen(s, at, 0.6 * S))
                .collect();
            if visible.is_empty() {
                continue;
            }
            let style = action_style(kind);

            p = p.shadow(hexa(style.glow, 0.65 * k), px(9.0), point(px(0.0), px(0.0)));
            for &(at, confirming) in &visible {
                let sw = (if confirming { 5.0 } else { 4.2 } * px1).min(0.11 * S);
                p = circle(p, at, r + 0.012 * S)
                    .stroke_color(hexa(style.outline, 0.38 * k))
                    .line_width(sw * 0.9)
                    .stroke();
            }
            p = art::no_shadow(p);

            for &(at, confirming) in &visible {
                let sw = (if confirming { 5.0 } else { 4.2 } * px1).min(0.11 * S);
                p = circle(p, at, r)
                    .stroke_color(hexa(style.casing, 0.82 * k))
                    .line_width(sw + casing_pad)
                    .stroke()
                    .fill_color(hexa(if confirming { style.outline } else { 0xffffff }, 0.92 * k))
                    .fill()
                    .stroke_color(hexa(style.outline, k))
                    .line_width(sw)
                    .stroke()
                    .stroke_color(hexa(style.highlight, 0.60 * k))
                    .line_width(sw * 0.26)
                    .stroke();
                if confirming {
                    p = circle(p, at, r + 0.06 * S)
                        .stroke_color(hexa(confirm_gold.outline, k))
                        .line_width((2.6 * px1).min(0.065 * S))
                        .stroke();
                }
            }
        }
    }

    // Unoccupied Spider Webs stretched across hex tiles (with HP bar if damaged & rounds badge).
    for web in &g.spider_webs {
        let c = tile_pos(g, web.tile);
        if !on_screen(s, c, S) {
            continue;
        }
        let hp_ratio = web.hp as f32 / balance::SPIDER_WEB_HP.max(1) as f32;
        p = art::spider_web(p, c, 0.78 * S, (1.5 * px1).max(1.2), hp_ratio);
        let left = (web.last_round + 1).saturating_sub(g.round);
        p = count_badge(p, (c.0 + 0.44 * S, c.1 - 0.30 * S * PERSP_Y), left, 0x4c3575, px1);
        if web.hp < balance::SPIDER_WEB_HP {
            p = art::hp_bar(p, (c.0, c.1 + 0.40 * S * PERSP_Y), web.hp, balance::SPIDER_WEB_HP, 0.42 * S, 0.080 * S);
        }
    }

    // Fallen Bones piles waiting for a Necromancer to raise (or a living unit to clear).
    for bp in &g.bone_piles {
        let at = (tile_pos(g, bp.tile).0 - 0.24 * S, tile_pos(g, bp.tile).1 + 0.04 * S * PERSP_Y);
        if !on_screen(s, at, 0.9 * S) {
            continue;
        }
        let r = (0.18 * S).max(6.0 * px1);
        p = art::bone_pile(p, at, r, 0.11 * r);
    }

    // Items waiting for a unit, with the rounds left before they vanish.
    for item in &g.items {
        let at = piece_pos(g, item.tile);
        if !on_screen(s, at, 0.9 * S) {
            continue;
        }
        let u = (0.255 * S).max(7.2 * px1);
        p = art::chest(p, at, u, 0.085 * u);
        let left = (item.last_round + 1).saturating_sub(g.round);
        p = count_badge(p, (at.0 + 1.05 * u + 4.0 * px1, at.1 - 0.55 * u - 3.0 * px1), left, palette::INK, px1);
    }

    // Units and robbers (sliding when they just moved, sorted back-to-front by Y).
    let slide_pos = |piece: &Piece, final_pos: (f32, f32)| {
        s.anims
            .iter()
            .filter(|a| a.now_or_pending(s.now))
            .find_map(|a| match &a.kind {
                AnimKind::Slide { piece: q, from, to } if q == piece => {
                    Some(lerp(*from, *to, ease_out(a.t(s.now))))
                }
                _ => None,
            })
            .unwrap_or(final_pos)
    };
    let mut sorted_robbers: Vec<_> = g
        .robbers
        .iter()
        .filter(|r| {
            !s.anims.iter().any(|a| {
                a.running(s.now) && matches!(a.kind, AnimKind::BanditAmbush { robber, .. } if robber == r.id)
            })
        })
        .map(|r| (r, slide_pos(&Piece::Robber(r.id), piece_pos(g, r.tile))))
        .collect();
    sorted_robbers.sort_by(|(_, a), (_, b)| a.1.total_cmp(&b.1));
    for (r, base_at) in sorted_robbers {
        if on_screen(s, base_at, 0.8 * S) {
            let (hit_off, hit_flash) = target_hit_reaction(s.anims, s.now, r.tile, None);
            let at = (base_at.0 + hit_off.0, base_at.1 + hit_off.1);
            let br = 0.255 * S;
            p = art::robber_piece(p, r.kind, at, br, 0.095 * br, anim_secs(s.now) + r.id.0 as f32 * 0.7);
            if hit_flash > 0.02 {
                p = circle(p, (at.0, at.1 - 0.1 * br), br * 0.92)
                    .fill_color(hexa(0xffffff, 0.55 * hit_flash))
                    .fill();
            }
            let max_hp = r.max_hp();
            if r.hp < max_hp {
                p = art::hp_bar(p, (at.0, at.1 + 0.34 * S), r.hp, max_hp, 0.40 * S, 0.080 * S);
            }
        }
    }
    let my_turn = !s.spectating && g.is_active(s.seat) && matches!(g.phase, Phase::Playing);
    let mut sorted_units: Vec<_> = g
        .units
        .iter()
        .filter(|u| {
            !s.anims.iter().any(|a| {
                s.now < a.start && matches!(a.kind, AnimKind::UnitAppear { unit } if unit == u.id)
            })
        })
        .map(|u| {
            let (base_pos, scale) = unit_slot(g, u.id).unwrap_or((piece_pos(g, u.tile), 1.0));
            let at = slide_pos(&Piece::Unit(u.id), base_pos);
            (u, at, scale)
        })
        .collect();
    sorted_units.sort_by(|(_, a, _), (_, b, _)| a.1.total_cmp(&b.1));
    let mut unit_hp_bars: Vec<((f32, f32), u32, u32, f32, f32)> = Vec::new();
    let mut ready_boot_badges: Vec<((f32, f32), f32)> = Vec::new();
    let mut selected_move_badges: Vec<((f32, f32), u32, f32)> = Vec::new();
    for (u, at, scale) in sorted_units {
        if !on_screen(s, at, S) {
            continue;
        }
        if let Some(b) = u.blockade {
            let raising = s.anims.iter().any(|a| {
                a.running(s.now)
                    && matches!(a.kind, AnimKind::BlockadeAnim { tile, raising: true, .. } if tile == u.tile)
            });
            if !raising {
                p = palisade(p, g, u.tile, u.owner, b, px1);
            }
        }
        let ur = 0.285 * scale * S;
        // Grounded selection ring drawn BEHIND the unit so it hugs its feet
        // instead of slicing across its face/body.
        let selected_in_group = matches!(
            s.mode,
            Mode::TileUnits(t, filter)
            | Mode::ConfirmGroupAttack(t, filter, _)
            | Mode::ConfirmGroupWardMove(t, filter, _)
                if u.tile == t
                    && tile_group_units_filtered(g, s.seat, t, filter).contains(&u.id)
        );
        let is_selected = selected_in_group
            || matches!(
                s.mode,
                Mode::Unit(id) | Mode::MageSpell(id, _) | Mode::ConfirmAttack(id, _) | Mode::ConfirmWardMove(id, _)
                    if id == u.id
            );
        if is_selected {
            if let Some(actor) = s.spectator_actor {
                let ring_c = (at.0, at.1 + 0.55 * ur);
                p = art::ellipse(p, ring_c, 1.24 * ur, 0.62 * ur, 0.0)
                    .stroke_color(hex(palette::player_in(g, actor)))
                    .line_width(4.5 * px1)
                    .stroke();
            }
            p = draw_selection_corners(p, (at.0, at.1 - 0.05 * ur), 2.65 * ur, 2.75 * ur, 0.96 * ur, s.now);
            if u.kind != UnitKind::Skeleton {
                selected_move_badges.push((movement_badge_pos(at, ur), u.ap, ur));
            }
        } else if my_turn && u.owner == s.seat && u.ap > 0 && u.blockade.is_none() && !u.is_webbed() {
            ready_boot_badges.push((movement_boot_pos(at, ur), ur));
        }
        // Kick up Tiny Swords footstep dust behind sliding units.
        for a in s.anims.iter().filter(|a| a.running(s.now)) {
            if let AnimKind::Slide { piece, from, to } = &a.kind
                && *piece == Piece::Unit(u.id)
            {
                let st = a.t(s.now);
                let trail = lerp(*from, *to, (ease_out(st) - 0.18).max(0.0));
                p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (trail.0, trail.1 + 0.55 * ur), 0.36 * S, st);
            }
        }
        let (pose_off, pose_scale, pose_tilt, hit_flash) = unit_combat_pose(s.anims, s.now, u.id, u.tile);
        let draw_at = (at.0 + pose_off.0, at.1 + pose_off.1);
        let animated_pose = pose_off.0.abs() > 0.01
            || pose_off.1.abs() > 0.01
            || (pose_scale.0 - 1.0).abs() > 0.005
            || (pose_scale.1 - 1.0).abs() > 0.005
            || pose_tilt.abs() > 0.005;
        if animated_pose {
            p = p
                .save()
                .translate(draw_at.0, draw_at.1)
                .rotate(pose_tilt)
                .scale(pose_scale.0, pose_scale.1)
                .translate(-draw_at.0, -draw_at.1);
        }
        let idle_t = if u.is_webbed() { 0.0 } else { anim_secs(s.now) + u.id.0 as f32 * 1.17 };
        p = art::unit_piece_animated(p, draw_at, u.kind, palette::player_in(g, u.owner), ur, 0.095 * ur, idle_t);
        if u.is_webbed() {
            p = art::unit_cocoon(p, draw_at, ur, 0.095 * ur, u.webbed_turns);
        }
        if hit_flash > 0.02 {
            p = circle(p, (draw_at.0, draw_at.1 - 0.06 * ur), ur * 0.92)
                .fill_color(hexa(0xffffff, 0.55 * hit_flash))
                .fill();
        }
        if animated_pose {
            p = p.restore();
        }
        // Defer HP bars to a foreground pass so stacked units (e.g. 6 Skeletons around a Necromancer)
        // never paint over another unit's health bar.
        let max_hp = u.max_hp();
        if max_hp > 1 {
            let bar_scale = if u.kind == UnitKind::Necromancer { scale.max(0.72) } else { scale };
            unit_hp_bars.push(((at.0, at.1 + 1.24 * ur), u.hp, max_hp, 0.34 * bar_scale * S, 0.068 * bar_scale * S));
        }
        // Per-unit veterancy stars (1 gold star for Lv 2, 2 gold stars for Lv 3).
        if u.level > 1 {
            let badge = (at.0 - 1.05 * ur, at.1 - 1.15 * ur);
            p = art::veterancy_stars(p, badge, u.level, 0.088 * scale * S, 1.1 * px1);
        }
        // Feral indicator when a solo Skeleton is not sharing a tile with a friendly Necromancer.
        if g.is_feral_skeleton(u) {
            let dec = (at.0 + 1.12 * ur, at.1 - 0.45 * ur);
            p = circle(p, dec, 0.105 * scale * S)
                .fill_color(hex(0xd97706))
                .fill()
                .stroke_color(hex(0xffffff))
                .line_width(1.2 * px1)
                .stroke();
            p = text_at(p, "!", (dec.0, dec.1 + 0.01 * scale * S), 0.11 * scale * S, 0xffffff, 900, px1);
        }
        // "Drained" pill on unfunded Necromancers (matching special buildings' "Unfunded" pill) or `-1` unsupplied badge on combat units.
        if g.is_unit_unsupplied(u) {
            if u.kind == UnitKind::Necromancer {
                let badge_txt = "Drained";
                let by = at.1 - 1.72 * ur;
                let bw = (badge_txt.chars().count() as f32 * 6.0 + 10.0) * px1;
                p = art::rrect(p, (at.0, by), bw, 15.0 * px1, 7.5 * px1)
                    .fill_color(hex(palette::WARM))
                    .fill()
                    .stroke_color(hex(0xffffff))
                    .line_width(1.2 * px1)
                    .stroke();
                p = text_at(p, badge_txt, (at.0, by + 0.4 * px1), 9.0 * px1, 0xffffff, 800, px1);
            } else {
                let deg = (at.0 + 1.12 * ur, at.1 + 0.50 * ur);
                p = circle(p, deg, 0.10 * scale * S)
                    .fill_color(hex(palette::DANGER))
                    .fill()
                    .stroke_color(hex(0xffffff))
                    .line_width(1.2 * px1)
                    .stroke();
                p = text_at(p, "-1", (deg.0, deg.1 + 0.01 * scale * S), 0.095 * scale * S, 0xffffff, 900, px1);
            }
        }
        if my_turn && u.owner == s.seat && u.action_ready && u.blockade.is_none() {
            let show_action = u.kind.attack_range() > 0
                || u.kind.is_caster()
                || !g.repair_targets(s.seat, u.id).is_empty();
            if show_action {
                let px_ = at.0 + 0.22 * scale * S;
                let py = at.1 - 1.32 * ur;
                let dr = 0.075 * scale * S;
                p = poly(
                    p,
                    &[(px_, py - dr), (px_ + dr, py), (px_, py + dr), (px_ - dr, py)],
                )
                .fill_color(hex(0xf97316))
                .fill()
                .stroke_color(hex(palette::INK))
                .line_width(1.3 * px1)
                .stroke();
            }
        }
    }

    // Foreground HP bars drawn above all unit sprites so crowded tiles never obscure a unit's health.
    for (pos, hp, max_hp, w, h) in unit_hp_bars {
        p = art::hp_bar(p, pos, hp, max_hp, w, h);
    }

    // Compact boot-only indicator at the bottom-right corner of unselected
    // friendly units that still have movement points available.
    for (pos, ur) in ready_boot_badges {
        p = art::movement_boot_badge(p, pos, ur);
    }

    // Compact movement badge (boot + MP number) at the bottom-right corner of
    // the selected unit(s), drawn above units & selection brackets so it
    // overlaps the corner bracket cleanly.
    for (pos, mp, ur) in selected_move_badges {
        p = art::movement_badge(p, pos, mp, ur, px1);
    }

    // Inline CombatPreview / Ward-entry floating badge over the armed confirmation target
    // (its targeting ring was drawn behind the target object above).
    match s.mode {
        Mode::ConfirmAttack(unit, target) => {
            if let (Ok(preview), Some(at)) = (g.combat_preview(unit, target), target_world_pos(g, target)) {
                p = combat_preview_pill(p, at, &preview, px1);
            }
        }
        Mode::ConfirmGroupAttack(tile, filter, target) => {
            let computed;
            let plan = match s.group_attack_plan {
                Some(cached) => Some(cached),
                None => {
                    computed = plan_group_attack(g, s.seat, tile, filter, target);
                    computed.as_ref()
                }
            };
            if let (Some(plan), Some(at)) = (plan, target_world_pos(g, target)) {
                p = group_combat_preview_pill(p, at, plan, px1);
            }
        }
        Mode::ConfirmWardMove(_, tile) | Mode::ConfirmGroupWardMove(_, _, tile) => {
            p = ward_confirm_pill(p, piece_pos(g, tile), px1);
        }
        _ => {}
    }

    // Effects, at screen size whatever the zoom.
    for a in s.anims.iter().filter(|a| a.running(s.now)) {
        let t = a.t(s.now);
        p = match &a.kind {
            AnimKind::Gain { tile, resource, amount, color, mine, slot, of } => {
                let c = tile_pos(g, *tile);
                let k = 0.85;
                let x = c.0 + (*slot as f32 - (*of as f32 - 1.0) / 2.0) * 96.0 * k * px1;
                let y = c.1 - 0.1 * S - ease_out(t) * 70.0 * px1;
                let pop = ease_out_back(phase(t, 0.0, 0.16)).max(0.05);
                let p = p.global_alpha(1.0 - phase(t, 0.75, 1.0));
                gain_badge(p, (x, y), *resource, *amount, *color, *mine, px1 * k * pop, px1).global_alpha(1.0)
            }
            AnimKind::Float { at, color, label } => {
                let y = at.1 - ease_out(t) * 44.0 * px1;
                let p = p.global_alpha(1.0 - phase(t, 0.7, 1.0));
                let w = (label.chars().count() as f32 * 9.0 + 24.0) * px1;
                let p = art::rrect(p, (at.0, y), w, 28.0 * px1, 14.0 * px1).fill_color(hex(*color)).fill();
                text_at(p, label, (at.0, y), 15.0 * px1, palette::ink_on(*color), 800, px1).global_alpha(1.0)
            }
            AnimKind::BuildDust { at, color } => {
                let e = ease_out(t);
                let mut p = circle(p, (at.0, at.1 + 0.10 * S), (0.14 + 0.48 * e) * S)
                    .stroke_color(hexa(*color, 0.7 * (1.0 - t)))
                    .line_width(3.2 * px1 * (1.0 - t) + px1)
                    .stroke();
                p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (at.0, at.1 + 0.08 * S), 1.05 * S, t);
                let spread = (0.18 + 0.24 * e) * S;
                let puff_t = phase(t, 0.08, 0.96);
                if puff_t > 0.0 {
                    p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (at.0 - spread, at.1 + 0.16 * S), 0.56 * S, puff_t);
                    p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (at.0 + spread, at.1 + 0.16 * S), 0.56 * S, puff_t);
                }
                p
            }
            AnimKind::Pop { at, color } => {
                let e = ease_out(t);
                let mut p = circle(p, *at, (0.15 + 0.65 * e) * S)
                    .stroke_color(hexa(*color, 1.0 - t))
                    .line_width(5.0 * px1 * (1.0 - t) + px1)
                    .stroke();
                let fx = if *color == palette::DANGER { sprites::FX_DUST2 } else { sprites::FX_HEAL };
                p = sprites::draw_centered_progress(p, fx, *at, 0.95 * S, t);
                for k in 0..10 {
                    let ang = k as f32 * TAU / 10.0 + 0.3;
                    let r = (0.25 + 0.7 * e) * S;
                    let spark = (at.0 + r * ang.cos(), at.1 + r * ang.sin());
                    p = art::star(p, spark, (1.0 - t) * 6.0 * px1)
                        .fill_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xffffff }, 1.0 - t))
                        .fill();
                }
                p
            }
            AnimKind::Burst { at, heavy } => {
                let scale = if *heavy { 1.42 } else { 1.15 };
                let mut p = if *heavy {
                    sprites::draw_centered_progress(p, sprites::FX_DUST2, (at.0, at.1 + 0.08 * S), 1.38 * S, t)
                } else {
                    p
                };
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, *at, scale * S, t);
                if *heavy {
                    let fire_k = phase(t, 0.08, 0.94);
                    if fire_k > 0.0 && fire_k < 1.0 {
                        let f_frame = (t * 14.0).floor() as u32;
                        let fa = 1.0 - phase(fire_k, 0.65, 1.0);
                        p = p.save().global_alpha(fa);
                        p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (at.0 - 0.16 * S, at.1 + 0.12 * S), 0.52 * S, f_frame);
                        p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (at.0 + 0.14 * S, at.1 + 0.08 * S), 0.44 * S, f_frame + 3);
                        p = p.restore();
                    }
                }
                p = p.stroke_color(hexa(palette::DANGER, 1.0 - t)).line_width(4.0 * px1);
                for k in 0..10 {
                    let ang = k as f32 * TAU / 10.0;
                    let (r0, r1) = ((0.1 + 0.35 * t) * S, (0.3 + 0.55 * ease_out(t)) * S);
                    p = p
                        .begin_path()
                        .move_to(at.0 + r0 * ang.cos(), at.1 + r0 * ang.sin())
                        .line_to(at.0 + r1 * ang.cos(), at.1 + r1 * ang.sin())
                        .stroke();
                }
                p
            }
            AnimKind::Cast { tile, spell } => cast_spell_anim(p, g, *tile, *spell, t, px1),
            AnimKind::RingComplete { tile, castle_corner, color } => {
                ring_sky_beam(p, g, *tile, *castle_corner, *color, t, px1)
            }
            AnimKind::MagicArc { from, to, resource } => magic_arc(p, g, *from, *to, *resource, t, px1),
            AnimKind::BanditAmbush { tile, .. } => bandit_ambush(p, g, *tile, t, px1),
            AnimKind::WindfallSwirl { player, gained } => windfall_swirl(p, g, *player, gained, t, px1),
            AnimKind::LureHook { from, to } => lure_hook(p, g, *from, *to, t, px1),
            AnimKind::WardZap { from, to, color } => ward_zap(p, g, *from, *to, *color, t, px1),
            AnimKind::Clash { attacker_kind, from, to, attacker_color, defender_color, .. } => {
                clash_anim(p, *attacker_kind, *from, *to, *attacker_color, *defender_color, t, px1)
            }
            AnimKind::BlockadeAnim { tile, color, raising } => blockade_anim(p, g, *tile, *color, *raising, t, px1),
            AnimKind::MillSpin { tile } => mill_spin(p, g, *tile, t, px1),
            AnimKind::MineSpark { tile } => mine_spark(p, g, *tile, t, px1),
            AnimKind::ShrineFlare { tile, color, snuffed } => shrine_flare(p, g, *tile, *color, *snuffed, t, px1),
            AnimKind::ItemHeist { tile } => item_heist(p, g, *tile, t, px1),
            AnimKind::ItemFade { tile } => item_fade(p, g, *tile, t, px1),
            AnimKind::ArrowShot { from, to, color, volley, .. } => {
                arrow_shot_anim(p, *from, *to, *color, *volley, t, px1)
            }
            AnimKind::MageCast { from, to, spell, color, .. } => {
                mage_cast_anim(p, *from, *to, *spell, *color, t, px1)
            }
            AnimKind::Heal { at } => heal_anim(p, *at, t, px1),
            AnimKind::Repair { at, color } => repair_anim(p, *at, *color, t, px1),
            AnimKind::SpectatorFocus { at, color, radius } => {
                let e = ease_out(t);
                let fade = 1.0 - phase(t, 0.35, 1.0);
                let r = (*radius * (0.65 + 0.75 * e)).max(0.22 * S);
                let p = circle(p, *at, r)
                    .fill_color(hexa(*color, 0.18 * fade))
                    .fill()
                    .stroke_color(hexa(*color, 0.95 * fade))
                    .line_width(4.5 * px1)
                    .stroke();
                circle(p, *at, r * 0.72)
                    .stroke_color(hexa(0xffffff, 0.9 * fade))
                    .line_width(2.2 * px1)
                    .stroke()
            }
            AnimKind::Jelly { .. }
            | AnimKind::TileRumble { .. }
            | AnimKind::WindfallWave
            | AnimKind::RoadBuild { .. }
            | AnimKind::BuildDrop { .. }
            | AnimKind::Slide { .. }
            | AnimKind::UnitAppear { .. }
            | AnimKind::EarthSplit { .. } => p,
        };
    }
    p.restore()
}

/// Tiny Swords stylized wave crests in the sea around an island of `rings` rings.
fn waves(mut p: Painter, px1: f32, rings: f32) -> Painter {
    p = p.stroke_color(hexa(0xe8fffd, 0.24)).line_width(2.2 * px1).line_cap(LineCap::Round);
    // Each ring widens the island by about √3 tile sizes.
    let shore = 5.3 + (rings - 2.0) * 1.73;
    for i in 0..(44.0 * (rings + 3.0) / 5.0) as u32 {
        let ang = hash01(i) * TAU;
        let d = (shore + hash01(i + 100) * 4.0) * S;
        let (x, y) = (d * ang.cos() * 1.1, d * ang.sin());
        let r = (0.16 + hash01(i + 200) * 0.12) * S;
        p = p.begin_path().arc(x, y, r, PI * 1.16, PI * 1.84).stroke();
        p = p.begin_path().arc(x + r * 1.28, y + r * 0.08, r * 0.8, PI * 1.2, PI * 1.8).stroke();
    }
    p.line_cap(LineCap::Butt)
}

/// Places on a tile for scenery, clear of the token and the piece spot.
const SPOTS: [(f32, f32); 8] =
    [(-0.5, -0.42), (0.5, -0.42), (-0.2, -0.62), (0.22, -0.6), (-0.64, 0.1), (0.64, 0.1), (-0.44, 0.5), (0.44, 0.5)];

/// One tile on the continuous landmass: vibrant full-tile biome graphics and
/// seasonal Tiny Swords scenery, with subtle seamless territory edges and its
/// rich badge.
fn tile_art(p: Painter, g: &Game, t: TileId, px1: f32, detail: bool, theme: palette::SeasonTheme) -> Painter {
    let p = tile_ground(p, g, t, px1, theme);
    let p = tile_scenery_static(p, g, t, px1, detail, theme);
    let p = tile_scenery_animated(p, g, t, detail, theme, 0);
    tile_overlay(p, g, t, px1)
}

/// Pass 1 of a tile: cel-shaded biome ground for Wood/Stone/Iron (matching the
/// cel-shaded buildings & units), Tiny Swords painterly ground for Food &
/// Plains/Barren, seasonal blends, and crisp hex bevel + border.
fn tile_ground(mut p: Painter, g: &Game, t: TileId, px1: f32, theme: palette::SeasonTheme) -> Painter {
    let tile = g.board.tile(t);
    let c = tile_pos(g, t);
    let barren = g.structure_at(t).is_some() || tile.barren;
    let plains = !barren && tile.plains;
    let base = if barren {
        theme.clearing
    } else if plains {
        palette::mix(theme.clearing, theme.sand, 0.22)
    } else {
        theme.tile_color(tile.resource)
    };
    let outline = tile_hex_outline(g, t, S * 0.96);
    let use_sprite_ground = barren || plains || matches!(tile.resource, Resource::Food | Resource::Mana);
    p = poly(p.save(), &outline).clip();
    // Always paint the cel-shaded biome base underneath so terrain hexes never
    // appear as blank dark seams on cold web loads before ground PNGs decode.
    p = poly(p, &outline)
        .fill_style(art::vgrad(
            c.1 - S * PERSP_Y,
            c.1 + S * PERSP_Y,
            palette::lighten(base, 0.18),
            palette::shade(base, 0.84),
        ))
        .fill();
    if use_sprite_ground {
        let ground_sp = if barren || plains || tile.resource == Resource::Mana {
            sprites::GROUND_PLAINS
        } else {
            sprites::GROUND_FOOD
        };
        p = sprites::draw_board_centered(p, ground_sp, c, 2.08 * S);
        if theme.autumn_leaves > 0.04 {
            p = p.save().global_alpha(0.55 * theme.autumn_leaves);
            p = sprites::draw_board_centered(p, sprites::GROUND_AUTUMN, c, 2.08 * S).restore();
        }
        if theme.snow > 0.04 {
            p = p.save().global_alpha(0.82 * theme.snow);
            p = sprites::draw_board_centered(p, sprites::GROUND_WINTER, c, 2.08 * S).restore();
        }
    } else if theme.snow > 0.04 {
        let snow_alpha = match tile.resource {
            Resource::Stone | Resource::Iron => 0.32 * theme.snow,
            _ => 0.52 * theme.snow,
        };
        p = poly(p, &outline).fill_color(hexa(0xf4fbff, snow_alpha)).fill();
    }
    if theme.warm_glow > 0.02 {
        p = poly(p, &outline).fill_color(hexa(0xffe896, 0.07 * theme.warm_glow)).fill();
    }
    if barren {
        p = poly(p, &outline).fill_color(hexa(0xfffbe0, 0.10)).fill();
    } else if !plains && tile.resource == Resource::Food {
        // Subtle sunlit golden pasture bands (clipped to the Food hex).
        p = p.line_width(0.11 * S);
        for i in (-6..=6).step_by(2) {
            let x = c.0 + i as f32 * 0.22 * S;
            p = p
                .stroke_color(hexa(0xfff5b8, 0.14 * (1.0 - theme.snow * 0.8)))
                .begin_path()
                .move_to(x - 0.55 * S, c.1 + 1.0 * S)
                .line_to(x + 0.55 * S, c.1 - 1.0 * S)
                .stroke();
        }
    }
    p = p.restore();
    if theme.snow > 0.02 {
        // Soft frosty rim highlight so snowy tiles stay crisp and readable.
        p = poly(p, &tile_hex_outline(g, t, S * 0.91))
            .stroke_color(hexa(0xf4fbff, 0.45 * theme.snow))
            .line_width(2.6 * px1)
            .stroke();
    }
    p = poly(p, &tile_hex_outline(g, t, S * 0.90))
        .stroke_color(hexa(0xffffff, 0.22))
        .line_width(2.0 * px1)
        .line_join(LineJoin::Round)
        .stroke();
    poly(p, &outline)
        .stroke_color(hex(palette::shade(base, 0.6)))
        .line_width(1.5 * px1)
        .line_join(LineJoin::Round)
        .stroke()
}

/// Static unclipped 2.5D cel-shaded resource scenery (fluffy rounded trees,
/// faceted mountain crags, iron-veined mounds) rendered once on `ground`.
fn tile_scenery_static(
    p: Painter,
    g: &Game,
    t: TileId,
    px1: f32,
    detail: bool,
    theme: palette::SeasonTheme,
) -> Painter {
    let tile = g.board.tile(t);
    let barren = g.structure_at(t).is_some() || tile.barren;
    if barren || tile.plains {
        return p;
    }
    let base = theme.tile_color(tile.resource);
    scenery_static(p, tile.resource, tile_pos(g, t), t.0 as u32, base, px1, detail, theme)
}

/// Animated unclipped 2.5D living nature (swaying trees, grazing sheep, rustling
/// bushes) rendered on `spells` above borders/roads/highlights and below buildings.
fn tile_scenery_animated(
    p: Painter,
    g: &Game,
    t: TileId,
    detail: bool,
    theme: palette::SeasonTheme,
    anim_frame: u32,
) -> Painter {
    let tile = g.board.tile(t);
    let c = tile_pos(g, t);
    let barren = g.structure_at(t).is_some() || tile.barren;
    let plains = !barren && tile.plains;
    let center_clear = g.tile_building(t).is_none() && g.structure_at(t).is_none() && !tile.rich;
    if barren || plains {
        p
    } else {
        scenery_animated(p, tile.resource, c, t.0 as u32, detail, center_clear, theme, anim_frame)
    }
}

/// Pass 3 of a tile: rich 2x badge and robbed shadow over ground & scenery.
fn tile_overlay(mut p: Painter, g: &Game, t: TileId, px1: f32) -> Painter {
    let tile = g.board.tile(t);
    let c = tile_pos(g, t);
    let barren = g.structure_at(t).is_some() || tile.barren;
    let plains = !barren && tile.plains;
    let robbed = g.robber_at(t).is_some();
    if !barren && !plains && tile.rich {
        let (pos, r) = rich_badge_pos(g, t);
        p = art::rich_badge(p, pos, r, 1.4 * px1);
    }
    if robbed {
        p = poly(p, &hex_points(c, S * 0.96)).fill_color(hexa(0x101824, 0.26)).fill();
    }
    p
}

/// A tile whose number came up: it swells, wobbles and glows; blocked by a
/// robber it shakes in red; under a spell it shivers or swells in the
/// spell's colour. `k` runs 0..1 through it.
fn wobbling_tile(
    p: Painter,
    g: &Game,
    t: TileId,
    k: f32,
    mood: Mood,
    px1: f32,
    theme: palette::SeasonTheme,
) -> Painter {
    let c = tile_pos(g, t);
    let fade = 1.0 - k;
    let (dx, sx, sy) = match mood {
        Mood::Blocked => ((k * TAU * 4.0).sin() * fade * 0.1 * S, 1.0, 1.0),
        Mood::Stopped(_) => ((k * TAU * 9.0).sin() * fade * 0.05 * S, 1.0, 1.0),
        Mood::Normal | Mood::Doubled(_) => {
            let size = if mood == Mood::Normal { 0.14 } else { 0.24 };
            let swell = size * (PI * phase(k, 0.0, 0.3)).sin();
            let wobble = 0.13 * fade * fade * (k * TAU * 3.0).sin();
            (0.0, 1.0 + swell + wobble, 1.0 + swell - wobble)
        }
    };
    let (tint, glow) = match mood {
        Mood::Normal => (0xffffff, palette::GOLD),
        Mood::Blocked => (palette::DANGER, palette::DANGER),
        Mood::Stopped(s) | Mood::Doubled(s) => (art::spell_colors(s).2, art::spell_colors(s).2),
    };
    let mut p = p.save().translate(c.0 + dx, c.1).scale(sx, sy).translate(-c.0, -c.1);
    p = art::shadow(p, 0.45 * fade, 14.0, 4.0);
    p = poly(p, &hex_points(c, S * 0.96)).fill_color(hex(theme.sand)).fill();
    p = art::no_shadow(p);
    p = tile_art(p, g, t, px1, true, theme);
    p = poly(p, &hex_points(c, S * 0.96))
        .fill_color(hexa(tint, 0.35 * fade))
        .fill()
        .stroke_color(hexa(glow, fade))
        .line_width(6.0 * px1)
        .stroke();
    p = p.restore();
    // A shockwave rolling off the tile.
    let wave = phase(k, 0.0, 0.6);
    if wave < 1.0 {
        p = poly(p, &hex_points(c, S * (1.0 + 0.7 * ease_out(wave))))
            .stroke_color(hexa(glow, 0.8 * (1.0 - wave)))
            .line_width(5.0 * px1)
            .stroke();
    }
    p
}

/// A resource tile rumbling/shaking before firing a magic arc for an item pickup.
fn rumbling_tile(
    mut p: Painter,
    g: &Game,
    t: TileId,
    k: f32,
    resource: Resource,
    px1: f32,
    theme: palette::SeasonTheme,
) -> Painter {
    let c = tile_pos(g, t);
    let env = (phase(k, 0.0, 0.18) * (1.0 - phase(k, 0.72, 1.0))).clamp(0.0, 1.0);
    let freq = 18.0;
    let dx = (k * TAU * freq).sin() * 0.085 * S * env;
    let dy = (k * TAU * freq * 1.37 + 1.1).cos() * 0.065 * S * env;
    let scale = 1.0 + 0.06 * (PI * phase(k, 0.25, 0.75)).sin();
    let res_col = theme.tile_color(resource);
    let glow = palette::lighten(res_col, 0.45);
    p = p.save().translate(c.0 + dx, c.1 + dy).scale(scale, scale).translate(-c.0, -c.1);
    p = art::shadow(p, 0.4 * env, 12.0, 3.0);
    p = poly(p, &hex_points(c, S * 0.96)).fill_color(hex(theme.sand)).fill();
    p = art::no_shadow(p);
    p = tile_art(p, g, t, px1, true, theme);
    p = poly(p, &hex_points(c, S * 0.96))
        .fill_color(hexa(glow, 0.32 * env))
        .fill()
        .stroke_color(hexa(palette::GOLD, 0.85 * env))
        .line_width(5.0 * px1)
        .stroke();
    p = p.restore();
    // Rising dust & magic motes shaken loose from the tile.
    for i in 0..8u32 {
        let ang = i as f32 * TAU / 8.0 + hash01(t.0 as u32 * 19 + i) * 0.6;
        let r = S * (0.45 + 0.48 * ease_out(k));
        let lift = ease_out(k) * 0.35 * S;
        let at = (c.0 + r * ang.cos(), c.1 + r * ang.sin() - lift);
        p = art::sparkle(p, at, (0.11 * S) * env)
            .fill_color(hexa(if i % 2 == 0 { glow } else { palette::GOLD }, 0.9 * env))
            .fill();
    }
    p
}

/// Phase 1 of completing a ringed tile: a wide, luminous magic flash racing
/// around the 6 sides of `tile`, starting and ending at `castle_corner`,
/// drawn underneath the roads and buildings so it shines out on both sides.
fn ring_flash_under(
    mut p: Painter,
    g: &Game,
    tile: TileId,
    castle_corner: usize,
    color: u32,
    t: f32,
    px1: f32,
) -> Painter {
    if tile.index() >= g.board.tiles.len() {
        return p;
    }
    let verts = g.board.tile(tile).vertices;
    let corners: [(f32, f32); 6] = std::array::from_fn(|i| vertex_pos(g, verts[(castle_corner + i) % 6]));
    let race = ease_in_out(phase(t, 0.0, 0.54));
    let total = race * 6.0;
    let fade = 1.0 - phase(t, 0.72, 1.0);
    if fade <= 0.0 {
        return p;
    }
    let aura_col = palette::lighten(color, 0.35);
    // Helper to stroke the path from distance `d0` to `d1` (in side units 0..=6).
    let stroke_arc = |mut p: Painter, d0: f32, d1: f32, width: f32, col: u32, alpha: f32| {
        if d1 <= d0 + 0.001 || alpha <= 0.001 {
            return p;
        }
        p = p.begin_path();
        let start_seg = (d0.floor() as usize).min(5);
        let start_f = d0 - start_seg as f32;
        let start_pt = lerp(corners[start_seg], corners[(start_seg + 1) % 6], start_f);
        p = p.move_to(start_pt.0, start_pt.1);
        let mut seg = start_seg;
        while (seg as f32 + 1.0) < d1 && seg < 6 {
            let next = corners[(seg + 1) % 6];
            p = p.line_to(next.0, next.1);
            seg += 1;
        }
        if seg < 6 {
            let end_f = (d1 - seg as f32).clamp(0.0, 1.0);
            let end_pt = lerp(corners[seg], corners[(seg + 1) % 6], end_f);
            p = p.line_to(end_pt.0, end_pt.1);
        }
        p.stroke_color(hexa(col, alpha)).line_width(width).stroke()
    };

    // Soft lingering illuminated ring already traced behind the flash (wide enough to shine past 0.2*S roads).
    p = stroke_arc(p, 0.0, total, 0.46 * S, aura_col, 0.38 * fade);
    p = stroke_arc(p, 0.0, total, 0.34 * S, palette::GOLD, 0.62 * fade);
    p = stroke_arc(p, 0.0, total, 0.24 * S, 0xfff8d6, 0.55 * fade);

    // The intense bright comet flash racing along the perimeter during phase 1.
    if t < 0.62 {
        let head_fade = 1.0 - phase(t, 0.52, 0.62);
        let tail = (total - 1.55).max(0.0);
        p = stroke_arc(p, tail, total, 0.58 * S, palette::GOLD, 0.52 * head_fade);
        p = stroke_arc(p, (total - 0.95).max(0.0), total, 0.42 * S, 0xffffff, 0.85 * head_fade);
        // Bright orb & sparkles at the leading head.
        let seg = (total.floor() as usize).min(5);
        let frac = (total - seg as f32).clamp(0.0, 1.0);
        let head = if total >= 6.0 { corners[0] } else { lerp(corners[seg], corners[(seg + 1) % 6], frac) };
        p = circle(p, head, 0.36 * S)
            .fill_color(hexa(palette::GOLD, 0.55 * head_fade))
            .fill();
        p = circle(p, head, 0.2 * S)
            .fill_color(hexa(0xffffff, 0.92 * head_fade))
            .fill();
        for k in 0..4u32 {
            let ang = t * 14.0 + k as f32 * TAU / 4.0;
            let sp = (head.0 + 0.28 * S * ang.cos(), head.1 + 0.28 * S * ang.sin());
            p = art::sparkle(p, sp, 0.14 * S * head_fade).fill_color(hexa(0xffffff, head_fade)).fill();
        }
    }
    let _ = px1;
    p
}

/// Phase 2 of completing a ringed tile: once the perimeter flash returns to the
/// castle, a beam of light shoots up into the sky from the entire tile, with a
/// thicker, brighter beam centered over the castle itself.
fn ring_sky_beam(
    mut p: Painter,
    g: &Game,
    tile: TileId,
    castle_corner: usize,
    color: u32,
    t: f32,
    px1: f32,
) -> Painter {
    let k = phase(t, 0.50, 1.0);
    if k <= 0.0 || tile.index() >= g.board.tiles.len() {
        return p;
    }
    let c = tile_pos(g, tile);
    let castle_v = g.board.tile(tile).vertices[castle_corner % 6];
    let castle = vertex_pos(g, castle_v);
    let rise = ease_out(phase(k, 0.0, 0.34));
    let fade = 1.0 - phase(k, 0.54, 1.0);
    let width_k = 0.85 + 0.25 * (PI * phase(k, 0.0, 0.45)).sin();
    let tint = palette::lighten(color, 0.35);

    // Tile-wide luminous wash & hex base flash.
    let tile_h = 6.2 * S * rise;
    let tile_half_w = 0.86 * S * width_k;
    p = poly(p, &hex_points(c, S * 0.98))
        .fill_color(hexa(0xfff4c4, 0.52 * fade))
        .fill();
    // Vertical beam rising from the entire tile into the sky (fading smoothly toward top).
    let tile_grad = CanvasGradient::linear(point(px(c.0), px(c.1 + 0.45 * S)), point(px(c.0), px(c.1 - tile_h)))
        .add_color_stop(percentage(0.0), hexa(palette::GOLD, 0.58 * fade))
        .add_color_stop(percentage(0.28), hexa(tint, 0.42 * fade))
        .add_color_stop(percentage(0.7), hexa(0xfff6d2, 0.24 * fade))
        .add_color_stop(percentage(1.0), hexa(0xffffff, 0.0));
    p = p
        .fill_style(tile_grad)
        .fill_rect(c.0 - tile_half_w, c.1 - tile_h, tile_half_w * 2.0, tile_h + 0.45 * S);
    // Inner bright shimmer band across the tile column.
    let inner_grad = CanvasGradient::linear(point(px(c.0), px(c.1 + 0.3 * S)), point(px(c.0), px(c.1 - tile_h * 0.92)))
        .add_color_stop(percentage(0.0), hexa(0xffffff, 0.46 * fade))
        .add_color_stop(percentage(0.55), hexa(0xffe896, 0.22 * fade))
        .add_color_stop(percentage(1.0), hexa(0xffffff, 0.0));
    p = p
        .fill_style(inner_grad)
        .fill_rect(c.0 - tile_half_w * 0.58, c.1 - tile_h * 0.92, tile_half_w * 1.16, tile_h * 0.92 + 0.3 * S);

    // Thicker, intensely concentrated beam shooting directly up over the castle!
    let castle_h = 8.4 * S * rise;
    let castle_outer_w = 0.68 * S * width_k;
    let castle_core_w = 0.32 * S * width_k;
    let castle_outer =
        CanvasGradient::linear(point(px(castle.0), px(castle.1 + 0.2 * S)), point(px(castle.0), px(castle.1 - castle_h)))
            .add_color_stop(percentage(0.0), hexa(palette::GOLD, 0.85 * fade))
            .add_color_stop(percentage(0.35), hexa(0xffe58a, 0.65 * fade))
            .add_color_stop(percentage(0.78), hexa(0xffffff, 0.32 * fade))
            .add_color_stop(percentage(1.0), hexa(0xffffff, 0.0));
    p = p
        .fill_style(castle_outer)
        .fill_rect(castle.0 - castle_outer_w * 0.5, castle.1 - castle_h, castle_outer_w, castle_h + 0.2 * S);
    let castle_core =
        CanvasGradient::linear(point(px(castle.0), px(castle.1 + 0.15 * S)), point(px(castle.0), px(castle.1 - castle_h * 0.95)))
            .add_color_stop(percentage(0.0), hexa(0xffffff, 0.96 * fade))
            .add_color_stop(percentage(0.5), hexa(0xfffbe0, 0.72 * fade))
            .add_color_stop(percentage(1.0), hexa(0xffffff, 0.0));
    p = p
        .fill_style(castle_core)
        .fill_rect(castle.0 - castle_core_w * 0.5, castle.1 - castle_h * 0.95, castle_core_w, castle_h * 0.95 + 0.15 * S);

    // Radiant burst ring & Tiny Swords sparkle flourish at the castle base.
    let burst = ease_out(phase(k, 0.0, 0.65));
    p = circle(p, castle, (0.22 + 0.95 * burst) * S)
        .stroke_color(hexa(palette::GOLD, 0.85 * (1.0 - burst)))
        .line_width(4.5 * px1)
        .stroke();
    p = circle(p, castle, 0.42 * S * fade).fill_color(hexa(0xffffff, 0.7 * fade)).fill();
    p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (castle.0, castle.1 - 0.18 * S), 1.25 * S, k);

    // Rising golden motes drifting up the sky beam.
    for i in 0..10u32 {
        let rx = (hash01(tile.0 as u32 * 53 + i * 7) - 0.5) * tile_half_w * 1.7;
        let climb = ease_out(k) * (1.5 + hash01(i * 19 + 3) * 4.2) * S;
        let at = (c.0 + rx, c.1 - climb);
        let sz = (0.12 + 0.07 * hash01(i * 11)) * S * fade;
        p = art::sparkle(p, at, sz).fill_color(hexa(if i % 2 == 0 { 0xffffff } else { palette::GOLD }, fade)).fill();
    }
    p
}

/// An arc of magic firing from `from`'s tile center into the knight on `to`.
fn magic_arc(mut p: Painter, g: &Game, from: TileId, to: TileId, resource: Resource, t: f32, px1: f32) -> Painter {
    let start = tile_pos(g, from);
    let end = piece_pos(g, to);
    let mid = lerp(start, end, 0.5);
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let len = dx.hypot(dy).max(1.0);
    // Arch gracefully upward perpendicular to the chord.
    let lift = (len * 0.42).clamp(1.1 * S, 3.2 * S);
    let ctrl = (mid.0 - dy / len * lift * 0.25, mid.1 - lift);
    let quad = |u: f32| {
        let v = 1.0 - u;
        (v * v * start.0 + 2.0 * v * u * ctrl.0 + u * u * end.0, v * v * start.1 + 2.0 * v * u * ctrl.1 + u * u * end.1)
    };
    let head_u = ease_in_out(phase(t, 0.0, 0.84));
    let tail_u = (head_u - 0.36).max(0.0);
    let fade = 1.0 - phase(t, 0.80, 1.0);
    let base = palette::resource(resource);
    let bright = palette::lighten(base, 0.55);

    if head_u > tail_u + 0.005 && fade > 0.0 {
        let steps = 14;
        for i in 0..steps {
            let u0 = tail_u + (head_u - tail_u) * (i as f32 / steps as f32);
            let u1 = tail_u + (head_u - tail_u) * ((i + 1) as f32 / steps as f32);
            let frac = (i + 1) as f32 / steps as f32;
            let (p0, p1) = (quad(u0), quad(u1));
            p = p
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(base, 0.45 * frac * fade))
                .line_width((0.30 * S * frac).max(3.0 * px1))
                .stroke()
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(bright, 0.82 * frac * fade))
                .line_width((0.16 * S * frac).max(2.0 * px1))
                .stroke()
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(0xffffff, 0.9 * frac * fade))
                .line_width((0.07 * S * frac).max(1.0 * px1))
                .stroke();
        }
        let head = quad(head_u);
        p = circle(p, head, 0.24 * S * fade).fill_color(hexa(palette::GOLD, 0.55 * fade)).fill();
        p = circle(p, head, 0.13 * S * fade).fill_color(hexa(0xffffff, 0.95 * fade)).fill();
        p = art::sparkle(p, head, 0.28 * S * fade).fill_color(hexa(0xffffff, fade)).fill();
    }

    // Impact burst on the knight as the arc arrives.
    let impact = phase(t, 0.72, 1.0);
    if impact > 0.0 {
        let e = ease_out(impact);
        let alpha = 1.0 - impact;
        p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, end, 0.95 * S, impact);
        p = circle(p, end, (0.18 + 0.72 * e) * S)
            .stroke_color(hexa(bright, alpha))
            .line_width(4.5 * px1)
            .stroke();
        for k in 0..8u32 {
            let ang = k as f32 * TAU / 8.0 + 0.35;
            let r = (0.2 + 0.65 * e) * S;
            p = art::sparkle(p, (end.0 + r * ang.cos(), end.1 + r * ang.sin()), 0.14 * S * alpha)
                .fill_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xffffff }, alpha))
                .fill();
        }
    }
    p
}

/// Dramatic ambush entrance for a bandit spawned by a Bandit's Hoard.
fn bandit_ambush(mut p: Painter, g: &Game, tile: TileId, t: f32, px1: f32) -> Painter {
    let at = piece_pos(g, tile);
    // Dark crimson vortex swirling on the tile before and during landing.
    let vortex = phase(t, 0.0, 0.55);
    let vortex_alpha = phase(t, 0.0, 0.15) * (1.0 - phase(t, 0.45, 0.75));
    if vortex_alpha > 0.0 {
        let r = S * (0.65 - 0.15 * vortex);
        p = circle(p, at, r).fill_color(hexa(0x1e0808, 0.55 * vortex_alpha)).fill();
        p = circle(p, at, r * 1.08)
            .stroke_color(hexa(palette::DANGER, 0.9 * vortex_alpha))
            .line_width(4.0 * px1)
            .stroke();
        for k in 0..6u32 {
            let ang = t * 10.0 + k as f32 * TAU / 6.0;
            let pt = (at.0 + r * 0.85 * ang.cos(), at.1 + r * 0.85 * ang.sin());
            p = circle(p, pt, 0.08 * S * vortex_alpha).fill_color(hexa(palette::DANGER, vortex_alpha)).fill();
        }
    }
    // Bandit slams down from above with scale overshoot.
    let drop = phase(t, 0.06, 0.36);
    let bounce = ease_out_back(drop);
    let lift = (1.0 - ease_out(drop)) * 1.45 * S;
    let scale = 1.0 + 0.55 * (1.0 - drop) + 0.16 * (PI * phase(t, 0.32, 0.55)).sin();
    let alpha = phase(t, 0.04, 0.16);
    let pos = (at.0, at.1 - lift);
    p = p
        .save()
        .global_alpha(alpha)
        .translate(pos.0, pos.1)
        .scale(scale.max(0.1), scale.max(0.1))
        .translate(-pos.0, -pos.1);
    p = art::bandit(p, pos, 0.22 * S, 0.095 * 0.22 * S);
    p = p.restore();
    let _ = bounce;

    // Shockwave rings, Tiny Swords cartoon explosion & jagged crimson slashes on impact.
    let slam = phase(t, 0.30, 0.85);
    if slam > 0.0 && slam < 1.0 {
        let e = ease_out(slam);
        let a = 1.0 - slam;
        p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, (at.0, at.1 - 0.12 * S), 1.35 * S, slam);
        p = circle(p, at, (0.2 + 1.05 * e) * S)
            .stroke_color(hexa(palette::DANGER, 0.95 * a))
            .line_width(6.0 * px1 * a + px1)
            .stroke();
        p = circle(p, at, (0.15 + 0.7 * e) * S)
            .stroke_color(hexa(0x1a1414, 0.85 * a))
            .line_width(4.0 * px1 * a + px1)
            .stroke();
        for k in 0..10u32 {
            let ang = k as f32 * TAU / 10.0 + 0.2;
            let (r0, r1) = ((0.22 + 0.35 * slam) * S, (0.42 + 0.82 * e) * S);
            p = p
                .begin_path()
                .move_to(at.0 + r0 * ang.cos(), at.1 + r0 * ang.sin())
                .line_to(at.0 + r1 * ang.cos(), at.1 + r1 * ang.sin())
                .stroke_color(hexa(if k % 2 == 0 { palette::DANGER } else { palette::GOLD }, a))
                .line_width(3.0 * px1)
                .stroke();
        }
    }

    // Bold callout pill rising above the ambushing bandit.
    let callout = phase(t, 0.30, 1.0);
    if callout > 0.0 {
        let y = at.1 - 0.42 * S - ease_out(callout) * 46.0 * px1;
        let ca = phase(callout, 0.0, 0.14) * (1.0 - phase(callout, 0.72, 1.0));
        let label = "Bandit Ambush!";
        let w = (label.chars().count() as f32 * 9.2 + 28.0) * px1;
        p = p.global_alpha(ca);
        p = art::rrect(p, (at.0, y), w, 30.0 * px1, 15.0 * px1)
            .fill_color(hex(0x7c1d18))
            .fill()
            .stroke_color(hex(palette::GOLD))
            .line_width(2.0 * px1)
            .stroke();
        p = text_at(p, label, (at.0, y), 15.0 * px1, 0xffffff, 900, px1).global_alpha(1.0);
    }
    p
}

/// Subtle living-ocean touches far out in the sea margins: foaming sea rocks,
/// shimmering wave glints, a drifting medieval caravel, and ocean clouds (all viewport-culled).
fn ocean_ambience(mut p: Painter, s: &Scene, px1: f32) -> Painter {
    let g = s.game;
    let now = s.now;
    if now <= 0.0 {
        return p;
    }
    let t = anim_secs(now);
    let rings = g.board.tiles.iter().map(|tl| tl.q.abs().max(tl.r.abs()).max((tl.q + tl.r).abs())).max().unwrap_or(2);
    let shore = (5.6 + (rings as f32 - 2.0) * 1.73) * S;
    let sea_frame = (t * AMBIENT_FPS).floor() as u32;
    // Animated foaming Tiny Swords sea rocks scattered in the surrounding waters.
    let rocks = (6 + rings) as u32;
    for i in 0..rocks {
        let ang = (i as f32 + hash01(i + 410) * 0.65) * TAU / rocks as f32;
        let d = shore + (0.4 + hash01(i + 510) * 2.8) * S;
        let (x, y) = (d * ang.cos() * 1.08, d * ang.sin());
        if !on_screen(s, (x, y), 0.7 * S) {
            continue;
        }
        let sp = sprites::WATER_ROCKS[(i as usize) % sprites::WATER_ROCKS.len()];
        let h = (0.38 + hash01(i + 610) * 0.18) * S;
        p = sprites::draw_centered_frame(p, sp, (x, y), h, sea_frame + i * 2);
    }
    // Gentle twinkling wave glints drifting slowly around the sea.
    for i in 0..10u32 {
        let ang = hash01(i * 41 + 9) * TAU + t * 0.012;
        let d = shore + (0.6 + hash01(i * 17 + 3) * 3.0) * S;
        let (x, y) = (d * ang.cos() * 1.08, d * ang.sin());
        if !on_screen(s, (x, y), 0.4 * S) {
            continue;
        }
        let shimmer = ((t * 1.6 + hash01(i * 23) * TAU).sin() * 0.5 + 0.5).powi(2);
        if shimmer > 0.15 {
            let r = (0.14 + 0.06 * hash01(i * 11)) * S;
            p = p
                .stroke_color(hexa(0xcff6f4, 0.24 * shimmer))
                .line_width(2.0 * px1)
                .begin_path()
                .arc(x, y, r, PI * 1.2, PI * 1.8)
                .stroke();
        }
    }
    // Periodic Tiny Swords water splashes breaking out across the surrounding sea.
    for i in 0..5u32 {
        let cycle = 3.6 + hash01(i * 31 + 17) * 1.8;
        let phase_t = ((t + hash01(i * 53 + 7) * cycle) % cycle) / 0.85;
        if phase_t >= 0.0 && phase_t <= 1.0 {
            let ang = (i as f32 + 0.35 + hash01(i * 19 + 4) * 0.45) * TAU / 5.0;
            let d = shore + (0.85 + hash01(i * 43 + 9) * 2.4) * S;
            let (sx, sy) = (d * ang.cos() * 1.08, d * ang.sin());
            if on_screen(s, (sx, sy), 0.7 * S) {
                p = sprites::draw_centered_progress(p, sprites::FX_SPLASH, (sx, sy), 0.52 * S, phase_t);
            }
        }
    }
    // A chunky Tiny Swords medieval caravel drifting peacefully outside the island.
    let boat_ang = t * 0.045 + 0.6;
    let boat_r = shore + 1.85 * S;
    let (bx, by) = (boat_r * boat_ang.cos() * 1.08, boat_r * boat_ang.sin());
    if on_screen(s, (bx, by), 0.8 * S) {
        let bob = (t * 2.4).sin() * 0.05 * S;
        let dir = if boat_ang.sin() > 0.0 { -1.0_f32 } else { 1.0 };
        let u = 0.20 * S;
        // Occasional bow wave splash as the caravel cuts through the swell.
        let bow_splash = ((t + 0.4) % 2.8) / 0.75;
        if bow_splash <= 1.0 {
            p = sprites::draw_centered_progress(
                p,
                sprites::FX_SPLASH,
                (bx + dir * 0.85 * u, by + bob + 0.42 * u),
                0.38 * S,
                bow_splash,
            );
        }
        p = p.save().translate(bx, by + bob).scale(dir, 1.0).line_join(LineJoin::Round).line_cap(LineCap::Round);
        p = p
            .stroke_color(hexa(0xffffff, 0.55))
            .line_width(1.8 * px1)
            .begin_path()
            .move_to(-1.55 * u, 0.42 * u)
            .line_to(-0.55 * u, 0.42 * u)
            .move_to(-1.25 * u, 0.56 * u)
            .line_to(-0.68 * u, 0.56 * u)
            .stroke();
        p = p
            .stroke_color(hex(palette::INK))
            .line_width(1.6 * px1)
            .begin_path()
            .move_to(0.0, 0.08 * u)
            .line_to(0.0, -1.32 * u)
            .stroke();
        p = poly(p, &[(0.0, -1.32 * u), (-0.52 * u, -1.16 * u), (0.0, -u)])
            .fill_color(hex(0xd94343))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(1.1 * px1)
            .stroke();
        p = poly(p, &[(-0.82 * u, 0.04 * u), (0.92 * u, 0.04 * u), (0.60 * u, 0.50 * u), (-0.60 * u, 0.50 * u)])
            .fill_color(hex(0x9b5e2c))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(1.3 * px1)
            .stroke();
        p = poly(p, &[(0.0, -0.02 * u), (0.0, -1.12 * u), (0.82 * u, -0.34 * u), (0.72 * u, -0.04 * u)])
            .fill_color(hex(0xfff9ea))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(1.2 * px1)
            .stroke();
        p = p.restore();
    }

    // Drifting Tiny Swords clouds floating peacefully over the surrounding ocean
    // outside the island coastline so they frame the sea without covering tiles.
    let cloud_count = (7 + rings) as u32;
    let ocean_span = shore + 5.2 * S;
    for i in 0..cloud_count {
        let sp = sprites::CLOUDS[(i as usize) % sprites::CLOUDS.len()];
        let speed = (0.14 + hash01(i * 19 + 5) * 0.16) * S;
        let base_x = (hash01(i * 31 + 11) - 0.5) * 2.0 * ocean_span;
        let x = ((base_x + t * speed + ocean_span).rem_euclid(2.0 * ocean_span)) - ocean_span;
        let y = (hash01(i * 47 + 19) - 0.5) * 2.0 * (shore + 3.8 * S);
        if !on_screen(s, (x, y), 2.8 * S) {
            continue;
        }
        let dist_from_center = (x / 1.06).hypot(y);
        let clear = ((dist_from_center - (shore - 0.25 * S)) / (1.5 * S)).clamp(0.0, 1.0);
        if clear > 0.04 {
            let h = (0.95 + hash01(i * 59 + 3) * 0.65) * S;
            let alpha = clear * (0.76 + hash01(i * 67 + 7) * 0.18);
            p = p.save().global_alpha(alpha);
            p = sprites::draw_board_centered(p, sp, (x, y), h).restore();
        }
    }
    p
}

/// Windfall cast: a wave of golden light rippling underneath the island,
/// visible ONLY along the interior edges (seams) between adjacent tiles.
fn windfall_under_wave(mut p: Painter, g: &Game, t: f32, px1: f32) -> Painter {
    let max_r = g
        .board
        .tiles
        .iter()
        .map(|tl| {
            let c = tile_pos(g, tl.id);
            c.0.hypot(c.1)
        })
        .fold(3.0 * S, f32::max);
    let band = 1.75 * S;
    let wave_r = ease_in_out(t) * (max_r + band * 1.4) - band * 0.35;
    let fade = phase(t, 0.0, 0.12) * (1.0 - phase(t, 0.82, 1.0));
    if fade <= 0.01 {
        return p;
    }
    let steps = 4;
    for edge in &g.board.edges {
        // Only interior edges between two tiles so the light shines strictly through the inter-tile seams!
        if edge.tiles.len() < 2 {
            continue;
        }
        let (a, b) = edge_ends(g, edge.id);
        let mid = lerp(a, b, 0.5);
        let d_mid = mid.0.hypot(mid.1);
        if (d_mid - wave_r).abs() > band + S {
            continue;
        }
        for i in 0..steps {
            let u0 = i as f32 / steps as f32;
            let u1 = (i + 1) as f32 / steps as f32;
            let p0 = lerp(a, b, u0);
            let p1 = lerp(a, b, u1);
            let m = lerp(p0, p1, 0.5);
            let dist = (m.0.hypot(m.1) - wave_r).abs();
            if dist >= band {
                continue;
            }
            let intensity = ((1.0 - dist / band).powi(2)) * fade;
            if intensity < 0.03 {
                continue;
            }
            p = p
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(palette::GOLD, 0.72 * intensity))
                .line_width((0.15 * S).max(4.0 * px1))
                .stroke()
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(0xfff6c2, 0.92 * intensity))
                .line_width((0.08 * S).max(2.2 * px1))
                .stroke()
                .begin_path()
                .move_to(p0.0, p0.1)
                .line_to(p1.0, p1.1)
                .stroke_color(hexa(0xffffff, 0.95 * intensity))
                .line_width((0.038 * S).max(1.2 * px1))
                .stroke();
        }
        // Subtle light spark peeking up from the brightest seams at the wave crest.
        let crest = (1.0 - (d_mid - wave_r).abs() / (band * 0.55)).clamp(0.0, 1.0) * fade;
        if crest > 0.45 && hash01(edge.id.0 as u32 * 31 + 7) > 0.55 {
            p = art::sparkle(p, mid, 0.14 * S * crest).fill_color(hexa(0xffffff, crest)).fill();
        }
    }
    p
}

/// Windfall payout: mini icons of each gained resource spiraling up from the
/// caster's tiles with golden sparkles.
fn windfall_swirl(mut p: Painter, g: &Game, player: PlayerId, gained: &Resources, t: f32, px1: f32) -> Painter {
    let resources: Vec<Resource> = Resource::ALL.into_iter().filter(|&r| gained.get(r) > 0).collect();
    if resources.is_empty() {
        return p;
    }
    // Anchor on one of the caster's settlements (or world origin if none).
    let origin = g
        .buildings
        .iter()
        .enumerate()
        .find_map(|(i, b)| b.filter(|b| b.owner == player).map(|_| vertex_pos(g, VertexId(i as u16))))
        .unwrap_or((0.0, 0.0));
    let alpha = phase(t, 0.0, 0.15) * (1.0 - phase(t, 0.72, 1.0));
    let lift = ease_out(t) * 1.45 * S;
    let spread = (0.3 + 0.65 * ease_out(t)) * S;
    for (i, r) in resources.into_iter().enumerate() {
        let ang = i as f32 * TAU / 4.0 + t * 5.2;
        let pos = (origin.0 + ang.cos() * spread, origin.1 - lift + ang.sin() * spread * 0.42);
        let pop = ease_out_back(phase(t, 0.0, 0.25)).max(0.05);
        p = p.save().global_alpha(alpha);
        p = art::resource_icon(p, r, pos, 24.0 * px1 * pop, 1.5 * px1);
        p = art::sparkle(p, (pos.0 + 10.0 * px1, pos.1 - 10.0 * px1), 6.0 * px1 * alpha)
            .fill_color(hexa(palette::GOLD, alpha))
            .fill();
        p = p.restore();
    }
    p
}

/// Per-spell cast flair: cracking frost ice, golden bounty shower, spinning
/// luck clover, or ward burst.
fn cast_spell_anim(mut p: Painter, g: &Game, tile: TileId, spell: Spell, t: f32, px1: f32) -> Painter {
    let c = tile_pos(g, tile);
    let e = ease_out(t);
    let (_, deep, glow) = art::spell_colors(spell);
    match spell {
        Spell::Frost => {
            // Jagged ice cracks spider-webbing out from the tile center to all 6 corners.
            let corners = hex_points(c, S * 0.95);
            let crack_k = ease_out(phase(t, 0.0, 0.5));
            let fade = 1.0 - phase(t, 0.65, 1.0);
            p = poly(p, &corners).fill_color(hexa(0xdaf3ff, 0.55 * fade)).fill();
            for (i, &corner) in corners.iter().enumerate() {
                let mid = lerp(c, corner, 0.52);
                let perp = (-(corner.1 - c.1), corner.0 - c.0);
                let jig = if i % 2 == 0 { 0.14 } else { -0.14 };
                let kink = (mid.0 + perp.0 * jig, mid.1 + perp.1 * jig);
                let end = if crack_k < 0.5 {
                    lerp(c, kink, crack_k * 2.0)
                } else {
                    lerp(kink, corner, (crack_k - 0.5) * 2.0)
                };
                p = p
                    .begin_path()
                    .move_to(c.0, c.1)
                    .line_to(if crack_k < 0.5 { end.0 } else { kink.0 }, if crack_k < 0.5 { end.1 } else { kink.1 });
                if crack_k >= 0.5 {
                    p = p.line_to(end.0, end.1);
                }
                p = p.stroke_color(hexa(0xffffff, 0.95 * fade)).line_width(3.0 * px1).stroke();
                if crack_k > 0.55 {
                    let branch = (kink.0 + perp.0 * (-jig * 1.4), kink.1 + perp.1 * (-jig * 1.4));
                    p = p
                        .begin_path()
                        .move_to(kink.0, kink.1)
                        .line_to(branch.0, branch.1)
                        .stroke_color(hexa(glow, 0.85 * fade))
                        .line_width(2.0 * px1)
                        .stroke();
                }
            }
            // Frost mist & drifting snowflakes.
            for k in 0..10u32 {
                let ang = k as f32 * TAU / 10.0 + 0.15;
                let r = (0.25 + 0.95 * e) * S;
                let at = (c.0 + r * ang.cos(), c.1 + r * ang.sin());
                p = art::snowflake(p, at, 0.13 * S * (1.0 - t) + px1, 0xffffff, 1.6 * px1);
            }
            let pop = ease_out_back(phase(t, 0.0, 0.35)).max(0.01);
            p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, c, 1.35 * S, t);
            let p = p.global_alpha(1.0 - phase(t, 0.72, 1.0));
            art::spell_emblem(p, spell, c, 0.40 * S * pop, 2.0 * px1).global_alpha(1.0)
        }
        Spell::Bounty => {
            // Golden sunbeam + showering coins & sparkles.
            let fade = 1.0 - phase(t, 0.7, 1.0);
            let beam = CanvasGradient::linear(point(px(c.0), px(c.1 - 2.6 * S)), point(px(c.0), px(c.1 + 0.5 * S)))
                .add_color_stop(percentage(0.0), hexa(0xffffff, 0.0))
                .add_color_stop(percentage(0.55), hexa(0xffe58a, 0.35 * fade))
                .add_color_stop(percentage(1.0), hexa(palette::GOLD, 0.55 * fade));
            p = p.fill_style(beam).fill_rect(c.0 - 0.85 * S, c.1 - 2.6 * S, 1.7 * S, 3.1 * S);
            p = poly(p, &hex_points(c, S * (0.92 + 0.75 * e)))
                .stroke_color(hexa(palette::GOLD, 1.0 - t))
                .line_width(5.5 * px1 * (1.0 - t) + px1)
                .stroke();
            p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (c.0, c.1 - 0.1 * S), 1.45 * S, t);
            for k in 0..10u32 {
                let x = c.0 + (hash01(tile.0 as u32 * 23 + k) - 0.5) * 1.3 * S;
                let fall = ease_in_out(phase(t, k as f32 * 0.03, 0.7 + k as f32 * 0.03));
                let y = c.1 - 1.2 * S + fall * 1.6 * S;
                let a = phase(fall, 0.0, 0.2) * (1.0 - phase(fall, 0.75, 1.0));
                p = circle(p, (x, y), 0.08 * S)
                    .fill_color(hexa(palette::GOLD, a))
                    .fill()
                    .stroke_color(hexa(0xffffff, a))
                    .line_width(1.2 * px1)
                    .stroke();
            }
            let pop = ease_out_back(phase(t, 0.0, 0.35)).max(0.01);
            let p = p.global_alpha(1.0 - phase(t, 0.7, 1.0));
            art::spell_emblem(p, spell, c, 0.42 * S * pop, 2.0 * px1).global_alpha(1.0)
        }
        Spell::Luck | Spell::SeaMist => {
            // Spinning emblem dropping onto the hex with bright gleam.
            let spin = (1.0 - ease_out(phase(t, 0.0, 0.6))) * TAU * 1.5;
            let pop = ease_out_back(phase(t, 0.0, 0.42)).max(0.01);
            let fade = 1.0 - phase(t, 0.72, 1.0);
            p = poly(p, &hex_points(c, S * (0.9 + 0.85 * e)))
                .stroke_color(hexa(glow, 1.0 - t))
                .line_width(5.5 * px1 * (1.0 - t) + px1)
                .stroke();
            p = sprites::draw_centered_progress(p, sprites::FX_HEAL, c, 1.40 * S, t);
            for k in 0..8u32 {
                let ang = k as f32 * TAU / 8.0 + t * 4.0;
                let r = (0.3 + 0.85 * e) * S;
                p = art::sparkle(p, (c.0 + r * ang.cos(), c.1 + r * ang.sin()), 0.14 * S * (1.0 - t) + px1)
                    .fill_color(hexa(if k % 2 == 0 { glow } else { palette::GOLD }, 1.0 - t * 0.5))
                    .fill();
            }
            p = p.save().global_alpha(fade).translate(c.0, c.1 - 0.08 * S).rotate(spin).scale(pop, pop);
            p = art::spell_emblem(p, spell, (0.0, 0.0), 0.44 * S, 2.0 * px1);
            p.restore().global_alpha(1.0)
        }
        Spell::Bolt | Spell::Siphon => {
            // Crackling violet-white sky & ground lightning flash + Tiny Swords `FX_ARCANE`.
            let strike = phase(t, 0.0, 0.28);
            let fade = 1.0 - phase(t, 0.40, 1.0);
            p = poly(p, &hex_points(c, S * 0.96)).fill_color(hexa(0xffffff, 0.55 * fade)).fill();
            p = poly(p, &hex_points(c, S * (0.85 + 0.80 * e)))
                .stroke_color(hexa(glow, 1.0 - t))
                .line_width(5.5 * px1 * (1.0 - t) + px1)
                .stroke();
            // Twin jagged arcane lightning forks converging onto the hex center.
            if fade > 0.02 {
                for fork in [-1.0_f32, 1.0] {
                    let top = (c.0 + fork * 0.42 * S, c.1 - 1.65 * S);
                    let mut pts = Vec::with_capacity(6);
                    for i in 0..=5 {
                        let u = (i as f32 / 5.0) * strike;
                        let base = lerp(top, c, u);
                        let jit = if i == 0 || i == 5 {
                            0.0
                        } else {
                            let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                            s * fork * (0.14 + 0.08 * hash01(tile.0 as u32 * 23 + i as u32)) * S
                        };
                        pts.push((base.0 + jit, base.1));
                    }
                    let stroke_fork = |mut p: Painter, col: u32, a: f32, w: f32| {
                        p = p.begin_path();
                        for (i, &(x, y)) in pts.iter().enumerate() {
                            p = if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
                        }
                        p.stroke_color(hexa(col, a)).line_width(w).stroke()
                    };
                    p = stroke_fork(p, deep, 0.72 * fade, 7.5 * px1);
                    p = stroke_fork(p, glow, 0.92 * fade, 4.2 * px1);
                    p = stroke_fork(p, 0xffffff, 0.98 * fade, 2.0 * px1);
                }
            }
            p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, c, 1.50 * S, t);
            for k in 0..8u32 {
                let ang = k as f32 * TAU / 8.0 + 0.25;
                let r0 = (0.20 + 0.35 * t) * S;
                let r1 = (0.40 + 0.75 * e) * S;
                p = p
                    .begin_path()
                    .move_to(c.0 + r0 * ang.cos(), c.1 + r0 * ang.sin())
                    .line_to(c.0 + r1 * ang.cos(), c.1 + r1 * ang.sin())
                    .stroke_color(hexa(if k % 2 == 0 { glow } else { 0xffffff }, 1.0 - t))
                    .line_width(2.5 * px1)
                    .stroke();
            }
            p
        }
        Spell::Shatter | Spell::RuinTide => {
            // Fiery seismic fracture: radial shatter cracks + `FX_BOOM2` + crackling `FX_FIRE1` + flying debris!
            let crack_k = ease_out(phase(t, 0.0, 0.42));
            let fade = 1.0 - phase(t, 0.62, 1.0);
            p = poly(p, &hex_points(c, S * 0.96)).fill_color(hexa(0xff8652, 0.45 * fade)).fill();
            p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (c.0, c.1 + 0.12 * S), 1.48 * S, t);
            p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, c, 1.55 * S, phase(t, 0.0, 0.88));
            if fade > 0.02 {
                for i in 0..6u32 {
                    let ang = i as f32 * TAU / 6.0 + 0.3;
                    let mid = (c.0 + ang.cos() * 0.44 * S * crack_k, c.1 + ang.sin() * 0.44 * S * crack_k);
                    let tip = (
                        c.0 + (ang + 0.16).cos() * 0.90 * S * crack_k,
                        c.1 + (ang + 0.16).sin() * 0.90 * S * crack_k,
                    );
                    p = p
                        .begin_path()
                        .move_to(c.0, c.1)
                        .line_to(mid.0, mid.1)
                        .line_to(tip.0, tip.1)
                        .stroke_color(hexa(deep, 0.95 * fade))
                        .line_width(4.2 * px1)
                        .stroke()
                        .stroke_color(hexa(0xffd066, 0.90 * fade))
                        .line_width(1.8 * px1)
                        .stroke();
                }
                let f_frame = (t * 16.0).floor() as u32;
                p = p.save().global_alpha(fade);
                p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (c.0 - 0.24 * S, c.1 + 0.16 * S), 0.56 * S, f_frame);
                p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (c.0 + 0.22 * S, c.1 + 0.10 * S), 0.52 * S, f_frame + 3);
                p = p.restore();
            }
            for k in 0..8u32 {
                let ang = k as f32 * TAU / 8.0 + hash01(tile.0 as u32 * 31 + k) * 0.4;
                let dist = (0.18 + 0.78 * e) * S;
                let sx = c.0 + ang.cos() * dist;
                let sy = c.1 + ang.sin() * dist - (PI * t).sin() * 0.36 * S;
                p = art::rrect(p, (sx, sy), 0.10 * S * (1.0 - t * 0.5), 0.08 * S * (1.0 - t * 0.5), 0.02 * S)
                    .fill_color(hexa(if k % 2 == 0 { 0xb8c3cf } else { 0xff9a44 }, 1.0 - t))
                    .fill();
            }
            p
        }
        Spell::Mend | Spell::KnitBone => {
            // Tiny Swords Monk-inspired restoration bloom: radiant emerald-gold `FX_HEAL` + rising `+` glints.
            let fade = 1.0 - phase(t, 0.70, 1.0);
            p = poly(p, &hex_points(c, S * (0.90 + 0.70 * e)))
                .stroke_color(hexa(glow, 0.9 * (1.0 - t)))
                .line_width(5.0 * px1 * (1.0 - t) + px1)
                .stroke();
            p = circle(p, c, (0.28 + 0.58 * e) * S)
                .fill_color(hexa(0x6ae89e, 0.22 * fade))
                .fill();
            p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (c.0, c.1 - 0.10 * S), 1.62 * S, t);
            for k in 0..7u32 {
                let local = phase(t, k as f32 * 0.06, 0.72 + k as f32 * 0.04);
                if local > 0.0 && local < 1.0 {
                    let ang = k as f32 * TAU / 7.0 + 0.4;
                    let r = (0.22 + 0.42 * hash01(tile.0 as u32 * 13 + k)) * S;
                    let px_ = c.0 + ang.cos() * r;
                    let py_ = c.1 + ang.sin() * r * 0.65 - ease_out(local) * 0.65 * S;
                    let a = phase(local, 0.0, 0.2) * (1.0 - phase(local, 0.65, 1.0));
                    let col = if k % 2 == 0 { 0x6ae89e } else { palette::GOLD };
                    p = art::heal_plus(p, (px_, py_), 0.10 * S, col, a, 1.4 * px1);
                }
            }
            p
        }
        Spell::Ward | Spell::FogShroud => {
            // Hexagonal runic ward barrier snapping open with `FX_ARCANE` & glowing corner runes.
            let snap = ease_out_back(phase(t, 0.0, 0.36)).max(0.05);
            let fade = 1.0 - phase(t, 0.68, 1.0);
            p = poly(p, &hex_points(c, S * 0.94 * snap))
                .fill_color(hexa(glow, 0.30 * fade))
                .fill()
                .stroke_color(hexa(0xffffff, 0.92 * fade))
                .line_width(4.2 * px1)
                .stroke();
            p = poly(p, &hex_points(c, S * (0.94 + 0.68 * e)))
                .stroke_color(hexa(glow, 0.85 * (1.0 - t)))
                .line_width(4.5 * px1 * (1.0 - t) + px1)
                .stroke();
            p = art::rune_circle(p, c, 0.68 * S * snap, t * 2.2, glow, fade, px1);
            p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, c, 1.40 * S, t);
            let pop = ease_out_back(phase(t, 0.0, 0.35)).max(0.01);
            let p = p.global_alpha(fade);
            art::spell_emblem(p, spell, c, 0.40 * S * pop, 2.0 * px1).global_alpha(1.0)
        }
        Spell::SummonWolf
        | Spell::SummonGiant
        | Spell::RaiseDead
        | Spell::RaiseSeaColossus
        | Spell::PressGang => {
            // Arcane conjuring portal: spinning rune circle -> `FX_ARCANE` swirl -> `FX_DUST2` landing cloud!
            let portal = ease_out_back(phase(t, 0.0, 0.32)).max(0.05);
            let fade = 1.0 - phase(t, 0.68, 1.0);
            let big = matches!(spell, Spell::SummonGiant | Spell::RaiseSeaColossus);
            let ring_r = if big { 0.86 * S } else { 0.72 * S };
            p = art::rune_circle(p, (c.0, c.1 + 0.10 * S), ring_r * portal, t * 4.5, 0xa876ff, fade, px1);
            p = sprites::draw_centered_progress(
                p,
                sprites::FX_ARCANE,
                c,
                if big { 1.70 * S } else { 1.42 * S },
                phase(t, 0.0, 0.82),
            );
            let dust_t = phase(t, 0.14, 1.0);
            if dust_t > 0.0 {
                p = sprites::draw_centered_progress(
                    p,
                    sprites::FX_DUST2,
                    (c.0, c.1 + 0.14 * S),
                    if big { 1.60 * S } else { 1.25 * S },
                    dust_t,
                );
            }
            for k in 0..8u32 {
                let ang = k as f32 * TAU / 8.0 + t * 3.5;
                let r = (0.28 + 0.78 * e) * S;
                p = art::sparkle(p, (c.0 + r * ang.cos(), c.1 + r * ang.sin()), 0.13 * S * (1.0 - t) + px1)
                    .fill_color(hexa(if k % 2 == 0 { 0xc9a3ff } else { palette::GOLD }, 1.0 - t * 0.5))
                    .fill();
            }
            p
        }
        _ => {
            let mut p = poly(p, &hex_points(c, S * 0.96)).fill_color(hexa(0xffffff, 0.6 * (1.0 - t))).fill();
            p = poly(p, &hex_points(c, S * (0.9 + 0.9 * e)))
                .stroke_color(hexa(glow, 1.0 - t))
                .line_width(6.0 * px1 * (1.0 - t) + px1)
                .stroke();
            p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, c, 1.45 * S, t);
            for k in 0..12 {
                let ang = k as f32 * TAU / 12.0 + 0.2;
                let r = (0.3 + 1.1 * e) * S;
                let at = (c.0 + r * ang.cos(), c.1 + r * ang.sin());
                p = art::sparkle(p, at, 0.14 * S * (1.0 - t) + px1)
                    .fill_color(hexa(if k % 2 == 0 { glow } else { 0xffffff }, 1.0 - t * 0.6))
                    .fill();
            }
            let pop = ease_out_back(phase(t, 0.0, 0.35)).max(0.01);
            let p = p.global_alpha(1.0 - phase(t, 0.7, 1.0));
            let _ = deep;
            art::spell_emblem(p, spell, c, 0.42 * S * pop, 2.0 * px1).global_alpha(1.0)
        }
    }
}

/// Lure spell: a glowing bait-and-hook line casts from `to` out to `from` and
/// reels the bandit across.
fn lure_hook(mut p: Painter, g: &Game, from: TileId, to: TileId, t: f32, px1: f32) -> Painter {
    let start = piece_pos(g, to);
    let target = piece_pos(g, from);
    let mid = lerp(start, target, 0.5);
    let ctrl = (mid.0, mid.1 - 0.9 * S);
    let quad = |u: f32| {
        let v = 1.0 - u;
        (
            v * v * start.0 + 2.0 * v * u * ctrl.0 + u * u * target.0,
            v * v * start.1 + 2.0 * v * u * ctrl.1 + u * u * target.1,
        )
    };
    let (_, deep, glow) = art::spell_colors(Spell::Lure);
    // Cast out (0..0.34), then reel back in (0.34..0.92).
    let tip_u = if t < 0.34 {
        ease_out(phase(t, 0.0, 0.34))
    } else {
        1.0 - ease_in_out(phase(t, 0.34, 0.92))
    };
    let fade = 1.0 - phase(t, 0.86, 1.0);
    if tip_u > 0.02 && fade > 0.01 {
        let steps = 12;
        p = p.begin_path().move_to(start.0, start.1);
        for i in 1..=steps {
            let pt = quad(tip_u * (i as f32 / steps as f32));
            p = p.line_to(pt.0, pt.1);
        }
        p = p.stroke_color(hexa(glow, 0.85 * fade)).line_width(4.0 * px1).stroke();
        p = p.stroke_color(hexa(0xffffff, 0.9 * fade)).line_width(1.8 * px1).stroke();

        // Glowing golden hook at the tip.
        let tip = quad(tip_u);
        p = circle(p, tip, 0.14 * S)
            .fill_color(hexa(palette::GOLD, 0.9 * fade))
            .fill()
            .stroke_color(hexa(deep, fade))
            .line_width(2.0 * px1)
            .stroke();
        p = art::sparkle(p, tip, 0.22 * S * fade).fill_color(hexa(0xffffff, fade)).fill();
    }
    // Landing bait flash on destination tile.
    let bait = phase(t, 0.0, 0.3);
    p = circle(p, start, (0.2 + 0.55 * ease_out(bait)) * S)
        .stroke_color(hexa(glow, (1.0 - bait) * fade))
        .line_width(3.5 * px1)
        .stroke();
    p
}

/// Ward strike: a crisp jagged arcane lightning bolt zapping from the Ward's
/// center tile straight onto the felled intruder.
fn ward_zap(mut p: Painter, g: &Game, from: TileId, to: TileId, color: u32, t: f32, px1: f32) -> Painter {
    let end = piece_pos(g, to);
    let start = if from == to { (end.0, end.1 - 2.6 * S) } else { tile_pos(g, from) };
    let (_, deep, glow) = art::spell_colors(Spell::Ward);
    let strike = phase(t, 0.0, 0.25);
    let fade = 1.0 - phase(t, 0.28, 1.0);
    if fade <= 0.01 {
        return p;
    }
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len = dx.hypot(dy).max(1.0);
    let perp = (-dy / len, dx / len);
    let segs = 6;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let u = (i as f32 / segs as f32) * strike;
        let base = lerp(start, end, u);
        let jitter = if i == 0 || i == segs {
            0.0
        } else {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            sign * (0.14 + 0.1 * hash01(to.0 as u32 * 19 + i as u32 + (t * 20.0) as u32)) * S
        };
        pts.push((base.0 + perp.0 * jitter, base.1 + perp.1 * jitter));
    }
    let draw_bolt = |mut p: Painter, col: u32, alpha: f32, width: f32| {
        p = p.begin_path();
        for (i, &(x, y)) in pts.iter().enumerate() {
            p = if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
        }
        p.stroke_color(hexa(col, alpha)).line_width(width).stroke()
    };
    p = draw_bolt(p, deep, 0.65 * fade, 9.0 * px1);
    p = draw_bolt(p, glow, 0.9 * fade, 5.0 * px1);
    p = draw_bolt(p, 0xffffff, 0.98 * fade, 2.2 * px1);

    // Electric impact ring, Tiny Swords arcane explosion & sparks at the struck piece.
    let hit_k = phase(t, 0.12, 1.0);
    let e = ease_out(hit_k);
    if hit_k > 0.0 {
        p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, end, 1.25 * S, hit_k);
    }
    p = circle(p, end, (0.18 + 0.78 * e) * S)
        .stroke_color(hexa(glow, fade))
        .line_width(4.5 * px1)
        .stroke();
    p = circle(p, end, 0.24 * S * fade).fill_color(hexa(0xffffff, 0.85 * fade)).fill();
    let _ = color;
    p
}

/// Live pose offset, scale, tilt, and hit-flash alpha for a unit participating
/// in a running attack, mage spell cast, or receiving a hit.
fn unit_combat_pose(
    anims: &[Anim],
    now: f64,
    unit_id: UnitId,
    unit_tile: TileId,
) -> ((f32, f32), (f32, f32), f32, f32) {
    let mut off = (0.0_f32, 0.0_f32);
    let mut scale = (1.0_f32, 1.0_f32);
    let mut tilt = 0.0_f32;

    for a in anims.iter().filter(|a| a.running(now)) {
        let t = a.t(now);
        match &a.kind {
            AnimKind::ArrowShot { attacker, from, to, .. } if *attacker == Some(unit_id) => {
                let dx = to.0 - from.0;
                let dy = to.1 - from.1;
                let len = dx.hypot(dy).max(1.0);
                let (ux, uy) = (dx / len, dy / len);
                let facing = if dx >= 0.0 { 1.0_f32 } else { -1.0 };
                // Tiny Swords Archer bow-draw anticipation -> crisp forward snap on loose.
                if t < 0.24 {
                    let draw = ease_in_out(phase(t, 0.0, 0.24));
                    off.0 -= ux * 0.11 * S * draw;
                    off.1 -= uy * 0.09 * S * draw;
                    scale.0 *= 1.0 - 0.09 * draw;
                    scale.1 *= 1.0 + 0.08 * draw;
                    tilt -= facing * 0.14 * draw;
                } else if t < 0.50 {
                    let snap = (PI * phase(t, 0.22, 0.48)).sin();
                    off.0 += ux * 0.07 * S * snap;
                    off.1 += uy * 0.05 * S * snap;
                    scale.0 *= 1.0 + 0.08 * snap;
                    scale.1 *= 1.0 - 0.06 * snap;
                    tilt += facing * 0.10 * snap;
                }
            }
            AnimKind::Clash { attacker, attacker_kind, from, to, .. } if *attacker == Some(unit_id) => {
                let dx = to.0 - from.0;
                let dy = to.1 - from.1;
                let dist = dx.hypot(dy).max(1.0);
                let (ux, uy) = (dx / dist, dy / dist);
                let reach = dist.min(1.55 * S);
                let facing = if dx >= 0.0 { 1.0_f32 } else { -1.0 };
                match attacker_kind {
                    UnitKind::BatteringRam => {
                        // Heavy siege wind-up pull-back, thunderous ram charge, squash on slam, slow recoil.
                        if t < 0.26 {
                            let pull = ease_in_out(phase(t, 0.0, 0.26));
                            off.0 -= ux * 0.18 * S * pull;
                            off.1 -= uy * 0.14 * S * pull;
                            scale.0 *= 1.0 - 0.08 * pull;
                            scale.1 *= 1.0 + 0.06 * pull;
                        } else if t < 0.50 {
                            let charge = ease_in(phase(t, 0.26, 0.48));
                            let d = lerp((-0.18 * S, 0.0), (0.60 * reach, 0.0), charge).0;
                            off.0 += ux * d;
                            off.1 += uy * d;
                            scale.0 *= 1.0 + 0.14 * charge;
                            scale.1 *= 1.0 - 0.10 * charge;
                        } else {
                            let rec = ease_out(phase(t, 0.50, 0.96));
                            let squash = (PI * phase(t, 0.48, 0.68)).sin();
                            let d = 0.60 * reach * (1.0 - rec);
                            off.0 += ux * d;
                            off.1 += uy * d;
                            scale.0 *= 1.0 - 0.16 * squash;
                            scale.1 *= 1.0 + 0.18 * squash;
                        }
                    }
                    UnitKind::Giant => {
                        // Towering overhead wind-up lift -> crushing ground-pound slam.
                        if t < 0.28 {
                            let lift = ease_out(phase(t, 0.0, 0.28));
                            off.0 -= ux * 0.08 * S * lift;
                            off.1 -= 0.24 * S * lift;
                            scale.0 *= 1.0 - 0.10 * lift;
                            scale.1 *= 1.0 + 0.18 * lift;
                            tilt -= facing * 0.14 * lift;
                        } else if t < 0.50 {
                            let slam = ease_in(phase(t, 0.28, 0.48));
                            off.0 += ux * (0.48 * reach * slam);
                            off.1 += uy * (0.48 * reach * slam) - 0.24 * S * (1.0 - slam);
                            tilt += facing * 0.22 * slam;
                        } else {
                            let rec = ease_out(phase(t, 0.50, 0.95));
                            let squash = (PI * phase(t, 0.46, 0.70)).sin();
                            off.0 += ux * (0.48 * reach * (1.0 - rec));
                            off.1 += uy * (0.48 * reach * (1.0 - rec));
                            scale.0 *= 1.0 + 0.20 * squash;
                            scale.1 *= 1.0 - 0.18 * squash;
                            tilt += facing * 0.18 * (1.0 - rec);
                        }
                    }
                    UnitKind::Wolf => {
                        // Nimble crouch -> high parabolic feral pounce -> agile hop back.
                        if t < 0.18 {
                            let crouch = ease_out(phase(t, 0.0, 0.18));
                            off.0 -= ux * 0.10 * S * crouch;
                            scale.0 *= 1.0 + 0.10 * crouch;
                            scale.1 *= 1.0 - 0.14 * crouch;
                        } else if t < 0.50 {
                            let pounce = ease_in_out(phase(t, 0.18, 0.46));
                            let hop = (PI * pounce).sin() * 0.28 * S;
                            off.0 += ux * (0.62 * reach * pounce);
                            off.1 += uy * (0.62 * reach * pounce) - hop;
                            scale.0 *= 1.0 + 0.14 * (PI * pounce).sin();
                            scale.1 *= 1.0 - 0.08 * (PI * pounce).sin();
                            tilt += facing * 0.18 * (PI * pounce).sin();
                        } else {
                            let rec = ease_out(phase(t, 0.50, 0.90));
                            let hop = (PI * rec).sin() * 0.14 * S;
                            off.0 += ux * (0.62 * reach * (1.0 - rec));
                            off.1 += uy * (0.62 * reach * (1.0 - rec)) - hop;
                        }
                    }
                    _ => {
                        // Knight / Warrior: crisp Tiny Swords wind-up -> swift dash slash -> poised recovery.
                        if t < 0.18 {
                            let wind = ease_out(phase(t, 0.0, 0.18));
                            off.0 -= ux * 0.10 * S * wind;
                            off.1 -= uy * 0.08 * S * wind;
                            tilt -= facing * 0.16 * wind;
                        } else if t < 0.48 {
                            let dash = ease_out(phase(t, 0.18, 0.45));
                            off.0 += ux * (0.56 * reach * dash);
                            off.1 += uy * (0.56 * reach * dash);
                            scale.0 *= 1.0 + 0.12 * dash;
                            scale.1 *= 1.0 - 0.08 * dash;
                            tilt += facing * 0.22 * dash;
                        } else {
                            let rec = ease_out(phase(t, 0.48, 0.92));
                            off.0 += ux * (0.56 * reach * (1.0 - rec));
                            off.1 += uy * (0.56 * reach * (1.0 - rec));
                            tilt += facing * 0.16 * (1.0 - rec);
                        }
                    }
                }
            }
            AnimKind::MageCast { caster, .. } if *caster == Some(unit_id) => {
                // Arcane levitation bob + energetic release flourish as the spell leaves the staff.
                let float = (PI * phase(t, 0.0, 0.56)).sin();
                let burst = (PI * phase(t, 0.24, 0.46)).sin();
                off.1 -= 0.13 * S * float;
                scale.0 *= 1.0 + 0.07 * burst;
                scale.1 *= 1.0 + 0.10 * burst;
            }
            _ => {}
        }
    }

    let (hit_off, hit_flash) = target_hit_reaction(anims, now, unit_tile, Some(unit_id));
    off.0 += hit_off.0;
    off.1 += hit_off.1;
    (off, scale, tilt, hit_flash)
}

/// Knockback nudge + white impact flash for any defender (unit or robber) on `tile`
/// when an arrow or melee blow lands.
fn target_hit_reaction(
    anims: &[Anim],
    now: f64,
    tile: TileId,
    self_unit: Option<UnitId>,
) -> ((f32, f32), f32) {
    let mut off = (0.0_f32, 0.0_f32);
    let mut flash = 0.0_f32;
    for a in anims.iter().filter(|a| a.running(now)) {
        let t = a.t(now);
        let hit_spec = match &a.kind {
            AnimKind::ArrowShot { attacker, from, to, target_tile, .. }
                if *target_tile == Some(tile) && (*attacker != self_unit || self_unit.is_none()) =>
            {
                Some((*from, *to, phase(t, 0.62, 0.94)))
            }
            AnimKind::Clash { attacker, from, to, target_tile, .. }
                if *target_tile == Some(tile) && (*attacker != self_unit || self_unit.is_none()) =>
            {
                Some((*from, *to, phase(t, 0.44, 0.84)))
            }
            _ => None,
        };
        if let Some((from, to, k)) = hit_spec
            && k > 0.0
            && k < 1.0
        {
            let dx = to.0 - from.0;
            let dy = to.1 - from.1;
            let len = dx.hypot(dy).max(1.0);
            let recoil = (PI * k).sin() * (1.0 - k * 0.5);
            let shake = (k * TAU * 3.0).sin() * (1.0 - k) * 0.06 * S;
            off.0 += (dx / len) * 0.14 * S * recoil + (-dy / len) * shake;
            off.1 += (dy / len) * 0.14 * S * recoil + (dx / len) * shake;
            flash = flash.max(1.0 - phase(k, 0.0, 0.55));
        }
    }
    (off, flash)
}

/// Unit-specific melee & siege combat VFX inspired by Tiny Swords Warrior slashes,
/// siege ram impacts, colossus club smashes, and feral wolf claw rends.
#[allow(clippy::too_many_arguments)]
fn clash_anim(
    mut p: Painter,
    attacker_kind: UnitKind,
    from: (f32, f32),
    to: (f32, f32),
    attacker_color: u32,
    _defender_color: Option<u32>,
    t: f32,
    px1: f32,
) -> Painter {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let ang = dy.atan2(dx);
    let hit_pt = lerp(from, to, 0.82);

    match attacker_kind {
        UnitKind::BatteringRam => {
            // Rolling charge dust puff at wheels during wind-up & charge.
            let charge_k = phase(t, 0.16, 0.54);
            if charge_k > 0.0 && charge_k < 1.0 {
                let trail = lerp(from, to, charge_k * 0.45);
                p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (trail.0, trail.1 + 0.18 * S), 0.56 * S, charge_k);
            }
            // Thunderous ram slam impact!
            let k = phase(t, 0.44, 1.0);
            if k > 0.0 {
                let e = ease_out(k);
                let a = 1.0 - k;
                p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (to.0, to.1 + 0.10 * S), 1.48 * S, k);
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, to, 1.32 * S, phase(k, 0.0, 0.90));
                // Heavy shockwave rings radiating from the ram head.
                p = circle(p, to, (0.18 + 0.82 * e) * S)
                    .stroke_color(hexa(0xffe082, 0.92 * a))
                    .line_width((5.5 * a + 1.2) * px1)
                    .stroke();
                p = circle(p, to, (0.12 + 0.52 * e) * S)
                    .stroke_color(hexa(0xffffff, 0.85 * a))
                    .line_width((3.2 * a + 1.0) * px1)
                    .stroke();
                // Flying wood splinters & stone chips bursting forward in a cone.
                for i in 0..8u32 {
                    let spread = ang + (i as f32 - 3.5) * 0.28;
                    let dist = (0.16 + 0.72 * e) * S;
                    let sx = to.0 + spread.cos() * dist;
                    let sy = to.1 + spread.sin() * dist + 0.24 * S * k * k;
                    let col = if i % 2 == 0 { 0xc98842 } else { 0xd0dae4 };
                    p = art::rrect(p, (sx, sy), 0.10 * S * a + 2.0 * px1, 0.055 * S * a + px1, 0.015 * S)
                        .fill_color(hexa(col, a))
                        .fill();
                }
            }
            p
        }
        UnitKind::Giant => {
            // Massive overhead club smash arc swinging down onto the target!
            let swing = phase(t, 0.26, 0.62);
            if swing > 0.0 && swing < 1.0 {
                let sweep = ease_out(phase(swing, 0.0, 0.65));
                let fade = 1.0 - phase(swing, 0.55, 1.0);
                let dir = if dx >= 0.0 { 1.0_f32 } else { -1.0 };
                let start_a = -PI * 0.5 - dir * 1.1;
                p = art::slash_arc(
                    p,
                    lerp(from, to, 0.60),
                    0.72 * S,
                    start_a,
                    dir * 2.15 * sweep,
                    0.26 * S,
                    0xffd078,
                    fade,
                );
            }
            // Earth-shaking crater shockwave + Tiny Swords dust & boom!
            let k = phase(t, 0.44, 1.0);
            if k > 0.0 {
                let e = ease_out(k);
                let a = 1.0 - k;
                p = art::ellipse(p, (to.0, to.1 + 0.14 * S), (0.24 + 0.88 * e) * S, (0.14 + 0.46 * e) * S, 0.0)
                    .stroke_color(hexa(0xe8bc7a, 0.90 * a))
                    .line_width((5.0 * a + 1.2) * px1)
                    .stroke();
                p = art::ellipse(p, (to.0, to.1 + 0.14 * S), (0.14 + 0.54 * e) * S, (0.08 + 0.28 * e) * S, 0.0)
                    .stroke_color(hexa(0xffffff, 0.85 * a))
                    .line_width((3.0 * a + px1) * px1)
                    .stroke();
                p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (to.0, to.1 + 0.12 * S), 1.56 * S, k);
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, to, 1.28 * S, phase(k, 0.0, 0.88));
                // Bouncing stone pebbles popping up around the impact.
                for i in 0..6u32 {
                    let pa = i as f32 * TAU / 6.0 + 0.4;
                    let r = (0.20 + 0.58 * e) * S;
                    let bounce = (PI * k).sin() * 0.34 * S;
                    p = circle(p, (to.0 + pa.cos() * r, to.1 + pa.sin() * r * 0.6 - bounce), 0.055 * S * a + px1)
                        .fill_color(hexa(0xa0aebc, a))
                        .fill()
                        .stroke_color(hexa(palette::INK, 0.7 * a))
                        .line_width(px1)
                        .stroke();
                }
            }
            p
        }
        UnitKind::Wolf => {
            // Nimble kick-up dust on launch + leaping feral claw-rend slashes!
            let launch_k = phase(t, 0.12, 0.55);
            if launch_k > 0.0 && launch_k < 1.0 {
                p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (from.0, from.1 + 0.16 * S), 0.44 * S, launch_k);
            }
            let k = phase(t, 0.38, 1.0);
            if k > 0.0 {
                let a = 1.0 - k;
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM1, to, 0.86 * S, phase(k, 0.0, 0.85));
                p = art::claw_slashes(p, to, ang - 0.32, 0.86 * S, k, px1);
                let flash = 1.0 - phase(k, 0.0, 0.45);
                if flash > 0.02 {
                    p = art::sparkle(p, to, 0.32 * S * flash).fill_color(hexa(0xffffff, flash)).fill();
                }
                p = circle(p, to, (0.14 + 0.45 * ease_out(k)) * S)
                    .stroke_color(hexa(0xdbe8f5, 0.75 * a))
                    .line_width((2.8 * a + px1) * px1)
                    .stroke();
            }
            p
        }
        _ => {
            // Knight / Warrior (inspired by Tiny Swords Warrior Attack1/Attack2):
            // Sweeping curved crescent sword-slash smear + counter glint + `FX_DUST2` + `FX_BOOM1` + metallic sparks!
            let dash_k = phase(t, 0.12, 0.52);
            if dash_k > 0.0 && dash_k < 1.0 {
                p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (from.0, from.1 + 0.18 * S), 0.46 * S, dash_k);
            }
            let slash_k = phase(t, 0.28, 0.78);
            if slash_k > 0.0 && slash_k < 1.0 {
                let sweep = ease_out(phase(slash_k, 0.0, 0.55));
                let fade = 1.0 - phase(slash_k, 0.48, 1.0);
                // Primary broad sweeping steel/faction crescent smear centered right in front of the lunge.
                p = art::slash_arc(
                    p,
                    lerp(from, to, 0.54),
                    0.56 * S,
                    ang - 1.35,
                    2.55 * sweep,
                    0.22 * S,
                    palette::lighten(attacker_color, 0.45),
                    fade,
                );
                // Crisp inner golden counter-glint trailing slightly behind.
                let sub = phase(slash_k, 0.14, 0.90);
                if sub > 0.0 && sub < 1.0 {
                    p = art::slash_arc(
                        p,
                        lerp(from, to, 0.58),
                        0.44 * S,
                        ang + 1.05,
                        -1.85 * ease_out(phase(sub, 0.0, 0.6)),
                        0.13 * S,
                        palette::GOLD,
                        (1.0 - phase(sub, 0.5, 1.0)) * 0.85,
                    );
                }
            }
            let k = phase(t, 0.40, 1.0);
            if k > 0.0 {
                let e = ease_out(k);
                let a = 1.0 - k;
                p = sprites::draw_centered_progress(p, sprites::FX_DUST2, hit_pt, 1.12 * S, k);
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM1, to, 1.02 * S, phase(k, 0.0, 0.85));
                let flash = 1.0 - phase(k, 0.0, 0.48);
                if flash > 0.02 {
                    p = art::sparkle(p, to, 0.42 * S * flash).fill_color(hexa(palette::GOLD, flash)).fill();
                    p = art::sparkle(p, to, 0.24 * S * flash).fill_color(hexa(0xffffff, flash)).fill();
                }
                // Metallic clang sparks flying outward from the blow.
                for i in 0..8u32 {
                    let sa = ang + (i as f32 - 3.5) * 0.46 + 0.15;
                    let r0 = (0.14 + 0.30 * k) * S;
                    let r1 = (0.30 + 0.56 * e) * S;
                    p = p
                        .begin_path()
                        .move_to(to.0 + r0 * sa.cos(), to.1 + r0 * sa.sin())
                        .line_to(to.0 + r1 * sa.cos(), to.1 + r1 * sa.sin())
                        .stroke_color(hexa(if i % 2 == 0 { palette::GOLD } else { 0xffffff }, a))
                        .line_width(2.6 * px1)
                        .stroke();
                }
            }
            p
        }
    }
}

/// Blockade palisade stakes popping up one-by-one clockwise (`raising: true`)
/// or sinking back into the earth with dust puffs (`raising: false`).
fn blockade_anim(mut p: Painter, g: &Game, tile: TileId, color: u32, raising: bool, t: f32, px1: f32) -> Painter {
    let c = tile_pos(g, tile);
    let ring_alpha = if raising { ease_out(t) * 0.95 } else { (1.0 - t) * 0.85 };
    p = poly(p, &hex_points(c, S * 0.8)).stroke_color(hexa(color, ring_alpha)).line_width(4.0 * px1).stroke();
    for i in 0..18 {
        let a = i as f32 * TAU / 18.0;
        let (x, y) = (c.0 + a.cos() * 0.7 * S, c.1 + a.sin() * 0.7 * S);
        let delay = (i as f32 / 18.0) * 0.62;
        let local = phase(t, delay, delay + 0.38);
        let h = if raising { ease_out_back(local).max(0.0) } else { 1.0 - ease_in_out(local) };
        if h > 0.02 {
            let top = y + 0.05 * S - 0.13 * S * h;
            p = poly(p, &[(x - 0.035 * S, y + 0.05 * S), (x + 0.035 * S, y + 0.05 * S), (x, top)])
                .fill_color(hexa(palette::shade(color, 0.7), ring_alpha.max(0.4)))
                .fill()
                .stroke_color(hexa(palette::INK, ring_alpha.max(0.4)))
                .line_width(px1)
                .stroke();
        }
        // Tiny Swords dust puff right as stakes thunk into place or sink away.
        if i % 3 == 0 && local > 0.12 && local < 0.95 {
            let d = (local - 0.12) / 0.83;
            p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (x, y + 0.04 * S), 0.36 * S, d);
        }
    }
    p
}

/// Lumber mill saw blade spinning rapidly with flying woodchips on payout.
fn mill_spin(mut p: Painter, g: &Game, tile: TileId, t: f32, px1: f32) -> Painter {
    let at = structure_pos(g, tile);
    let u = (0.24 * S).max(7.0 * px1);
    let blade = (at.0 + 0.85 * u, at.1 + 0.35 * u);
    let spin = t * TAU * 5.0;
    let fade = 1.0 - phase(t, 0.72, 1.0);
    // Spinning saw teeth blur.
    p = p.save().translate(blade.0, blade.1).rotate(spin);
    for i in 0..8 {
        let a = i as f32 * TAU / 8.0;
        let r0 = 0.32 * u;
        let r1 = 0.54 * u;
        p = p
            .begin_path()
            .move_to(a.cos() * r0, a.sin() * r0)
            .line_to(a.cos() * r1, a.sin() * r1)
            .stroke_color(hexa(0xffffff, 0.85 * fade))
            .line_width(2.0 * px1)
            .stroke();
    }
    p = p.restore();
    // Tiny Swords sawdust puff kicking off the spinning saw blade.
    p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (blade.0, blade.1 - 0.12 * u), 0.44 * S, t);
    // Spray of woodchips arcing upward & to the right.
    for k in 0..7u32 {
        let local = phase(t, k as f32 * 0.07, 0.58 + k as f32 * 0.06);
        if local > 0.0 && local < 1.0 {
            let ang = -PI * 0.65 + (hash01(tile.0 as u32 * 13 + k) - 0.5) * 1.1;
            let dist = (0.2 + 0.65 * ease_out(local)) * S;
            let cx = blade.0 + ang.cos() * dist;
            let cy = blade.1 + ang.sin() * dist + 0.28 * S * local * local;
            p = circle(p, (cx, cy), 0.045 * S * (1.0 - local * 0.4))
                .fill_color(hexa(if k % 2 == 0 { 0xe8bc80 } else { 0xc98f55 }, 1.0 - local))
                .fill();
        }
    }
    p
}

/// Mine pickaxe sparks flashing inside the dark tunnel mouth on payout.
fn mine_spark(mut p: Painter, g: &Game, tile: TileId, t: f32, px1: f32) -> Painter {
    let at = structure_pos(g, tile);
    let u = (0.24 * S).max(7.0 * px1);
    let mouth = (at.0, at.1 + 0.35 * u);
    // Tiny Swords ore-dust puff billowing from the mine tunnel mouth.
    p = sprites::draw_centered_progress(p, sprites::FX_DUST1, mouth, 0.46 * S, t);
    // Two quick pickaxe-clink flashes inside the tunnel.
    for burst_start in [0.0_f32, 0.36] {
        let local = phase(t, burst_start, burst_start + 0.56);
        if local > 0.0 && local < 1.0 {
            let a = 1.0 - local;
            p = art::sparkle(p, mouth, 0.26 * S * a).fill_color(hexa(0xffffff, a)).fill();
            for k in 0..6u32 {
                let ang = -PI * 0.15 - hash01(tile.0 as u32 * 17 + k + (burst_start * 10.0) as u32) * PI * 0.7;
                let r = (0.1 + 0.46 * ease_out(local)) * S;
                let sp = (mouth.0 + ang.cos() * r, mouth.1 + ang.sin() * r + 0.15 * S * local * local);
                p = circle(p, sp, 0.04 * S * a)
                    .fill_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xdce6f2 }, a))
                    .fill();
            }
        }
    }
    p
}

/// Shrine flame flaring tall in the holder's color when taken, or snuffing out
/// into curling dark smoke when seized by a bandit.
fn shrine_flare(mut p: Painter, g: &Game, tile: TileId, color: u32, snuffed: bool, t: f32, px1: f32) -> Painter {
    let at = structure_pos(g, tile);
    let u = (0.24 * S).max(7.0 * px1);
    let bowl = (at.0, at.1 + 0.05 * u);
    if snuffed {
        // Tiny Swords dust/smoke puff + curling dark smoke wisps as the flame goes out.
        p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (bowl.0, bowl.1 - 0.18 * S), 0.78 * S, t);
        for k in 0..5u32 {
            let local = phase(t, k as f32 * 0.08, 0.72 + k as f32 * 0.07);
            if local > 0.0 && local < 1.0 {
                let sx = bowl.0 + (local * 5.0 + k as f32).sin() * 0.14 * S;
                let sy = bowl.1 - ease_out(local) * 0.85 * S;
                p = circle(p, (sx, sy), (0.08 + 0.12 * local) * S)
                    .fill_color(hexa(0x2a2726, 0.65 * (1.0 - local)))
                    .fill();
            }
        }
    } else {
        // Tall luminous flame flare + expanding color halo.
        let flare = (PI * phase(t, 0.0, 0.82)).sin();
        let h = (0.55 + 0.95 * flare) * S;
        let w = (0.22 + 0.14 * flare) * S;
        p = circle(p, (bowl.0, bowl.1 - h * 0.35), (0.3 + 0.65 * ease_out(t)) * S)
            .stroke_color(hexa(color, (1.0 - t) * 0.9))
            .line_width(4.0 * px1)
            .stroke();
        if flare > 0.02 {
            let fire_frame = (t * 16.0).round() as u32;
            p = sprites::draw_grounded_frame(
                p,
                sprites::FX_FIRE1,
                (bowl.0, bowl.1 + 0.14 * S),
                (0.55 + 0.55 * flare) * S,
                fire_frame,
            );
            p = poly(
                p,
                &[(bowl.0, bowl.1 - h), (bowl.0 + w, bowl.1 - h * 0.25), (bowl.0, bowl.1 + 0.1 * S), (bowl.0 - w, bowl.1 - h * 0.25)],
            )
            .fill_color(hexa(color, 0.52 * flare))
            .fill();
            p = poly(
                p,
                &[
                    (bowl.0, bowl.1 - h * 0.78),
                    (bowl.0 + w * 0.45, bowl.1 - h * 0.25),
                    (bowl.0, bowl.1),
                    (bowl.0 - w * 0.45, bowl.1 - h * 0.25),
                ],
            )
            .fill_color(hexa(0xffffff, 0.65 * flare))
            .fill();
        }
    }
    p
}

/// Road zip-laying from its connected vertex toward the far vertex with a tiny dust puff.
fn road_build_anim(
    mut p: Painter,
    g: &Game,
    edge: EdgeId,
    from_vertex: VertexId,
    color: u32,
    t: f32,
    _px1: f32,
) -> Painter {
    if edge.index() >= g.board.edges.len() {
        return p;
    }
    let [va, vb] = g.board.edge(edge).vertices;
    let (a, b) = (vertex_pos(g, va), vertex_pos(g, vb));
    let reversed = from_vertex == vb;
    let prog = ease_out(t);
    let (start, tip) = if reversed { (b, lerp(b, a, prog)) } else { (a, lerp(a, b, prog)) };
    let road_w = 0.142 * S;
    p = art::road_layer_outline(p, start, tip, road_w);
    p = art::road_layer_sides(p, start, tip, color, road_w);
    p = art::road_layer_stones(p, a, b, edge.0 as u32, road_w, prog, reversed);
    if t < 0.96 {
        p = sprites::draw_centered_progress(p, sprites::FX_DUST1, tip, 0.46 * S, t);
    }
    p
}

/// Squash-and-stretch building drop-in with dust puff; Town puffs chimney smoke,
/// Castle snaps its golden pennant up with a glint.
fn build_drop_anim(
    mut p: Painter,
    g: &Game,
    vertex: VertexId,
    kind: BuildingKind,
    color: u32,
    t: f32,
    _px1: f32,
) -> Painter {
    let at = vertex_pos(g, vertex);
    let drop = ease_out(phase(t, 0.0, 0.48));
    let lift = (1.0 - drop) * 0.65 * S;
    let land = phase(t, 0.42, 0.92);
    let squash = (PI * land).sin() * 0.22 * (1.0 - land);
    let sx = 1.0 + squash;
    let sy = (1.0 - squash).max(0.7);
    let pos = (at.0, at.1 - lift);
    let faction = g.building(vertex).map_or(kings_cove_engine::Faction::Human, |b| g.faction_of(b.owner));
    p = p.save().translate(pos.0, pos.1).scale(sx, sy).translate(-pos.0, -pos.1);
    p = art::building_for(p, pos, kind, faction, color, 0.165 * S, 0.115 * 0.165 * S);
    p = p.restore();
    // Landing Tiny Swords dust clouds (`FX_DUST2` main burst + flanking `FX_DUST1` puffs).
    if land > 0.0 {
        let spread = (0.16 + 0.22 * ease_out(land)) * S;
        p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (at.0, at.1 + 0.14 * S), 1.05 * S, land);
        p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (at.0 - spread, at.1 + 0.18 * S), 0.50 * S, land);
        p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (at.0 + spread, at.1 + 0.18 * S), 0.50 * S, land);
    }
    // Town: Tiny Swords chimney dust wisp; Castle: golden pennant flash.
    match kind {
        BuildingKind::Town if land > 0.1 => {
            let sm = phase(t, 0.48, 1.0);
            p = sprites::draw_centered_progress(
                p,
                sprites::FX_DUST1,
                (at.0 + 0.14 * S, at.1 - 0.28 * S - ease_out(sm) * 0.22 * S),
                0.38 * S,
                sm,
            );
        }
        BuildingKind::City if land > 0.05 => {
            let bu = 0.155 * S;
            let flag = (at.0 - 1.1 * bu, at.1 - 2.9 * bu);
            let glint = (PI * phase(t, 0.45, 0.95)).sin();
            if glint > 0.02 {
                p = art::sparkle(p, flag, 0.24 * S * glint).fill_color(hexa(palette::GOLD, glint)).fill();
                p = art::sparkle(p, flag, 0.13 * S * glint).fill_color(hexa(0xffffff, glint)).fill();
            }
        }
        _ => {}
    }
    p
}

/// Bandit snatching an item: cheeky shadow smoke puff + stray gold coins spilling out.
fn item_heist(mut p: Painter, g: &Game, tile: TileId, t: f32, px1: f32) -> Painter {
    let at = piece_pos(g, tile);
    let e = ease_out(t);
    let fade = 1.0 - phase(t, 0.55, 1.0);
    // Cheeky Tiny Swords dust/smoke getaway puff.
    p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (at.0, at.1 - 0.08 * S * e), 0.92 * S, t);
    for i in 0..5u32 {
        let ang = i as f32 * TAU / 5.0 + 0.2;
        let r = (0.08 + 0.3 * e) * S;
        p = circle(p, (at.0 + r * ang.cos(), at.1 + r * ang.sin() - 0.12 * S * e), (0.11 - 0.04 * t) * S)
            .fill_color(hexa(0x282321, 0.42 * fade))
            .fill();
    }
    // Stray gold coins tumbling out.
    for k in 0..4u32 {
        let ang = -PI * 0.8 + k as f32 * (PI * 0.6 / 3.0);
        let cx = at.0 + ang.cos() * (0.48 * S * e);
        let cy = at.1 + ang.sin() * (0.45 * S * e) + 0.36 * S * t * t;
        p = circle(p, (cx, cy), 0.065 * S)
            .fill_color(hexa(palette::GOLD, 1.0 - t))
            .fill()
            .stroke_color(hexa(palette::INK, 1.0 - t))
            .line_width(1.2 * px1)
            .stroke();
    }
    p
}

/// Unclaimed chest dissolving upward into drifting golden fireflies.
fn item_fade(mut p: Painter, g: &Game, tile: TileId, t: f32, px1: f32) -> Painter {
    let at = piece_pos(g, tile);
    let u = (0.255 * S).max(7.2 * px1);
    let chest_alpha = 1.0 - phase(t, 0.0, 0.48);
    if chest_alpha > 0.02 {
        let s = 1.0 - 0.35 * phase(t, 0.0, 0.48);
        p = p.save().global_alpha(chest_alpha).translate(at.0, at.1).scale(s, s).translate(-at.0, -at.1);
        p = art::chest(p, at, u, 0.085 * u);
        p = p.restore();
    }
    for k in 0..8u32 {
        let local = phase(t, k as f32 * 0.05, 0.72 + k as f32 * 0.04);
        if local > 0.0 && local < 1.0 {
            let drift = (local * 5.5 + k as f32 * 1.4).sin() * 0.18 * S;
            let fx = at.0 + (hash01(tile.0 as u32 * 29 + k) - 0.5) * 0.55 * S + drift;
            let fy = at.1 - ease_out(local) * 0.9 * S;
            let a = phase(local, 0.0, 0.2) * (1.0 - phase(local, 0.6, 1.0));
            p = art::sparkle(p, (fx, fy), 0.11 * S * a)
                .fill_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xfff6c2 }, a))
                .fill();
        }
    }
    p
}

/// A tile under a spell, `tile` being the spell's own. Each spell has a look of its own that moves with `now` (ms).
fn enchanted_tile(mut p: Painter, g: &Game, e: &Enchantment, tile: TileId, now: f64, px1: f32) -> Painter {
    let c = tile_pos(g, tile);
    let t = ((now / 1000.0) % 10_000.0) as f32;
    let seed = tile.0 as u32 * 37;
    let outline = hex_points(c, S * 0.96);
    let (fill, _deep, glow) = art::spell_colors(e.spell);
    let pulse = 0.5 + 0.5 * (t * 2.4).sin();
    p = poly(p.save(), &outline).clip();
    match e.spell {
        Spell::Frost => {
            p = poly(p, &outline).fill_color(hexa(fill, 0.5)).fill();
            p = p.stroke_color(hexa(0xffffff, 0.8)).line_width(1.6 * px1);
            for i in 0..14 {
                let a = i as f32 * TAU / 14.0 + hash01(seed + i) * 0.3;
                let (r0, r1) = (0.98 * S, (0.6 + 0.18 * hash01(seed + i + 20)) * S);
                let (from, to) = ((c.0 + a.cos() * r0, c.1 + a.sin() * r0), (c.0 + a.cos() * r1, c.1 + a.sin() * r1));
                p = p.begin_path().move_to(from.0, from.1).line_to(to.0, to.1).stroke();
                let mid = lerp(from, to, 0.5);
                for side in [-0.6, 0.6] {
                    let b = a + PI + side;
                    let len = 0.1 * S;
                    p = p
                        .begin_path()
                        .move_to(mid.0, mid.1)
                        .line_to(mid.0 + b.cos() * len, mid.1 + b.sin() * len)
                        .stroke();
                }
            }
            for i in 0..9 {
                let x = c.0 + (hash01(seed + i + 40) - 0.5) * 1.6 * S + (t * 1.3 + i as f32).sin() * 0.06 * S;
                let fall = (t * 0.22 + hash01(seed + i + 60)) % 1.0;
                let y = c.1 - S + fall * 2.0 * S;
                let r = (0.05 + 0.03 * hash01(seed + i + 80)) * S;
                p = art::snowflake(p, (x, y), r, 0xffffff, 1.3 * px1);
            }
        }
        Spell::Bounty => {
            p = poly(p, &outline).fill_color(hexa(0xfff0a0, 0.28 + 0.2 * pulse)).fill();
            p = light_rays(p, c, t, 0xffffff, 0.22 + 0.12 * pulse);
            p = rising_motes(p, c, t, seed, 0xffe066);
            p = twinkles(p, c, t, seed, 0xffffff);
        }
        Spell::SeaMist => {
            p = poly(p, &outline).fill_color(hexa(fill, 0.40 + 0.14 * pulse)).fill();
            p = rising_motes(p, c, t, seed, 0x7dd3fc);
            p = twinkles(p, c, t, seed, 0x99f6e4);
        }
        Spell::GraveHex => {
            p = poly(p, &outline).fill_color(hexa(glow, 0.28 + 0.14 * pulse)).fill();
            p = rising_motes(p, c, t, seed, 0x4ae0b5);
            p = twinkles(p, c, t, seed, 0x99f6e4);
        }
        Spell::HexWard | Spell::Ward | Spell::FogShroud => {
            p = poly(p, &outline).fill_color(hexa(glow, 0.22 + 0.14 * pulse)).fill();
            p = twinkles(p, c, t, seed, 0xffffff);
        }
        _ => {}
    }
    p = p.restore();
    // A bright rim in the spell's glow, lined in white.
    if e.spell != Spell::Frost {
        p = poly(p, &outline).stroke_color(hex(glow)).line_width(5.0 * px1).stroke();
    }
    p = poly(p, &hex_points(c, S * 0.92)).stroke_color(hexa(0xffffff, 0.9)).line_width(2.5 * px1).stroke();
    if g.board.tile(tile).is_productive() && g.board.tile(tile).rich {
        let (pos, r) = rich_badge_pos(g, tile);
        p = art::rich_badge(p, pos, r, 1.5 * px1);
    }
    p
}

/// Tiny Swords Archer-inspired parabolic arrow shot:
/// 1. Bow-draw anticipation sparkle + footstep dust puff (`FX_DUST1`) on loose
/// 2. Inked wooden/steel/fletched arrow(s) arcing along a quadratic trajectory, rotating tangent to flight
/// 3. Target impact burst (`FX_BOOM1`) + quivering embedded arrow twang wobble!
fn arrow_shot_anim(
    mut p: Painter,
    from: (f32, f32),
    to: (f32, f32),
    color: u32,
    volley: u8,
    t: f32,
    px1: f32,
) -> Painter {
    let bow_pos = (from.0, from.1 - 0.10 * S);
    let dx = to.0 - bow_pos.0;
    let dy = to.1 - bow_pos.1;
    let dist = dx.hypot(dy).max(1.0);
    let aim_ang = dy.atan2(dx);

    // Stage 1: Bow-draw tension glint + release whoosh & Tiny Swords foot dust.
    let draw_k = phase(t, 0.0, 0.28);
    if draw_k > 0.0 && draw_k < 1.0 {
        let glint = (PI * draw_k).sin();
        let tip = (bow_pos.0 + aim_ang.cos() * 0.24 * S, bow_pos.1 + aim_ang.sin() * 0.24 * S);
        p = art::sparkle(p, tip, 0.18 * S * glint).fill_color(hexa(0xffffff, glint)).fill();
        p = circle(p, tip, (0.06 + 0.14 * draw_k) * S)
            .stroke_color(hexa(palette::GOLD, 0.75 * (1.0 - draw_k)))
            .line_width(2.0 * px1)
            .stroke();
    }
    let dust_k = phase(t, 0.14, 0.56);
    if dust_k > 0.0 && dust_k < 1.0 {
        p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (from.0, from.1 + 0.20 * S), 0.42 * S, dust_k);
    }

    // Helper to render one parabolic arrow (supporting twin-arrow volley for promoted archers).
    let draw_one_arrow = |mut p: Painter, delay: f32, lift_mult: f32, target_offset: (f32, f32)| -> Painter {
        let start = bow_pos;
        let end = (to.0 + target_offset.0, to.1 + target_offset.1);
        let mid = lerp(start, end, 0.5);
        let lift = (dist * 0.34 * lift_mult).clamp(0.46 * S, 1.48 * S);
        let ctrl = (mid.0, mid.1 - lift);
        let quad = |u: f32| {
            let v = 1.0 - u;
            (
                v * v * start.0 + 2.0 * v * u * ctrl.0 + u * u * end.0,
                v * v * start.1 + 2.0 * v * u * ctrl.1 + u * u * end.1,
            )
        };
        let tangent = |u: f32| {
            let ddx = 2.0 * (1.0 - u) * (ctrl.0 - start.0) + 2.0 * u * (end.0 - ctrl.0);
            let ddy = 2.0 * (1.0 - u) * (ctrl.1 - start.1) + 2.0 * u * (end.1 - ctrl.1);
            ddy.atan2(ddx)
        };

        let flight_start = 0.16 + delay;
        let flight_end = 0.64 + delay;
        let arrow_len = 0.46 * S;
        let arrow_line = 0.032 * S;

        if t >= flight_start && t < flight_end {
            let u = phase(t, flight_start, flight_end);
            // Tapered curved white/gold whoosh ribbon trailing behind the arrow.
            let tail_u = (u - 0.34).max(0.0);
            let segs = 8;
            for i in 0..segs {
                let u0 = tail_u + (u - tail_u) * (i as f32 / segs as f32);
                let u1 = tail_u + (u - tail_u) * ((i + 1) as f32 / segs as f32);
                let frac = (i + 1) as f32 / segs as f32;
                let (p0, p1) = (quad(u0), quad(u1));
                p = p
                    .begin_path()
                    .move_to(p0.0, p0.1)
                    .line_to(p1.0, p1.1)
                    .stroke_color(hexa(0xfff6d6, 0.45 * frac))
                    .line_width((0.095 * S * frac).max(2.2 * px1))
                    .line_cap(LineCap::Round)
                    .stroke()
                    .begin_path()
                    .move_to(p0.0, p0.1)
                    .line_to(p1.0, p1.1)
                    .stroke_color(hexa(0xffffff, 0.78 * frac))
                    .line_width((0.042 * S * frac).max(1.1 * px1))
                    .line_cap(LineCap::Round)
                    .stroke();
            }
            let pos = quad(u);
            let ang = tangent(u);
            p = art::arrow(p, pos, ang, arrow_len, color, arrow_line);
        } else if t >= flight_end {
            // Signature Tiny Swords detail: arrow sticks into target and twangs/wobbles!
            let embed = phase(t, flight_end, 1.0);
            let fade = 1.0 - phase(embed, 0.62, 1.0);
            if fade > 0.02 {
                let impact_ang = tangent(0.98);
                let twang = (embed * TAU * 3.5).sin() * (1.0 - embed) * 0.24;
                let ang = impact_ang + twang;
                // Anchor the arrowhead at `end` so the shaft pivots cleanly around the stuck point.
                let center = (
                    end.0 - ang.cos() * arrow_len * 0.34,
                    end.1 - ang.sin() * arrow_len * 0.34,
                );
                p = p.save().global_alpha(fade);
                p = art::arrow(p, center, ang, arrow_len, color, arrow_line);
                p = p.restore();
            }
        }
        p
    };

    if volley >= 2 {
        p = draw_one_arrow(p, 0.07, 1.24, (-0.11 * S, -0.07 * S));
    }
    p = draw_one_arrow(p, 0.0, 1.0, (0.0, 0.0));

    // Stage 3: Impact burst (`FX_BOOM1` + crisp star flash + directional splinter streaks).
    let hit = phase(t, 0.62, 1.0);
    if hit > 0.0 {
        let a = 1.0 - hit;
        let e = ease_out(hit);
        p = sprites::draw_centered_progress(p, sprites::FX_BOOM1, to, 0.86 * S, hit);
        p = circle(p, to, (0.10 + 0.46 * e) * S)
            .stroke_color(hexa(palette::GOLD, 0.90 * a))
            .line_width((3.6 * a + 1.0) * px1)
            .stroke();
        let flash = 1.0 - phase(hit, 0.0, 0.45);
        if flash > 0.02 {
            p = art::sparkle(p, to, 0.30 * S * flash).fill_color(hexa(0xffffff, flash)).fill();
        }
        for k in 0..6u32 {
            let sa = aim_ang + PI + (k as f32 - 2.5) * 0.42;
            let r0 = (0.10 + 0.22 * hit) * S;
            let r1 = (0.24 + 0.46 * e) * S;
            p = p
                .begin_path()
                .move_to(to.0 + r0 * sa.cos(), to.1 + r0 * sa.sin())
                .line_to(to.0 + r1 * sa.cos(), to.1 + r1 * sa.sin())
                .stroke_color(hexa(if k % 2 == 0 { 0xffffff } else { palette::GOLD }, a))
                .line_width(2.2 * px1)
                .stroke();
        }
    }
    p
}

/// Two-stage Tiny Swords magic casting animation from a Mage's staff to the target:
/// Stage 1: Rotating arcane rune circle + gathering mana orb at staff tip + cast release burst
/// Stage 2: Spell-typed projectile/channel (`Bolt`, `Shatter`, `Mend`, `Frost`, `Bounty`, `Ward`, Summons)
fn mage_cast_anim(
    mut p: Painter,
    from: (f32, f32),
    to: (f32, f32),
    spell: Spell,
    _color: u32,
    t: f32,
    px1: f32,
) -> Painter {
    let (_, deep, glow) = art::spell_colors(spell);
    let staff = (from.0 + 0.21 * S, from.1 - 0.20 * S);

    // Stage 1: Rune circle beneath the Mage's feet + gathering orb at staff crystal.
    let charge = phase(t, 0.0, 0.44);
    let caster_fade = phase(t, 0.0, 0.14) * (1.0 - phase(t, 0.42, 0.68));
    if caster_fade > 0.01 {
        let r = (0.42 + 0.16 * ease_out(charge)) * S;
        p = art::rune_circle(p, (from.0, from.1 + 0.16 * S), r, t * 4.2, glow, caster_fade, px1);
        // Converging arcane sparks drawn into the staff crystal during charge.
        if charge < 0.92 {
            for k in 0..6u32 {
                let ang = k as f32 * TAU / 6.0 + t * 5.0;
                let dist = (1.0 - ease_in(charge)) * 0.44 * S;
                let sp = (staff.0 + ang.cos() * dist, staff.1 + ang.sin() * dist);
                p = art::sparkle(p, sp, 0.10 * S * (1.0 - charge * 0.4))
                    .fill_color(hexa(if k % 2 == 0 { 0xffffff } else { glow }, caster_fade))
                    .fill();
            }
        }
        // Pulsing staff orb glow.
        let orb_r = (0.10 + 0.16 * (PI * phase(t, 0.0, 0.48)).sin()) * S;
        p = circle(p, staff, orb_r * 1.65).fill_color(hexa(glow, 0.42 * caster_fade)).fill();
        p = circle(p, staff, orb_r).fill_color(hexa(0xffffff, 0.92 * caster_fade)).fill();
    }

    // Tiny Swords burst right at the staff crystal on spell release!
    let release = phase(t, 0.18, 0.56);
    if release > 0.0 && release < 1.0 {
        let fx = match spell {
            Spell::Mend | Spell::Bounty | Spell::KnitBone => sprites::FX_HEAL,
            _ => sprites::FX_ARCANE,
        };
        p = sprites::draw_centered_progress(p, fx, staff, 0.72 * S, release);
    }

    // Stage 2: Spell-typed projectile / beam traveling from staff tip to target (`0.22..0.66`).
    let fly = phase(t, 0.22, 0.64);
    let impact = phase(t, 0.56, 1.0);
    let dx = to.0 - staff.0;
    let dy = to.1 - staff.1;
    let len = dx.hypot(dy).max(1.0);
    let perp = (-dy / len, dx / len);

    match spell {
        Spell::Bolt | Spell::Siphon => {
            // Crackling jagged arcane lightning bolt zipping from staff to target!
            let bolt_fade = 1.0 - phase(t, 0.58, 0.92);
            if fly > 0.0 && bolt_fade > 0.01 {
                let reach = ease_out(fly);
                let segs = 7;
                let mut pts = Vec::with_capacity(segs + 1);
                for i in 0..=segs {
                    let u = (i as f32 / segs as f32) * reach;
                    let base = lerp(staff, to, u);
                    let jit = if i == 0 || i == segs {
                        0.0
                    } else {
                        let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                        s * (0.11 + 0.09 * hash01(i as u32 * 29 + (t * 24.0) as u32)) * S
                    };
                    pts.push((base.0 + perp.0 * jit, base.1 + perp.1 * jit));
                }
                let draw_seg = |mut p: Painter, col: u32, a: f32, w: f32| {
                    p = p.begin_path();
                    for (i, &(x, y)) in pts.iter().enumerate() {
                        p = if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
                    }
                    p.stroke_color(hexa(col, a)).line_width(w).line_cap(LineCap::Round).stroke()
                };
                p = draw_seg(p, deep, 0.68 * bolt_fade, 8.5 * px1);
                p = draw_seg(p, glow, 0.92 * bolt_fade, 4.6 * px1);
                p = draw_seg(p, 0xffffff, 0.98 * bolt_fade, 2.0 * px1);
                if let Some(&tip) = pts.last() {
                    p = art::sparkle(p, tip, 0.24 * S * bolt_fade).fill_color(hexa(0xffffff, bolt_fade)).fill();
                }
            }
            if impact > 0.0 {
                p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, to, 1.32 * S, impact);
            }
        }
        Spell::Shatter | Spell::RuinTide => {
            // Blazing fiery meteoric orb arcing from staff to target -> fiery explosion + `FX_FIRE1`!
            let mid = lerp(staff, to, 0.5);
            let lift = (len * 0.36).clamp(0.55 * S, 1.65 * S);
            let ctrl = (mid.0, mid.1 - lift);
            let quad = |u: f32| {
                let v = 1.0 - u;
                (
                    v * v * staff.0 + 2.0 * v * u * ctrl.0 + u * u * to.0,
                    v * v * staff.1 + 2.0 * v * u * ctrl.1 + u * u * to.1,
                )
            };
            if fly > 0.0 && fly < 1.0 {
                let head_u = ease_in_out(fly);
                let tail_u = (head_u - 0.36).max(0.0);
                let steps = 10;
                for i in 0..steps {
                    let u0 = tail_u + (head_u - tail_u) * (i as f32 / steps as f32);
                    let u1 = tail_u + (head_u - tail_u) * ((i + 1) as f32 / steps as f32);
                    let frac = (i + 1) as f32 / steps as f32;
                    let (p0, p1) = (quad(u0), quad(u1));
                    p = p
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(deep, 0.55 * frac))
                        .line_width((0.24 * S * frac).max(3.2 * px1))
                        .line_cap(LineCap::Round)
                        .stroke()
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(0xffe066, 0.90 * frac))
                        .line_width((0.11 * S * frac).max(1.8 * px1))
                        .line_cap(LineCap::Round)
                        .stroke();
                }
                let head = quad(head_u);
                p = circle(p, head, 0.20 * S).fill_color(hexa(deep, 0.85)).fill();
                p = circle(p, head, 0.13 * S).fill_color(hex(0xffe066)).fill();
                p = circle(p, head, 0.07 * S).fill_color(hex(0xffffff)).fill();
            }
            if impact > 0.0 {
                let e = ease_out(impact);
                let a = 1.0 - impact;
                p = sprites::draw_centered_progress(p, sprites::FX_DUST2, (to.0, to.1 + 0.08 * S), 1.35 * S, impact);
                p = sprites::draw_centered_progress(p, sprites::FX_BOOM2, to, 1.38 * S, impact);
                let f_frame = (t * 16.0).floor() as u32;
                p = p.save().global_alpha(a);
                p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (to.0 - 0.18 * S, to.1 + 0.12 * S), 0.52 * S, f_frame);
                p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (to.0 + 0.18 * S, to.1 + 0.10 * S), 0.46 * S, f_frame + 4);
                p = p.restore();
                p = circle(p, to, (0.16 + 0.72 * e) * S)
                    .stroke_color(hexa(glow, 0.90 * a))
                    .line_width((4.5 * a + 1.0) * px1)
                    .stroke();
            }
        }
        Spell::Mend | Spell::KnitBone => {
            // Flowing emerald-gold healing ribbon + floating `+` motes arcing to the healed target!
            let mid = lerp(staff, to, 0.5);
            let ctrl = (mid.0, mid.1 - (len * 0.28).clamp(0.45 * S, 1.2 * S));
            let quad = |u: f32| {
                let v = 1.0 - u;
                (
                    v * v * staff.0 + 2.0 * v * u * ctrl.0 + u * u * to.0,
                    v * v * staff.1 + 2.0 * v * u * ctrl.1 + u * u * to.1,
                )
            };
            if fly > 0.0 && fly < 1.0 {
                let head_u = ease_in_out(fly);
                let tail_u = (head_u - 0.45).max(0.0);
                let steps = 10;
                for i in 0..steps {
                    let u0 = tail_u + (head_u - tail_u) * (i as f32 / steps as f32);
                    let u1 = tail_u + (head_u - tail_u) * ((i + 1) as f32 / steps as f32);
                    let frac = (i + 1) as f32 / steps as f32;
                    let (p0, p1) = (quad(u0), quad(u1));
                    p = p
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(glow, 0.65 * frac))
                        .line_width((0.18 * S * frac).max(2.6 * px1))
                        .line_cap(LineCap::Round)
                        .stroke()
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(0xffffff, 0.90 * frac))
                        .line_width((0.07 * S * frac).max(1.2 * px1))
                        .line_cap(LineCap::Round)
                        .stroke();
                }
                let head = quad(head_u);
                p = art::heal_plus(p, head, 0.13 * S, 0x6ae89e, 0.95, 1.4 * px1);
            }
            if impact > 0.0 {
                p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (to.0, to.1 - 0.08 * S), 1.38 * S, impact);
            }
        }
        _ => {
            // Frost / Bounty / Ward / Summons: graceful spell-colored arcane comet arc from staff to target!
            let mid = lerp(staff, to, 0.5);
            let lift = (len * 0.30).clamp(0.45 * S, 1.4 * S);
            let ctrl = (mid.0 - perp.0 * 0.14 * S, mid.1 - lift);
            let quad = |u: f32| {
                let v = 1.0 - u;
                (
                    v * v * staff.0 + 2.0 * v * u * ctrl.0 + u * u * to.0,
                    v * v * staff.1 + 2.0 * v * u * ctrl.1 + u * u * to.1,
                )
            };
            if fly > 0.0 && fly < 1.0 {
                let head_u = ease_in_out(fly);
                let tail_u = (head_u - 0.40).max(0.0);
                let steps = 10;
                for i in 0..steps {
                    let u0 = tail_u + (head_u - tail_u) * (i as f32 / steps as f32);
                    let u1 = tail_u + (head_u - tail_u) * ((i + 1) as f32 / steps as f32);
                    let frac = (i + 1) as f32 / steps as f32;
                    let (p0, p1) = (quad(u0), quad(u1));
                    p = p
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(deep, 0.42 * frac))
                        .line_width((0.22 * S * frac).max(2.8 * px1))
                        .line_cap(LineCap::Round)
                        .stroke()
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(glow, 0.85 * frac))
                        .line_width((0.12 * S * frac).max(1.8 * px1))
                        .line_cap(LineCap::Round)
                        .stroke()
                        .begin_path()
                        .move_to(p0.0, p0.1)
                        .line_to(p1.0, p1.1)
                        .stroke_color(hexa(0xffffff, 0.92 * frac))
                        .line_width((0.05 * S * frac).max(1.0 * px1))
                        .line_cap(LineCap::Round)
                        .stroke();
                }
                let head = quad(head_u);
                p = circle(p, head, 0.16 * S).fill_color(hexa(glow, 0.72)).fill();
                p = art::sparkle(p, head, 0.24 * S).fill_color(hex(0xffffff)).fill();
            }
            if impact > 0.0 {
                let e = ease_out(impact);
                let a = 1.0 - impact;
                p = circle(p, to, (0.16 + 0.56 * e) * S)
                    .stroke_color(hexa(glow, 0.85 * a))
                    .line_width((3.5 * a + 1.0) * px1)
                    .stroke();
            }
        }
    }
    p
}

/// Tiny Swords Monk-inspired heal burst: vibrant `FX_HEAL` + gentle emerald ring + rising `+` glints.
fn heal_anim(mut p: Painter, at: (f32, f32), t: f32, px1: f32) -> Painter {
    let e = ease_out(t);
    let a = 1.0 - t;
    p = circle(p, at, (0.18 + 0.56 * e) * S)
        .stroke_color(hexa(0x6ae89e, 0.88 * a))
        .line_width((4.2 * a + 1.0) * px1)
        .stroke();
    p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (at.0, at.1 - 0.10 * S), 1.32 * S, t);
    for k in 0..6u32 {
        let local = phase(t, k as f32 * 0.07, 0.74 + k as f32 * 0.04);
        if local > 0.0 && local < 1.0 {
            let ang = k as f32 * TAU / 6.0 + 0.35;
            let r = (0.20 + 0.28 * hash01(k * 17 + 5)) * S;
            let x = at.0 + ang.cos() * r;
            let y = at.1 + ang.sin() * r * 0.55 - ease_out(local) * 0.58 * S;
            let pa = phase(local, 0.0, 0.2) * (1.0 - phase(local, 0.65, 1.0));
            let col = if k % 2 == 0 { 0x6ae89e } else { palette::GOLD };
            p = art::heal_plus(p, (x, y), 0.095 * S, col, pa, 1.3 * px1);
        }
    }
    p
}

/// Tiny Swords Pawn-inspired repair flourish: dust puff + golden hammer spark ticks + `FX_HEAL` sheen.
fn repair_anim(mut p: Painter, at: (f32, f32), color: u32, t: f32, px1: f32) -> Painter {
    let e = ease_out(t);
    let a = 1.0 - t;
    p = circle(p, at, (0.14 + 0.48 * e) * S)
        .stroke_color(hexa(color, 0.78 * a))
        .line_width((3.6 * a + 1.0) * px1)
        .stroke();
    p = sprites::draw_centered_progress(p, sprites::FX_DUST1, (at.0, at.1 + 0.12 * S), 0.70 * S, phase(t, 0.0, 0.78));
    p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (at.0, at.1 - 0.06 * S), 1.04 * S, t);
    // Two brisk golden hammer-strike spark bursts.
    for strike_start in [0.05_f32, 0.38] {
        let local = phase(t, strike_start, strike_start + 0.48);
        if local > 0.0 && local < 1.0 {
            let la = 1.0 - local;
            let le = ease_out(local);
            p = art::sparkle(p, (at.0, at.1 - 0.08 * S), 0.24 * S * la)
                .fill_color(hexa(0xffffff, la))
                .fill();
            for k in 0..5u32 {
                let sa = -PI * 0.85 + k as f32 * (PI * 0.70 / 4.0);
                let r0 = (0.08 + 0.16 * local) * S;
                let r1 = (0.20 + 0.36 * le) * S;
                p = p
                    .begin_path()
                    .move_to(at.0 + r0 * sa.cos(), at.1 + r0 * sa.sin())
                    .line_to(at.0 + r1 * sa.cos(), at.1 + r1 * sa.sin())
                    .stroke_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xffffff }, la))
                    .line_width(2.2 * px1)
                    .stroke();
            }
        }
    }
    p
}

/// Slowly turning rays of light from a tile's centre.
fn light_rays(mut p: Painter, c: (f32, f32), t: f32, color: u32, alpha: f32) -> Painter {
    p = p.save().translate(c.0, c.1).rotate(t * 0.35);
    for i in 0..8 {
        let a = i as f32 * TAU / 8.0;
        let r = 1.3 * S;
        p = poly(
            p,
            &[(0.0, 0.0), (r * (a - 0.13).cos(), r * (a - 0.13).sin()), (r * (a + 0.13).cos(), r * (a + 0.13).sin())],
        )
        .fill_color(hexa(color, alpha))
        .fill();
    }
    p.restore()
}

/// Position and radius for a Rich ("2×") tile badge: centered on empty tiles,
/// shifted cleanly to the top-right corner when a tile building is present.
fn rich_badge_pos(g: &Game, t: TileId) -> ((f32, f32), f32) {
    let c = tile_pos(g, t);
    if g.tile_building(t).is_some() {
        ((c.0 + 0.50 * S, c.1 - 0.44 * S), 0.16 * S)
    } else {
        (c, 0.22 * S)
    }
}

/// Subtle emerald/jade shimmer motes drifting inside a Rich ("2×") tile,
/// keeping the hex border free for territory outlines.
fn rich_tile_smoke(mut p: Painter, c: (f32, f32), seed: u32, now: f64, _px1: f32) -> Painter {
    let t = anim_secs(now);
    let outer = hex_points(c, S * 0.94);

    p = poly(p.save(), &outer).clip();
    let mote_colors = [0x34d399, 0x10b981, 0xa7f3d0];
    for k in 0..7 {
        let idx = seed * 31 + k as u32 * 13;
        let speed = 0.18 + 0.09 * hash01(idx + 1);
        let u = (t * speed + (k as f32 + 0.35 * hash01(idx + 2)) / 7.0) % 1.0;
        let fade = (u * PI).sin().powi(2);
        let angle = hash01(idx + 3) * TAU;
        let dist = (0.18 + 0.46 * hash01(idx + 4)) * S;
        let sway = (u * TAU + hash01(idx + 5) * TAU).sin() * 0.05 * S;
        let pos = (
            c.0 + angle.cos() * dist + sway,
            c.1 + angle.sin() * dist - u * 0.22 * S + 0.10 * S,
        );
        let r = (0.042 + 0.025 * hash01(idx + 6)) * S;
        let col = mote_colors[k % mote_colors.len()];
        p = circle(p, pos, r * 2.1).fill_color(hexa(col, 0.16 * fade)).fill();
        p = circle(p, pos, r).fill_color(hexa(0xd1fae5, 0.55 * fade)).fill();
    }
    p.restore()
}

/// Motes of light drifting up a tile.
fn rising_motes(mut p: Painter, c: (f32, f32), t: f32, seed: u32, color: u32) -> Painter {
    for i in 0..8 {
        let x = c.0 + (hash01(seed + i + 40) - 0.5) * 1.5 * S;
        let rise = (t * 0.2 + hash01(seed + i + 60)) % 1.0;
        let y = c.1 + S - rise * 2.0 * S;
        p = circle(p, (x, y), 0.04 * S).fill_color(hexa(color, 1.0 - rise)).fill();
    }
    p
}

/// Sparkles winking on and off across a tile.
fn twinkles(mut p: Painter, c: (f32, f32), t: f32, seed: u32, color: u32) -> Painter {
    for i in 0..5 {
        let a = hash01(seed + i + 100) * TAU;
        let d = (0.25 + 0.45 * hash01(seed + i + 120)) * S;
        let twinkle = (t * 2.5 + hash01(seed + i + 140) * 6.0).sin().max(0.0);
        p = art::sparkle(p, (c.0 + a.cos() * d, c.1 + a.sin() * d), 0.11 * S * twinkle)
            .fill_color(hexa(color, twinkle))
            .fill();
    }
    p
}

/// A knight's blockade: a ring of stakes round its tile in the owner's
/// colour, faded while it packs up, with the rounds it still holds.
fn palisade(mut p: Painter, g: &Game, tile: TileId, owner: PlayerId, b: Blockade, px1: f32) -> Painter {
    let c = tile_pos(g, tile);
    let color = palette::player_in(g, owner);
    let alpha = if b == Blockade::Holding { 0.95 } else { 0.5 };
    p = poly(p, &hex_points(c, S * 0.8)).stroke_color(hexa(color, alpha)).line_width(4.0 * px1).stroke();
    for i in 0..18 {
        let a = i as f32 * TAU / 18.0;
        let (x, y) = (c.0 + a.cos() * 0.7 * S, c.1 + a.sin() * 0.7 * S);
        p = poly(p, &[(x - 0.035 * S, y + 0.05 * S), (x + 0.035 * S, y + 0.05 * S), (x, y - 0.08 * S)])
            .fill_color(hexa(palette::shade(color, 0.7), alpha))
            .fill()
            .stroke_color(hexa(palette::INK, alpha))
            .line_width(px1)
            .stroke();
    }
    if let Blockade::Lifting { free_after } = b {
        let left = (free_after + 1).saturating_sub(g.round);
        let badge = (c.0 - 0.5 * S, c.1 + 0.45 * S);
        p = circle(p, badge, 0.1 * S).fill_color(hex(color)).fill();
        p = text_at(p, &left.to_string(), badge, 0.13 * S, palette::ink_on(color), 900, px1);
    }
    p
}

/// The spell's seal at the top of its tile, with the rolls it has left,
/// legible at any zoom. It stays clear of the number token below it
/// (raised to its spell's place, its top 0.38 S above the centre): zoomed
/// out, where the tile is too small for both, it rises past the tile's top.
fn spell_seal(p: Painter, g: &Game, e: &Enchantment, tile: TileId, px1: f32) -> Painter {
    let c = tile_pos(g, tile);
    let (_, deep, _) = art::spell_colors(e.spell);
    // The seal reaches 11 points below its centre; 2 more keep it apart.
    // A structure on the tile pushes it aside.
    let lift = (0.62 * S).max(0.38 * S + 13.0 * px1);
    let aside = if g.structure_at(tile).is_some() { 0.45 * S } else { 0.0 };
    let mut p = p.save().translate(c.0 + aside, c.1 - lift).scale(px1, px1);
    p = art::shadow(p, 0.45, 6.0, 2.0);
    p = art::spell_emblem(p, e.spell, (0.0, 0.0), 11.0, 1.5);
    p = art::no_shadow(p);
    let left = (e.last_round + 1).saturating_sub(g.round);
    p = count_badge(p, (10.0, 4.0), left, deep, 1.0);
    p.restore()
}

/// A count on a dot of `fill`, ringed in white, the same size on screen at
/// any zoom (`pt` world units to a point): rolls or rounds left.
fn count_badge(p: Painter, at: (f32, f32), n: u32, fill: u32, pt: f32) -> Painter {
    let p =
        circle(p, at, 7.0 * pt).fill_color(hex(fill)).fill().stroke_color(hex(0xffffff)).line_width(1.5 * pt).stroke();
    text_at(p, &n.to_string(), (at.0, at.1 + 0.5 * pt), 10.0 * pt, 0xffffff, 900, pt)
}

/// Full-tile Tiny Swords seasonal scenery: fluffy rounded trees, faceted
/// mountain crags, plowed golden wheat fields with stalks/hay bales, and
/// rocky iron-veined hills.
/// Interior spots used when a tile has no tile building, structure, or 2x badge
/// so tiles feel like lush organic groves and outcrops rather than empty rings.
const CENTER_SPOTS: [(f32, f32); 4] = [(-0.22, -0.18), (0.24, -0.12), (-0.12, 0.18), (0.20, 0.20)];

fn scenery_spots(c: (f32, f32), seed: u32, detail: bool, center_clear: bool, max_edge: usize, max_center: usize) -> Vec<((f32, f32), f32, usize)> {
    let mut spots: Vec<((f32, f32), f32, usize)> = SPOTS
        .iter()
        .enumerate()
        .filter(|&(i, _)| hash01(seed * 8 + i as u32) > 0.18)
        .take(if detail { max_edge } else { max_edge.min(3) })
        .map(|(i, &(x, y))| {
            let jx = (hash01(seed * 13 + i as u32 + 11) - 0.5) * 0.16;
            let jy = (hash01(seed * 17 + i as u32 + 23) - 0.5) * 0.14;
            (
                (c.0 + (x + jx) * S, c.1 + (y + jy) * S * PERSP_Y),
                0.90 + hash01(seed * 8 + i as u32 + 50) * 0.26,
                i,
            )
        })
        .collect();
    if center_clear {
        for (j, &(x, y)) in CENTER_SPOTS.iter().take(if detail { max_center } else { max_center.min(1) }).enumerate() {
            let idx = SPOTS.len() + j;
            let jx = (hash01(seed * 31 + idx as u32) - 0.5) * 0.16;
            let jy = (hash01(seed * 37 + idx as u32 + 5) - 0.5) * 0.14;
            spots.push((
                (c.0 + (x + jx) * S, c.1 + (y + jy) * S * PERSP_Y),
                0.94 + hash01(seed * 41 + idx as u32) * 0.24,
                idx,
            ));
        }
    }
    spots.sort_by(|a, b| a.0.1.total_cmp(&b.0.1));
    spots
}

/// Static cel-shaded resource scenery (fluffy rounded trees, faceted mountain
/// crags, and iron-veined mounds) painted once on the static `ground` layer so
/// they match the cel-shaded buildings & units and cost 0 redraws/sec idle.
#[allow(clippy::too_many_arguments)]
fn scenery_static(
    mut p: Painter,
    r: Resource,
    c: (f32, f32),
    seed: u32,
    base: u32,
    px1: f32,
    detail: bool,
    theme: palette::SeasonTheme,
) -> Painter {
    if matches!(r, Resource::Food | Resource::Mana) {
        return p;
    }
    let mut spots: Vec<((f32, f32), f32, usize)> = SPOTS
        .iter()
        .enumerate()
        .filter(|&(i, _)| hash01(seed * 8 + i as u32) > 0.18)
        .take(if detail { SPOTS.len() } else { 3 })
        .map(|(i, &(x, y))| ((c.0 + x * S, c.1 + y * S * PERSP_Y), 0.85 + hash01(seed * 8 + i as u32 + 50) * 0.35, i))
        .collect();
    spots.sort_by(|a, b| a.0.1.total_cmp(&b.0.1));
    let ink = hex(palette::INK);
    let lw = 0.018 * S;
    let _ = px1;
    p = p.line_join(LineJoin::Round).line_cap(LineCap::Round);
    match r {
        Resource::Wood => {
            if detail && theme.flowers > 0.05 {
                p = scatter_wildflowers(p, c, seed, theme.flowers);
            }
            if detail && theme.autumn_leaves > 0.05 {
                p = scatter_fallen_leaves(p, c, seed, theme.autumn_leaves);
            }
            let autumn_palette = [0xe86c28, 0xd43e24, 0xf2a428, 0xc74e22];
            for &((x, y), k, idx) in &spots {
                let dense_scale = 1.0 + 0.14 * theme.dense_foliage;
                let u = 0.14 * S * k * dense_scale;
                let green_leaf = palette::mix(0x3ea642, 0x2d7a46, if theme.snow > 0.5 { 0.45 } else { 0.0 });
                let autumn_leaf = autumn_palette[(seed as usize + idx) % autumn_palette.len()];
                let leaf_col = palette::mix(green_leaf, autumn_leaf, theme.autumn_leaves);
                let leaf_lit = palette::lighten(leaf_col, 0.26);
                let leaf_dark = palette::shade(leaf_col, 0.68);
                p = art::ellipse(p, (x, y + 0.78 * u), 0.72 * u, 0.24 * u, 0.0)
                    .fill_color(hexa(0x101c26, 0.24))
                    .fill();
                p = art::rrect(p, (x, y + 0.48 * u), 0.34 * u, 0.64 * u, 0.08 * u)
                    .fill_color(hex(0x824f26))
                    .fill()
                    .stroke_color(ink)
                    .line_width(lw)
                    .stroke();
                p = circle(p, (x - 0.38 * u, y - 0.02 * u), 0.46 * u)
                    .fill_color(hex(leaf_dark))
                    .fill()
                    .stroke_color(ink)
                    .line_width(lw)
                    .stroke();
                p = circle(p, (x + 0.38 * u, y - 0.02 * u), 0.46 * u)
                    .fill_color(hex(leaf_dark))
                    .fill()
                    .stroke();
                p = circle(p, (x, y - 0.42 * u), 0.54 * u)
                    .fill_color(hex(leaf_col))
                    .fill()
                    .stroke();
                p = circle(p, (x - 0.32 * u, y - 0.05 * u), 0.38 * u).fill_color(hex(leaf_col)).fill();
                p = circle(p, (x + 0.28 * u, y - 0.02 * u), 0.34 * u).fill_color(hex(leaf_dark)).fill();
                p = circle(p, (x - 0.06 * u, y - 0.42 * u), 0.44 * u).fill_color(hex(leaf_col)).fill();
                p = circle(p, (x - 0.16 * u, y - 0.56 * u), 0.22 * u).fill_color(hex(leaf_lit)).fill();
                if theme.snow > 0.05 {
                    p = art::ellipse(p, (x, y - 0.62 * u), 0.46 * u, 0.24 * u, 0.0)
                        .fill_color(hexa(0xf5fbff, 0.94 * theme.snow))
                        .fill();
                }
            }
            p
        }
        Resource::Stone => {
            for &((x, y), k, _) in &spots {
                let u = 0.16 * S * k;
                p = art::ellipse(p, (x, y + 0.62 * u), 0.96 * u, 0.26 * u, 0.0)
                    .fill_color(hexa(0x101c26, 0.22))
                    .fill();
                let peak = [
                    (x - 0.96 * u, y + 0.56 * u),
                    (x - 0.58 * u, y - 0.22 * u),
                    (x - 0.04 * u, y - 0.88 * u),
                    (x + 0.52 * u, y - 0.24 * u),
                    (x + 0.96 * u, y + 0.56 * u),
                ];
                p = poly(p, &peak).fill_color(hex(palette::lighten(base, 0.14))).fill();
                p = poly(
                    p,
                    &[
                        (x - 0.04 * u, y - 0.88 * u),
                        (x + 0.52 * u, y - 0.24 * u),
                        (x + 0.96 * u, y + 0.56 * u),
                        (x + 0.08 * u, y + 0.56 * u),
                        (x + 0.06 * u, y - 0.08 * u),
                    ],
                )
                .fill_color(hex(palette::shade(base, 0.68)))
                .fill();
                let cap_drop = 0.30 - 0.42 * theme.snow;
                let cap_w = 0.36 + 0.30 * theme.snow;
                p = poly(
                    p,
                    &[
                        (x - 0.04 * u, y - 0.88 * u),
                        (x - cap_w * u, y - cap_drop * u),
                        (x, y - (cap_drop + 0.12) * u),
                        (x + cap_w * u, y - cap_drop * u),
                    ],
                )
                .fill_color(hex(palette::mix(0xf7f5ef, 0xf6fbff, theme.snow)))
                .fill();
                p = poly(p, &peak).stroke_color(ink).line_width(lw).stroke();
            }
            p
        }
        Resource::Iron => {
            for &((x, y), k, _) in &spots {
                let u = 0.155 * S * k;
                p = art::ellipse(p, (x, y + 0.52 * u), 0.96 * u, 0.24 * u, 0.0)
                    .fill_color(hexa(0x101c26, 0.22))
                    .fill();
                let mound = |p: Painter| {
                    p.begin_path()
                        .move_to(x - 0.98 * u, y + 0.48 * u)
                        .quadratic_curve_to(point(px(x), px(y - 1.24 * u)), point(px(x + 0.98 * u), px(y + 0.48 * u)))
                        .close_path()
                };
                p = mound(p).fill_color(hex(palette::shade(base, 0.80))).fill();
                if theme.snow > 0.05 {
                    p = p
                        .begin_path()
                        .move_to(x - 0.55 * u, y - 0.05 * u)
                        .quadratic_curve_to(point(px(x), px(y - 1.08 * u)), point(px(x + 0.55 * u), px(y - 0.05 * u)))
                        .close_path()
                        .fill_color(hexa(0xf5fbff, 0.80 * theme.snow))
                        .fill();
                }
                p = mound(p).stroke_color(ink).line_width(lw).stroke();
                p = poly(
                    p,
                    &[
                        (x - 0.46 * u, y + 0.08 * u),
                        (x - 0.24 * u, y - 0.22 * u),
                        (x + 0.02 * u, y + 0.06 * u),
                        (x - 0.18 * u, y + 0.26 * u),
                    ],
                )
                .fill_color(hex(0x6e7d8f))
                .fill()
                .stroke_color(ink)
                .line_width((lw * 0.75).max(0.7))
                .stroke();
                p = circle(p, (x - 0.24 * u, y - 0.02 * u), 0.08 * u).fill_color(hex(0xf4f9ff)).fill();
                p = poly(
                    p,
                    &[
                        (x + 0.12 * u, y + 0.16 * u),
                        (x + 0.34 * u, y - 0.04 * u),
                        (x + 0.50 * u, y + 0.22 * u),
                        (x + 0.26 * u, y + 0.34 * u),
                    ],
                )
                .fill_color(hex(0x556270))
                .fill()
                .stroke();
            }
            p
        }
        Resource::Food | Resource::Mana => p,
    }
}

fn scatter_wildflowers(mut p: Painter, c: (f32, f32), seed: u32, alpha: f32) -> Painter {
    let colors = [0xfff3a1, 0xffb3d1, 0xffffff, 0xc7f0ff];
    for i in 0..7u32 {
        let a = hash01(seed * 31 + i) * TAU;
        let r = (0.2 + hash01(seed * 37 + i + 5) * 0.58) * S;
        let col = colors[(seed as usize + i as usize) % colors.len()];
        p = circle(p, (c.0 + a.cos() * r, c.1 + a.sin() * r * PERSP_Y), 0.048 * S)
            .fill_color(hexa(col, 0.85 * alpha))
            .fill();
    }
    p
}

fn scatter_fallen_leaves(mut p: Painter, c: (f32, f32), seed: u32, alpha: f32) -> Painter {
    let colors = [0xe06d24, 0xc73c22, 0xe8a42c];
    for i in 0..8u32 {
        let a = hash01(seed * 41 + i) * TAU;
        let r = (0.18 + hash01(seed * 43 + i + 9) * 0.6) * S;
        let col = colors[(seed as usize + i as usize) % colors.len()];
        let rot = hash01(seed * 47 + i) * PI;
        p = art::ellipse(p, (c.0 + a.cos() * r, c.1 + a.sin() * r * PERSP_Y), 0.055 * S, 0.028 * S, rot)
            .fill_color(hexa(col, 0.8 * alpha))
            .fill();
    }
    p
}

/// Animated living terrain props (Food pasture grazing sheep & rustling bushes)
/// using pre-sliced cached frame URIs on `spells`.
#[allow(clippy::too_many_arguments)]
fn scenery_animated(
    mut p: Painter,
    r: Resource,
    c: (f32, f32),
    seed: u32,
    detail: bool,
    center_clear: bool,
    _theme: palette::SeasonTheme,
    anim_frame: u32,
) -> Painter {
    if r != Resource::Food {
        return p;
    }
    let spots = scenery_spots(c, seed, detail, center_clear, 4, 2);
    for (n, &((x, y), k, idx)) in spots.iter().enumerate() {
        let f = anim_frame + seed * 2 + idx as u32;
        if n % 2 == 0 {
            p = sprites::draw_grounded_frame(p, sprites::SHEEP, (x, y + 0.08 * S * k), 0.24 * S * k, f);
        } else if detail {
            let bush = sprites::BUSHES[(seed as usize + idx) % sprites::BUSHES.len()];
            p = sprites::draw_grounded_frame(p, bush, (x, y + 0.09 * S * k), 0.21 * S * k, f / 2);
        }
    }
    p
}

/// Light, non-intrusive drifting seasonal pixel motes (spring petals, autumn leaves, winter snow).
fn draw_seasonal_atmosphere(
    mut p: Painter,
    g: &Game,
    theme: palette::SeasonTheme,
    now: f64,
    px1: f32,
) -> Painter {
    let is_blizzard = g.season.active_event.is_some_and(|e| e.event == SeasonalEvent::Blizzard);
    let (count, alpha, color_a, color_b, size_k, fall_speed, drift_speed) = if theme.snow > 0.25 {
        let mult = if is_blizzard { 1.6 } else { 1.0 };
        (
            if is_blizzard { 32 } else { 18 },
            0.55 * theme.snow,
            0xffffff,
            0xd8effa,
            (0.036 * S) * mult,
            24.0 * mult,
            18.0 * mult,
        )
    } else if theme.autumn_leaves > 0.35 {
        (12, 0.45 * theme.autumn_leaves, 0xe27229, 0xc83e22, 0.042 * S, 16.0, 22.0)
    } else if theme.flowers > 0.35 {
        (10, 0.34 * theme.flowers, 0xffd1e6, 0xfff8cf, 0.032 * S, 12.0, 15.0)
    } else {
        return p;
    };
    let span = 4.6 * S;
    let t = anim_secs(now);
    for i in 0..count {
        let seed = i * 73 + 11;
        let bx = (hash01(seed) - 0.5) * 2.0 * span;
        let by = (hash01(seed + 19) - 0.5) * 2.0 * span;
        let x = ((bx + t * drift_speed * (0.6 + 0.7 * hash01(seed + 3)) + (t * 1.4 + i as f32).sin() * 14.0 + span)
            .rem_euclid(2.0 * span))
            - span;
        let y = ((by + t * fall_speed * (0.7 + 0.6 * hash01(seed + 7)) + span).rem_euclid(2.0 * span)) - span;
        let col = if i % 2 == 0 { color_a } else { color_b };
        let s = (size_k * (0.75 + 0.5 * hash01(seed + 13))).max(1.6 * px1);
        p = p.fill_color(hexa(col, alpha)).fill_rect(x - s * 0.5, y - s * 0.5, s, s);
    }
    p
}

/// A collected-resources badge in the collector's color: the resource's
/// icon, ringed so it stands out on any color, and `+amount`, drawn in
/// badge points of `unit` world units each.
#[allow(clippy::too_many_arguments)]
fn gain_badge(
    p: Painter,
    (x, y): (f32, f32),
    r: Resource,
    amount: u32,
    color: u32,
    mine: bool,
    unit: f32,
    px1: f32,
) -> Painter {
    let mut p = p.save().translate(x, y).scale(unit, unit);
    if mine {
        p = art::rrect(p, (0.0, 0.0), 104.0, 56.0, 28.0).fill_color(hexa(palette::GOLD, 0.55)).fill();
    }
    p = art::shadow(p, 0.4, 10.0, 4.0);
    p = art::rrect(p, (0.0, 0.0), 94.0, 46.0, 23.0).fill_color(hex(color)).fill();
    p = art::no_shadow(p);
    p = art::rrect(p, (-23.0, 0.0), 38.0, 38.0, 11.0).fill_color(hex(0xfffaf0)).fill();
    p = art::resource_icon(p, r, (-23.0, 0.0), 32.0, 1.2);
    p = text_at(p, &format!("+{amount}"), (19.0, 1.0), 28.0, palette::ink_on(color), 900, px1 / unit);
    p.restore()
}

// ----- The view -----

#[derive(Default)]
struct Gesture {
    /// Fingers down: id and position in the canvas.
    fingers: Vec<(u32, (f32, f32))>,
    /// How far the current touch sequence moved, and whether it had two
    /// fingers: either makes it a pan or pinch rather than a tap.
    travelled: f32,
    multi: bool,
}

/// What is moving the camera now. While anything is, the layers move as
/// drawn, and are drawn again only once they no longer cover the view.
#[derive(Copy, Clone, Default, PartialEq)]
struct Moving {
    touch: bool,
    pinch: bool,
    wheel: bool,
    flight: bool,
}

impl Moving {
    fn any(self) -> bool {
        self.touch || self.pinch || self.wheel || self.flight
    }
}

fn centroid(f: &[(u32, (f32, f32))]) -> (f32, f32) {
    let n = f.len().max(1) as f32;
    (f.iter().map(|p| p.1.0).sum::<f32>() / n, f.iter().map(|p| p.1.1).sum::<f32>() / n)
}

fn spread(f: &[(u32, (f32, f32))]) -> f32 {
    let c = centroid(f);
    f.iter().map(|p| dist(p.1, c)).sum::<f32>() / f.len().max(1) as f32
}

pub fn board_view(app: AppState) -> impl IntoElement {
    let size = signal((0.0_f32, 0.0_f32));
    // Where the camera is, and where the layers were drawn from: the layers
    // move from one to the other on the GPU, and are drawn again with the
    // camera once it settles, or once they no longer cover the view.
    let cam = signal(None::<Camera>);
    let drawn = signal(None::<Camera>);
    let moving = signal(Moving::default());
    let gesture = stored(Gesture::default());
    let owner = Owner::current();
    // The camera's flight to where it belongs, while it lasts.
    let flight = stored(None::<Spawned<()>>);
    let land = move || {
        if let Some(f) = flight.replace(None) {
            f.cancel();
            moving.update(|m| m.flight = false);
        }
    };
    // Ends a wheel scroll once its events stop.
    let wheel_settle = stored(None::<Spawned<()>>);
    effect(move || {
        let (Some(c), still) = (cam.get(), !moving.get().any()) else { return };
        let size = size.get_untracked();
        if drawn.get_untracked().is_none_or(|d| d != c && (still || !d.covers(c, size, overscan(size)))) {
            drawn.set(Some(c));
        }
    });
    // The layers' transform from the drawn camera to the live one, about
    // their center (which is also the viewport's center).
    let (shift_x, shift_y, stretch) = (animated_value(0.0), animated_value(0.0), animated_value(1.0));
    effect(move || {
        let (Some(c), Some(d)) = (cam.get(), drawn.get()) else { return };
        let (w, h) = size.get();
        let (cx, cy) = (w / 2.0, h / 2.0);
        let k = c.scale / d.scale;
        shift_x.set((c.x - cx) - k * (d.x - cx));
        shift_y.set((c.y - cy) - k * (d.y - cy));
        stretch.set(k);
    });
    // The rectangle the HUD leaves clear, as laid out now.
    let rect = move || clear_rect(size.get_untracked(), app.hud.get_untracked(), app.dock_side.get_untracked());
    // Start zoomed into the player's home territory on initial load; once the
    // player focuses a tile or taps Recenter (`app.look_at(None)`), `None`
    // zooms all the way out to fit the whole island just like before.
    let initial_home = stored(true);
    let goal = move || {
        let w = size.get_untracked().0;
        let g = app.game().filter(|_| w > 0.0)?;
        let r = rect();
        Some(match app.focus.get_untracked() {
            Some(t) if app.is_local_scenario_untracked() => {
                let guide_open = app.scenario_guide_expanded.get_untracked();
                let checklist_open = app.scenario_checklist_open.get_untracked();
                scenario_focus_camera(&g, t, r, guide_open, checklist_open)
            }
            Some(t) => Camera::focus(&g, t, r),
            None if app.is_local_scenario_untracked() => {
                // Frame the entire compact tutorial cove cleanly below the top Objective Pill.
                let pill_pad = 48.0_f32.min((r.3 * 0.22).max(0.0));
                let scen_rect = (r.0, r.1 + pill_pad, r.2, (r.3 - pill_pad).max(80.0));
                Camera::fit(&g, scen_rect)
            }
            None if initial_home.get() => Camera::home(&g, app.seat(), r),
            None => Camera::fit(&g, r),
        })
    };

    // Put the camera where it belongs when the viewport first knows its
    // size or changes it.
    let refit = move || {
        land();
        if let Some(c) = goal() {
            cam.set(Some(c));
        }
    };
    // Fit once the first game state arrives.
    effect(move || {
        let has_game = app.view.with(|v| v.as_ref().is_some_and(|v| v.game.is_some()));
        if has_game && cam.get_untracked().is_none() {
            untracked(refit);
        }
    });
    // Glide there whenever the focus is written, even unchanged: the player
    // may have panned away from it.
    let fly = move || {
        land();
        let (Some(from), Some(to)) = (cam.get_untracked(), goal()) else { return };
        let start = nsh_core::time::now();
        moving.update(|m| m.flight = true);
        let task = owner.run(|| {
            spawn(async move {
                loop {
                    next_frame().await;
                    let elapsed = nsh_core::time::now().saturating_duration_since(start).as_secs_f64() * 1000.0;
                    let k = (elapsed / FLY_MS).clamp(0.0, 1.0) as f32;
                    cam.set(Some(if k < 1.0 { from.toward(to, ease_in_out_sine(k)) } else { to }));
                    if k >= 1.0 {
                        moving.update(|m| m.flight = false);
                        break;
                    }
                }
            })
        });
        flight.replace(Some(task));
    };
    // Fit again once the HUD is measured for the current dock side (first load
    // snaps; re-anchoring the dock glides smoothly).
    let measured_side = stored(None::<DockSide>);
    effect(move || {
        let side = app.dock_side.get();
        let ok = app.hud.with(|h| h.measured(side));
        if ok && measured_side.get() != Some(side) && cam.get_untracked().is_some() {
            let had_before = measured_side.replace(Some(side)).is_some();
            if had_before {
                untracked(fly);
            } else {
                untracked(refit);
            }
        }
    });
    let first = stored(true);
    effect(move || {
        app.focus.with(|_| ());
        if !first.replace(false) {
            initial_home.replace(false);
            untracked(fly);
        }
    });
    // Broadcast our live tap/selection state during our own turn so other
    // seats with Spectator mode on can follow along in real time.
    effect(move || {
        let mode = app.mode.get();
        let inspect = app.inspect.get();
        let focus = app.focus.get();
        let kind = local_activity_kind(mode, inspect);
        app.broadcast_activity(focus, kind);
    });

    let tap = move |sx: f32, sy: f32| {
        app.economy_resource.set(None);
        app.season_open.set(false);
        app.dismiss_briefing();
        app.collapse_scenario_card();
        let (Some(g), Some(seat), Some(c)) = (app.game(), app.seat(), cam.get_untracked()) else {
            return;
        };
        let p = c.to_world(sx, sy);
        let outcome = if app.is_spectating() {
            Tap::Inspect(inspect_at(&g, None, p))
        } else {
            resolve_tap(&g, seat, app.mode.get_untracked(), p)
        };
        match outcome {
            Tap::Act(action, next) => {
                app.inspect.set(None);
                app.mode.set(next);
                app.send(action);
                // Keep targeting modes active only while the engine confirms valid targets remain.
                if let Some(after) = app.game() {
                    let done = match next {
                        Mode::Unit(u) => !after.unit_context(seat, u).is_some_and(|ctx| ctx.has_remaining_actions),
                        Mode::Road => !after.has_road_spot(seat),
                        Mode::Outpost => !after.has_outpost_spot(seat),
                        _ => false,
                    };
                    if done {
                        app.mode.set(Mode::Idle);
                    }
                }
            }
            Tap::ActMany(actions, next) => {
                app.inspect.set(None);
                app.mode.set(next);
                app.send_batch(actions);
            }
            Tap::Select(mode) => {
                app.inspect.set(None);
                app.mode.set(mode);
                let target_tile = match mode {
                    Mode::Unit(id) => g.unit(id).map(|u| u.tile).or_else(|| tile_under(&g, p)),
                    Mode::TileUnits(tile, _) => Some(tile),
                    Mode::Idle
                    | Mode::ConfirmAttack(..)
                    | Mode::ConfirmWardMove(..)
                    | Mode::ConfirmGroupAttack(..)
                    | Mode::ConfirmGroupWardMove(..) => None,
                    _ => tile_under(&g, p),
                };
                if let Some(tile) = target_tile
                    && app.take_tap_focus()
                {
                    app.focus_from_tap(tile);
                }
            }
            Tap::Inspect(i) => {
                if !matches!(
                    app.mode.get_untracked(),
                    Mode::Road | Mode::Outpost | Mode::Cast(..)
                ) {
                    app.mode.set(Mode::Idle);
                }
                // Tapping the currently inspected tile again deselects it without zooming out.
                let again = matches!(i, Some(Inspect::Tile(_))) && app.inspect.get_untracked() == i;
                if again {
                    app.inspect.set(None);
                } else {
                    let prev = app.inspect.get_untracked();
                    let next = if prev == i { None } else { i };
                    if next.is_some() {
                        app.pause_spectator_follow();
                    }
                    app.inspect.set(next);
                    let target_tile = match next {
                        Some(Inspect::Tile(tile)) => Some(tile),
                        Some(Inspect::Vertex(v)) => {
                            tile_under(&g, p).or_else(|| g.board.vertex(v).tiles.first().copied())
                        }
                        Some(Inspect::Edge(e)) => {
                            tile_under(&g, p).or_else(|| g.board.edge(e).tiles.first().copied())
                        }
                        None => None,
                    };
                    if let Some(tile) = target_tile
                        && app.take_tap_focus()
                    {
                        app.focus_from_tap(tile);
                    }
                }
            }
        }
    };

    let on_touch = move |e: &TouchEvent| {
        let ended = matches!(e.phase, TouchPhase::End | TouchPhase::Cancel);
        let mut now: Vec<(u32, (f32, f32))> = if e.phase == TouchPhase::Cancel {
            Vec::new()
        } else {
            e.points.iter().filter(|p| !(ended && p.changed)).map(|p| (p.id, (p.page.x.0, p.page.y.0))).collect()
        };
        now.sort_unstable_by_key(|p| p.0);
        if e.phase == TouchPhase::Start {
            moving.update(|m| m.touch = !now.is_empty());
            land();
        } else if (ended && now.is_empty()) || now.is_empty() {
            moving.update(|m| m.touch = false);
        }
        gesture.with(|gs| {
            if e.phase == TouchPhase::Start && now.len() == 1 {
                gs.travelled = 0.0;
                gs.multi = false;
            }
            gs.multi |= now.len() > 1;
            let same = e.phase == TouchPhase::Move
                && gs.fingers.len() == now.len()
                && gs.fingers.iter().zip(&now).all(|(a, b)| a.0 == b.0);
            if same && !now.is_empty() {
                let (c0, c1) = (centroid(&gs.fingers), centroid(&now));
                let (dx, dy) = (c1.0 - c0.0, c1.1 - c0.1);
                gs.travelled += dx.abs() + dy.abs();
                if gs.travelled > 8.0 || gs.multi {
                    app.pause_spectator_follow();
                    app.disarm_tap_focus();
                    cam.update(|c| {
                        if let Some(c) = c {
                            c.x += dx;
                            c.y += dy;
                            if now.len() > 1 {
                                let (s0, s1) = (spread(&gs.fingers), spread(&now));
                                if s0 > 1.0 {
                                    c.zoom(s1 / s0, c1.0, c1.1);
                                }
                            }
                        }
                    });
                }
            }
            gs.fingers = now;
        });
    };

    // Memoized so `ground` only redraws when something it actually draws
    // changes (tile numbers, structures, robbers, or wobbling tiles), not on
    // every road, building, unit move, trade, or turn change.
    let jelly = computed(move || app.anims.with(|a| jelly_tiles(a)));
    let building_roads = computed(move || app.anims.with(|a| road_build_edges(a)));
    let ground_key = computed(move || {
        app.replay_step.get();
        let mode_idle = matches!(app.mode.get(), Mode::Idle);
        let spectating = app.is_spectating();
        let now = app.clock.get_untracked();
        app.with_display_game(now, |v, g| {
            let active_turn = g.is_active(v.seat);
            let tiles: Vec<(u8, bool, bool, bool)> =
                g.board.tiles.iter().map(|t| (t.resource as u8, t.rich, t.barren, t.plains)).collect();
            let structures: Vec<u16> = g.structures.iter().map(|s| s.tile.0).collect();
            let robbers: Vec<u16> = g.robbers.iter().map(|r| r.tile.0).collect();
            let tile_buildings: Vec<bool> = g.tile_buildings.iter().map(Option::is_some).collect();
            let roads: Vec<Option<(u8, u32)>> = g.roads.iter().map(|r| r.as_ref().map(|r| (r.owner.0, r.hp))).collect();
            let buildings: Vec<Option<(u8, u8)>> =
                g.buildings.iter().map(|b| b.as_ref().map(|b| (b.owner.0, b.kind as u8))).collect();
            let cracks: Vec<(u32, u32)> = g.earth_cracks.iter().map(|c| (c.id, c.rounds_remaining)).collect();
            (
                v.code.clone(),
                g.season.current,
                active_turn,
                mode_idle,
                spectating,
                tiles,
                structures,
                robbers,
                tile_buildings,
                roads,
                buildings,
                cracks,
            )
        })
    });
    // Quantize season crossfade updates for the heavy `ground` canvas (~10 FPS
    // instead of 60 FPS) so mobile GPUs don't repaint full terrain 108 times in 1.8s.
    let season_ground_tick = computed(move || {
        let Some((_, _, start)) = app.season_transition.get() else {
            return None;
        };
        let elapsed = (app.clock.get() - start).max(0.0);
        Some((elapsed / 100.0).floor() as u32)
    });
    // Smoothly redraw `ground` while an `EarthSplit` tectonic crack animation is running (0 redraws/sec idle).
    let crack_ground_tick = computed(move || {
        let has_split = app
            .anims
            .with(|anims| anims.iter().any(|a| matches!(a.kind, AnimKind::EarthSplit { .. })));
        if !has_split {
            return None;
        }
        let now = app.clock.get();
        let active = app
            .anims
            .with_untracked(|anims| anims.iter().any(|a| a.now_or_pending(now) && matches!(a.kind, AnimKind::EarthSplit { .. })));
        active.then(|| (now / 33.0).floor() as u64)
    });
    // Precompute buildable-territory perimeter loops only when `view` changes.
    let perimeter_loops = computed(move || {
        if app.is_spectating() {
            return Vec::new();
        }
        app.view
            .with(|v| {
                let v = v.as_ref()?;
                let g = v.game.as_ref()?;
                let tiles = buildable_tiles(g, v.seat);
                Some(region_perimeter_loops(g, &tiles, 0.025 * S))
            })
            .unwrap_or_default()
    });
    // The highlighted places, worked out again only when the game, our mode,
    // or the remote active player's live Spectator selection changes.
    let opts = computed(move || {
        let spectating = app.is_spectating();
        let mode = app.mode.get();
        let local_inspect = app.inspect.get();
        let spectator_on = app.spectator_on.get();
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now).is_some();
        let held = app.is_camera_held(now);
        app.with_display_game(now, |v, g| {
            if !spectating && g.is_active(v.seat) && !eor {
                return options(g, v.seat, mode);
            }
            if local_inspect.is_none()
                && !held
                && !eor
                && let Some((actor, remote_mode, _)) =
                    spectator_overlay(g, v.seat, spectating, spectator_on, v.activity.as_ref())
            {
                return options(g, actor, remote_mode);
            }
            Vec::new()
        })
        .unwrap_or_default()
    });
    // Smooth 150ms enter/exit transition for ALL board action highlights,
    // driven strictly by `opts` (the existing eligibility logic).
    let action_hl_target = computed(move || {
        let spectating = app.is_spectating();
        let mode = app.mode.get();
        let inspect = app.inspect.get();
        let spectator_on = app.spectator_on.get();
        app.replay_step.get();
        let now = app.clock.get_untracked();
        let eor = app.end_of_round_at(now).is_some();
        let held = app.is_camera_held(now);
        opts.with(|opts| {
            app.with_display_game(now, |v, g| {
                let draw_mode = if !spectating && g.is_active(v.seat) && !eor {
                    mode
                } else if inspect.is_none()
                    && !eor
                    && !held
                    && let Some((_, remote_mode, _)) =
                        spectator_overlay(g, v.seat, spectating, spectator_on, v.activity.as_ref())
                {
                    remote_mode
                } else {
                    mode
                };
                (v.code.clone(), action_highlights(g, draw_mode, opts))
            })
        })
    });
    let action_hl_origin = nsh_core::time::now();
    let action_hl_now = move || {
        nsh_core::time::now().saturating_duration_since(action_hl_origin).as_secs_f64() * 1000.0
    };
    let action_hl_anim = stored(ActionHighlightAnim::default());
    let action_hl_room = stored(None::<String>);
    let action_hl_task = stored(None::<Spawned<()>>);
    let action_hl_live = signal(None::<ActionHighlight>);
    effect(move || {
        let target = action_hl_target.get();
        let now = action_hl_now();
        let (room, next_targets) = match target {
            Some((code, targets)) => (Some(code), targets),
            None => (None, None),
        };
        let room_changed = action_hl_room.replace(room.clone()) != room;
        let animating = action_hl_anim.with(|a| {
            if room_changed {
                a.reset();
            }
            a.set_target(next_targets, now)
        });
        let snap = action_hl_anim.with(|a| a.sample(now));
        action_hl_live.set(snap);
        if let Some(t) = action_hl_task.replace(None) {
            t.cancel();
        }
        if animating {
            let task = owner.run(|| {
                spawn(async move {
                    loop {
                        next_frame().await;
                        let now = action_hl_now();
                        let (snap, still) = action_hl_anim.with(|a| (a.sample(now), a.is_animating(now)));
                        action_hl_live.set(snap);
                        if !still {
                            break;
                        }
                    }
                })
            });
            action_hl_task.replace(Some(task));
        }
    });
    // Three layers, each redrawn only for what it shows:
    // 1. `ground`: static terrain, territory borders, roads, cel-shaded trees/rocks/ores (0 redraws/sec idle).
    // 2. `spells`: ocean clouds/rocks, spells, ground highlights & animated Food sheep/bushes.
    // 3. `pieces`: buildings, units/bandits/structures & combat/particle overlays.
    let ground = canvas(move || {
        let (w, h) = size.get();
        let _ = app.ground_sprites_ready.get();
        ground_key.with(|_| ());
        let step = season_ground_tick.get();
        let _crack_step = crack_ground_tick.get();
        let now = if step.is_some() { app.clock.get_untracked() } else { app.clock.get_untracked() };
        let mode = app.mode.get_untracked();
        let spectating = app.is_spectating();
        app.anims.with_untracked(|anims| {
            with_crack_anims(anims, now, || {
                perimeter_loops.with(|perimeter| {
                    jelly.with(|skip| {
                        building_roads.with(|skip_roads| {
                            app.with_display_game_untracked(now, |v, g| {
                                let theme = app.current_season_theme(g.season.current, now);
                                drawn.get().map(|cam| {
                                    draw_ground(
                                        &Scene {
                                            theme,
                                            mode,
                                            spectating,
                                            perimeter: Some(perimeter),
                                            ..Scene::bare(g, v.seat, cam, (w, h))
                                        },
                                        skip,
                                        skip_roads,
                                    )
                                })
                            })
                            .flatten()
                            .unwrap_or_else(|| {
                                let (pad_x, pad_y) = overscan((w, h));
                                Painter::new()
                                    .fill_color(hex(palette::TABLE))
                                    .fill_rect(0.0, 0.0, w + 2.0 * pad_x, h + 2.0 * pad_y)
                            })
                        })
                    })
                })
            })
        })
    })
    .absolute()
    .inset_0()
    .pointer_events(PointerEvents::None);
    // Pace the merged dynamic board layer cleanly: full 60 FPS whenever board
    // animations or replays are actively running, and quantized ~10 FPS during
    // idle shimmer or screen-wide FX banners (e.g. "Your turn!") so mobile/iPad
    // Safari never floods JSON or GPU canvas backing stores.
    let board_tick = computed(move || {
        let now = app.clock.get();
        let fast = app.is_replaying(now)
            || app.anims.with_untracked(|a| a.iter().any(|x| now >= x.start && now < x.end()));
        if fast {
            (true, now.to_bits())
        } else {
            (false, (now / 100.0).floor() as u64)
        }
    });
    let group_attack_cache = stored(None::<((u64, u64, Mode), Option<GroupAttackPlan>)>);
    // Single merged foreground canvas (spells + living nature + action overlay +
    // buildings/units + combat anims + tutorial highlight) cuts full-screen
    // high-DPI canvas backing-store VRAM by 60%+ on iPad/iOS Safari.
    let foreground = canvas(move || {
        let size = size.get();
        let mode = app.mode.get();
        let inspect = app.inspect.get();
        let spectating = app.is_spectating();
        let spectator_on = app.spectator_on.get();
        let _ = board_tick.get();
        let now = app.clock.get_untracked();
        let replay_step = app.replay_step.get();
        let tutorial_target = crate::tutorial::board_hint(app).map(|(t, _)| t);
        let eor = app.end_of_round_at(now).is_some();
        let held = app.is_camera_held(now);
        app.anims.with(|anims| {
            action_hl_live.with(|action_hl| {
                app.with_display_game(now, |v, g| {
                    let theme = app.current_season_theme(g.season.current, now);
                    let cam = drawn.get()?;
                    let base = Scene::bare(g, v.seat, cam, size);
                    let (draw_mode, draw_inspect, spectator_actor) = if !spectating && g.is_active(v.seat) && !eor {
                        (mode, inspect, None)
                    } else if inspect.is_none()
                        && !eor
                        && !held
                        && let Some((actor, remote_mode, remote_inspect)) =
                            spectator_overlay(g, v.seat, spectating, spectator_on, v.activity.as_ref())
                    {
                        (remote_mode, remote_inspect, Some(actor))
                    } else {
                        (mode, inspect, None)
                    };
                    let plan_key = (v.version, replay_step, draw_mode);
                    let cached_plan = group_attack_cache.with(|slot| {
                        if let Mode::ConfirmGroupAttack(tile, filter, target) = draw_mode {
                            if !slot.as_ref().is_some_and(|(k, _)| *k == plan_key) {
                                *slot = Some((plan_key, plan_group_attack(g, v.seat, tile, filter, target)));
                            }
                            slot.as_ref().and_then(|(_, p)| p.clone())
                        } else {
                            *slot = None;
                            None
                        }
                    });
                    let scene = Scene {
                        mode: draw_mode,
                        inspect: draw_inspect,
                        anims,
                        now,
                        spectating,
                        spectator_actor,
                        theme,
                        action_highlight: action_hl.as_ref(),
                        group_attack_plan: cached_plan.as_ref(),
                        ..base
                    };
                    with_crack_anims(anims, now, || {
                        let mut p = draw_spells_onto(Painter::new(), &scene);
                        p = draw_pieces_onto(p, &scene);
                        if let Some(target) = tutorial_target {
                            p = draw_tutorial_highlight_onto(p, &scene, target, now);
                        }
                        Some(p)
                    })
                })
                .flatten()
            })
            .unwrap_or_default()
        })
    })
    .absolute()
    .inset_0()
    .pointer_events(PointerEvents::None);
    // Floating non-intrusive tooltip anchored cleanly in an unobstructed pocket
    // around the highlighted tile/edge/corner, avoiding units, structures,
    // buildings, rich badges, HUD buttons, and the expanded top guide card.
    let tutorial_tooltip = dynamic(move || {
        let (target, tip_text) = crate::tutorial::board_tooltip(app)?;
        let c = cam.get()?;
        let (vw, vh) = size.get();
        if vw <= 0.0 || vh <= 0.0 {
            return None;
        }
        let guide_expanded = app.scenario_guide_expanded.get();
        let checklist_open = app.scenario_checklist_open.get();
        let guide_clearance = tutorial_guide_clearance(guide_expanded, checklist_open);
        let rect = clear_rect((vw, vh), app.hud.get(), app.dock_side.get());
        let now = app.clock.get_untracked();
        let placed = app
            .with_display_game(now, |mv, g| {
                place_tutorial_tooltip_with_clearance(g, mv.seat, c, target, &tip_text, rect, guide_clearance)
            })??;

        let pill = view()
            .px(px(11.0))
            .py(px(6.0))
            .rounded(px(14.0))
            .bg(hexa(0x14100b, 0.92))
            .border_1()
            .border_color(hexa(palette::GOLD, 0.85))
            .shadow_md()
            .child(
                text(tip_text)
                    .text_size(px(12.0))
                    .font_weight(FontWeight::BOLD)
                    .text_color(hex(0xfffdf6))
                    .text_center(),
            );
        let pill_box = view()
            .absolute()
            .left(px(placed.box_x))
            .w(px(placed.box_w))
            .pointer_events(PointerEvents::None)
            .test_id("tutorial-board-tooltip")
            .child(pill);
        let pill_box = match placed.align {
            TooltipAlign::Center => pill_box.items_center(),
            TooltipAlign::Left => pill_box.items_start(),
            TooltipAlign::Right => pill_box.items_end(),
        };
        let pill_box = if placed.pin_bottom {
            pill_box.bottom(px((vh - (placed.box_y + placed.box_h)).max(0.0)))
        } else {
            pill_box.top(px(placed.box_y))
        };

        // Size the leader canvas tightly to the line/dot bounding box instead of
        // allocating a full-screen 2× Retina backing store just for a short pointer.
        let pad = 10.0_f32;
        let ox = placed.dot_x.min(placed.lead_x) - pad;
        let oy = placed.dot_y.min(placed.lead_y) - pad;
        let lw = (placed.dot_x.max(placed.lead_x) - placed.dot_x.min(placed.lead_x) + 2.0 * pad).max(16.0);
        let lh = (placed.dot_y.max(placed.lead_y) - placed.dot_y.min(placed.lead_y) + 2.0 * pad).max(16.0);
        let leader = canvas(move || {
            let mut p = Painter::new();
            let (lx, ly) = (placed.lead_x - ox, placed.lead_y - oy);
            let (dx, dy) = (placed.dot_x - ox, placed.dot_y - oy);
            let dist = ((dx - lx).powi(2) + (dy - ly).powi(2)).sqrt();
            if dist > 4.0 {
                // Dark halo behind golden leader line so it reads clearly over light or dark terrain.
                p = p
                    .stroke_color(hexa(0x14100b, 0.72))
                    .line_width(4.0)
                    .line_cap(LineCap::Round)
                    .begin_path()
                    .move_to(lx, ly)
                    .line_to(dx, dy)
                    .stroke();
                p = p
                    .stroke_color(hexa(palette::GOLD, 0.92))
                    .line_width(2.0)
                    .line_cap(LineCap::Round)
                    .begin_path()
                    .move_to(lx, ly)
                    .line_to(dx, dy)
                    .stroke();
            }
            p = p.fill_color(hexa(0x14100b, 0.85));
            p = art::circle(p, (dx, dy), 5.0).fill();
            p = p.fill_color(hex(palette::GOLD));
            art::circle(p, (dx, dy), 3.4).fill()
        })
        .absolute()
        .left(px(ox))
        .top(px(oy))
        .w(px(lw))
        .h(px(lh))
        .pointer_events(PointerEvents::None);

        Some(
            view()
                .absolute()
                .inset_0()
                .pointer_events(PointerEvents::None)
                .child(leader)
                .child(pill_box),
        )
    });
    // The board layers, reaching past the viewport so a pan or pinch can
    // move them as drawn.
    let layers = view()
        .absolute()
        .left(move || px(-overscan(size.get()).0))
        .right(move || px(-overscan(size.get()).0))
        .top(move || px(-overscan(size.get()).1))
        .bottom(move || px(-overscan(size.get()).1))
        .pointer_events(PointerEvents::None)
        .bind_translate_x(&shift_x)
        .bind_translate_y(&shift_y)
        .bind_scale(&stretch)
        .child(ground)
        .child(foreground);
    view()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .test_id("board")
        .on_layout(move |frame: &Bounds<Points>| {
            let next = (frame.size.width.0, frame.size.height.0);
            if untracked(|| size.try_get()).is_some_and(|prev| prev != next) {
                size.try_set(next);
                refit();
            }
        })
        .on_touch(on_touch)
        .on_press(move |e: &PressEvent| {
            // Recover from any dropped `touchend` or `PinchPhase::End`
            // and reset gesture state so a gesture never wedges camera redraws or swallows clicks.
            moving.update(|m| {
                m.touch = false;
                m.pinch = false;
            });
            let was_gesture = gesture.with(|gs| {
                let g = gs.travelled > 8.0 || gs.multi;
                gs.travelled = 0.0;
                gs.multi = false;
                g
            });
            if !was_gesture {
                tap(e.position.x.0, e.position.y.0);
            }
        })
        .on_wheel(move |e: &WheelEvent| {
            app.pause_spectator_follow();
            let intentional_move = match e.delta {
                WheelDelta::Points(d) if !e.modifiers.ctrl => d.x.0.abs() + d.y.0.abs() > 8.0,
                _ => true,
            };
            if intentional_move {
                app.disarm_tap_focus();
            }
            moving.update(|m| {
                m.touch = false;
                m.pinch = false;
                m.wheel = true;
            });
            land();
            if let Some(t) = wheel_settle.replace(None) {
                t.cancel();
            }
            let settle = owner.run(|| {
                set_timeout(Duration::from_millis(WHEEL_SETTLE_MS), move || moving.update(|m| m.wheel = false))
            });
            wheel_settle.replace(Some(settle));
            let (sx, sy) = (e.position.x.0, e.position.y.0);
            cam.update(|c| {
                let Some(c) = c else { return };
                match e.delta {
                    WheelDelta::Points(d) if !e.modifiers.ctrl => {
                        c.x -= d.x.0;
                        c.y -= d.y.0;
                    }
                    WheelDelta::Points(d) => c.zoom((1.0 - d.y.0 * 0.01).clamp(0.8, 1.25), sx, sy),
                    WheelDelta::Lines(d) => c.zoom(if d.y > 0.0 { 1.0 / 1.1 } else { 1.1 }, sx, sy),
                }
            });
        })
        .on_pinch(move |e: &PinchEvent| {
            app.pause_spectator_follow();
            app.disarm_tap_focus();
            moving.update(|m| {
                m.touch = false;
                m.pinch = e.phase != PinchPhase::End;
            });
            land();
            let (sx, sy) = (e.position.x.0, e.position.y.0);
            cam.update(|c| {
                if let Some(c) = c {
                    c.zoom(1.0 + e.delta.0, sx, sy);
                }
            });
        })
        .child(layers)
        .child(tutorial_tooltip)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TooltipAlign {
    Center,
    Left,
    Right,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct TooltipPlacement {
    below: bool,
    pin_bottom: bool,
    align: TooltipAlign,
    dot_x: f32,
    dot_y: f32,
    anchor_y: f32,
    box_x: f32,
    box_y: f32,
    box_w: f32,
    box_h: f32,
    lead_x: f32,
    lead_y: f32,
}

/// Vertical clearance (px below `clear_rect.top`) reserved by the top tutorial
/// objective pill, expanded NPC guide card, and optional checklist drawer.
fn tutorial_guide_clearance(guide_expanded: bool, checklist_open: bool) -> f32 {
    if guide_expanded && checklist_open {
        282.0
    } else if guide_expanded {
        220.0
    } else {
        52.0
    }
}

/// Focuses the camera on tutorial/scenario tile `t`, semi-offsetting it downward
/// enough that BOTH the focused tile AND its floating tooltip stay cleanly in view
/// below the top guide card while keeping southern settlements above the bottom dock.
fn scenario_focus_camera(
    g: &Game,
    t: TileId,
    rect: (f32, f32, f32, f32),
    guide_expanded: bool,
    checklist_open: bool,
) -> Camera {
    let mut c = Camera::focus(g, t, rect);
    let (_, ct, _, ch) = rect;
    let tile_half_h = S * PERSP_Y * 0.92 * c.scale;
    let tooltip_reserve = 56.0;
    let guide_bottom = ct + tutorial_guide_clearance(guide_expanded, checklist_open);
    let min_tile_sy = guide_bottom + tooltip_reserve + tile_half_h;
    let max_tile_sy = (ct + ch - tile_half_h - 34.0).max(ct + ch * 0.5);
    let base_sy = ct + ch * 0.5;
    let target_sy = base_sy.max(min_tile_sy).min(max_tile_sy);
    c.y += target_sy - base_sy;
    c
}

/// Computes an unobstructed screen-space placement around a tutorial board target
/// (evaluating above, below, left, right, diagonal, and high-above open pockets)
/// so tooltips never cover units, selection badges, settlements, tile buildings,
/// rich `2×` markers, HUD buttons, or the expanded top guide card.
#[cfg(test)]
fn place_tutorial_tooltip(
    g: &Game,
    seat: PlayerId,
    cam: Camera,
    target: ScenarioHintTarget,
    tip_text: &str,
    clear: (f32, f32, f32, f32),
    guide_expanded: bool,
) -> Option<TooltipPlacement> {
    place_tutorial_tooltip_with_clearance(
        g,
        seat,
        cam,
        target,
        tip_text,
        clear,
        tutorial_guide_clearance(guide_expanded, false),
    )
}

fn place_tutorial_tooltip_with_clearance(
    g: &Game,
    seat: PlayerId,
    cam: Camera,
    target: ScenarioHintTarget,
    tip_text: &str,
    clear: (f32, f32, f32, f32),
    guide_clearance: f32,
) -> Option<TooltipPlacement> {
    let (wx, wy, rim_x, rim_y, target_tile, target_vertex) = match target {
        ScenarioHintTarget::Tile(t) if t.index() < g.board.tiles.len() => {
            let (x, y) = tile_pos(g, t);
            (x, y, S * 0.90, S * PERSP_Y * 0.86, Some(t), None)
        }
        ScenarioHintTarget::Edge(e) if e.index() < g.board.edges.len() => {
            let (x, y) = edge_mid(g, e);
            (x, y, S * 0.42, S * PERSP_Y * 0.36, None, None)
        }
        ScenarioHintTarget::Vertex(v) if v.index() < g.board.vertices.len() => {
            let (x, y) = vertex_pos(g, v);
            (x, y, S * 0.48, S * PERSP_Y * 0.42, None, Some(v))
        }
        _ => return None,
    };

    let (cl, ct, cw, ch) = clear;
    let sx = wx * cam.scale + cam.x;
    let sy_center = wy * cam.scale + cam.y;
    let rim_sx = rim_x * cam.scale;
    let rim_sy = rim_y * cam.scale;

    let max_box_w = (cw - 24.0).clamp(150.0, 260.0);
    let raw_w = tip_text.len() as f32 * 6.8 + 26.0;
    let est_w = raw_w.clamp(108.0, max_box_w);
    let chars_per_line = ((max_box_w - 24.0) / 6.8).max(14.0);
    let line_count = (tip_text.len() as f32 / chars_per_line).ceil().clamp(1.0, 3.0);
    let est_h = 14.0 + line_count * 16.5;

    let min_x = cl + 10.0;
    let max_x = (cl + cw - est_w - 10.0).max(min_x);
    let top_min = ct + guide_clearance;
    let bot_max = (ct + ch - 10.0).max(top_min + est_h);

    let sc = cam.scale.clamp(0.75, 1.65);

    // Precompute obstacle rectangles `(x0, y0, x1, y1, penalty)` in screen space so
    // every candidate placement is scored identically against real drawn art bounds.
    let mut obstacles: Vec<(f32, f32, f32, f32, f32)> = Vec::new();

    // 1. The target itself (never obscure the highlighted hex/edge/vertex).
    obstacles.push((
        sx - 20.0 * sc,
        sy_center - 24.0 * sc,
        sx + 20.0 * sc,
        sy_center + 22.0 * sc,
        14_000.0,
    ));

    // 2. Units (full sprite height + boot/action icon + HP bar below).
    for u in &g.units {
        let (ux, uy) = piece_pos(g, u.tile);
        let (usx, usy) = (ux * cam.scale + cam.x, uy * cam.scale + cam.y);
        let pen = if u.owner == seat { 18_000.0 } else { 9_000.0 };
        obstacles.push((
            usx - 32.0 * sc,
            usy - 54.0 * sc,
            usx + 34.0 * sc,
            usy + 24.0 * sc,
            pen,
        ));
    }

    // 3. Robbers, neutral structures, items, and tile buildings.
    for r in &g.robbers {
        let (px, py) = piece_pos(g, r.tile);
        let (rx, ry) = (px * cam.scale + cam.x, py * cam.scale + cam.y);
        obstacles.push((rx - 26.0 * sc, ry - 44.0 * sc, rx + 26.0 * sc, ry + 20.0 * sc, 7_000.0));
    }
    for s in &g.structures {
        let (px, py) = tile_pos(g, s.tile);
        let (rx, ry) = (px * cam.scale + cam.x, py * cam.scale + cam.y);
        obstacles.push((rx - 28.0 * sc, ry - 36.0 * sc, rx + 28.0 * sc, ry + 22.0 * sc, 7_000.0));
    }
    for item in &g.items {
        let (px, py) = tile_pos(g, item.tile);
        let (rx, ry) = (px * cam.scale + cam.x, py * cam.scale + cam.y);
        obstacles.push((rx - 24.0 * sc, ry - 32.0 * sc, rx + 24.0 * sc, ry + 20.0 * sc, 7_000.0));
    }
    for (idx, tb) in g.tile_buildings.iter().enumerate() {
        if tb.is_some() {
            let (px, py) = tile_pos(g, TileId(idx as u16));
            let (rx, ry) = (px * cam.scale + cam.x, py * cam.scale + cam.y);
            obstacles.push((rx - 30.0 * sc, ry - 36.0 * sc, rx + 30.0 * sc, ry + 22.0 * sc, 7_500.0));
        }
    }

    // 4. Settlement buildings on vertices (including HP bar below).
    for (idx, b) in g.buildings.iter().enumerate() {
        let vid = VertexId(idx as u16);
        if b.is_some() && Some(vid) != target_vertex {
            let (vx, vy) = vertex_pos(g, vid);
            let (rx, ry) = (vx * cam.scale + cam.x, vy * cam.scale + cam.y);
            obstacles.push((rx - 26.0 * sc, ry - 36.0 * sc, rx + 26.0 * sc, ry + 24.0 * sc, 8_000.0));
        }
    }

    // 5. Rich `2×` resource badges (drawn near upper center of rich tiles) & gentle land-tile preference.
    for t in g.board.tile_ids() {
        let tile = g.board.tile(t);
        let (tx, ty) = tile_pos(g, t);
        let (rx, ry) = (tx * cam.scale + cam.x, ty * cam.scale + cam.y);
        if tile.rich {
            obstacles.push((rx - 22.0 * sc, ry - 44.0 * sc, rx + 22.0 * sc, ry - 10.0 * sc, 5_000.0));
        }
        if Some(t) != target_tile {
            obstacles.push((rx - 26.0 * sc, ry - 20.0 * sc, rx + 26.0 * sc, ry + 20.0 * sc, 180.0));
        }
    }

    // 6. Floating bottom-left Recenter pill and bottom-right Undo pill.
    obstacles.push((cl, (bot_max - 48.0).max(top_min), cl + 124.0, bot_max + 4.0, 8_000.0));
    obstacles.push(((cl + cw - 110.0).max(cl), (bot_max - 48.0).max(top_min), cl + cw, bot_max + 4.0, 5_000.0));

    let overlap_area = |ax0: f32, ay0: f32, ax1: f32, ay1: f32, bx0: f32, by0: f32, bx1: f32, by1: f32| -> bool {
        ax0 < bx1 && ax1 > bx0 && ay0 < by1 && ay1 > by0
    };

    let evaluate = |raw_x: f32,
                    raw_y: f32,
                    dot_x: f32,
                    dot_y: f32,
                    below: bool,
                    pin_bottom: bool,
                    align: TooltipAlign,
                    base_bias: f32|
     -> (f32, TooltipPlacement) {
        let rx0 = raw_x.clamp(min_x, max_x);
        let ry0 = raw_y.clamp(top_min, (bot_max - est_h).max(top_min));
        let rx1 = rx0 + est_w;
        let ry1 = ry0 + est_h;

        let clamp_shift = (rx0 - raw_x).abs() + (ry0 - raw_y).abs();
        let mut penalty = base_bias + clamp_shift * 22.0;

        for &(ox0, oy0, ox1, oy1, pen) in &obstacles {
            if overlap_area(rx0, ry0, rx1, ry1, ox0, oy0, ox1, oy1) {
                penalty += pen;
            }
        }

        // Leader line attachment point on the pill border closest to `(dot_x, dot_y)`.
        let lead_x = dot_x.clamp(rx0 + 14.0, (rx1 - 14.0).max(rx0 + 14.0));
        let lead_y = dot_y.clamp(ry0 + 6.0, (ry1 - 6.0).max(ry0 + 6.0));
        let leader_len = ((dot_x - lead_x).powi(2) + (dot_y - lead_y).powi(2)).sqrt();
        penalty += leader_len * 2.2;
        // Prefer leader lines that don't cut across a unit sprite when a clean side pocket exists.
        if leader_len > 24.0 {
            let mid_x = (dot_x + lead_x) * 0.5;
            let mid_y = (dot_y + lead_y) * 0.5;
            for u in &g.units {
                let (ux, uy) = piece_pos(g, u.tile);
                let (usx, usy) = (ux * cam.scale + cam.x, uy * cam.scale + cam.y);
                if (mid_x - usx).abs() < 26.0 * sc && mid_y >= usy - 48.0 * sc && mid_y <= usy + 20.0 * sc {
                    penalty += 2_500.0;
                }
            }
        }

        let anchor_y = if pin_bottom { ry1 + 8.0 } else { ry0 - 8.0 };
        (
            penalty,
            TooltipPlacement {
                below,
                pin_bottom,
                align,
                dot_x,
                dot_y,
                anchor_y,
                box_x: rx0,
                box_y: ry0,
                box_w: est_w,
                box_h: est_h,
                lead_x,
                lead_y,
            },
        )
    };

    let gap = 12.0;
    let side_gap = 18.0;
    let high_y = (sy_center - rim_sy - S * PERSP_Y * 1.45 * cam.scale - gap - est_h).max(top_min + 2.0);
    let diag_x_off = rim_sx + 16.0;

    let candidates = [
        // 1. Directly above target (default when clear).
        evaluate(
            sx - est_w * 0.5,
            sy_center - rim_sy - gap - est_h,
            sx,
            sy_center - rim_sy,
            false,
            true,
            TooltipAlign::Center,
            0.0,
        ),
        // 2. Directly below target.
        evaluate(
            sx - est_w * 0.5,
            sy_center + rim_sy + gap,
            sx,
            sy_center + rim_sy,
            true,
            false,
            TooltipAlign::Center,
            15.0,
        ),
        // 3. Directly right of target.
        evaluate(
            sx + rim_sx + side_gap,
            sy_center - est_h * 0.5,
            sx + rim_sx,
            sy_center,
            false,
            false,
            TooltipAlign::Left,
            30.0,
        ),
        // 4. Directly left of target.
        evaluate(
            sx - rim_sx - side_gap - est_w,
            sy_center - est_h * 0.5,
            sx - rim_sx,
            sy_center,
            false,
            false,
            TooltipAlign::Right,
            35.0,
        ),
        // 5. Above-right diagonal pocket.
        evaluate(
            sx + diag_x_off,
            sy_center - rim_sy - gap - est_h,
            sx + rim_sx * 0.65,
            sy_center - rim_sy * 0.75,
            false,
            true,
            TooltipAlign::Left,
            45.0,
        ),
        // 6. Above-left diagonal pocket.
        evaluate(
            sx - diag_x_off - est_w,
            sy_center - rim_sy - gap - est_h,
            sx - rim_sx * 0.65,
            sy_center - rim_sy * 0.75,
            false,
            true,
            TooltipAlign::Right,
            50.0,
        ),
        // 7. Below-right diagonal pocket.
        evaluate(
            sx + diag_x_off,
            sy_center + rim_sy + gap,
            sx + rim_sx * 0.65,
            sy_center + rim_sy * 0.75,
            true,
            false,
            TooltipAlign::Left,
            55.0,
        ),
        // 8. Below-left diagonal pocket.
        evaluate(
            sx - diag_x_off - est_w,
            sy_center + rim_sy + gap,
            sx - rim_sx * 0.65,
            sy_center + rim_sy * 0.75,
            true,
            false,
            TooltipAlign::Right,
            60.0,
        ),
        // 9. High above (lifted above an adjacent north unit/tile into open water).
        evaluate(
            sx - est_w * 0.5,
            high_y,
            sx,
            sy_center - rim_sy,
            false,
            true,
            TooltipAlign::Center,
            65.0,
        ),
        // 10. Farther right (clears an adjacent occupied east tile).
        evaluate(
            sx + rim_sx + S * 0.95 * cam.scale,
            sy_center - est_h * 0.5,
            sx + rim_sx,
            sy_center,
            false,
            false,
            TooltipAlign::Left,
            80.0,
        ),
    ];

    candidates
        .into_iter()
        .min_by(|(pa, _), (pb, _)| pa.total_cmp(pb))
        .map(|(_, placed)| placed)
}

/// Draws a gentle pulsing golden highlight around a tutorial/scenario target
/// (tile hex, road edge, or settlement corner) without obscuring board artwork.
#[cfg(test)]
fn draw_tutorial_highlight(s: &Scene, target: ScenarioHintTarget, now: f64) -> Painter {
    draw_tutorial_highlight_onto(Painter::new(), s, target, now)
}

fn draw_tutorial_highlight_onto(p: Painter, s: &Scene, target: ScenarioHintTarget, now: f64) -> Painter {
    let g = s.game;
    let px1 = 1.0 / s.cam.scale;
    let mut p = world(s, p);
    let pulse = 0.5 + 0.5 * ((now / 420.0) as f32).sin();
    let glow_alpha = 0.14 + 0.14 * pulse;
    let ring_alpha = 0.72 + 0.25 * pulse;

    match target {
        ScenarioHintTarget::Tile(t) if t.index() < g.board.tiles.len() => {
            let pts: Vec<(f32, f32)> = g.board.tile(t).vertices.iter().map(|&v| vertex_pos(g, v)).collect();
            p = p
                .stroke_color(hexa(palette::GOLD, ring_alpha * 0.45))
                .line_width((8.0 + 3.0 * pulse) * px1)
                .line_join(LineJoin::Round);
            p = poly(p, &pts).stroke();
            p = p
                .stroke_color(hexa(palette::GOLD, ring_alpha))
                .line_width((3.2 + 0.8 * pulse) * px1)
                .line_join(LineJoin::Round);
            p = poly(p, &pts).stroke();
        }
        ScenarioHintTarget::Edge(e) if e.index() < g.board.edges.len() => {
            let ((x1, y1), (x2, y2)) = edge_ends(g, e);
            p = p
                .stroke_color(hexa(palette::GOLD, ring_alpha * 0.45))
                .line_width((13.0 + 4.0 * pulse) * px1)
                .line_cap(LineCap::Round)
                .begin_path()
                .move_to(x1, y1)
                .line_to(x2, y2)
                .stroke();
            p = p
                .stroke_color(hexa(palette::GOLD, ring_alpha))
                .line_width((5.0 + 1.2 * pulse) * px1)
                .line_cap(LineCap::Round)
                .begin_path()
                .move_to(x1, y1)
                .line_to(x2, y2)
                .stroke();
        }
        ScenarioHintTarget::Vertex(v) if v.index() < g.board.vertices.len() => {
            let (vx, vy) = vertex_pos(g, v);
            let outer_r = (16.0 + 5.0 * pulse) * px1;
            let inner_r = (11.0 + 2.0 * pulse) * px1;
            p = p.fill_color(hexa(palette::GOLD, glow_alpha * 1.4));
            p = circle(p, (vx, vy), outer_r).fill();
            p = p.stroke_color(hexa(palette::GOLD, ring_alpha * 0.5)).line_width(4.5 * px1);
            p = circle(p, (vx, vy), outer_r).stroke();
            p = p.stroke_color(hexa(palette::GOLD, ring_alpha)).line_width(2.8 * px1);
            p = circle(p, (vx, vy), inner_r).stroke();
        }
        _ => {}
    }
    p.restore()
}

#[cfg(test)]
mod tests {
    use kings_cove_engine::{
        Building, BuildingKind, Game, Phase, PlayerId, Rng, TileBuilding, TileBuildingKind, Unit, UnitId, UnitKind,
        balance::Settings,
    };

    use super::*;

    fn playing_game() -> Game {
        let mut rng = Rng::new(7);
        let mut g = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
        g.phase = Phase::Playing;
        g.round = 3;
        g.current = PlayerId(0);
        g.buildings.fill(None);
        g.tile_buildings.fill(None);
        g.roads.fill(None);
        g.robbers.clear();
        g.units.clear();
        g.structures.clear();
        for t in &mut g.board.tiles {
            t.barren = false;
            t.plains = false;
        }
        g
    }

    #[test]
    fn buildable_tiles_match_full_town_and_castle_influence_zones() {
        let mut g = playing_game();
        // Place a Town on an inland vertex whose Castle zone covers all 6 tiles.
        let v = g
            .board
            .vertices
            .iter()
            .find(|v| v.tiles.len() == 3 && g.board.castle_influence_tiles(v.id).len() == 6)
            .unwrap()
            .id;
        g.buildings[v.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
        let town_zone = g.settlement_influence(v);
        assert_eq!(town_zone.len(), 3);

        // All 3 Town tiles stay in the region even with 0 resources or existing tile buildings/units.
        g.players[0].resources = Default::default();
        g.tile_buildings[town_zone[0].index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Market));
        g.units.push(Unit::new(UnitId(1), PlayerId(1), UnitKind::Knight, town_zone[1]));
        let mut got = buildable_tiles(&g, PlayerId(0));
        let mut expected = town_zone;
        got.sort();
        expected.sort();
        assert_eq!(got, expected);

        // Upgrading to a Castle expands the region to all 6 Castle influence tiles.
        g.buildings[v.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
        let mut castle_got = buildable_tiles(&g, PlayerId(0));
        let mut castle_expected = g.settlement_influence(v);
        castle_got.sort();
        castle_expected.sort();
        assert_eq!(castle_got, castle_expected);
        assert_eq!(castle_got.len(), 6);
    }

    #[test]
    fn region_perimeter_merges_contiguous_tiles_and_insets_inward() {
        let g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;

        // Single hex: 1 loop of 6 vertices, each moved inward toward tile center.
        let single = region_perimeter_loops(&g, &[center], 0.065 * S);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].len(), 6);
        let c = tile_pos(&g, center);
        for &pt in &single[0] {
            let d = hex_dist(pt, c);
            assert!(d < 0.96 * S && d > 0.86 * S, "expected inset radius inside hex, got {d}");
        }

        // Two adjacent hexes: merged into 1 single outer loop of 10 vertices (shared edge omitted).
        let adj = g.board.tile(center).neighbors[0];
        let pair = region_perimeter_loops(&g, &[center, adj], 0.065 * S);
        assert_eq!(pair.len(), 1);
        assert_eq!(pair[0].len(), 10);

        // Ring of 6 tiles around an excluded center tile: 2 loops (outer boundary + 6-vertex inner hole).
        let ring = g.board.tile(center).neighbors.clone();
        let donut = region_perimeter_loops(&g, &ring, 0.065 * S);
        assert_eq!(donut.len(), 2);
        let mut sizes: Vec<usize> = donut.iter().map(Vec::len).collect();
        sizes.sort();
        assert_eq!(sizes, vec![6, 18]);
    }

    #[test]
    fn rich_badge_centers_on_empty_tile_and_shifts_top_right_with_building() {
        let mut g = playing_game();
        let tile = g.board.tiles[0].id;
        let c = tile_pos(&g, tile);
        let (pos_empty, r_empty) = rich_badge_pos(&g, tile);
        assert_eq!(pos_empty, c);
        assert!((r_empty - 0.22 * S).abs() < 1e-3);

        g.tile_buildings[tile.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Armory));
        let (pos_built, r_built) = rich_badge_pos(&g, tile);
        assert!(pos_built.0 > c.0 && pos_built.1 < c.1, "badge should shift top-right when tile has a building");
        assert!(r_built < r_empty);
    }

    #[test]
    fn resolve_tap_keeps_outpost_and_road_modes_after_building() {
        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let verts = g.board.tile(center).vertices;
        let edges = g.board.tile(center).edges;
        g.buildings[verts[0].index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
        g.roads[edges[0].index()] = Some(kings_cove_engine::Road {
            owner: PlayerId(0),
            hp: kings_cove_engine::balance::ROAD_HP,
        });
        g.players[0].resources = kings_cove_engine::balance::res_mana(20, 20, 20, 20, 10);

        let outpost_v = g
            .board
            .vertices
            .iter()
            .find(|v| g.can_build_outpost(PlayerId(0), v.id).is_ok())
            .expect("legal outpost vertex")
            .id;
        match resolve_tap(&g, PlayerId(0), Mode::Outpost, vertex_pos(&g, outpost_v)) {
            Tap::Act(Action::BuildOutpost(v), Mode::Outpost) => assert_eq!(v, outpost_v),
            _ => panic!("expected Tap::Act(BuildOutpost, Mode::Outpost)"),
        }

        let road_e = g
            .board
            .edges
            .iter()
            .find(|e| g.can_build_road(PlayerId(0), e.id).is_ok())
            .expect("legal road edge")
            .id;
        match resolve_tap(&g, PlayerId(0), Mode::Road, edge_mid(&g, road_e)) {
            Tap::Act(Action::BuildRoad(e), Mode::Road) => assert_eq!(e, road_e),
            _ => panic!("expected Tap::Act(BuildRoad, Mode::Road)"),
        }
    }

    #[test]
    fn resolve_tap_disambiguates_unit_and_building_on_same_tile() {
        let mut g = playing_game();
        g.units.clear();
        g.robbers.clear();
        g.tile_buildings.fill(None);
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nb = g.board.tile(center).neighbors[0];

        let ram_id = UnitId(100);
        let enemy_id = UnitId(101);
        let mut ram = kings_cove_engine::Unit::new(ram_id, PlayerId(0), UnitKind::BatteringRam, center);
        ram.ap = 1;
        ram.action_ready = true;
        g.units.push(ram);
        g.units.push(kings_cove_engine::Unit::new(enemy_id, PlayerId(1), UnitKind::Knight, nb));
        g.tile_buildings[nb.index()] = Some(TileBuilding::new(PlayerId(1), TileBuildingKind::Armory));

        // Tapping near the unit arms an attack on the unit.
        match resolve_tap(&g, PlayerId(0), Mode::Unit(ram_id), piece_pos(&g, nb)) {
            Tap::Select(Mode::ConfirmAttack(u, Target::Unit(t))) => {
                assert_eq!(u, ram_id);
                assert_eq!(t, enemy_id);
            }
            _ => panic!("expected ConfirmAttack on enemy unit"),
        }

        // Tapping near the tile building arms an attack on the tile building.
        match resolve_tap(&g, PlayerId(0), Mode::Unit(ram_id), tile_building_pos(&g, nb)) {
            Tap::Select(Mode::ConfirmAttack(u, Target::TileBuilding(t))) => {
                assert_eq!(u, ram_id);
                assert_eq!(t, nb);
            }
            _ => panic!("expected ConfirmAttack on tile building"),
        }

        // While armed on the unit, tapping the building switches to the building.
        match resolve_tap(&g, PlayerId(0), Mode::ConfirmAttack(ram_id, Target::Unit(enemy_id)), tile_building_pos(&g, nb)) {
            Tap::Select(Mode::ConfirmAttack(u, Target::TileBuilding(t))) => {
                assert_eq!(u, ram_id);
                assert_eq!(t, nb);
            }
            _ => panic!("expected switching ConfirmAttack to tile building"),
        }

        // While armed on the building, tapping the building again executes the attack.
        match resolve_tap(
            &g,
            PlayerId(0),
            Mode::ConfirmAttack(ram_id, Target::TileBuilding(nb)),
            tile_building_pos(&g, nb),
        ) {
            Tap::Act(Action::Attack { unit, target }, next_mode) => {
                assert_eq!(unit, ram_id);
                assert_eq!(target, Target::TileBuilding(nb));
                assert_eq!(next_mode, Mode::Idle);
            }
            _ => panic!("expected executing Attack on tile building"),
        }
    }

    #[test]
    fn resolve_tap_prefers_attack_over_move_on_undefended_enemy_tile_building() {
        let mut g = playing_game();
        g.units.clear();
        g.robbers.clear();
        g.tile_buildings.fill(None);
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nb = g.board.tile(center).neighbors[0];

        let ram_id = UnitId(200);
        let mut ram = kings_cove_engine::Unit::new(ram_id, PlayerId(0), UnitKind::BatteringRam, center);
        ram.ap = 1;
        ram.action_ready = true;
        g.units.push(ram);
        g.tile_buildings[nb.index()] = Some(TileBuilding::new(PlayerId(1), TileBuildingKind::Armory));

        match resolve_tap(&g, PlayerId(0), Mode::Unit(ram_id), tile_pos(&g, nb)) {
            Tap::Select(Mode::ConfirmAttack(u, Target::TileBuilding(t))) => {
                assert_eq!(u, ram_id);
                assert_eq!(t, nb);
            }
            _ => panic!("expected tapping undefended enemy building tile to arm ConfirmAttack"),
        }
    }

    #[test]
    fn stacked_units_have_distinct_slots_and_repositionable_unit_remains_selectable() {
        let mut g = playing_game();
        g.units.clear();
        g.robbers.clear();
        g.items.clear();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nb = g.board.tile(center).neighbors[0];
        let far = g
            .board
            .tile(nb)
            .neighbors
            .iter()
            .copied()
            .find(|&t| t != center && !g.board.tile(center).neighbors.contains(&t))
            .unwrap();

        let u1 = UnitId(301);
        let u2 = UnitId(302);
        let u3 = UnitId(303);
        for (id, kind) in [(u1, UnitKind::Mage), (u2, UnitKind::Knight), (u3, UnitKind::Archer)] {
            let mut u = kings_cove_engine::Unit::new(id, PlayerId(0), kind, center);
            u.ap = 2;
            g.units.push(u);
        }

        // All 3 stacked units have distinct visual/hit positions.
        let p1 = unit_pos(&g, u1).unwrap();
        let p2 = unit_pos(&g, u2).unwrap();
        let p3 = unit_pos(&g, u3).unwrap();
        assert_ne!(p1, p2);
        assert_ne!(p2, p3);
        assert_ne!(p1, p3);

        // Tapping a tile with multiple stacked units from Mode::Idle selects ALL units on the tile!
        match resolve_tap(&g, PlayerId(0), Mode::Idle, tile_pos(&g, center)) {
            Tap::Select(Mode::TileUnits(t, None)) => assert_eq!(t, center),
            _ => panic!("expected tapping stacked tile to select all units via Mode::TileUnits"),
        }
        // Repeated taps on a mixed tile cycle: All -> Knight (u2) -> Archer (u3) -> Mage (u1) -> All.
        match resolve_tap(&g, PlayerId(0), Mode::TileUnits(center, None), tile_pos(&g, center)) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u2),
            other => panic!("expected 2nd tap to select first type (Knight u2), got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Unit(u2), tile_pos(&g, center)) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u3),
            other => panic!("expected 3rd tap to cycle to next type (Archer u3), got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Unit(u3), tile_pos(&g, center)) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u1),
            other => panic!("expected 4th tap to cycle to last type (Mage u1), got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Unit(u1), tile_pos(&g, center)) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("expected 5th tap to cycle to tile/building inspect, got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Idle, tile_pos(&g, center)) {
            Tap::Select(Mode::TileUnits(t, None)) => assert_eq!(t, center),
            other => panic!("expected 6th tap (from Idle/Inspect) to cycle back to All, got {other:?}"),
        }

        // Multi-select move: tapping a reachable neighbor tile in Mode::TileUnits moves ALL 3 stacked units atomically!
        match resolve_tap(&g, PlayerId(0), Mode::TileUnits(center, None), tile_pos(&g, nb)) {
            Tap::Act(Action::MoveUnits { units, to }, next_mode) => {
                assert_eq!(next_mode, Mode::Idle);
                assert_eq!(to, nb);
                assert_eq!(units.len(), 3);
                assert!(units.contains(&u1));
                assert!(units.contains(&u2));
                assert!(units.contains(&u3));
            }
            _ => panic!("expected multi-select move to return Tap::Act(Action::MoveUnits) for all 3 units"),
        }

        // When only 1 interactive unit remains on a stacked tile, plan_group_move emits a single MoveUnit.
        let mut g_partial = g.clone();
        g_partial.units.iter_mut().find(|u| u.id == u2).unwrap().ap = 0;
        g_partial.units.iter_mut().find(|u| u.id == u3).unwrap().ap = 0;
        assert_eq!(
            plan_group_move(&g_partial, PlayerId(0), center, None, nb),
            Some(Action::MoveUnit { unit: u1, to: nb })
        );

        // Group move distance is capped by the slowest selected unit (intersection of reachable tiles):
        // u1 (2 MP) + u2 (1 MP) + u3 (2 MP) can move together to `nb` (dist 1) but NOT to `far` (dist 2).
        let mut g_mixed = g.clone();
        g_mixed.units.iter_mut().find(|u| u.id == u2).unwrap().ap = 1;
        let mixed_opts = options(&g_mixed, PlayerId(0), Mode::TileUnits(center, None));
        assert!(mixed_opts.iter().any(|o| matches!(o.spot, Spot::Tile(t) if t == nb)), "dist 1 reachable by all");
        assert!(
            !mixed_opts.iter().any(|o| matches!(o.spot, Spot::Tile(t) if t == far)),
            "dist 2 exceeds slowest unit (1 MP) and must not be highlighted for group move"
        );
        assert_eq!(plan_group_move(&g_mixed, PlayerId(0), center, None, far), None);

        // Strictly move-all: if a selected unit has 0 MP left (still selected via action_ready),
        // no gold group move tiles are shown until the player narrows to a solo unit.
        let mut g_zero_mp = g.clone();
        {
            let u2_mut = g_zero_mp.units.iter_mut().find(|u| u.id == u2).unwrap();
            u2_mut.ap = 0;
            u2_mut.action_ready = true;
        }
        let zero_opts = options(&g_zero_mp, PlayerId(0), Mode::TileUnits(center, None));
        assert!(
            !zero_opts.iter().any(|o| o.kind == OptKind::Move),
            "0-MP unit in group must suppress group move tiles"
        );
        assert_eq!(plan_group_move(&g_zero_mp, PlayerId(0), center, None, nb), None);

        // Villagers are excluded from multi-select: on a tile with Villager + Knight + Archer,
        // tapping the tile multi-selects only [Knight, Archer], leaving the Villager untouched,
        // while tapping directly on the Villager selects it solo.
        let mut g_with_vil = g.clone();
        g_with_vil.units.iter_mut().find(|u| u.id == u1).unwrap().kind = UnitKind::Villager;
        assert_eq!(tile_group_units(&g_with_vil, PlayerId(0), center), vec![u2, u3]);
        match resolve_tap(&g_with_vil, PlayerId(0), Mode::TileUnits(center, None), tile_pos(&g_with_vil, nb)) {
            Tap::Act(Action::MoveUnits { units, to }, Mode::Idle) => {
                assert_eq!(to, nb);
                assert_eq!(units, vec![u2, u3], "Villager must not be included in group move");
            }
            other => panic!("expected group move of [u2, u3] without Villager, got {other:?}"),
        }
        let vil_pos = unit_pos(&g_with_vil, u1).unwrap();
        match resolve_tap(&g_with_vil, PlayerId(0), Mode::TileUnits(center, None), vil_pos) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u1, "tapping Villager directly selects it solo"),
            other => panic!("expected solo Villager selection, got {other:?}"),
        }

        // On a tile with 1 Knight + 1 Villager, tapping does NOT enter multi-select:
        // tapping either unit selects that unit solo.
        let mut g_pair = g_with_vil.clone();
        g_pair.units.retain(|u| u.id != u3);
        assert_eq!(tile_group_units(&g_pair, PlayerId(0), center), vec![u2]);
        let pair_vil = unit_pos(&g_pair, u1).unwrap();
        let pair_knt = unit_pos(&g_pair, u2).unwrap();
        match resolve_tap(&g_pair, PlayerId(0), Mode::Idle, pair_knt) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u2),
            other => panic!("expected solo Knight selection on Knight+Villager tile, got {other:?}"),
        }
        match resolve_tap(&g_pair, PlayerId(0), Mode::Idle, pair_vil) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u1),
            other => panic!("expected solo Villager selection on Knight+Villager tile, got {other:?}"),
        }

        // Destination stacking capacity: if `nb` cannot fit all 3 selected units, group move to `nb` is disallowed.
        let mut g_tight = g.clone();
        let mut blocker = kings_cove_engine::Unit::new(UnitId(399), PlayerId(0), UnitKind::Villager, nb);
        blocker.ap = 0;
        g_tight.units.push(blocker);
        assert_eq!(plan_group_move(&g_tight, PlayerId(0), center, None, nb), None);
        assert!(
            !options(&g_tight, PlayerId(0), Mode::TileUnits(center, None))
                .iter()
                .any(|o| matches!(o.spot, Spot::Tile(t) if t == nb)),
            "destination without room for all selected units must not be highlighted"
        );

        // Tapping a reachable move tile (even with AP remaining) returns Mode::Idle once the move fires.
        match resolve_tap(&g, PlayerId(0), Mode::Unit(u1), tile_pos(&g, nb)) {
            Tap::Act(Action::MoveUnit { unit, to }, next_mode) => {
                assert_eq!(unit, u1);
                assert_eq!(to, nb);
                assert_eq!(next_mode, Mode::Idle);
            }
            _ => panic!("expected MoveUnit to return Mode::Idle"),
        }

        // Move u1 2 tiles to `far` (0 AP left, anchored at `center`): tapping u1 still selects it and exposes `center`!
        let mut rng = kings_cove_engine::Rng::new(9);
        g.apply(PlayerId(0), Action::MoveUnit { unit: u1, to: far }, &mut rng).unwrap();
        assert_eq!(g.unit(u1).unwrap().ap, 0);
        let p1_far = unit_pos(&g, u1).unwrap();
        match resolve_tap(&g, PlayerId(0), Mode::Idle, p1_far) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, u1),
            _ => panic!("expected exhausted unit with active move anchor to remain selectable"),
        }
        let opts = options(&g, PlayerId(0), Mode::Unit(u1));
        assert!(opts.iter().any(|o| matches!(o.spot, Spot::Tile(t) if t == center)));
    }

    #[test]
    fn resolve_tap_deselects_unit_after_repair_even_with_ap_remaining() {
        let mut g = playing_game();
        let center = TileId(0);
        let v = g.board.tile(center).vertices[0];
        let mut town = kings_cove_engine::Building::new(PlayerId(0), kings_cove_engine::BuildingKind::Town);
        town.hp = 1;
        g.buildings[v.index()] = Some(town);
        let vil_id = kings_cove_engine::UnitId(200);
        let mut vil = kings_cove_engine::Unit::new(vil_id, PlayerId(0), kings_cove_engine::UnitKind::Villager, center);
        vil.ap = 2;
        vil.action_ready = true;
        g.units.push(vil);

        match resolve_tap(&g, PlayerId(0), Mode::Unit(vil_id), vertex_pos(&g, v)) {
            Tap::Act(Action::Repair { unit, target }, next_mode) => {
                assert_eq!(unit, vil_id);
                assert_eq!(target, RepairTarget::Building(v));
                assert_eq!(next_mode, Mode::Idle);
            }
            _ => panic!("expected Repair to return Mode::Idle"),
        }
    }

    #[test]
    fn spectator_overlay_shows_active_opponent_selection_only_when_enabled() {
        let mut g = playing_game();
        g.current = PlayerId(1);
        let tile = TileId(0);
        let uid = kings_cove_engine::UnitId(301);
        let mut knight = kings_cove_engine::Unit::new(uid, PlayerId(1), kings_cove_engine::UnitKind::Knight, tile);
        knight.ap = 2;
        g.units.push(knight);

        let act = TurnActivity {
            seat: PlayerId(1),
            seq: 1,
            focus: Some(tile),
            kind: ActivityKind::Unit(uid),
        };

        // Spectator ON for Player 0 watching Player 1 -> exposes Player 1's selected unit & highlights!
        assert_eq!(
            spectator_overlay(&g, PlayerId(0), false, true, Some(&act)),
            Some((PlayerId(1), Mode::Unit(uid), None))
        );
        assert!(!options(&g, PlayerId(1), Mode::Unit(uid)).is_empty());
        assert_eq!(activity_focus_tile(&g, &act), Some(tile));
        assert!(activity_world_pos(&g, &act).is_some());

        // Spectator OFF -> hidden.
        assert_eq!(spectator_overlay(&g, PlayerId(0), false, false, Some(&act)), None);

        // Own seat (when not tournament-spectating) -> not treated as remote spectator overlay.
        assert_eq!(spectator_overlay(&g, PlayerId(1), false, true, Some(&act)), None);

        // Inactive seat's stale activity -> ignored.
        let stale = TurnActivity { seat: PlayerId(0), seq: 2, focus: Some(tile), kind: ActivityKind::Road };
        assert_eq!(spectator_overlay(&g, PlayerId(1), false, true, Some(&stale)), None);
    }

    #[test]
    fn multi_select_group_attack_combines_damage_and_avoids_overkill() {
        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nb = g.board.tile(center).neighbors[0];
        let v_town = g.board.tile(center).vertices[0];

        // Stack 3 Knights (2 dmg each vs units & buildings) on `center`.
        for id in [UnitId(401), UnitId(402), UnitId(403)] {
            let mut k = kings_cove_engine::Unit::new(id, PlayerId(0), UnitKind::Knight, center);
            k.ap = 2;
            k.action_ready = true;
            g.units.push(k);
        }

        // Enemy Town with 3 HP at `v_town` (plus another enemy Town elsewhere so Final Stand doesn't trigger)
        // and a fragile enemy Scout (2 HP) on `nb`.
        let mut enemy_town = kings_cove_engine::Building::new(PlayerId(1), kings_cove_engine::BuildingKind::Town);
        enemy_town.hp = 3;
        g.buildings[v_town.index()] = Some(enemy_town);
        let far_v = g.board.tile(TileId(g.board.tiles.len() as u16 - 1)).vertices[0];
        if far_v != v_town {
            g.buildings[far_v.index()] = Some(kings_cove_engine::Building::new(PlayerId(1), kings_cove_engine::BuildingKind::Town));
        }
        let scout_id = UnitId(501);
        let mut enemy_scout = kings_cove_engine::Unit::new(scout_id, PlayerId(1), UnitKind::Scout, nb);
        enemy_scout.hp = 2;
        g.units.push(enemy_scout);

        // 1. Attacking 3-HP enemy Town: 1st tap arms ConfirmGroupAttack, 2nd tap fires all 3 Knights!
        match resolve_tap(&g, PlayerId(0), Mode::TileUnits(center, None), vertex_pos(&g, v_town)) {
            Tap::Select(Mode::ConfirmGroupAttack(t, None, Target::Building(v))) => {
                assert_eq!(t, center);
                assert_eq!(v, v_town);
            }
            _ => panic!("expected 1st tap to arm ConfirmGroupAttack on enemy town"),
        }
        let town_plan = plan_group_attack(&g, PlayerId(0), center, None, Target::Building(v_town)).unwrap();
        assert_eq!(town_plan.attackers, 3);
        assert_eq!(town_plan.total_damage, 3);
        assert!(town_plan.kills);
        match resolve_tap(
            &g,
            PlayerId(0),
            Mode::ConfirmGroupAttack(center, None, Target::Building(v_town)),
            vertex_pos(&g, v_town),
        ) {
            Tap::ActMany(actions, next_mode) => {
                assert_eq!(next_mode, Mode::Idle);
                assert_eq!(actions.len(), 3);
            }
            _ => panic!("expected 2nd tap to execute 3-Knight volley"),
        }

        // 2. Attacking 2-HP enemy Scout: only 1 Knight attacks (other 2 Knights are not wasted on overkill!).
        let scout_plan = plan_group_attack(&g, PlayerId(0), center, None, Target::Unit(scout_id)).unwrap();
        assert_eq!(scout_plan.attackers, 1, "should stop volley once target dies");
        assert_eq!(scout_plan.total_damage, 2);
        assert!(scout_plan.kills);
    }

    #[test]
    fn stacked_tile_tap_cycles_all_then_each_type_and_moves_five_unit_undead_stacks() {
        let mut g = playing_game();
        g.players[0].faction = kings_cove_engine::Faction::Undead;
        g.units.clear();
        g.robbers.clear();
        g.items.clear();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nb = g.board.tile(center).neighbors[0];

        // 1 Necromancer + 4 Bone Slingers = 5 stacked independently movable Undead units on `center`.
        let necro = UnitId(700);
        let slingers = [UnitId(701), UnitId(702), UnitId(703), UnitId(704)];
        let mut n = Unit::new(necro, PlayerId(0), UnitKind::Necromancer, center);
        n.ap = 2;
        n.action_ready = true;
        g.units.push(n);
        for id in slingers {
            let mut s = Unit::new(id, PlayerId(0), UnitKind::BoneSlinger, center);
            s.ap = 2;
            s.action_ready = true;
            g.units.push(s);
        }

        let tap_center = tile_pos(&g, center);
        // Tap 1: All 5 units.
        let m1 = match resolve_tap(&g, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(m) => m,
            other => panic!("tap 1 expected Select, got {other:?}"),
        };
        assert_eq!(m1, Mode::TileUnits(center, None));
        // All 5 can move together to `nb`.
        match resolve_tap(&g, PlayerId(0), m1, tile_pos(&g, nb)) {
            Tap::Act(Action::MoveUnits { units, to }, Mode::Idle) => {
                assert_eq!(to, nb);
                assert_eq!(units.len(), 5);
            }
            other => panic!("expected 5-unit group move, got {other:?}"),
        }

        // Tap 2: All 4 Bone Slingers (leaves Necromancer behind!).
        let m2 = match resolve_tap(&g, PlayerId(0), m1, tap_center) {
            Tap::Select(m) => m,
            other => panic!("tap 2 expected Select, got {other:?}"),
        };
        assert_eq!(m2, Mode::TileUnits(center, Some(UnitKind::BoneSlinger)));
        match resolve_tap(&g, PlayerId(0), m2, tile_pos(&g, nb)) {
            Tap::Act(Action::MoveUnits { units, to }, Mode::Idle) => {
                assert_eq!(to, nb);
                assert_eq!(units, slingers.to_vec());
            }
            other => panic!("expected 4-BoneSlinger move leaving Necromancer, got {other:?}"),
        }

        // Tap 3: Solo Necromancer (1 of its type -> full Unit mode).
        let m3 = match resolve_tap(&g, PlayerId(0), m2, tap_center) {
            Tap::Select(m) => m,
            other => panic!("tap 3 expected Select, got {other:?}"),
        };
        assert_eq!(m3, Mode::Unit(necro));

        // Tap 4: Cycles to Tile / Building inspect so player can build or manage tile buildings!
        match resolve_tap(&g, PlayerId(0), m3, tap_center) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("tap 4 expected Inspect(Tile), got {other:?}"),
        }
        // Tap 5 (from Mode::Idle after Inspect): Wraps back to All 5 units!
        let m5 = match resolve_tap(&g, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(m) => m,
            other => panic!("tap 5 expected Select, got {other:?}"),
        };
        assert_eq!(m5, Mode::TileUnits(center, None));

        // Pied Piper warband: 1 Necromancer + 6 Skeletons (7 units!):
        // - Tap 1 selects Mode::TileUnits (all 7 highlighted; HUD shows Necromancer via tile_warband_necro;
        //   moving sends MoveUnits with all 7!).
        // - Tap 2 cycles to Mode::Unit(necro) (ONLY Necromancer highlighted; moving sends solo MoveUnit without Skeletons!).
        // - Tap 3 cycles to Tile Inspect!
        let mut g_herd = playing_game();
        g_herd.players[0].faction = kings_cove_engine::Faction::Undead;
        g_herd.units.clear();
        g_herd.robbers.clear();
        g_herd.items.clear();
        let mut hn = Unit::new(UnitId(800), PlayerId(0), UnitKind::Necromancer, center);
        hn.ap = 2;
        hn.action_ready = true;
        g_herd.units.push(hn);
        for i in 1..=6u32 {
            let mut hs = Unit::new(UnitId(800 + i), PlayerId(0), UnitKind::Skeleton, center);
            hs.action_ready = true;
            g_herd.units.push(hs);
        }
        assert_eq!(tile_warband_necro(&g_herd, PlayerId(0), center, None), Some(UnitId(800)));
        let hm1 = match resolve_tap(&g_herd, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(m) => m,
            other => panic!("warband tap 1 expected Select, got {other:?}"),
        };
        assert_eq!(hm1, Mode::TileUnits(center, None));
        match resolve_tap(&g_herd, PlayerId(0), hm1, tile_pos(&g_herd, nb)) {
            Tap::Act(Action::MoveUnits { units, to }, Mode::Idle) => {
                assert_eq!(to, nb);
                assert_eq!(units.len(), 7);
            }
            other => panic!("expected MoveUnits carrying Necro + 6 Skeletons, got {other:?}"),
        }
        let hm2 = match resolve_tap(&g_herd, PlayerId(0), hm1, tap_center) {
            Tap::Select(m) => m,
            other => panic!("warband tap 2 expected solo Necromancer, got {other:?}"),
        };
        assert_eq!(hm2, Mode::Unit(UnitId(800)));
        match resolve_tap(&g_herd, PlayerId(0), hm2, tile_pos(&g_herd, nb)) {
            Tap::Act(Action::MoveUnit { unit, to }, Mode::Idle) => {
                assert_eq!(unit, UnitId(800));
                assert_eq!(to, nb);
            }
            other => panic!("expected solo MoveUnit(necro) without Skeletons, got {other:?}"),
        }
        match resolve_tap(&g_herd, PlayerId(0), hm2, tap_center) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("warband tap 3 expected Inspect(Tile), got {other:?}"),
        }

        // Two Necromancers + 2 Skeletons on the same tile: Tap 1 = All 4, Tap 2 = Necro 1 solo, Tap 3 = Necro 2 solo!
        let mut g_two = playing_game();
        g_two.players[0].faction = kings_cove_engine::Faction::Undead;
        g_two.units.clear();
        g_two.robbers.clear();
        g_two.items.clear();
        for id in [UnitId(850), UnitId(851)] {
            let mut n2 = Unit::new(id, PlayerId(0), UnitKind::Necromancer, center);
            n2.ap = 2;
            n2.action_ready = true;
            g_two.units.push(n2);
        }
        for id in [UnitId(852), UnitId(853)] {
            let mut s2 = Unit::new(id, PlayerId(0), UnitKind::Skeleton, center);
            s2.action_ready = true;
            g_two.units.push(s2);
        }
        let tm1 = match resolve_tap(&g_two, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(m) => m,
            other => panic!("2-necro tap 1 expected Select, got {other:?}"),
        };
        assert_eq!(tm1, Mode::TileUnits(center, None));
        let tm2 = match resolve_tap(&g_two, PlayerId(0), tm1, tap_center) {
            Tap::Select(m) => m,
            other => panic!("2-necro tap 2 expected Necro 1 solo, got {other:?}"),
        };
        assert_eq!(tm2, Mode::Unit(UnitId(850)));
        let tm3 = match resolve_tap(&g_two, PlayerId(0), tm2, tap_center) {
            Tap::Select(m) => m,
            other => panic!("2-necro tap 3 expected Necro 2 solo, got {other:?}"),
        };
        assert_eq!(tm3, Mode::Unit(UnitId(851)));
        match resolve_tap(&g_two, PlayerId(0), tm3, tap_center) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("2-necro tap 4 expected Inspect(Tile), got {other:?}"),
        }

        // Mixed warband tile: 1 Bone Slinger + 1 Necromancer + 4 Skeletons:
        // - Tap 1 selects All 6 (TileUnits); Tap 2 selects Bone Slinger solo; Tap 3 selects Solo Necromancer; Tap 4 Inspects!
        // - Moving all 6 units 2 tiles via MoveUnits keeps Bone Slinger's move_anchor so it remains selectable
        //   and cyclable at the destination even after spending both AP!
        // - If the Necromancer finishes its turn on a 7-unit tile (Necro + 5 Skeletons + ready Bone Slinger),
        //   tapping the tile center STILL selects the Bone Slinger even though it stands on the outer rim!
        let far = g
            .board
            .tile(nb)
            .neighbors
            .iter()
            .copied()
            .find(|&t| t != center && !g.board.are_adjacent(center, t))
            .expect("tile 2 steps from center");
        let mut g_mix = playing_game();
        g_mix.players[0].faction = kings_cove_engine::Faction::Undead;
        g_mix.players[0].resources.mana = 6;
        g_mix.units.clear();
        g_mix.robbers.clear();
        g_mix.items.clear();
        let mix_necro = UnitId(860);
        let mix_slinger = UnitId(865);
        let mut mn = Unit::new(mix_necro, PlayerId(0), UnitKind::Necromancer, center);
        mn.ap = 2;
        mn.action_ready = true;
        g_mix.units.push(mn);
        for i in 1..=4u32 {
            let mut ms = Unit::new(UnitId(860 + i), PlayerId(0), UnitKind::Skeleton, center);
            ms.action_ready = true;
            g_mix.units.push(ms);
        }
        let mut mbs = Unit::new(mix_slinger, PlayerId(0), UnitKind::BoneSlinger, center);
        mbs.ap = 2;
        mbs.action_ready = true;
        g_mix.units.push(mbs);

        let mm1 = match resolve_tap(&g_mix, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(m) => m,
            other => panic!("mixed warband tap 1 expected Select, got {other:?}"),
        };
        assert_eq!(mm1, Mode::TileUnits(center, None));
        let mm2 = match resolve_tap(&g_mix, PlayerId(0), mm1, tap_center) {
            Tap::Select(m) => m,
            other => panic!("mixed warband tap 2 expected Bone Slinger, got {other:?}"),
        };
        assert_eq!(mm2, Mode::Unit(mix_slinger));
        let mm3 = match resolve_tap(&g_mix, PlayerId(0), mm2, tap_center) {
            Tap::Select(m) => m,
            other => panic!("mixed warband tap 3 expected Solo Necromancer, got {other:?}"),
        };
        assert_eq!(mm3, Mode::Unit(mix_necro));
        match resolve_tap(&g_mix, PlayerId(0), mm3, tap_center) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("mixed warband tap 4 expected Inspect(Tile), got {other:?}"),
        }

        // Move all 6 units 2 tiles to `far`: Necromancer locks (carrying Skeletons), Bone Slinger keeps move_anchor!
        let move_act = match resolve_tap(&g_mix, PlayerId(0), mm1, tile_pos(&g_mix, far)) {
            Tap::Act(act, Mode::Idle) => act,
            other => panic!("expected MoveUnits for all 6 mixed units to far, got {other:?}"),
        };
        let mut rng = kings_cove_engine::Rng::new(77);
        g_mix.apply(PlayerId(0), move_act, &mut rng).unwrap();
        assert!(g_mix.unit(mix_necro).unwrap().move_anchor.is_none());
        assert!(g_mix.unit(mix_slinger).unwrap().move_anchor.is_some());
        let tap_far = tile_pos(&g_mix, far);
        let dm1 = match resolve_tap(&g_mix, PlayerId(0), Mode::Idle, tap_far) {
            Tap::Select(m) => m,
            other => panic!("post-move tap 1 expected TileUnits, got {other:?}"),
        };
        assert_eq!(dm1, Mode::TileUnits(far, None));
        let dm2 = match resolve_tap(&g_mix, PlayerId(0), dm1, tap_far) {
            Tap::Select(m) => m,
            other => panic!("post-move tap 2 expected Bone Slinger, got {other:?}"),
        };
        assert_eq!(dm2, Mode::Unit(mix_slinger));

        // Exhausted Necromancer + 5 Skeletons + ready Bone Slinger (7 units): tapping tile center selects Bone Slinger!
        let mut g_rim = playing_game();
        g_rim.players[0].faction = kings_cove_engine::Faction::Undead;
        g_rim.players[0].resources.mana = 0;
        g_rim.units.clear();
        g_rim.robbers.clear();
        g_rim.items.clear();
        let mut rn = Unit::new(UnitId(870), PlayerId(0), UnitKind::Necromancer, center);
        rn.ap = 0;
        rn.action_ready = false;
        g_rim.units.push(rn);
        for i in 1..=5u32 {
            g_rim.units.push(Unit::new(UnitId(870 + i), PlayerId(0), UnitKind::Skeleton, center));
        }
        let rim_slinger = UnitId(876);
        let mut rbs = Unit::new(rim_slinger, PlayerId(0), UnitKind::BoneSlinger, center);
        rbs.ap = 2;
        rbs.action_ready = true;
        g_rim.units.push(rbs);
        match resolve_tap(&g_rim, PlayerId(0), Mode::Idle, tap_center) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, rim_slinger),
            other => panic!("tapping crowded 7-unit tile center must select ready rim Bone Slinger, got {other:?}"),
        }

        // Single-unit tile with a building also cycles: Unit -> Tile/Building Inspect -> Unit!
        let mut g_single = playing_game();
        g_single.units.clear();
        g_single.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Armory));
        let solo = UnitId(750);
        let mut k = Unit::new(solo, PlayerId(0), UnitKind::Knight, center);
        k.ap = 2;
        k.action_ready = true;
        g_single.units.push(k);
        let solo_pos = unit_pos(&g_single, solo).unwrap();
        match resolve_tap(&g_single, PlayerId(0), Mode::Idle, solo_pos) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, solo),
            other => panic!("single-unit tap 1 expected Unit, got {other:?}"),
        }
        match resolve_tap(&g_single, PlayerId(0), Mode::Unit(solo), solo_pos) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("single-unit tap 2 expected Inspect(Tile/Building), got {other:?}"),
        }
        match resolve_tap(&g_single, PlayerId(0), Mode::Idle, solo_pos) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, solo),
            other => panic!("single-unit tap 3 expected Unit again, got {other:?}"),
        }
    }

    #[test]
    fn anim_secs_keeps_submillisecond_precision_at_current_epoch() {
        let base = 1_797_152_057_000.0_f64;
        let a = anim_secs(base);
        let b = anim_secs(base + 16.0);
        assert!((b - a - 0.016).abs() < 1e-4, "expected ~16ms step, got {}", b - a);
    }

    #[test]
    fn camera_zoom_and_board_lookups_ignore_invalid_inputs() {
        let g = playing_game();
        let mut cam = Camera::fit(&g, (0.0, 0.0, 400.0, 800.0));
        let before = cam;
        cam.zoom(f32::NAN, 100.0, 100.0);
        cam.zoom(f32::INFINITY, 100.0, 100.0);
        cam.zoom(-1.0, 100.0, 100.0);
        cam.zoom(1.2, f32::NAN, 100.0);
        assert_eq!(cam, before);

        // Out-of-bounds board IDs return safe origin instead of panicking.
        assert_eq!(tile_pos(&g, TileId(9999)), (0.0, 0.0));
        assert_eq!(vertex_pos(&g, VertexId(9999)), (0.0, 0.0));
        assert_eq!(edge_ends(&g, EdgeId(9999)), ((0.0, 0.0), (0.0, 0.0)));

        // Non-finite polygon coordinates do not hang `stroke_perimeter_stripes`.
        let _ = stroke_perimeter_stripes(
            Painter::new(),
            &[(0.0, 0.0), (f32::INFINITY, 0.0), (0.0, 10.0)],
            20.0,
            8.0,
            0.0,
            hex(0xffffff),
            2.0,
        );
    }

    #[test]
    fn camera_is_zoomed_in_detects_any_zoom_past_fit() {
        let g = playing_game();
        let rect = (0.0, 0.0, 400.0, 600.0);
        let fit = Camera::fit(&g, rect);
        assert!(!fit.is_zoomed_in(), "full-island fit must not count as zoomed in");

        let mut zoomed_out = fit;
        zoomed_out.zoom(0.85, 200.0, 300.0);
        assert!(!zoomed_out.is_zoomed_in(), "zooming out past fit must not count as zoomed in");

        let mut tiny_in = fit;
        tiny_in.zoom(1.005, 200.0, 300.0);
        assert!(tiny_in.is_zoomed_in(), "even a 0.5% zoom-in past fit must count as zoomed in");

        let mut round_trip = fit;
        round_trip.zoom(1.1, 200.0, 300.0);
        assert!(round_trip.is_zoomed_in());
        round_trip.zoom(1.0 / 1.1, 200.0, 300.0);
        assert!(!round_trip.is_zoomed_in(), "returning to fit must clear zoomed-in state");

        let home = Camera::home(&g, Some(PlayerId(0)), rect);
        assert!(home.scale > fit.scale);
        assert!(home.is_zoomed_in(), "default home view zoomed past fit must count as zoomed in");

        let focus = Camera::focus(&g, TileId(0), rect);
        assert!(focus.is_zoomed_in(), "focused view must count as zoomed in");
    }

    #[test]
    fn activity_focus_prefers_kind_target_over_stale_focus() {
        let mut g = playing_game();
        let t0 = TileId(0);
        let t1 = g.board.tile(t0).neighbors[0];
        let uid = UnitId(305);
        g.units.push(kings_cove_engine::Unit::new(uid, PlayerId(1), UnitKind::Knight, t1));
        let act = TurnActivity {
            seat: PlayerId(1),
            seq: 5,
            focus: Some(t0),
            kind: ActivityKind::Unit(uid),
        };
        assert_eq!(activity_focus_tile(&g, &act), Some(t1));
    }

    #[test]
    fn resolve_tap_hits_castle_sprite_hex_corners_and_stacked_unit_heads() {
        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let castle_v = g.board.tile(center).vertices[0];
        g.buildings[castle_v.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));

        // 2 Knights stacked on `center` adjacent to the Castle.
        let k1 = UnitId(1);
        let k2 = UnitId(2);
        let mut u1 = Unit::new(k1, PlayerId(0), UnitKind::Knight, center);
        let mut u2 = Unit::new(k2, PlayerId(0), UnitKind::Knight, center);
        u1.ap = 1;
        u2.ap = 1;
        g.units.push(u1);
        g.units.push(u2);

        // Clicking the Castle's upper battlements / side tower inspects the Castle
        // rather than missing it or letting stacked units on `center` steal the click.
        let (vx, vy) = vertex_pos(&g, castle_v);
        match resolve_tap(&g, PlayerId(0), Mode::Idle, (vx, vy - 0.34 * S)) {
            Tap::Inspect(Some(Inspect::Vertex(v))) => assert_eq!(v, castle_v),
            other => panic!("expected Castle upper roof click to inspect Castle, got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Idle, (vx + 0.32 * S, vy - 0.08 * S)) {
            Tap::Inspect(Some(Inspect::Vertex(v))) => assert_eq!(v, castle_v),
            other => panic!("expected Castle side tower click to inspect Castle, got {other:?}"),
        }

        // Tapping a same-type stack (`k1`, `k2`) cycles: All -> k1 -> k2 -> Tile/Building -> All.
        let p2 = unit_pos(&g, k2).unwrap();
        match resolve_tap(&g, PlayerId(0), Mode::TileUnits(center, None), (p2.0, p2.1 - 0.28 * S)) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, k1),
            other => panic!("expected 2nd tap on 2-Knight tile to cycle to k1, got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Unit(k1), (p2.0, p2.1 - 0.28 * S)) {
            Tap::Select(Mode::Unit(id)) => assert_eq!(id, k2),
            other => panic!("expected 3rd tap on 2-Knight tile to cycle to k2, got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Unit(k2), (p2.0, p2.1 - 0.28 * S)) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, center),
            other => panic!("expected 4th tap on 2-Knight tile to inspect tile/building, got {other:?}"),
        }
        match resolve_tap(&g, PlayerId(0), Mode::Idle, (p2.0, p2.1 - 0.28 * S)) {
            Tap::Select(Mode::TileUnits(t, None)) => assert_eq!(t, center),
            other => panic!("expected 5th tap on 2-Knight tile to wrap back to All, got {other:?}"),
        }

        // Clicking deep into a hex corner of a reachable neighbor moves there (no dead zone).
        let nb = g.board.tile(center).neighbors[0];
        let nc = tile_pos(&g, nb);
        match resolve_tap(&g, PlayerId(0), Mode::Unit(k1), (nc.0, nc.1 - 0.91 * S)) {
            Tap::Act(Action::MoveUnit { unit, to }, Mode::Idle) => {
                assert_eq!(unit, k1);
                assert_eq!(to, nb);
            }
            other => panic!("expected hex corner click inside reachable tile to move there, got {other:?}"),
        }

        // Clicking inside a non-reachable tile south of `nb` must NOT bleed into `nb`.
        let south_far = g
            .board
            .tile(nb)
            .neighbors
            .iter()
            .copied()
            .find(|&t| t != center && !g.board.tile(center).neighbors.contains(&t) && tile_pos(&g, t).1 > nc.1)
            .expect("expected a distance-2 tile south of nb");
        let sc = tile_pos(&g, south_far);
        // Point inside `south_far`, near the edge it shares with `nb`.
        let near_shared_edge = lerp(sc, nc, 0.42);
        assert_eq!(tile_under(&g, near_shared_edge), Some(south_far));
        match resolve_tap(&g, PlayerId(0), Mode::Unit(k1), near_shared_edge) {
            Tap::Inspect(Some(Inspect::Tile(t))) => assert_eq!(t, south_far),
            other => panic!("expected click inside non-reachable south tile not to trigger nb, got {other:?}"),
        }
    }

    #[test]
    fn finished_road_build_anim_stays_drawn_until_anims_clear() {
        let mut g = playing_game();
        let edge = EdgeId(0);
        let from_vertex = g.board.edge(edge).vertices[0];
        g.roads[edge.index()] = Some(kings_cove_engine::Road { owner: PlayerId(0), hp: balance::ROAD_HP });

        let cam = Camera::fit(&g, (0.0, 0.0, 400.0, 800.0));
        let start = 1000.0;
        let anims = vec![
            Anim {
                start,
                dur: ROAD_BUILD_MS,
                kind: AnimKind::RoadBuild { edge, from_vertex, color: palette::player_in(&g, PlayerId(0)) },
            },
            // Another longer animation keeps `app.anims` alive after `RoadBuild` ends.
            Anim { start, dur: 2000.0, kind: AnimKind::Float { at: (0.0, 0.0), color: palette::GOLD, label: "+1".into() } },
        ];
        // `draw_ground` skips `edge` while `RoadBuild` is still in `anims`.
        assert_eq!(road_build_edges(&anims), vec![edge]);

        // Once `RoadBuild` has finished (`now >= start + ROAD_BUILD_MS`), `draw_ground_highlights`
        // must still render the completed road so it never vanishes before `anims` clears.
        let now_after = start + ROAD_BUILD_MS + 100.0;
        let scene_with = Scene { anims: &anims, now: now_after, ..Scene::bare(&g, PlayerId(0), cam, (400.0, 800.0)) };
        let scene_without = Scene { anims: &[], now: now_after, ..Scene::bare(&g, PlayerId(0), cam, (400.0, 800.0)) };
        let with_ops = draw_ground_highlights(Painter::new(), &scene_with, 1.0 / cam.scale).finish().ops.len();
        let without_ops = draw_ground_highlights(Painter::new(), &scene_without, 1.0 / cam.scale).finish().ops.len();
        assert!(
            with_ops > without_ops,
            "expected finished RoadBuild to still draw road in ground highlights ({with_ops} vs {without_ops})"
        );
    }

    #[test]
    fn end_of_round_anims_omit_floating_text_badges() {
        let g = playing_game();
        let tile = TileId(0);
        let events = [
            Event::ItemAppeared { tile },
            Event::ItemVanished { tile },
            Event::RobberSpawned { robber: kings_cove_engine::RobberId(1), tile },
            Event::BlockadeEnded { player: PlayerId(0), unit: UnitId(1), tile },
        ];
        for ev in &events {
            let anims = anims_for(&g, ev, 100.0);
            assert!(!anims.is_empty(), "expected visual animation for {ev:?}");
            assert!(
                anims.iter().all(|a| !matches!(a.kind, AnimKind::Float { .. })),
                "expected no floating text badge for {ev:?}, got {anims:?}"
            );
        }
    }

    #[test]
    fn activity_focus_ignores_idle_kind() {
        let g = playing_game();
        let act = TurnActivity { seat: PlayerId(1), seq: 3, focus: Some(TileId(0)), kind: ActivityKind::Idle };
        assert_eq!(activity_focus_tile(&g, &act), None);
        assert_eq!(activity_world_pos(&g, &act), None);
    }

    #[test]
    fn action_highlights_cover_moves_attacks_spells_repairs_and_construction() {
        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nbs = g.board.tile(center).neighbors.clone();
        let uid = UnitId(1);
        let mut u = Unit::new(uid, PlayerId(0), UnitKind::Knight, center);
        u.ap = 1;
        u.action_ready = true;
        g.units.push(u);

        // Place an enemy knight on nbs[0] so `Mode::Unit` has BOTH gold moves and red attacks.
        let enemy_tile = nbs[0];
        let mut enemy = Unit::new(UnitId(2), PlayerId(1), UnitKind::Knight, enemy_tile);
        enemy.ap = 1;
        g.units.push(enemy);

        // Single unit: reachable moves -> Gold, enemy unit -> Red, selected tile stays bright.
        let opts = options(&g, PlayerId(0), Mode::Unit(uid));
        let ah = action_highlights(&g, Mode::Unit(uid), &opts).expect("expected active unit highlights");
        assert!(ah.bright_tiles.contains(&center), "origin tile stays bright");
        assert!(
            ah.tile_outlines.iter().any(|h| h.tile == enemy_tile && h.kind == OptKind::Attack),
            "attackable tile gets Red OptKind::Attack"
        );
        assert!(
            ah.tile_outlines.iter().any(|h| h.tile == nbs[1] && h.kind == OptKind::Move),
            "reachable move tile gets Gold OptKind::Move"
        );
        assert!(
            !ah.tile_outlines.iter().any(|h| h.tile == center),
            "origin tile is not outlined as a move target"
        );

        // Warded reachable tile stays bright and gets Red (`OptKind::Attack`) instead of Gold.
        let warded_nb = nbs[2];
        let mut g_ward = g.clone();
        g_ward.enchantments.push(Enchantment {
            spell: Spell::Ward,
            caster: PlayerId(1),
            tile: warded_nb,
            last_round: g_ward.round + 2,
        });
        let ward_opts = options(&g_ward, PlayerId(0), Mode::Unit(uid));
        let ward_ah = action_highlights(&g_ward, Mode::Unit(uid), &ward_opts).unwrap();
        assert!(ward_ah.bright_tiles.contains(&warded_nb));
        assert!(
            ward_ah.tile_outlines.iter().any(|h| h.tile == warded_nb && h.kind == OptKind::Attack),
            "warded move tile gets Red warning outline"
        );

        // Unit with 0 AP but adjacent enemy still highlights attack target in Red (no move targets).
        let mut g_no_mp = g.clone();
        g_no_mp.units[0].ap = 0;
        let no_mp_opts = options(&g_no_mp, PlayerId(0), Mode::Unit(uid));
        let no_mp_ah = action_highlights(&g_no_mp, Mode::Unit(uid), &no_mp_opts)
            .expect("0-AP unit with an attack target must still highlight");
        assert_eq!(
            no_mp_ah.tile_outlines,
            vec![TileHighlight { tile: enemy_tile, kind: OptKind::Attack, confirming: false }]
        );
        assert!(no_mp_ah.bright_tiles.contains(&center));
        assert!(no_mp_ah.bright_tiles.contains(&enemy_tile));

        // Unit with 0 AP and already attacked (no opts at all) returns `None` (no darkening).
        g_no_mp.units[0].attacked_this_turn = true;
        let empty_opts = options(&g_no_mp, PlayerId(0), Mode::Unit(uid));
        assert_eq!(action_highlights(&g_no_mp, Mode::Unit(uid), &empty_opts), None);

        // Mage casting spells (`Mode::MageSpell`) uses Purple (`OptKind::Spell`) for ALL spells
        // and keeps the casting mage's tile bright.
        let mut g_mage = playing_game();
        g_mage.players[0].resources.mana = 20;
        let mage_id = UnitId(10);
        let mut mage = Unit::new(mage_id, PlayerId(0), UnitKind::Mage, center);
        mage.ap = 1;
        mage.action_ready = true;
        mage.level = 3;
        mage.mage_branch = Some(kings_cove_engine::MageBranch::Battlemage);
        g_mage.units.push(mage);
        g_mage.units.push(Unit::new(UnitId(11), PlayerId(1), UnitKind::Knight, enemy_tile));

        for spell in [Spell::HexWard, Spell::Bounty, Spell::Bolt, Spell::Shatter] {
            let spell_opts = options(&g_mage, PlayerId(0), Mode::MageSpell(mage_id, spell));
            assert!(!spell_opts.is_empty(), "expected targets for {spell:?}");
            assert!(
                spell_opts.iter().all(|o| o.kind == OptKind::Spell),
                "all mage spell targets for {spell:?} must use OptKind::Spell (purple)"
            );
            let spell_ah = action_highlights(&g_mage, Mode::MageSpell(mage_id, spell), &spell_opts)
                .expect("expected spell highlights");
            assert!(spell_ah.bright_tiles.contains(&center), "caster tile stays bright for {spell:?}");
            assert!(
                spell_ah.tile_outlines.iter().all(|h| h.kind == OptKind::Spell),
                "tile outlines for {spell:?} must be purple"
            );
        }

        // Global spell (`Mode::Cast`) also uses Purple (`OptKind::Spell`) and keeps picked first tile bright.
        let mut g_lure = playing_game();
        g_lure.players[0].resources.mana = 20;
        let robber_tile = nbs[3];
        g_lure.robbers.push(kings_cove_engine::Robber {
            id: kings_cove_engine::RobberId(1),
            kind: kings_cove_engine::RobberKind::Bandit,
            tile: robber_tile,
            hp: 3,
            frozen_through_round: 0,
            ability_ready_round: 0,
        });
        let lure1_opts = options(&g_lure, PlayerId(0), Mode::Cast(Spell::Lure, None));
        assert!(!lure1_opts.is_empty());
        assert!(lure1_opts.iter().all(|o| o.kind == OptKind::Spell));
        let lure2_opts = options(&g_lure, PlayerId(0), Mode::Cast(Spell::Lure, Some(robber_tile)));
        let lure2_ah = action_highlights(&g_lure, Mode::Cast(Spell::Lure, Some(robber_tile)), &lure2_opts)
            .expect("expected Lure step-2 highlights");
        assert!(lure2_ah.bright_tiles.contains(&robber_tile), "first-picked Lure tile stays bright");
        assert!(lure2_ah.tile_outlines.iter().all(|h| h.kind == OptKind::Spell));

        // Road placement (`Mode::Road`) highlights edges in Gold and keeps touching tiles bright.
        let mut g_road = playing_game();
        let town_v = g_road.board.tile(center).vertices[0];
        g_road.buildings[town_v.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
        g_road.players[0].resources.wood = 5;
        g_road.players[0].resources.stone = 5;
        let road_opts = options(&g_road, PlayerId(0), Mode::Road);
        assert!(!road_opts.is_empty());
        let road_ah = action_highlights(&g_road, Mode::Road, &road_opts).expect("expected road highlights");
        assert!(!road_ah.edge_outlines.is_empty());
        assert!(road_ah.edge_outlines.iter().all(|h| h.kind == OptKind::Move));
        for eh in &road_ah.edge_outlines {
            for &t in &g_road.board.edges[eh.edge.index()].tiles {
                assert!(road_ah.bright_tiles.contains(&t), "tile touching legal road edge stays bright");
            }
        }

        // Idle with empty opts never activates darkening.
        assert_eq!(action_highlights(&g, Mode::Idle, &[]), None);
    }

    #[test]
    fn action_overlay_draws_zero_tint_color_coded_outlines_glow_and_darkening() {
        use nsh_core::{
            Color,
            canvas::{CanvasOp, Paint, PathOp},
        };

        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nbs = g.board.tile(center).neighbors.clone();
        g.board.tiles[nbs[0].index()].resource = Resource::Food;
        g.board.tiles[nbs[1].index()].resource = Resource::Iron;
        g.players[0].resources.mana = 20;

        // 1. Unit mode with BOTH gold move tiles and a red attackable tile (enemy knight).
        let uid = UnitId(1);
        let mut u = Unit::new(uid, PlayerId(0), UnitKind::Knight, center);
        u.ap = 1;
        u.action_ready = true;
        g.units.push(u);
        let enemy_tile = nbs[0];
        g.units.push(Unit::new(UnitId(2), PlayerId(1), UnitKind::Knight, enemy_tile));

        let cam = Camera::fit(&g, (0.0, 0.0, 900.0, 900.0));
        let px1 = 1.0 / cam.scale;
        let opts = options(&g, PlayerId(0), Mode::Unit(uid));
        let targets = action_highlights(&g, Mode::Unit(uid), &opts).unwrap();
        let ah = ActionHighlight { targets: targets.clone(), strength: 1.0 };

        let scene_unit = Scene {
            mode: Mode::Unit(uid),
            action_highlight: Some(&ah),
            ..Scene::bare(&g, PlayerId(0), cam, (900.0, 900.0))
        };
        let overlay_ops = draw_action_overlay(Painter::new(), &scene_unit, px1).finish().ops;

        let mut fill_colors: Vec<Color> = Vec::new();
        let mut dark_hex_subpaths = 0usize;
        let mut current_fill: Option<Color> = None;
        let mut current_stroke: Option<Color> = None;
        let mut current_lw: f32 = 0.0;
        let mut path_subpaths = 0usize;
        let mut gold_outline_strokes = 0usize;
        let mut red_outline_strokes = 0usize;
        let mut glow_shadows = 0usize;
        let mut shadow_cleared = 0usize;

        let dark_color: Color = hexa(0x000000, ACTION_NON_TARGET_DIM_ALPHA).into();
        let gold_style = action_style(OptKind::Move);
        let red_style = action_style(OptKind::Attack);
        let gold_glow: Color = hexa(gold_style.glow, 0.62).into();
        let red_glow: Color = hexa(red_style.glow, 0.62).into();
        let clear_shadow: Color = hexa(0x000000, 0.0).into();
        let gold_color: Color = hexa(gold_style.outline, 1.0).into();
        let red_color: Color = hexa(red_style.outline, 1.0).into();
        let expected_lw = (ACTION_OUTLINE_WIDTH_PX * px1).min(0.20 * S);

        for op in &overlay_ops {
            match op {
                CanvasOp::BeginPath => path_subpaths = 0,
                CanvasOp::Path(PathOp::MoveTo(_, _)) => path_subpaths += 1,
                CanvasOp::FillStyle(Paint::Color(c)) => current_fill = Some(*c),
                CanvasOp::StrokeStyle(Paint::Color(c)) => current_stroke = Some(*c),
                CanvasOp::LineWidth(nsh_core::canvas::Num::Const(w)) => current_lw = *w,
                CanvasOp::ShadowColor(c) => {
                    if *c == gold_glow || *c == red_glow {
                        glow_shadows += 1;
                    } else if *c == clear_shadow {
                        shadow_cleared += 1;
                    }
                }
                CanvasOp::Fill(_, _) => {
                    if let Some(c) = current_fill {
                        fill_colors.push(c);
                        if c == dark_color {
                            dark_hex_subpaths += path_subpaths;
                        }
                    }
                }
                CanvasOp::Stroke(_) => {
                    if let Some(c) = current_stroke
                        && (current_lw - expected_lw).abs() < 1e-3
                    {
                        if c == gold_color {
                            gold_outline_strokes += 1;
                        } else if c == red_color {
                            red_outline_strokes += 1;
                        }
                    }
                }
                _ => {}
            }
        }

        // Only a single neutral-black ~30% overlay fill exists — ZERO yellow or red surface tint!
        let expected_dark_tiles = g.board.tiles.len() - targets.bright_tiles.len();
        assert_eq!(fill_colors, vec![dark_color]);
        assert_eq!(dark_hex_subpaths, expected_dark_tiles);

        let expected_gold = targets.tile_outlines.iter().filter(|h| h.kind == OptKind::Move).count();
        let expected_red = targets.tile_outlines.iter().filter(|h| h.kind == OptKind::Attack).count();
        assert!(expected_gold > 0 && expected_red > 0);
        assert_eq!(gold_outline_strokes, expected_gold);
        assert_eq!(red_outline_strokes, expected_red);
        assert_eq!(glow_shadows, 2, "expected outer glow shadow passes for both gold moves and red attacks");
        assert_eq!(shadow_cleared, 2, "expected each glow shadow pass to be reset");

        // 2. Mage casting spell (`Mode::MageSpell`) renders purple outlines with zero surface tint
        //    and darkens non-target tiles.
        let mut g_mage = playing_game();
        g_mage.players[0].resources.mana = 20;
        let mage_id = UnitId(5);
        let mut mage = Unit::new(mage_id, PlayerId(0), UnitKind::Mage, center);
        mage.ap = 1;
        mage.action_ready = true;
        g_mage.units.push(mage);
        let spell_opts = options(&g_mage, PlayerId(0), Mode::MageSpell(mage_id, Spell::Bounty));
        let spell_targets = action_highlights(&g_mage, Mode::MageSpell(mage_id, Spell::Bounty), &spell_opts).unwrap();
        let spell_ah = ActionHighlight { targets: spell_targets.clone(), strength: 1.0 };
        let scene_spell = Scene {
            mode: Mode::MageSpell(mage_id, Spell::Bounty),
            action_highlight: Some(&spell_ah),
            ..Scene::bare(&g_mage, PlayerId(0), cam, (900.0, 900.0))
        };
        let spell_ops = draw_action_overlay(Painter::new(), &scene_spell, px1).finish().ops;
        let purple_style = action_style(OptKind::Spell);
        let purple_color: Color = hexa(purple_style.outline, 1.0).into();
        let purple_glow: Color = hexa(purple_style.glow, 0.62).into();
        let mut spell_fills: Vec<Color> = Vec::new();
        let mut purple_strokes = 0usize;
        let mut saw_purple_glow = false;
        current_fill = None;
        current_stroke = None;
        current_lw = 0.0;
        for op in &spell_ops {
            match op {
                CanvasOp::FillStyle(Paint::Color(c)) => current_fill = Some(*c),
                CanvasOp::StrokeStyle(Paint::Color(c)) => current_stroke = Some(*c),
                CanvasOp::LineWidth(nsh_core::canvas::Num::Const(w)) => current_lw = *w,
                CanvasOp::ShadowColor(c) if *c == purple_glow => saw_purple_glow = true,
                CanvasOp::Fill(_, _) => {
                    if let Some(c) = current_fill {
                        spell_fills.push(c);
                    }
                }
                CanvasOp::Stroke(_) => {
                    if current_stroke == Some(purple_color) && (current_lw - expected_lw).abs() < 1e-3 {
                        purple_strokes += 1;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(spell_fills, vec![dark_color], "mage spell must only fill dark overlay (zero purple/yellow tint)");
        assert_eq!(purple_strokes, spell_targets.tile_outlines.len());
        assert!(saw_purple_glow, "expected purple outer glow for mage spell");

        // 3. `draw_ground_highlights` must NOT draw any legacy translucent tile fill in any mode.
        let legacy_gold_fill: Color = hexa(palette::GOLD, 0.26).into();
        let legacy_red_fill: Color = hexa(palette::DANGER, 0.26).into();
        for scene in [&scene_unit, &scene_spell] {
            let ground_hl_ops = draw_ground_highlights(Painter::new(), scene, px1).finish().ops;
            let has_legacy_fill = ground_hl_ops.iter().any(|op| {
                matches!(op, CanvasOp::FillStyle(Paint::Color(c)) if *c == legacy_gold_fill || *c == legacy_red_fill)
            });
            assert!(!has_legacy_fill, "legacy translucent tile fill must not be drawn");
        }

        // 4. Deselecting restores exact normal board appearance (0 overlay ops).
        let scene_idle = Scene::bare(&g, PlayerId(0), cam, (900.0, 900.0));
        let idle_overlay_ops = draw_action_overlay(Painter::new(), &scene_idle, px1).finish().ops;
        assert!(idle_overlay_ops.is_empty(), "idle board must have zero action overlay ops");
    }

    #[test]
    fn action_highlight_anim_transitions_150ms_enter_exit_and_restores_cleanly() {
        let mut anim = ActionHighlightAnim::default();
        let targets_a = ActionHighlights {
            bright_tiles: vec![TileId(0), TileId(1)],
            tile_outlines: vec![TileHighlight { tile: TileId(1), kind: OptKind::Move, confirming: false }],
            edge_outlines: Vec::new(),
            vertex_outlines: Vec::new(),
        };
        let targets_b = ActionHighlights {
            bright_tiles: vec![TileId(2), TileId(3)],
            tile_outlines: vec![TileHighlight { tile: TileId(3), kind: OptKind::Spell, confirming: false }],
            edge_outlines: Vec::new(),
            vertex_outlines: Vec::new(),
        };

        // Enter action mode at t = 1000ms -> 150ms fade in.
        assert!(anim.set_target(Some(targets_a.clone()), 1000.0));
        assert!(anim.is_animating(1000.0));
        assert!(anim.sample(1000.0).is_none());
        let mid = anim.sample(1075.0).expect("expected mid-enter strength");
        assert!(mid.strength > 0.5 && mid.strength < 1.0, "expected eased mid strength, got {}", mid.strength);
        let full = anim.sample(1150.0).expect("expected full strength at 150ms");
        assert!((full.strength - 1.0).abs() < 1e-5);
        assert!(!anim.is_animating(1150.0));

        // Switching directly to another action (e.g. unit -> mage spell) updates targets without blinking.
        assert!(!anim.set_target(Some(targets_b.clone()), 1200.0));
        let switched = anim.sample(1200.0).expect("expected steady strength on mode switch");
        assert_eq!(switched.targets, targets_b);
        assert!((switched.strength - 1.0).abs() < 1e-5);

        // Exiting at t = 2000ms starts a 150ms fade-out and restores `None` cleanly at 2150ms.
        assert!(anim.set_target(None, 2000.0));
        let exit_mid = anim.sample(2075.0).expect("expected mid-exit fade");
        assert_eq!(exit_mid.targets, targets_b);
        assert!(exit_mid.strength > 0.0 && exit_mid.strength < 0.5, "got {}", exit_mid.strength);
        assert!(anim.sample(2150.0).is_none(), "expected normal board restored after 150ms exit");
        assert!(!anim.is_animating(2150.0));

        // Rapid mid-transition reversal fades cleanly from current progress without snapping.
        assert!(anim.set_target(Some(targets_a), 3000.0));
        let cur = anim.strength_at(3050.0);
        assert!(cur > 0.0 && cur < 1.0);
        assert!(anim.set_target(None, 3050.0));
        assert!((anim.strength_at(3050.0) - cur).abs() < 1e-4);
        assert!(anim.sample(3200.0).is_none());
    }

    #[test]
    fn movement_badge_shows_boot_when_idle_and_boot_with_number_when_selected() {
        use nsh_core::{
            Color,
            canvas::{CanvasOp, Num, Paint, PathOp},
        };

        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let nbs = g.board.tile(center).neighbors.clone();
        let u1 = UnitId(1);
        let u2 = UnitId(2);
        let u3_zero = UnitId(3);
        let u4_block = UnitId(4);
        let u5_enemy = UnitId(5);
        let mut k1 = Unit::new(u1, PlayerId(0), UnitKind::Knight, center);
        k1.ap = 2;
        k1.action_ready = true;
        let mut k2 = Unit::new(u2, PlayerId(0), UnitKind::Knight, nbs[0]);
        k2.ap = 2;
        k2.action_ready = true;
        let mut k3 = Unit::new(u3_zero, PlayerId(0), UnitKind::Knight, nbs[1]);
        k3.ap = 0;
        k3.action_ready = false;
        let mut k4 = Unit::new(u4_block, PlayerId(0), UnitKind::Knight, nbs[2]);
        k4.ap = 2;
        k4.action_ready = false;
        k4.blockade = Some(Blockade::Holding);
        let mut k5 = Unit::new(u5_enemy, PlayerId(1), UnitKind::Knight, nbs[3]);
        k5.ap = 2;
        g.units.extend([k1, k2, k3, k4, k5]);

        let cam = Camera::fit(&g, (0.0, 0.0, 900.0, 900.0));
        let bg_color: Color = hex(art::MOVEMENT_BADGE_BG).into();
        let gold_color: Color = hex(art::MOVEMENT_BADGE_GOLD).into();
        let action_color: Color = hex(0xf97316).into();

        let inspect_ops = |ops: &[CanvasOp]| {
            let mut cur_fill: Option<Color> = None;
            let mut cur_stroke: Option<Color> = None;
            let mut cur_font_weight: u16 = 400;
            let mut last_round_rect: Option<(f32, f32, f32, f32)> = None;
            let mut last_arc_y: Option<f32> = None;
            let mut badge_rects: Vec<(f32, f32, f32, f32)> = Vec::new();
            let mut badge_strokes: Vec<Color> = Vec::new();
            let mut texts: Vec<(String, Option<Color>, u16)> = Vec::new();
            let mut gold_dot_above_unit = 0usize;
            let mut action_diamonds = 0usize;

            let (u1_pos, _) = unit_slot(&g, u1).unwrap();
            let (u2_pos, _) = unit_slot(&g, u2).unwrap();
            let ur = 0.285 * S;

            for op in ops {
                match op {
                    CanvasOp::BeginPath => {
                        last_round_rect = None;
                        last_arc_y = None;
                    }
                    CanvasOp::Path(PathOp::RoundRect(
                        [Num::Const(x), Num::Const(y), Num::Const(w), Num::Const(h)],
                        _,
                    )) => {
                        last_round_rect = Some((*x, *y, *w, *h));
                    }
                    CanvasOp::Path(PathOp::Arc { y: Num::Const(cy), .. }) => {
                        last_arc_y = Some(*cy);
                    }
                    CanvasOp::Font(f) => cur_font_weight = f.weight,
                    CanvasOp::FillStyle(Paint::Color(c)) => cur_fill = Some(*c),
                    CanvasOp::StrokeStyle(Paint::Color(c)) => cur_stroke = Some(*c),
                    CanvasOp::Fill(_, _) => {
                        if cur_fill == Some(bg_color)
                            && let Some(rr) = last_round_rect
                        {
                            badge_rects.push(rr);
                        }
                        if cur_fill == Some(action_color) {
                            action_diamonds += 1;
                        }
                        if cur_fill == Some(gold_color)
                            && let Some(ay) = last_arc_y
                            && ((ay - (u1_pos.1 - 1.32 * ur)).abs() < 1.0
                                || (ay - (u2_pos.1 - 1.32 * ur)).abs() < 1.0)
                        {
                            gold_dot_above_unit += 1;
                        }
                    }
                    CanvasOp::Stroke(_) => {
                        if last_round_rect.is_some()
                            && let Some(c) = cur_stroke
                            && (c == gold_color || c == hex(art::MOVEMENT_BADGE_ZERO).into())
                        {
                            badge_strokes.push(c);
                        }
                    }
                    CanvasOp::FillText { text, .. } => {
                        texts.push((text.to_string(), cur_fill, cur_font_weight));
                    }
                    _ => {}
                }
            }
            (badge_rects, badge_strokes, texts, gold_dot_above_unit, action_diamonds)
        };

        let (u1_pos, scale) = unit_slot(&g, u1).unwrap();
        let ur = 0.285 * scale * S;

        // 1. Idle (no unit selected): only friendly movable units (`u1`, `u2`) get the compact
        // square boot-only badge (no MP number text). 0-MP, blockading, and enemy units get none.
        let idle_ops = draw_pieces(&Scene::bare(&g, PlayerId(0), cam, (900.0, 900.0))).finish().ops;
        let (idle_badges, idle_strokes, idle_texts, idle_dots, idle_actions) = inspect_ops(&idle_ops);
        assert_eq!(idle_badges.len(), 2, "only the 2 friendly units with available MP should show boot badges");
        assert_eq!(idle_strokes, vec![gold_color, gold_color]);
        for &(bx, by, bw, bh) in &idle_badges {
            assert!((bw - bh).abs() < 1e-3, "unselected boot badge should be compact/square (w={bw}, h={bh})");
            let _ = (bx, by);
        }
        assert!(
            !idle_texts.iter().any(|(_, c, _)| *c == Some(gold_color)),
            "unselected boot badges must not show MP numbers, got {idle_texts:?}"
        );
        assert_eq!(idle_dots, 0, "legacy yellow movement-point dots must be removed");
        assert_eq!(idle_actions, 2, "existing action-ready diamonds must be preserved");

        // Verify `u1`'s unselected boot badge sits at `movement_boot_pos` and clears the HP bar.
        let expected_boot = movement_boot_pos(u1_pos, ur);
        let u1_idle = idle_badges
            .iter()
            .copied()
            .find(|(bx, by, bw, bh)| {
                ((bx + bw * 0.5) - expected_boot.0).abs() < 1e-3 && ((by + bh * 0.5) - expected_boot.1).abs() < 1e-3
            })
            .expect("expected u1 boot badge at movement_boot_pos");
        let hp_bar_right = u1_pos.0 + 0.17 * scale * S;
        assert!(u1_idle.0 > hp_bar_right, "unselected boot badge must not overlap unit HP bar");

        // Off-turn (Player 1's turn): no friendly boot badges shown for Player 0.
        let mut g_off = g.clone();
        g_off.current = PlayerId(1);
        let off_ops = draw_pieces(&Scene::bare(&g_off, PlayerId(0), cam, (900.0, 900.0))).finish().ops;
        let (off_badges, _, _, _, _) = inspect_ops(&off_ops);
        assert!(off_badges.is_empty(), "off-turn units must not show boot badges");

        // 2. Unit `u1` selected: `u1` expands to the full boot+number badge (`w > h`) while
        // unselected `u2` keeps its compact square boot-only badge.
        let sel_scene = Scene { mode: Mode::Unit(u1), ..Scene::bare(&g, PlayerId(0), cam, (900.0, 900.0)) };
        let sel_ops = draw_pieces(&sel_scene).finish().ops;
        let (badges, strokes, texts, dots, _) = inspect_ops(&sel_ops);
        assert_eq!(dots, 0, "legacy yellow movement-point dots must be removed even when selected");
        assert_eq!(badges.len(), 2, "expected 1 unselected boot badge + 1 selected boot+number badge");
        assert_eq!(strokes, vec![gold_color, gold_color]);
        let wide_badges: Vec<_> = badges.iter().copied().filter(|(_, _, bw, bh)| *bw > *bh + 1e-3).collect();
        let square_badges: Vec<_> = badges.iter().copied().filter(|(_, _, bw, bh)| (*bw - *bh).abs() < 1e-3).collect();
        assert_eq!(wide_badges.len(), 1, "only selected u1 should show the expanded boot+number badge");
        assert_eq!(square_badges.len(), 1, "unselected u2 should remain a compact boot-only badge");
        assert_eq!(
            texts.iter().filter(|(t, c, w)| t == "2" && *c == Some(gold_color) && *w >= 700).count(),
            1,
            "expected exactly one bold gold '2' movement text for selected u1, got {texts:?}"
        );

        // Verify selected badge position slightly overlaps the bottom-right selection bracket and clears HP bar,
        // and its boot center matches the unselected boot center.
        let (bx, by, bw, bh) = wide_badges[0];
        let bcx = bx + bw * 0.5;
        let bcy = by + bh * 0.5;
        let expected_center = movement_badge_pos(u1_pos, ur);
        assert!((bcx - expected_center.0).abs() < 1e-3);
        assert!((bcy - expected_center.1).abs() < 1e-3);
        assert!(((bcx - 0.28 * ur) - expected_boot.0).abs() < 1e-3, "boot icon should stay anchored on select");

        let bracket_br_x = u1_pos.0 + 1.325 * ur;
        let bracket_br_y = u1_pos.1 + 1.325 * ur;
        assert!(bx < bracket_br_x && bx + bw > bracket_br_x, "badge should horizontally overlap bottom-right bracket");
        assert!(by < bracket_br_y && by + bh > bracket_br_y, "badge should vertically overlap bottom-right bracket");
        assert!(bx > hp_bar_right, "movement badge must not overlap unit HP bar");
    }

    #[test]
    fn movement_badge_updates_immediately_and_switches_to_muted_gray_at_zero() {
        use nsh_core::{
            Color,
            canvas::{CanvasOp, Num, Paint, PathOp},
        };

        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let uid = UnitId(1);
        let mut knight = Unit::new(uid, PlayerId(0), UnitKind::Knight, center);
        knight.ap = 2;
        knight.action_ready = true;
        g.units.push(knight);

        let cam = Camera::fit(&g, (0.0, 0.0, 900.0, 900.0));
        let bg_color: Color = hex(art::MOVEMENT_BADGE_BG).into();
        let gold_color: Color = hex(art::MOVEMENT_BADGE_GOLD).into();
        let muted_color: Color = hex(art::MOVEMENT_BADGE_ZERO).into();

        let sample_badge = |ap: u32| {
            let mut g_step = g.clone();
            g_step.units[0].ap = ap;
            let scene = Scene { mode: Mode::Unit(uid), ..Scene::bare(&g_step, PlayerId(0), cam, (900.0, 900.0)) };
            let ops = draw_pieces(&scene).finish().ops;

            let mut cur_fill: Option<Color> = None;
            let mut cur_stroke: Option<Color> = None;
            let mut in_badge = false;
            let mut badge_size: Option<(f32, f32)> = None;
            let mut border_color: Option<Color> = None;
            let mut boot_fill: Option<Color> = None;
            let mut text_entry: Option<(String, Option<Color>)> = None;
            let mut last_round_rect: Option<(f32, f32)> = None;
            let mut saw_quad_curve = false;

            for op in &ops {
                match op {
                    CanvasOp::BeginPath => {
                        last_round_rect = None;
                        saw_quad_curve = false;
                    }
                    CanvasOp::Path(PathOp::RoundRect([_, _, Num::Const(w), Num::Const(h)], _)) => {
                        last_round_rect = Some((*w, *h));
                    }
                    CanvasOp::Path(PathOp::QuadTo(_)) => {
                        saw_quad_curve = true;
                    }
                    CanvasOp::FillStyle(Paint::Color(c)) => cur_fill = Some(*c),
                    CanvasOp::StrokeStyle(Paint::Color(c)) => cur_stroke = Some(*c),
                    CanvasOp::Fill(_, _) => {
                        if cur_fill == Some(bg_color)
                            && let Some(sz) = last_round_rect
                        {
                            in_badge = true;
                            badge_size = Some(sz);
                        } else if in_badge && saw_quad_curve {
                            boot_fill = cur_fill;
                        }
                    }
                    CanvasOp::Stroke(_) => {
                        if in_badge && last_round_rect.is_some() {
                            border_color = cur_stroke;
                        }
                    }
                    CanvasOp::FillText { text, .. } if in_badge => {
                        text_entry = Some((text.to_string(), cur_fill));
                        in_badge = false;
                    }
                    _ => {}
                }
            }
            (badge_size, border_color, boot_fill, text_entry)
        };

        let (sz2, border2, boot2, txt2) = sample_badge(2);
        let (sz1, border1, boot1, txt1) = sample_badge(1);
        let (sz0, border0, boot0, txt0) = sample_badge(0);

        // Consistent dimensions across all MP values.
        assert!(sz2.is_some());
        assert_eq!(sz2, sz1, "badge dimensions must remain consistent when MP decreases");
        assert_eq!(sz2, sz0, "badge dimensions must remain consistent at 0 MP");

        // Active (> 0 MP) uses gold border, boot icon, and text, updating immediately from 2 -> 1.
        assert_eq!(border2, Some(gold_color));
        assert_eq!(boot2, Some(gold_color));
        assert_eq!(txt2, Some(("2".to_owned(), Some(gold_color))));

        assert_eq!(border1, Some(gold_color));
        assert_eq!(boot1, Some(gold_color));
        assert_eq!(txt1, Some(("1".to_owned(), Some(gold_color))));

        // Zero MP switches border, boot icon, and text to muted gray.
        assert_eq!(border0, Some(muted_color), "0 MP border must be muted gray");
        assert_eq!(boot0, Some(muted_color), "0 MP boot icon must be muted gray");
        assert_eq!(txt0, Some(("0".to_owned(), Some(muted_color))), "0 MP text must be muted gray");
    }

    #[test]
    fn movement_badge_scales_with_board_zoom() {
        use nsh_core::canvas::CanvasOp;

        let mut g = playing_game();
        let center = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
        let uid = UnitId(1);
        let mut knight = Unit::new(uid, PlayerId(0), UnitKind::Knight, center);
        knight.ap = 2;
        g.units.push(knight);

        let fit = Camera::fit(&g, (0.0, 0.0, 900.0, 900.0));
        let cam_1x = Camera { x: fit.x, y: fit.y, scale: 1.0, fit: fit.fit };
        let cam_2x = Camera { x: fit.x, y: fit.y, scale: 2.0, fit: fit.fit };
        let ops_1x = draw_pieces(&Scene { mode: Mode::Unit(uid), ..Scene::bare(&g, PlayerId(0), cam_1x, (900.0, 900.0)) })
            .finish()
            .ops;
        let ops_2x = draw_pieces(&Scene { mode: Mode::Unit(uid), ..Scene::bare(&g, PlayerId(0), cam_2x, (900.0, 900.0)) })
            .finish()
            .ops;

        let font_px = |ops: &[CanvasOp]| -> f32 {
            let mut last_size = 0.0f32;
            for op in ops {
                match op {
                    CanvasOp::Font(f) => last_size = f.size.0,
                    CanvasOp::FillText { text, .. } if text.as_ref() == "2" => return last_size,
                    _ => {}
                }
            }
            panic!("expected movement badge text '2'");
        };

        let f1 = font_px(&ops_1x);
        let f2 = font_px(&ops_2x);
        assert!((f2 - 2.0 * f1).abs() < 0.25, "expected badge font size to double at 2x zoom (1x={f1}, 2x={f2})");
    }

    #[test]
    fn tutorial_tooltip_avoids_covering_villager_and_rich_badge_around_chest() {
        let (mut g, scen) = kings_cove_engine::ScenarioState::start(kings_cove_engine::ScenarioId::Episode1, "Ty");
        let lm = scen.landmarks;
        // Move the player's Villager onto T0 (directly above-left of the T2 iron tile).
        let villager = g.units.iter_mut().find(|u| u.owner == PlayerId(0)).unwrap();
        villager.tile = lm.mill_tile;
        let rect = (0.0, 56.0, 820.0, 600.0);
        let cam = Camera::focus(&g, lm.mill_tile, rect);
        let placed = place_tutorial_tooltip(
            &g,
            PlayerId(0),
            cam,
            ScenarioHintTarget::Tile(lm.iron_tile),
            "Grab this chest before its timer runs out!",
            rect,
            false,
        )
        .expect("expected valid tooltip placement");
        let (vx, vy) = piece_pos(&g, lm.mill_tile);
        let (vsx, vsy) = (vx * cam.scale + cam.x, vy * cam.scale + cam.y);
        let (rx0, ry0, rx1, ry1) = (placed.box_x, placed.box_y, placed.box_x + placed.box_w, placed.box_y + placed.box_h);
        let overlaps = |ax0: f32, ay0: f32, ax1: f32, ay1: f32| rx0 < ax1 && rx1 > ax0 && ry0 < ay1 && ry1 > ay0;
        assert!(
            !overlaps(vsx - 28.0, vsy - 48.0, vsx + 28.0, vsy + 20.0),
            "tooltip ({rx0:.1}..{rx1:.1}, {ry0:.1}..{ry1:.1}) must not cover Villager on T0 ({vsx:.1}, {vsy:.1})"
        );
        // Also must not cover T4's 2× Rich Food badge directly south of T2.
        let (fx, fy) = tile_pos(&g, lm.south_food_tile);
        let (fsx, fsy) = (fx * cam.scale + cam.x, fy * cam.scale + cam.y);
        assert!(
            !overlaps(fsx - 20.0, fsy - 40.0, fsx + 20.0, fsy - 10.0),
            "tooltip ({rx0:.1}..{rx1:.1}, {ry0:.1}..{ry1:.1}) must not cover Rich Food 2× badge ({fsx:.1}, {fsy:.1})"
        );
    }

    #[test]
    fn scenario_focus_camera_semi_offsets_lumber_mill_so_tile_and_tooltip_stay_in_view() {
        let (g, scen) = kings_cove_engine::ScenarioState::start(kings_cove_engine::ScenarioId::Episode2, "Ty");
        let mill = scen.chapter_tiles[0];
        let rect = (0.0, 56.0, 820.0, 580.0);
        let cam = scenario_focus_camera(&g, mill, rect, true, true);
        let (wx, wy) = tile_pos(&g, mill);
        let sx = wx * cam.scale + cam.x;
        let sy = wy * cam.scale + cam.y;
        assert!((sx - 410.0).abs() < 1.0, "Lumber Mill should be horizontally centered, got sx={sx}");
        assert!(sy + S * PERSP_Y * 0.9 * cam.scale <= rect.1 + rect.3, "Lumber Mill must stay above bottom dock");

        let guide_clearance = tutorial_guide_clearance(true, true);
        let placed = place_tutorial_tooltip_with_clearance(
            &g,
            PlayerId(0),
            cam,
            ScenarioHintTarget::Tile(mill),
            "Move your Villager onto the Lumber Mill to claim it",
            rect,
            guide_clearance,
        )
        .expect("expected valid tooltip placement");
        assert!(!placed.below, "tooltip should sit cleanly above the semi-offset Lumber Mill: {placed:?}");
        assert!(
            placed.anchor_y - 54.0 >= rect.1 + guide_clearance - 2.0,
            "tooltip must sit cleanly below expanded guide card + checklist: anchor_y={}",
            placed.anchor_y
        );
    }

    #[test]
    fn chapter_1_repair_tooltip_never_covers_villager_or_outpost_on_desktop_or_phone() {
        let (g, scen) = kings_cove_engine::ScenarioState::start(kings_cove_engine::ScenarioId::Episode1, "Ty");
        let lm = scen.landmarks;
        let tip = "Tap your Villager, then tap this Outpost to repair it";
        let guide_clearance = tutorial_guide_clearance(true, true);

        for (label, rect) in [
            ("desktop_820", (0.0_f32, 56.0_f32, 820.0_f32, 620.0_f32)),
            ("phone_400", (0.0_f32, 56.0_f32, 400.0_f32, 620.0_f32)),
        ] {
            let cam = scenario_focus_camera(&g, lm.rich_wood_tile, rect, true, true);
            let placed = place_tutorial_tooltip_with_clearance(
                &g,
                PlayerId(0),
                cam,
                ScenarioHintTarget::Vertex(lm.player_town),
                tip,
                rect,
                guide_clearance,
            )
            .expect("expected valid tooltip placement");

            let (vx, vy) = piece_pos(&g, lm.rich_wood_tile);
            let (vsx, vsy) = (vx * cam.scale + cam.x, vy * cam.scale + cam.y);
            let (ox, oy) = vertex_pos(&g, lm.player_town);
            let (osx, osy) = (ox * cam.scale + cam.x, oy * cam.scale + cam.y);

            let (rx0, ry0, rx1, ry1) = (placed.box_x, placed.box_y, placed.box_x + placed.box_w, placed.box_y + placed.box_h);
            let overlaps = |ax0: f32, ay0: f32, ax1: f32, ay1: f32| rx0 < ax1 && rx1 > ax0 && ry0 < ay1 && ry1 > ay0;

            assert!(
                !overlaps(vsx - 28.0, vsy - 48.0, vsx + 28.0, vsy + 20.0),
                "[{label}] tooltip ({rx0:.1}..{rx1:.1}, {ry0:.1}..{ry1:.1}) must not cover Villager at ({vsx:.1}, {vsy:.1})"
            );
            assert!(
                !overlaps(osx - 18.0, osy - 20.0, osx + 18.0, osy + 18.0),
                "[{label}] tooltip ({rx0:.1}..{rx1:.1}, {ry0:.1}..{ry1:.1}) must not cover Outpost at ({osx:.1}, {osy:.1})"
            );
            assert!(
                ry0 >= rect.1 + guide_clearance - 1.0,
                "[{label}] tooltip top ({ry0:.1}) must clear expanded guide card ({:.1})",
                rect.1 + guide_clearance
            );
        }
    }

    #[test]
    fn draw_tutorial_highlight_balances_canvas_save_and_restore() {
        use nsh_core::canvas::CanvasOp;
        let (g, scen) = kings_cove_engine::ScenarioState::start(kings_cove_engine::ScenarioId::Episode1, "Astrid");
        let cam = Camera::fit(&g, (0.0, 0.0, 820.0, 820.0));
        let scene = Scene::bare(&g, PlayerId(0), cam, (820.0, 820.0));
        let lm = scen.landmarks;
        for target in [
            ScenarioHintTarget::Tile(lm.rich_wood_tile),
            ScenarioHintTarget::Vertex(lm.player_town),
            ScenarioHintTarget::Edge(EdgeId(0)),
        ] {
            let drawing = draw_tutorial_highlight(&scene, target, 1234.0).finish();
            let saves = drawing.ops.iter().filter(|op| matches!(op, CanvasOp::Save)).count();
            let restores = drawing.ops.iter().filter(|op| matches!(op, CanvasOp::Restore)).count();
            assert_eq!(saves, restores, "unbalanced save/restore for {target:?}: saves={saves}, restores={restores}");
            assert!(saves >= 1, "expected world transform save/restore pair");
        }
    }

    #[test]
    fn draw_pieces_with_build_drop_and_spells_balance_canvas_save_and_restore() {
        use kings_cove_engine::BuildingKind;
        use nsh_core::canvas::CanvasOp;
        let (g, scen) = kings_cove_engine::ScenarioState::start(kings_cove_engine::ScenarioId::Episode1, "Astrid");
        let cam = Camera::fit(&g, (0.0, 0.0, 820.0, 820.0));
        let lm = scen.landmarks;
        let v = lm.player_town;
        for kind in [BuildingKind::Outpost, BuildingKind::Town, BuildingKind::City] {
            let anim = Anim {
                start: 100.0,
                dur: 550.0,
                kind: AnimKind::BuildDrop { vertex: v, color: palette::player(PlayerId(0)), kind },
            };
            let mut scene = Scene::bare(&g, PlayerId(0), cam, (820.0, 820.0));
            scene.anims = std::slice::from_ref(&anim);
            scene.now = 250.0;
            let pieces = draw_pieces(&scene).finish();
            let saves = pieces.ops.iter().filter(|op| matches!(op, CanvasOp::Save)).count();
            let restores = pieces.ops.iter().filter(|op| matches!(op, CanvasOp::Restore)).count();
            assert_eq!(
                saves, restores,
                "unbalanced save/restore in draw_pieces during BuildDrop({kind:?}): saves={saves}, restores={restores}"
            );
            // Verify world transform was never prematurely popped (depth never drops below 0).
            let mut depth = 0_i32;
            for op in &pieces.ops {
                match op {
                    CanvasOp::Save => depth += 1,
                    CanvasOp::Restore => {
                        depth -= 1;
                        assert!(depth >= 0, "canvas restore underflow during BuildDrop({kind:?})");
                    }
                    _ => {}
                }
            }
        }
        let scene = Scene::bare(&g, PlayerId(0), cam, (820.0, 820.0));
        let spells = draw_spells(&scene).finish();
        let s_saves = spells.ops.iter().filter(|op| matches!(op, CanvasOp::Save)).count();
        let s_restores = spells.ops.iter().filter(|op| matches!(op, CanvasOp::Restore)).count();
        assert_eq!(s_saves, s_restores, "unbalanced save/restore in draw_spells");
    }

    #[test]
    fn spider_stone_giant_webs_and_tectonic_cracks_render_and_separate_tiles() {
        use kings_cove_engine::{EarthCrack, Robber, RobberKind, SpiderWeb, Unit};
        use nsh_core::canvas::CanvasOp;

        let mut g = playing_game();
        let center = TileId(9);
        let nbs = g.board.tile(center).neighbors.clone();
        let e0 = g.shared_edge(center, nbs[0]).unwrap();
        let e1 = g
            .board
            .vertex(g.board.edge(e0).vertices[0])
            .edges
            .iter()
            .copied()
            .find(|&e| e != e0 && g.board.edge(e).tiles.len() == 2)
            .unwrap();

        let ka = g.board.tile(center).edges.iter().position(|&e| e == e0).unwrap();
        let kb = g.board.tile(nbs[0]).edges.iter().position(|&e| e == e0).unwrap();
        let rim_mid = |pts: &[(f32, f32)]| {
            if pts.len() == 2 { lerp(pts[0], pts[1], 0.5) } else { pts[pts.len() / 2] }
        };
        let rim_gap = |game: &Game| {
            let la = tile_edge_rim(game, center, ka, S * 0.96);
            let lb = tile_edge_rim(game, nbs[0], kb, S * 0.96);
            dist(rim_mid(&la), rim_mid(&lb))
        };
        let base_gap = rim_gap(&g);
        let uncracked_before = tile_pos(&g, nbs[3]);

        // Add Spider, Stone Giant, Spider Web, cocooned Unit, and active EarthCrack.
        g.robbers.push(Robber::new(RobberId(10), RobberKind::Spider, nbs[1], 10));
        g.robbers.push(Robber::new(RobberId(11), RobberKind::StoneGiant, nbs[2], 10));
        g.spider_webs.push(SpiderWeb { tile: nbs[3], hp: 6, last_round: 5 });
        let mut trapped = Unit::new(UnitId(55), PlayerId(0), UnitKind::Knight, nbs[4]);
        trapped.webbed_turns = 2;
        g.units.push(trapped);
        g.earth_cracks.push(EarthCrack {
            id: 77,
            edges: vec![e0, e1],
            created_round: 1,
            total_rounds: 5,
            rounds_remaining: 5,
        });

        let split_gap_full = rim_gap(&g);
        assert!(
            split_gap_full > base_gap + 0.16 * S,
            "Cracked tile rims must visibly separate: base={base_gap:.2}, split={split_gap_full:.2}"
        );
        assert_eq!(
            tile_pos(&g, nbs[3]),
            uncracked_before,
            "Uncracked surrounding tiles must never shift apart or leak water"
        );

        // Multi-step move around a crack emits chained Slide legs that detour instead of crossing the crack.
        let detour = crack_respecting_tile_path(&g, center, nbs[0]);
        assert!(detour.len() >= 3, "Path across cracked edge must detour around crack: {detour:?}");
        for w in detour.windows(2) {
            assert!(!g.are_tiles_separated_by_crack(w[0], w[1]), "Detour leg must never cross a crack");
        }

        // Gradual per-turn healing narrows the separation monotonically.
        g.earth_cracks[0].rounds_remaining = 2;
        let split_gap_partial = rim_gap(&g);
        assert!(
            split_gap_partial > base_gap && split_gap_partial < split_gap_full,
            "Partially healed crack should sit strictly between full split and sealed"
        );

        // Verify draw_ground and draw_pieces render cleanly with balanced save/restore during EarthSplit anim.
        let cam = Camera::fit(&g, (0.0, 0.0, 820.0, 820.0));
        let anim = Anim {
            start: 100.0,
            dur: 760.0,
            kind: AnimKind::EarthSplit { crack_id: 77, edges: vec![e0, e1], from_open: 0.0, to_open: 1.0 },
        };
        let mut scene = Scene::bare(&g, PlayerId(0), cam, (820.0, 820.0));
        scene.anims = std::slice::from_ref(&anim);
        scene.now = 450.0;
        with_crack_anims(scene.anims, scene.now, || {
            let ground = draw_ground(&scene, &[], &[]).finish();
            let g_saves = ground.ops.iter().filter(|op| matches!(op, CanvasOp::Save)).count();
            let g_restores = ground.ops.iter().filter(|op| matches!(op, CanvasOp::Restore)).count();
            assert_eq!(g_saves, g_restores, "unbalanced save/restore in draw_ground with earth cracks");

            let pieces = draw_pieces(&scene).finish();
            let p_saves = pieces.ops.iter().filter(|op| matches!(op, CanvasOp::Save)).count();
            let p_restores = pieces.ops.iter().filter(|op| matches!(op, CanvasOp::Restore)).count();
            assert_eq!(p_saves, p_restores, "unbalanced save/restore in draw_pieces with spider/giant/web/cocoon");
        });
    }
}
