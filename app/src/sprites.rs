//! Pixel Frog "Tiny Swords" PNG sprite catalogue, pre-sliced Retina animation
//! frames, and 3-slice / 9-slice UI frame rendering helpers.
//!
//! All sprites live under `app/assets/ts/` (published via `registry.assets(assets!())`
//! at `asset:/@kings-cove-app/ts/...`),
//! pre-sliced into standalone union-cropped frame PNGs so every `draw_image`
//! call hits the platform's decoded `CGImage` cache cleanly with zero runtime
//! sub-image allocation.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashSet;
#[cfg(target_arch = "wasm32")]
use std::{cell::Cell, collections::VecDeque, rc::Rc, time::Duration};

use nsh_core::{geometry::ScaledPixels, prelude::*};

use crate::palette;

/// Tracks background sprite preloading on web (`wasm32`) so cold-cache visits
/// warm the browser HTTP cache and `nsh.js`'s decoded `canvasImage` cache in
/// throttled, retried batches instead of firing 45+ simultaneous unretried
/// image fetches on the first board frame.
#[derive(Default)]
struct PreloadState {
    done: bool,
    prefetched: HashSet<&'static str>,
}

thread_local! {
    static PRELOAD: RefCell<PreloadState> = RefCell::new(PreloadState::default());
}

#[cfg(target_arch = "wasm32")]
const PRELOAD_WORKERS: usize = 6;
#[cfg(target_arch = "wasm32")]
const PRELOAD_MAX_ATTEMPTS: u32 = 3;
#[cfg(target_arch = "wasm32")]
const WARM_BATCH_SIZE: usize = 6;

/// Ground textures that `draw_ground` overlays onto terrain hexes.
pub const GROUND_URIS: [&str; 4] = [
    GROUND_PLAINS.uris[0],
    GROUND_FOOD.uris[0],
    GROUND_AUTUMN.uris[0],
    GROUND_WINTER.uris[0],
];

/// Every sprite and portrait URI in priority order (UI & ground first, then
/// board ambient loops, then combat/spell FX and tutorial portraits).
pub fn all_uris() -> Vec<&'static str> {
    let mut out = Vec::with_capacity(136);
    fn push(out: &mut Vec<&'static str>, uri: &'static str) {
        if !out.contains(&uri) {
            out.push(uri);
        }
    }
    fn push_sprite(out: &mut Vec<&'static str>, s: Sprite) {
        for &uri in s.uris {
            push(out, uri);
        }
    }

    // Tier 1: Home / HUD chrome and terrain ground textures.
    for uri in [
        UI_BTN_GREEN.uri,
        UI_BTN_YELLOW.uri,
        UI_BTN_BLUE.uri,
        UI_BTN_RED.uri,
        RIBBON_BIG_RED.uri,
        SWORD_YELLOW.uri,
        UI_PAPER.uri,
        UI_WOOD_TABLE.uri,
    ] {
        push(&mut out, uri);
    }
    for s in [GROUND_PLAINS, GROUND_FOOD, GROUND_AUTUMN, GROUND_WINTER] {
        push_sprite(&mut out, s);
    }

    // Tier 2: Board ambient sprites, selection corners, and banners.
    for s in CLOUDS {
        push_sprite(&mut out, s);
    }
    push_sprite(&mut out, SHEEP);
    for s in BUSHES {
        push_sprite(&mut out, s);
    }
    for s in WATER_ROCKS {
        push_sprite(&mut out, s);
    }
    push_sprite(&mut out, FX_SPLASH);
    for s in [CORNER_TL, CORNER_TR, CORNER_BL, CORNER_BR] {
        push_sprite(&mut out, s);
    }
    for ts in [
        RIBBON_BIG_BLUE,
        RIBBON_BIG_YELLOW,
        RIBBON_BIG_PURPLE,
        RIBBON_BIG_WHITE,
        RIBBON_BIG_BLACK,
        RIBBON_SMALL_RED,
        RIBBON_SMALL_BLUE,
        RIBBON_SMALL_YELLOW,
        RIBBON_SMALL_PURPLE,
        RIBBON_SMALL_WHITE,
        RIBBON_SMALL_BLACK,
    ] {
        push(&mut out, ts.uri);
    }

    // Tier 3: Combat/spell particle FX and tutorial portraits.
    for s in [FX_FIRE1, FX_DUST1, FX_DUST2, FX_BOOM1, FX_BOOM2, FX_HEAL, FX_ARCANE] {
        push_sprite(&mut out, s);
    }
    push(&mut out, PORTRAIT_TORSTEN);
    push(&mut out, PORTRAIT_HALVAR);
    push(&mut out, PORTRAIT_BAILIFF_ORM);
    push(&mut out, PORTRAIT_TORSTEN_UNDEAD);
    push(&mut out, PORTRAIT_MAREN);
    push(&mut out, PORTRAIT_MAREN_UNDEAD);
    push(&mut out, PORTRAIT_VALEN);
    push(&mut out, PORTRAIT_CASSIAN);
    push(&mut out, PORTRAIT_ANCHOR_WARDEN);

    out
}

