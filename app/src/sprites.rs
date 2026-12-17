//! Pixel Frog "Tiny Swords" PNG sprite catalogue, pre-sliced Retina animation
//! frames, and 3-slice / 9-slice UI frame rendering helpers.
//!
//! All sprites live under `app/assets/ts/` (published via `registry.assets(assets!())`
//! at `asset:/@kings-cove-app/ts/...`),
//! pre-sliced into standalone union-cropped frame PNGs so every `draw_image`
//! call hits the platform's decoded `CGImage` cache cleanly with zero runtime
//! sub-image allocation.

#![allow(dead_code)]

use nsh_core::{geometry::ScaledPixels, prelude::*};

use crate::palette;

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
fn draw_rect_frame(p: Painter, s: Sprite, dest: Bounds<Points>, frame: u32) -> Painter {
    let uri = if s.uris.len() <= 1 { s.uris[0] } else { s.uris[(frame as usize) % s.uris.len()] };
    p.draw_image(uri, dest)
}

/// Draws `s` (frame 0) centered at `(cx, cy)` with height `h`.
pub fn draw_centered(p: Painter, s: Sprite, (cx, cy): (f32, f32), h: f32) -> Painter {
    draw_centered_frame(p, s, (cx, cy), h, 0)
}

/// Draws `frame` of `s` centered at `(cx, cy)` with height `h`.
pub fn draw_centered_frame(p: Painter, s: Sprite, (cx, cy): (f32, f32), h: f32, frame: u32) -> Painter {
    let w = h * s.aspect();
    let dest = bounds(point(px(cx - w * 0.5), px(cy - h * 0.5)), size(px(w), px(h)));
    draw_rect_frame(p, s, dest, frame)
}

/// Draws `s` (frame 0) with its bottom edge anchored at `(cx, foot_y)` and height `h`.
pub fn draw_grounded(p: Painter, s: Sprite, (cx, foot_y): (f32, f32), h: f32) -> Painter {
    draw_grounded_frame(p, s, (cx, foot_y), h, 0)
}

/// Draws `frame` of `s` with its bottom edge anchored at `(cx, foot_y)` and height `h`.
pub fn draw_grounded_frame(p: Painter, s: Sprite, (cx, foot_y): (f32, f32), h: f32, frame: u32) -> Painter {
    let w = h * s.aspect();
    let dest = bounds(point(px(cx - w * 0.5), px(foot_y - h)), size(px(w), px(h)));
    draw_rect_frame(p, s, dest, frame)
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