/// Pure frame selection logic used by [`draw_rect_frame`] (and unit tests):
/// when `gate` is true and preloading is not yet `done`, avoids returning an
/// un-prefetched frame of a multi-frame animation so sprites never flicker
/// blank or poison the web canvas image cache on cold loads.
pub(crate) fn pick_frame_uri_with(
    s: Sprite,
    frame: u32,
    gate: bool,
    done: bool,
    is_ready: impl Fn(&'static str) -> bool,
) -> Option<&'static str> {
    if s.uris.is_empty() {
        return None;
    }
    if s.uris.len() == 1 {
        let uri = s.uris[0];
        return (!gate || done || is_ready(uri)).then_some(uri);
    }
    let target = s.uris[(frame as usize) % s.uris.len()];
    if !gate || done {
        return Some(target);
    }
    if s.uris.iter().all(|&u| is_ready(u)) {
        Some(target)
    } else {
        s.uris.iter().copied().find(|&u| is_ready(u))
    }
}

#[cfg(target_arch = "wasm32")]
fn is_ready_or_done(uri: &'static str) -> bool {
    PRELOAD.with(|p| {
        let p = p.borrow();
        p.done || p.prefetched.contains(uri)
    })
}

/// Starts throttled, retried background preloading of all Tiny Swords PNGs on
/// web (`wasm32`), flushing completed batches into `warm_batch` so a hidden
/// 1×1 canvas populates `nsh.js`'s decoded image map before gameplay needs them.
#[cfg(target_arch = "wasm32")]
pub fn start_preload(
    root: Owner,
    warm_batch: Signal<Vec<&'static str>>,
    ground_ready: Signal<bool>,
) {
    let queue = Rc::new(RefCell::new(VecDeque::from(all_uris())));
    let pending_warm = Rc::new(RefCell::new(Vec::<&'static str>::new()));
    let active_workers = Rc::new(Cell::new(PRELOAD_WORKERS));
    let ground_remaining = Rc::new(Cell::new(GROUND_URIS.len()));

    for _ in 0..PRELOAD_WORKERS {
        let queue = queue.clone();
        let pending_warm = pending_warm.clone();
        let active_workers = active_workers.clone();
        let ground_remaining = ground_remaining.clone();
        root.run(|| {
            spawn(async move {
                loop {
                    let next = queue.borrow_mut().pop_front();
                    let Some(uri) = next else {
                        break;
                    };
                    let mut ok = false;
                    for attempt in 1..=PRELOAD_MAX_ATTEMPTS {
                        if prefetch_image(uri).await.is_ok() {
                            ok = true;
                            break;
                        }
                        if attempt < PRELOAD_MAX_ATTEMPTS {
                            timer(Duration::from_millis(300 * attempt as u64)).await;
                        }
                    }
                    let is_ground = GROUND_URIS.contains(&uri);
                    let mut flush_now = false;
                    if ok {
                        PRELOAD.with(|p| {
                            p.borrow_mut().prefetched.insert(uri);
                        });
                        let mut pw = pending_warm.borrow_mut();
                        pw.push(uri);
                        if pw.len() >= WARM_BATCH_SIZE {
                            flush_now = true;
                        }
                    }
                    let mut mark_ground_ready = false;
                    if is_ground {
                        let left = ground_remaining.get().saturating_sub(1);
                        ground_remaining.set(left);
                        if left == 0 {
                            flush_now = true;
                            mark_ground_ready = true;
                        }
                    }
                    if flush_now {
                        let batch = std::mem::take(&mut *pending_warm.borrow_mut());
                        if !batch.is_empty() {
                            warm_batch.set(batch);
                        }
                    }
                    if mark_ground_ready {
                        ground_ready.set(true);
                    }
                }
                let left = active_workers.get().saturating_sub(1);
                active_workers.set(left);
                if left == 0 {
                    let batch = std::mem::take(&mut *pending_warm.borrow_mut());
                    if !batch.is_empty() {
                        warm_batch.set(batch);
                    }
                    PRELOAD.with(|p| {
                        p.borrow_mut().done = true;
                    });
                    if !ground_ready.get_untracked() {
                        ground_ready.set(true);
                    }
                    // Keep the hidden 1×1 canvas mounted briefly so the final
                    // batch's cached `img.onload` callbacks settle into `this.images`.
                    timer(Duration::from_millis(500)).await;
                    warm_batch.set(Vec::new());
                }
            });
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn start_preload(
    _root: Owner,
    _warm_batch: Signal<Vec<&'static str>>,
    ground_ready: Signal<bool>,
) {
    PRELOAD.with(|p| {
        p.borrow_mut().done = true;
    });
    ground_ready.set(true);
}

/// One tightly-cropped Tiny Swords PNG sprite (single frame or pre-sliced frame sequence).
#[derive(Copy, Clone, Debug)]
pub struct Sprite {
    pub uris: &'static [&'static str],
    pub fw: f32,
    pub fh: f32,
}

impl Sprite {
    #[inline]
    pub fn aspect(self) -> f32 {
        self.fw / self.fh
    }
}

macro_rules! single {
    ($uri:expr, $w:expr, $h:expr) => {
        Sprite { uris: &[$uri], fw: $w, fh: $h }
    };
}

macro_rules! anim4 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

macro_rules! anim6 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
                concat!($prefix, "_4.png"),
                concat!($prefix, "_5.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

macro_rules! anim8 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
                concat!($prefix, "_4.png"),
                concat!($prefix, "_5.png"),
                concat!($prefix, "_6.png"),
                concat!($prefix, "_7.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

macro_rules! anim9 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
                concat!($prefix, "_4.png"),
                concat!($prefix, "_5.png"),
                concat!($prefix, "_6.png"),
                concat!($prefix, "_7.png"),
                concat!($prefix, "_8.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

macro_rules! anim10 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
                concat!($prefix, "_4.png"),
                concat!($prefix, "_5.png"),
                concat!($prefix, "_6.png"),
                concat!($prefix, "_7.png"),
                concat!($prefix, "_8.png"),
                concat!($prefix, "_9.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

macro_rules! anim11 {
    ($prefix:expr, $w:expr, $h:expr) => {
        Sprite {
            uris: &[
                concat!($prefix, "_0.png"),
                concat!($prefix, "_1.png"),
                concat!($prefix, "_2.png"),
                concat!($prefix, "_3.png"),
                concat!($prefix, "_4.png"),
                concat!($prefix, "_5.png"),
                concat!($prefix, "_6.png"),
                concat!($prefix, "_7.png"),
                concat!($prefix, "_8.png"),
                concat!($prefix, "_9.png"),
                concat!($prefix, "_10.png"),
            ],
            fw: $w,
            fh: $h,
        }
    };
}

/// Maps any faction colour (including shaded/lightened variants) to the
/// closest King's Cove faction index: 0 = Red, 1 = Blue, 2 = White, 3 = Purple.
pub fn faction_index(color: u32) -> usize {
    let r = ((color >> 16) & 0xff) as i32;
    let g = ((color >> 8) & 0xff) as i32;
    let b = (color & 0xff) as i32;
    let mut best = 0usize;
    let mut best_d = i32::MAX;
    for (i, &c) in palette::PLAYERS.iter().enumerate() {
        let dr = r - ((c >> 16) & 0xff) as i32;
        let dg = g - ((c >> 8) & 0xff) as i32;
        let db = b - (c & 0xff) as i32;
        let d = dr * dr + dg * dg + db * db;
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

#[inline]
fn draw_rect_frame(p: Painter, s: Sprite, dest: Bounds<Points>, frame: u32, gate_single: bool) -> Painter {
    #[cfg(target_arch = "wasm32")]
    let uri = PRELOAD.with(|st| {
        let st = st.borrow();
        let gate = gate_single || s.uris.len() > 1;
        pick_frame_uri_with(s, frame, gate, st.done, |u| st.prefetched.contains(u))
    });
    #[cfg(not(target_arch = "wasm32"))]
    let uri = {
        let _ = gate_single;
        pick_frame_uri_with(s, frame, false, true, |_| true)
    };
    match uri {
        Some(uri) => p.draw_image(uri, dest),
        None => p,
    }
}

/// Draws `s` (frame 0) centered at `(cx, cy)` with height `h`.
pub fn draw_centered(p: Painter, s: Sprite, (cx, cy): (f32, f32), h: f32) -> Painter {
    draw_centered_frame(p, s, (cx, cy), h, 0)
}

/// Draws a single-frame board/ambient sprite `s` centered at `(cx, cy)` with
/// height `h`, waiting for the throttled web preloader while cold-cache loads
/// are in progress so terrain textures and clouds never fire unretried fetches.
pub fn draw_board_centered(p: Painter, s: Sprite, (cx, cy): (f32, f32), h: f32) -> Painter {
    let w = h * s.aspect();
    let dest = bounds(point(px(cx - w * 0.5), px(cy - h * 0.5)), size(px(w), px(h)));
    draw_rect_frame(p, s, dest, 0, true)
}

/// Draws `frame` of `s` centered at `(cx, cy)` with height `h`.
pub fn draw_centered_frame(p: Painter, s: Sprite, (cx, cy): (f32, f32), h: f32, frame: u32) -> Painter {
    let w = h * s.aspect();
    let dest = bounds(point(px(cx - w * 0.5), px(cy - h * 0.5)), size(px(w), px(h)));
    draw_rect_frame(p, s, dest, frame, false)
}

/// Draws `s` (frame 0) with its bottom edge anchored at `(cx, foot_y)` and height `h`.
pub fn draw_grounded(p: Painter, s: Sprite, (cx, foot_y): (f32, f32), h: f32) -> Painter {
    draw_grounded_frame(p, s, (cx, foot_y), h, 0)
}

/// Draws `frame` of `s` with its bottom edge anchored at `(cx, foot_y)` and height `h`.
pub fn draw_grounded_frame(p: Painter, s: Sprite, (cx, foot_y): (f32, f32), h: f32, frame: u32) -> Painter {
    let w = h * s.aspect();
    let dest = bounds(point(px(cx - w * 0.5), px(foot_y - h)), size(px(w), px(h)));
    draw_rect_frame(p, s, dest, frame, false)
}

/// Plays a one-shot particle sequence `s` from frame 0 to the last frame over `t` (`0.0..=1.0`), centered at `(cx, cy)`.
pub fn draw_centered_progress(p: Painter, s: Sprite, pos: (f32, f32), h: f32, t: f32) -> Painter {
    if !(0.0..=1.0).contains(&t) || s.uris.is_empty() {
        return p;
    }
    let idx = ((t * s.uris.len() as f32).floor() as usize).min(s.uris.len() - 1) as u32;
    draw_centered_frame(p, s, pos, h, idx)
}

/// Plays a one-shot particle sequence `s` from frame 0 to the last frame over `t` (`0.0..=1.0`), grounded at `(cx, foot_y)`.
pub fn draw_grounded_progress(p: Painter, s: Sprite, pos: (f32, f32), h: f32, t: f32) -> Painter {
    if !(0.0..=1.0).contains(&t) || s.uris.is_empty() {
        return p;
    }
    let idx = ((t * s.uris.len() as f32).floor() as usize).min(s.uris.len() - 1) as u32;
    draw_grounded_frame(p, s, pos, h, idx)
}

/// Draws 4 chunky Tiny Swords corner selection brackets framing `(cx, cy)` with
/// outer box `w × h` and individual bracket height `corner_h`.
pub fn draw_selection_box(mut p: Painter, (cx, cy): (f32, f32), w: f32, h: f32, corner_h: f32) -> Painter {
    let cw = corner_h * CORNER_TL.aspect();
    let ch = corner_h;
    let x0 = cx - w * 0.5;
    let y0 = cy - h * 0.5;
    let x1 = cx + w * 0.5 - cw;
    let y1 = cy + h * 0.5 - ch;
    p = p.draw_image(CORNER_TL.uris[0], bounds(point(px(x0), px(y0)), size(px(cw), px(ch))));
    p = p.draw_image(CORNER_TR.uris[0], bounds(point(px(x1), px(y0)), size(px(cw), px(ch))));
    p = p.draw_image(CORNER_BL.uris[0], bounds(point(px(x0), px(y1)), size(px(cw), px(ch))));
    p.draw_image(CORNER_BR.uris[0], bounds(point(px(x1), px(y1)), size(px(cw), px(ch))))
}

// ----- 3-Slice & 9-Slice UI Helpers -----

#[derive(Copy, Clone, Debug)]
pub struct ThreeSlice {
    pub uri: &'static str,
    pub lw: f32,
    pub cw: f32,
    pub rw: f32,
    pub h: f32,
}

/// Draws a horizontal 3-slice ribbon/sword centered at `(cx, cy)` with total
/// dimensions `w × h`, preserving left/right cap proportions cleanly.
pub fn draw_three_slice(mut p: Painter, ts: ThreeSlice, (cx, cy): (f32, f32), w: f32, h: f32) -> Painter {
    if w <= 1.0 || h <= 1.0 {
        return p;
    }
    let scale = h / ts.h;
    let mut dl = ts.lw * scale;
    let mut dr = ts.rw * scale;
    if dl + dr > w {
        let shrink = w / (dl + dr);
        dl *= shrink;
        dr *= shrink;
    }
    let dc = (w - dl - dr).max(0.0);
    let x0 = cx - w * 0.5;
    let y0 = cy - h * 0.5;
    let src = |sx: f32, sw: f32| {
        Some(Bounds {
            origin: Point::new(ScaledPixels(sx), ScaledPixels(0.0)),
            size: Size { width: ScaledPixels(sw), height: ScaledPixels(ts.h) },
        })
    };
    let ov = if dc > 1.0 { 0.5 } else { 0.0 };
    p = p.draw_image_part(ts.uri, src(0.0, ts.lw), bounds(point(px(x0), px(y0)), size(px(dl + ov), px(h))));
    if dc > 0.5 {
        p = p.draw_image_part(
            ts.uri,
            src(ts.lw, ts.cw),
            bounds(point(px(x0 + dl), px(y0)), size(px(dc + ov), px(h))),
        );
    }
    p.draw_image_part(
        ts.uri,
        src(ts.lw + ts.cw, ts.rw),
        bounds(point(px(x0 + dl + dc), px(y0)), size(px(dr), px(h))),
    )
}

#[derive(Copy, Clone, Debug)]
pub struct NineSlice {
    pub uri: &'static str,
    pub ws: [f32; 3],
    pub hs: [f32; 3],
}

/// Draws a 9-slice Tiny Swords UI panel/button filling `(x, y, w, h)` with
/// corner edges scaled by `edge_scale` (clamped cleanly for small boxes).
pub fn draw_nine_slice(
    mut p: Painter,
    ns: NineSlice,
    (x, y, w, h): (f32, f32, f32, f32),
    edge_scale: f32,
) -> Painter {
    if w <= 2.0 || h <= 2.0 {
        return p;
    }
    let sx_cap = (w / (ns.ws[0] + ns.ws[2])).min(edge_scale);
    let sy_cap = (h / (ns.hs[0] + ns.hs[2])).min(edge_scale);
    let sc = sx_cap.min(sy_cap).max(0.05);
    let dw = [ns.ws[0] * sc, (w - (ns.ws[0] + ns.ws[2]) * sc).max(0.0), ns.ws[2] * sc];
    let dh = [ns.hs[0] * sc, (h - (ns.hs[0] + ns.hs[2]) * sc).max(0.0), ns.hs[2] * sc];
    let sx = [0.0, ns.ws[0], ns.ws[0] + ns.ws[1]];
    let sy = [0.0, ns.hs[0], ns.hs[0] + ns.hs[1]];
    let dx = [x, x + dw[0], x + dw[0] + dw[1]];
    let dy = [y, y + dh[0], y + dh[0] + dh[1]];

    for r in 0..3 {
        if dh[r] <= 0.25 {
            continue;
        }
        let ov_y = if r < 2 && dh[r + 1] > 0.25 { 0.5 } else { 0.0 };
        for c in 0..3 {
            if dw[c] <= 0.25 {
                continue;
            }
            let ov_x = if c < 2 && dw[c + 1] > 0.25 { 0.5 } else { 0.0 };
            let src = Bounds {
                origin: Point::new(ScaledPixels(sx[c]), ScaledPixels(sy[r])),
                size: Size { width: ScaledPixels(ns.ws[c]), height: ScaledPixels(ns.hs[r]) },
            };
            let dest = bounds(point(px(dx[c]), px(dy[r])), size(px(dw[c] + ov_x), px(dh[r] + ov_y)));
            p = p.draw_image_part(ns.uri, Some(src), dest);
        }
    }
    p
}

pub const PORTRAIT_TORSTEN: &str = "asset:/@kings-cove-app/portraits/torsten.png";
pub const PORTRAIT_HALVAR: &str = "asset:/@kings-cove-app/portraits/halvar.png";
pub const PORTRAIT_BAILIFF_ORM: &str = "asset:/@kings-cove-app/portraits/bailiff_orm.png";
pub const PORTRAIT_TORSTEN_UNDEAD: &str = "asset:/@kings-cove-app/portraits/torsten_undead.png";
pub const PORTRAIT_MAREN: &str = "asset:/@kings-cove-app/portraits/maren.png";
pub const PORTRAIT_MAREN_UNDEAD: &str = "asset:/@kings-cove-app/portraits/maren_undead.png";
pub const PORTRAIT_VALEN: &str = "asset:/@kings-cove-app/portraits/valen.png";
pub const PORTRAIT_CASSIAN: &str = "asset:/@kings-cove-app/portraits/cassian.png";
pub const PORTRAIT_ANCHOR_WARDEN: &str = "asset:/@kings-cove-app/portraits/anchor_warden.png";

// ----- Animated Terrain, Sea & Clouds -----

pub const BUSHES: [Sprite; 2] = [
    anim4!("asset:/@kings-cove-app/ts/t/bush1", 80.0, 56.0),
    anim4!("asset:/@kings-cove-app/ts/t/bush2", 75.0, 56.0),
];
pub const SHEEP: Sprite = anim6!("asset:/@kings-cove-app/ts/t/sheep", 57.0, 56.0);
pub const WATER_ROCKS: [Sprite; 2] = [
    anim8!("asset:/@kings-cove-app/ts/t/water_rock1", 75.0, 52.0),
    anim8!("asset:/@kings-cove-app/ts/t/water_rock2", 79.0, 52.0),
];
pub const CLOUDS: [Sprite; 6] = [
    single!("asset:/@kings-cove-app/ts/t/cloud1.png", 273.0, 88.0),
    single!("asset:/@kings-cove-app/ts/t/cloud2.png", 240.0, 88.0),
    single!("asset:/@kings-cove-app/ts/t/cloud3.png", 169.0, 79.0),
    single!("asset:/@kings-cove-app/ts/t/cloud4.png", 110.0, 61.0),
    single!("asset:/@kings-cove-app/ts/t/cloud5.png", 237.0, 88.0),
    single!("asset:/@kings-cove-app/ts/t/cloud6.png", 265.0, 88.0),
];

// ----- Seamless Tiny Swords Painterly Ground Textures -----

pub const GROUND_PLAINS: Sprite = single!("asset:/@kings-cove-app/ts/t/g_plains.png", 128.0, 128.0);
pub const GROUND_FOOD: Sprite = single!("asset:/@kings-cove-app/ts/t/g_food.png", 128.0, 128.0);
pub const GROUND_AUTUMN: Sprite = single!("asset:/@kings-cove-app/ts/t/g_autumn.png", 128.0, 128.0);
pub const GROUND_WINTER: Sprite = single!("asset:/@kings-cove-app/ts/t/g_winter.png", 128.0, 128.0);

// ----- Tiny Swords UI Elements (3-Slice & 9-Slice) -----

pub const UI_PAPER: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/paper.png",
    ws: [52.0, 64.0, 52.0],
    hs: [44.0, 64.0, 45.0],
};
pub const UI_WOOD_TABLE: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/wood_table.png",
    ws: [84.0, 64.0, 84.0],
    hs: [85.0, 64.0, 103.0],
};
pub const UI_BTN_BLUE: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/btn_blue.png",
    ws: [45.0, 64.0, 45.0],
    hs: [47.0, 64.0, 47.0],
};
pub const UI_BTN_RED: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/btn_red.png",
    ws: [45.0, 64.0, 45.0],
    hs: [47.0, 64.0, 47.0],
};
pub const UI_BTN_YELLOW: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/btn_yellow.png",
    ws: [45.0, 64.0, 45.0],
    hs: [47.0, 64.0, 47.0],
};
pub const UI_BTN_GREEN: NineSlice = NineSlice {
    uri: "asset:/@kings-cove-app/ts/ui/btn_green.png",
    ws: [45.0, 64.0, 45.0],
    hs: [47.0, 64.0, 47.0],
};

const RIBBON_BIG_BLUE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_blue.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };
const RIBBON_BIG_RED: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_red.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };
const RIBBON_BIG_YELLOW: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_yellow.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };
const RIBBON_BIG_PURPLE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_purple.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };
const RIBBON_BIG_WHITE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_white.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };
const RIBBON_BIG_BLACK: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/ribbon_black.png", lw: 98.0, cw: 64.0, rw: 97.0, h: 103.0 };

const RIBBON_SMALL_BLUE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_blue.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };
const RIBBON_SMALL_RED: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_red.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };
const RIBBON_SMALL_YELLOW: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_yellow.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };
const RIBBON_SMALL_PURPLE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_purple.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };
const RIBBON_SMALL_WHITE: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_white.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };
const RIBBON_SMALL_BLACK: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sribbon_black.png", lw: 62.0, cw: 64.0, rw: 62.0, h: 60.0 };

pub const SWORD_YELLOW: ThreeSlice = ThreeSlice { uri: "asset:/@kings-cove-app/ts/ui/sword_yellow.png", lw: 105.0, cw: 64.0, rw: 92.0, h: 128.0 };
pub const CORNER_TL: Sprite = single!("asset:/@kings-cove-app/ts/ui/corner_tl.png", 21.0, 25.0);
pub const CORNER_TR: Sprite = single!("asset:/@kings-cove-app/ts/ui/corner_tr.png", 21.0, 25.0);
pub const CORNER_BL: Sprite = single!("asset:/@kings-cove-app/ts/ui/corner_bl.png", 21.0, 25.0);
pub const CORNER_BR: Sprite = single!("asset:/@kings-cove-app/ts/ui/corner_br.png", 21.0, 25.0);

// ----- Tiny Swords Particle FX (Pre-Sliced Cached Frames) -----

pub const FX_DUST1: Sprite = anim8!("asset:/@kings-cove-app/ts/fx/dust1", 35.0, 33.0);
pub const FX_DUST2: Sprite = anim10!("asset:/@kings-cove-app/ts/fx/dust2", 64.0, 57.0);
pub const FX_BOOM1: Sprite = anim8!("asset:/@kings-cove-app/ts/fx/boom1", 64.0, 64.0);
pub const FX_BOOM2: Sprite = anim10!("asset:/@kings-cove-app/ts/fx/boom2", 88.0, 112.0);
pub const FX_FIRE1: Sprite = anim8!("asset:/@kings-cove-app/ts/fx/fire1", 22.0, 24.0);
pub const FX_SPLASH: Sprite = anim9!("asset:/@kings-cove-app/ts/fx/splash", 93.0, 82.0);
pub const FX_HEAL: Sprite = anim11!("asset:/@kings-cove-app/ts/fx/heal", 86.0, 112.0);
pub const FX_ARCANE: Sprite = anim9!("asset:/@kings-cove-app/ts/fx/arcane", 100.0, 78.0);

/// Picks the closest Tiny Swords ribbon colour (`Red`, `Blue`, `Yellow`, `Purple`, `White`, `Black`).
fn ribbon_color_index(color: u32) -> usize {
    let candidates = [
        palette::PLAYERS[0], // 0: Red
        palette::PLAYERS[1], // 1: Blue
        palette::PLAYERS[2], // 2: White
        palette::PLAYERS[3], // 3: Purple
        palette::GOLD,       // 4: Yellow/Gold
        0x2b3442,            // 5: Black/Slate
    ];
    let r = ((color >> 16) & 0xff) as i32;
    let g = ((color >> 8) & 0xff) as i32;
    let b = (color & 0xff) as i32;
    let mut best = 0;
    let mut best_d = i32::MAX;
    for (i, &c) in candidates.iter().enumerate() {
        let dr = r - ((c >> 16) & 0xff) as i32;
        let dg = g - ((c >> 8) & 0xff) as i32;
        let db = b - (c & 0xff) as i32;
        let d = dr * dr + dg * dg + db * db;
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best
}

pub fn big_ribbon(color: u32) -> ThreeSlice {
    match ribbon_color_index(color) {
        0 => RIBBON_BIG_RED,
        1 => RIBBON_BIG_BLUE,
        2 => RIBBON_BIG_WHITE,
        3 => RIBBON_BIG_PURPLE,
        4 => RIBBON_BIG_YELLOW,
        _ => RIBBON_BIG_BLACK,
    }
}

pub fn small_ribbon(color: u32) -> ThreeSlice {
    match ribbon_color_index(color) {
        0 => RIBBON_SMALL_RED,
        1 => RIBBON_SMALL_BLUE,
        2 => RIBBON_SMALL_WHITE,
        3 => RIBBON_SMALL_PURPLE,
        4 => RIBBON_SMALL_YELLOW,
        _ => RIBBON_SMALL_BLACK,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_uris_covers_every_sprite_asset_once_with_ground_in_tier_one() {
        let uris = all_uris();
        let unique: HashSet<&str> = uris.iter().copied().collect();
        assert_eq!(uris.len(), unique.len(), "duplicate URI in all_uris()");

        // Every ground texture must be prioritized in Tier 1 (first 16 assets).
        for g in GROUND_URIS {
            let pos = uris.iter().position(|&u| u == g).expect("ground URI missing from preload list");
            assert!(pos < 16, "ground texture {g} should preload early (at {pos})");
        }

        // Verify every PNG under app/assets/ts/ and app/assets/portraits/ is preloaded.
        let assets_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
        for subdir in ["ts/t", "ts/ui", "ts/fx", "portraits"] {
            let dir = assets_dir.join(subdir);
            for entry in std::fs::read_dir(&dir).expect("read asset dir") {
                let path = entry.expect("dir entry").path();
                if path.extension().and_then(|e| e.to_str()) == Some("png") {
                    let rel = path.strip_prefix(&assets_dir).unwrap().to_str().unwrap();
                    let expected = format!("asset:/@kings-cove-app/{rel}");
                    assert!(
                        unique.contains(expected.as_str()),
                        "PNG asset missing from sprites::all_uris(): {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn pick_frame_uri_avoids_blinking_on_partial_cold_preload() {
        // Nothing loaded yet while preloading is active -> wait instead of firing unretried fetch.
        assert_eq!(pick_frame_uri_with(SHEEP, 0, true, false, |_| false), None);
        assert_eq!(pick_frame_uri_with(SHEEP, 3, true, false, |_| false), None);

        // Partial load (frames 0 and 2 ready, frame 1 not yet) -> hold a loaded frame rather than blanking.
        let partial = |u: &'static str| u == SHEEP.uris[0] || u == SHEEP.uris[2];
        assert_eq!(pick_frame_uri_with(SHEEP, 1, true, false, partial), Some(SHEEP.uris[0]));
        assert_eq!(pick_frame_uri_with(SHEEP, 4, true, false, partial), Some(SHEEP.uris[0]));

        // All frames of SHEEP ready -> animates freely through every frame even while other sprites still load.
        let all_sheep = |u: &'static str| SHEEP.uris.contains(&u);
        assert_eq!(pick_frame_uri_with(SHEEP, 0, true, false, all_sheep), Some(SHEEP.uris[0]));
        assert_eq!(pick_frame_uri_with(SHEEP, 1, true, false, all_sheep), Some(SHEEP.uris[1]));
        assert_eq!(pick_frame_uri_with(SHEEP, 5, true, false, all_sheep), Some(SHEEP.uris[5]));

        // Once preloading is done -> always draws requested frame regardless of set membership.
        assert_eq!(pick_frame_uri_with(SHEEP, 2, true, true, |_| false), Some(SHEEP.uris[2]));

        // Single-frame board sprite gated until ready, while ungated UI sprite draws immediately.
        assert_eq!(pick_frame_uri_with(GROUND_FOOD, 0, true, false, |_| false), None);
        assert_eq!(
            pick_frame_uri_with(GROUND_FOOD, 0, true, false, |u| u == GROUND_FOOD.uris[0]),
            Some(GROUND_FOOD.uris[0])
        );
        assert_eq!(pick_frame_uri_with(CORNER_TL, 0, false, false, |_| false), Some(CORNER_TL.uris[0]));
    }
}
