//! Drawings shared by the board, the HUD and the effects layer: resource
//! icons, pieces, buildings, structures and text, plus the easing curves the
//! animations use. Drawn in a crisp Tiny Swords storybook-medieval style:
//! chunky dark ink outlines, 2-tone cel shading, chibi unit silhouettes,
//! stone-and-timber architecture and vibrant faction colours.
//!
//! Every function draws around a center in the painter's current units;
//! `line` is the stroke width in those units.

use std::f32::consts::{PI, TAU};

use kings_cove_engine::{BuildingKind, Faction, Resource, RobberKind, Season, Spell, TileBuildingKind, UnitKind};
use nsh_core::{
    canvas::{CanvasGradient, CanvasTextAlign, CanvasTextBaseline, LineCap, LineJoin},
    prelude::*,
};

use crate::{
    palette::{self, hex, hexa},
    sprites,
};

// ----- Easing -----

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

pub fn ease_in(t: f32) -> f32 {
    t * t * t
}

pub fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) / 2.0 }
}

/// Starts and ends gently, never fast: a camera gliding.
pub fn ease_in_out_sine(t: f32) -> f32 {
    0.5 - 0.5 * (std::f32::consts::PI * t).cos()
}

/// Overshoots and settles back: things popping into place.
pub fn ease_out_back(t: f32) -> f32 {
    let (c1, c3) = (1.9, 2.9);
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// `t` through the window `from..to`, clamped to 0..=1.
pub fn phase(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

/// A stable pseudo-random 0..1 for `n`: scenery and particles that must not
/// flicker between frames.
pub fn hash01(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    (x & 0xffff) as f32 / 65535.0
}

// ----- Primitives -----

pub fn lerp(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

pub fn poly(mut p: Painter, pts: &[(f32, f32)]) -> Painter {
    p = p.begin_path();
    for (i, &(x, y)) in pts.iter().enumerate() {
        p = if i == 0 { p.move_to(x, y) } else { p.line_to(x, y) };
    }
    p.close_path()
}

pub fn circle(p: Painter, (x, y): (f32, f32), r: f32) -> Painter {
    p.begin_path().arc(x, y, r, 0.0, TAU)
}

pub fn ellipse(p: Painter, (x, y): (f32, f32), rx: f32, ry: f32, rotation: f32) -> Painter {
    p.begin_path().ellipse(
        point(px(x), px(y)),
        size(px(rx), px(ry)),
        radians(rotation),
        radians(0.0),
        radians(TAU),
        false,
    )
}

/// The corners of a pointy-top hexagon of corner radius `r` round `c`.
pub fn hex_points((cx, cy): (f32, f32), r: f32) -> [(f32, f32); 6] {
    std::array::from_fn(|i| {
        let a = -PI / 2.0 + i as f32 * PI / 3.0;
        (cx + r * a.cos(), cy + r * a.sin())
    })
}

pub fn rrect(p: Painter, (x, y): (f32, f32), w: f32, h: f32, r: f32) -> Painter {
    p.begin_path().round_rect(bounds(point(px(x - w / 2.0), px(y - h / 2.0)), size(px(w), px(h))), px(r))
}

/// Top-to-bottom gradient between `y0` and `y1`.
pub fn vgrad(y0: f32, y1: f32, top: u32, bottom: u32) -> CanvasGradient {
    CanvasGradient::linear(point(px(0.0), px(y0)), point(px(0.0), px(y1)))
        .add_color_stop(percentage(0.0), hex(top))
        .add_color_stop(percentage(1.0), hex(bottom))
}

/// A soft drop shadow for what is drawn next (screen points; transforms do
/// not scale it).
pub fn shadow(p: Painter, alpha: f32, blur: f32, dy: f32) -> Painter {
    p.shadow(hexa(0x0d1520, alpha), px(blur), point(px(0.0), px(dy)))
}

pub fn no_shadow(p: Painter) -> Painter {
    p.shadow(hexa(0x000000, 0.0), px(0.0), point(px(0.0), px(0.0)))
}

/// Configures Tiny Swords chunky dark ink stroke style.
fn ink_pen(p: Painter, line: f32) -> Painter {
    p.stroke_color(hex(palette::INK))
        .line_width(line)
        .line_join(LineJoin::Round)
        .line_cap(LineCap::Round)
}

/// Text of `size` units centered on a point, laid out at the screen's own
/// scale (`px1` units per screen point) so glyphs are hinted as on screen.
pub fn text_at(p: Painter, label: &str, (x, y): (f32, f32), size: f32, color: u32, weight: u32, px1: f32) -> Painter {
    p.save()
        .translate(x, y)
        .scale(px1, px1)
        .font(&format!("{weight} {:.1}px Helvetica, Arial, sans-serif", size / px1))
        .text_align(CanvasTextAlign::Center)
        .text_baseline(CanvasTextBaseline::Middle)
        .fill_color(hex(color))
        .fill_text(label, 0.0, 0.0)
        .restore()
}

/// A five-pointed star.
pub fn star(p: Painter, (x, y): (f32, f32), r: f32) -> Painter {
    let pts: [(f32, f32); 10] = std::array::from_fn(|i| {
        let a = -PI / 2.0 + i as f32 * PI / 5.0;
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        (x + rr * a.cos(), y + rr * a.sin())
    });
    poly(p, &pts)
}

/// A Pixel Frog Tiny Swords 3-slice swallowtail ribbon banner centered at `(cx, cy)`.
pub fn ribbon_banner(
    p: Painter,
    (cx, cy): (f32, f32),
    w: f32,
    h: f32,
    color: u32,
    _line: f32,
) -> Painter {
    let ts = sprites::big_ribbon(color);
    // Expand slightly so the swallowtail ends frame the interior text box cleanly.
    sprites::draw_three_slice(p, ts, (cx, cy), w + h * 0.85, h * 1.18)
}

/// Splash-screen variant of [`ribbon_banner`] that preserves the exact Tiny Swords
/// artwork while softly glazing the inner front panel to calm fabric texture noise
/// behind the title lettering.
pub fn splash_ribbon_banner(p: Painter, (cx, cy): (f32, f32), w: f32, h: f32, color: u32) -> Painter {
    let total_w = w + h * 0.85;
    let total_h = h * 1.18;
    let p = ribbon_banner(p, (cx, cy), w, h, color, 2.0);
    // The 3-slice big ribbon PNG is 259×103; its front scroll panel spans
    // ~72px inward from each side and y=10..76 vertically.
    let sc = total_h / 103.0;
    let face_w = (total_w - 144.0 * sc).max(0.0);
    let face_h = 62.0 * sc;
    let face_cy = cy - total_h * 0.5 + 43.0 * sc;
    if face_w > 4.0 && face_h > 4.0 {
        rrect(p, (cx, face_cy), face_w, face_h, 7.0 * sc)
            .fill_color(hexa(0x9a3533, 0.32))
            .fill()
    } else {
        p
    }
}

/// A compact Pixel Frog Tiny Swords 3-slice ribbon pill centered at `(cx, cy)`.
pub fn small_ribbon_banner(p: Painter, (cx, cy): (f32, f32), w: f32, h: f32, color: u32) -> Painter {
    let ts = sprites::small_ribbon(color);
    sprites::draw_three_slice(p, ts, (cx, cy), w + h * 0.9, h * 1.24)
}

// ----- Resource icons -----

/// A Tiny Swords framed medieval resource badge with its cel-shaded emblem, `s` across.
pub fn resource_icon(p: Painter, r: Resource, (x, y): (f32, f32), s: f32, line: f32) -> Painter {
    let base = palette::resource(r);
    let h = s / 2.0;
    let mut p = ink_pen(p, (line * 1.15).max(1.0));
    // Outer chunky badge with top highlight rim & dark ink outline.
    p = rrect(p, (x, y), s, s, s * 0.24)
        .fill_style(vgrad(y - h, y + h, palette::lighten(base, 0.28), palette::shade(base, 0.74)))
        .fill();
    // Subtle inner top bevel sheen.
    p = rrect(p, (x, y - h * 0.56), s * 0.76, s * 0.16, s * 0.08)
        .fill_color(hexa(0xffffff, 0.25))
        .fill();
    p = rrect(p, (x, y), s, s, s * 0.24).stroke();

    let u = h * 0.76;
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let stroke_w = (line * 0.85).max(0.8);
    p = ink_pen(p, stroke_w);

    match r {
        Resource::Wood => {
            // Chunky Tiny Swords puffy rounded tree on warm bark trunk.
            p = rrect(p, at(0.0, 0.56), 0.34 * u, 0.56 * u, 0.06 * u)
                .fill_color(hex(0x7c4a26))
                .fill()
                .stroke();
            // Puffy 3-lobe canopy silhouette.
            p = circle(p, at(-0.38, 0.02), 0.42 * u).fill_color(hex(0xc8f5a0)).fill().stroke();
            p = circle(p, at(0.38, 0.02), 0.42 * u).fill_color(hex(0x9ce372)).fill().stroke();
            p = circle(p, at(0.0, -0.34), 0.50 * u).fill_color(hex(0xeafcd4)).fill().stroke();
            // Inner bright foliage fill merging the lobes.
            p = circle(p, at(-0.34, 0.02), 0.34 * u).fill_color(hex(0xd6f8b6)).fill();
            p = circle(p, at(0.34, 0.02), 0.34 * u).fill_color(hex(0xa8e87e)).fill();
            p = circle(p, at(0.0, -0.30), 0.44 * u).fill_color(hex(0xf4ffe8)).fill();
            // Top highlight dot.
            circle(p, at(-0.16, -0.46), 0.16 * u).fill_color(hex(0xffffff)).fill()
        }
        Resource::Stone => {
            // Faceted chunky Tiny Swords boulders/crags with crisp ink outline.
            let back = [at(-0.02, 0.72), at(0.46, -0.18), at(0.88, 0.25), at(0.84, 0.72)];
            p = poly(p, &back).fill_color(hex(0xd2dce6)).fill().stroke();
            let front = [
                at(-0.84, 0.72),
                at(-0.62, -0.18),
                at(-0.12, -0.78),
                at(0.36, -0.18),
                at(0.56, 0.72),
            ];
            p = poly(p, &front).fill_color(hex(0xf7fafc)).fill();
            // Shaded right stone face.
            p = poly(p, &[at(-0.12, -0.78), at(0.36, -0.18), at(0.56, 0.72), at(0.04, 0.72), at(0.02, -0.05)])
                .fill_color(hex(0xb8c6d4))
                .fill();
            p = poly(p, &front).stroke();
            // Sunlit peak gleam.
            poly(p, &[at(-0.12, -0.66), at(-0.42, -0.15), at(-0.08, -0.22)])
                .fill_color(hex(0xffffff))
                .fill()
        }
        Resource::Food => {
            // Plump tied Tiny Swords golden wheat sheaf.
            let stalks = [
                at(-0.48, 0.80),
                at(-0.22, 0.08),
                at(-0.68, -0.66),
                at(0.0, -0.84),
                at(0.68, -0.66),
                at(0.22, 0.08),
                at(0.48, 0.80),
            ];
            p = poly(p, &stalks).fill_color(hex(0xfff5c2)).fill().stroke();
            // Plump wheat grain ears at top.
            for (dx, dy, rot) in [(-0.36, -0.46, -0.42), (0.36, -0.46, 0.42), (0.0, -0.56, 0.0)] {
                p = ellipse(p, at(dx, dy), 0.18 * u, 0.34 * u, rot)
                    .fill_color(hex(0xfffbe0))
                    .fill()
                    .stroke();
            }
            // Crimson medieval tie sash around waist.
            rrect(p, at(0.0, 0.14), 0.62 * u, 0.24 * u, 0.08 * u)
                .fill_color(hex(0xd94343))
                .fill()
                .stroke()
        }
        Resource::Iron => {
            // Stacked gleaming cel-shaded steel ingots.
            let ingot = |mut p: Painter, cx: f32, cy: f32| {
                let body = [
                    at(cx - 0.56, cy + 0.26),
                    at(cx + 0.56, cy + 0.26),
                    at(cx + 0.38, cy - 0.22),
                    at(cx - 0.38, cy - 0.22),
                ];
                p = poly(p, &body).fill_color(hex(0xeaf1f8)).fill();
                // Shaded right facet.
                p = poly(
                    p,
                    &[
                        at(cx + 0.56, cy + 0.26),
                        at(cx + 0.38, cy - 0.22),
                        at(cx + 0.18, cy - 0.22),
                        at(cx + 0.28, cy + 0.26),
                    ],
                )
                .fill_color(hex(0x9fb0c2))
                .fill();
                // Top specular strip.
                p = poly(
                    p,
                    &[
                        at(cx - 0.32, cy - 0.14),
                        at(cx + 0.16, cy - 0.14),
                        at(cx + 0.20, cy + 0.0),
                        at(cx - 0.36, cy + 0.0),
                    ],
                )
                .fill_color(hex(0xffffff))
                .fill();
                poly(p, &body).stroke()
            };
            p = ingot(p, -0.34, 0.44);
            p = ingot(p, 0.34, 0.44);
            ingot(p, 0.0, -0.14)
        }
        Resource::Mana => {
            // Faceted glowing arcane crystal gem inside the badge.
            let drop = [
                at(0.0, -0.88),
                at(0.56, -0.02),
                at(0.42, 0.64),
                at(0.0, 0.86),
                at(-0.42, 0.64),
                at(-0.56, -0.02),
            ];
            p = poly(p, &drop).fill_color(hex(0xdcf5ff)).fill();
            p = poly(p, &[at(0.0, -0.88), at(0.56, -0.02), at(0.42, 0.64), at(0.0, 0.86)])
                .fill_color(hex(0x7fd2ff))
                .fill();
            p = poly(p, &[at(0.0, -0.70), at(-0.34, -0.04), at(-0.08, 0.04)])
                .fill_color(hex(0xffffff))
                .fill();
            poly(p, &drop).stroke()
        }
    }
}

// ----- Backgrounds -----

/// A `w` × `h` Tiny Swords turquoise sea of hexagonal water tiles with softened
/// borders and wave crests plus a subtle radial vignette that draws focus toward
/// the centered logo and menu.
pub fn water_tiles(p: Painter, w: f32, h: f32) -> Painter {
    const R: f32 = 36.0;
    let (dx, dy) = (R * 3f32.sqrt(), R * 1.5);
    let mut p = p.fill_color(hex(0x247387)).fill_rect(0.0, 0.0, w, h);
    for row in -1..(h / dy) as i32 + 2 {
        for col in -1..(w / dx) as i32 + 2 {
            let c = (col as f32 * dx + if row % 2 != 0 { dx / 2.0 } else { 0.0 }, row as f32 * dy);
            let seed = (row + 1) as u32 * 131 + (col + 1) as u32;
            let top = palette::lighten(0x2f8fa4, 0.08 * hash01(seed));
            p = poly(p, &hex_points(c, R * 0.96))
                .fill_style(vgrad(c.1 - R, c.1 + R, top, palette::shade(top, 0.89)))
                .fill()
                .stroke_color(hexa(0xb8eef0, 0.08))
                .line_width(1.0)
                .stroke();
            p = p.stroke_color(hexa(0xdaf6f8, 0.085)).line_width(1.25).line_cap(LineCap::Round);
            for i in 0..2 {
                let at = (c.0 + (hash01(seed * 7 + i) - 0.5) * R * 0.85, c.1 + (hash01(seed * 11 + i) - 0.5) * R * 0.72);
                let r = R * (0.14 + 0.08 * hash01(seed * 13 + i));
                p = p.begin_path().arc(at.0, at.1, r, PI * 1.18, PI * 1.82).stroke();
                p = p.begin_path().arc(at.0 + r * 1.25, at.1 + r * 0.08, r * 0.78, PI * 1.2, PI * 1.8).stroke();
            }
        }
    }
    let middle = point(px(w * 0.5), px(h * 0.46));
    let edges = CanvasGradient::radial(middle, px(0.0), middle, px(w.max(h) * 0.78))
        .add_color_stop(percentage(0.0), hexa(0x092430, 0.02))
        .add_color_stop(percentage(0.45), hexa(0x092330, 0.14))
        .add_color_stop(percentage(0.78), hexa(0x071b26, 0.42))
        .add_color_stop(percentage(1.0), hexa(0x05131c, 0.64));
    p.fill_style(edges).fill_rect(0.0, 0.0, w, h)
}

/// Minimal user silhouette icon for the home screen profile button.
pub fn profile_icon(p: Painter, s: f32, color: u32) -> Painter {
    let p = p.stroke_color(hex(color)).line_width(s * 0.095).line_cap(LineCap::Round);
    let p = circle(p, (s * 0.5, s * 0.34), s * 0.16).stroke();
    p.begin_path().arc(s * 0.5, s * 0.91, s * 0.33, PI * 1.14, PI * 1.86).stroke()
}

/// Minimal gear icon for the home screen settings button.
pub fn gear_icon(p: Painter, s: f32, color: u32) -> Painter {
    let c = s * 0.5;
    let mut p = p.stroke_color(hex(color)).line_width(s * 0.09).line_cap(LineCap::Round);
    p = circle(p, (c, c), s * 0.13).stroke();
    p = circle(p, (c, c), s * 0.27).stroke();
    p = p.line_width(s * 0.11);
    for i in 0..8 {
        let a = i as f32 * TAU / 8.0;
        let (dx, dy) = (a.cos(), a.sin());
        p = p
            .begin_path()
            .move_to(c + dx * s * 0.29, c + dy * s * 0.29)
            .line_to(c + dx * s * 0.40, c + dy * s * 0.40)
            .stroke();
    }
    p
}

/// Chunky Tiny Swords medieval gold crown with ruby jewel & dark ink outline.
pub fn crown_icon(p: Painter, w: f32, h: f32) -> Painter {
    let at = |x: f32, y: f32| (x * w, y * h);
    let body = [
        at(0.14, 0.78),
        at(0.08, 0.32),
        at(0.32, 0.52),
        at(0.50, 0.18),
        at(0.68, 0.52),
        at(0.92, 0.32),
        at(0.86, 0.78),
    ];
    let mut p = ink_pen(p, (h * 0.055).max(1.3));
    p = poly(p, &body)
        .fill_style(vgrad(h * 0.16, h * 0.80, 0xffe478, 0xd8961c))
        .fill()
        .stroke();
    // Cel-shaded shadow on right half.
    p = poly(p, &[at(0.50, 0.18), at(0.68, 0.52), at(0.92, 0.32), at(0.86, 0.78), at(0.50, 0.78)])
        .fill_color(hexa(0x9a5c08, 0.24))
        .fill();
    p = poly(p, &body).stroke();
    // Base band with central ruby gem.
    p = rrect(p, (w * 0.5, h * 0.82), w * 0.78, h * 0.16, h * 0.07)
        .fill_color(hex(0xd9961e))
        .fill()
        .stroke();
    p = circle(p, at(0.50, 0.82), h * 0.065).fill_color(hex(0xd94343)).fill();
    // Three chunky golden finials.
    for (fx, fy, r) in [(0.08, 0.27, 0.075), (0.50, 0.14, 0.09), (0.92, 0.27, 0.075)] {
        p = circle(p, at(fx, fy), h * r)
            .fill_color(hex(0xfff0a0))
            .fill()
            .stroke();
    }
    p
}

/// Minimal checkmark icon for concise benefit checklists.
pub fn check_icon(p: Painter, s: f32, color: u32) -> Painter {
    p.stroke_color(hex(color))
        .line_width(s * 0.15)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(s * 0.16, s * 0.52)
        .line_to(s * 0.40, s * 0.76)
        .line_to(s * 0.84, s * 0.26)
        .stroke()
}

/// Minimal close ("x") icon for modal dismiss buttons.
pub fn close_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lo = s * 0.24;
    let hi = s * 0.76;
    p.stroke_color(hex(color))
        .line_width(s * 0.125)
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(lo, lo)
        .line_to(hi, hi)
        .move_to(hi, lo)
        .line_to(lo, hi)
        .stroke()
}

/// Minimal right-facing chevron icon for selectable list cards.
pub fn chevron_right_icon(p: Painter, s: f32, color: u32) -> Painter {
    p.stroke_color(hex(color))
        .line_width(s * 0.13)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(s * 0.36, s * 0.22)
        .line_to(s * 0.66, s * 0.50)
        .line_to(s * 0.36, s * 0.78)
        .stroke()
}

/// Minimal downward-facing chevron icon for expandable sections.
pub fn chevron_down_icon(p: Painter, s: f32, color: u32) -> Painter {
    p.stroke_color(hex(color))
        .line_width(s * 0.13)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(s * 0.22, s * 0.36)
        .line_to(s * 0.50, s * 0.66)
        .line_to(s * 0.78, s * 0.36)
        .stroke()
}

/// Compact two-sheet scroll copy icon in King's Cove ink stroke style.
pub fn copy_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lw = (s * 0.11).max(1.2);
    let mut p = p
        .stroke_color(hex(color))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);
    // Back sheet (top-left L-edge peeking out behind front sheet).
    p = p
        .begin_path()
        .move_to(s * 0.20, s * 0.64)
        .line_to(s * 0.20, s * 0.22)
        .line_to(s * 0.62, s * 0.22)
        .stroke();
    // Front sheet.
    rrect(p, (s * 0.56, s * 0.58), s * 0.48, s * 0.54, s * 0.08).stroke()
}

/// Compact diagonal quill/pencil icon for inline name editing.
pub fn edit_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lw = (s * 0.11).max(1.2);
    let mut p = p
        .stroke_color(hex(color))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);
    // Angled shaft + pointed tip.
    p = poly(
        p,
        &[
            (s * 0.18, s * 0.82),
            (s * 0.26, s * 0.58),
            (s * 0.68, s * 0.16),
            (s * 0.84, s * 0.32),
            (s * 0.42, s * 0.74),
        ],
    )
    .stroke();
    // Underline baseline.
    p.begin_path().move_to(s * 0.56, s * 0.82).line_to(s * 0.84, s * 0.82).stroke()
}

/// Compact story-scroll icon (unrolled parchment with script lines) for Story Scene replay.
pub fn scroll_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lw = (s * 0.10).max(1.2);
    let mut p = p
        .stroke_color(hex(color))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round);
    // Main parchment body.
    p = rrect(p, (s * 0.50, s * 0.50), s * 0.56, s * 0.68, s * 0.08).stroke();
    // Top & bottom curled scroll rolls.
    p = rrect(p, (s * 0.50, s * 0.18), s * 0.72, s * 0.14, s * 0.07)
        .fill_color(hex(palette::PAPER))
        .fill()
        .stroke();
    p = rrect(p, (s * 0.50, s * 0.82), s * 0.72, s * 0.14, s * 0.07)
        .fill_color(hex(palette::PAPER))
        .fill()
        .stroke();
    // Script lines.
    p = p
        .begin_path()
        .move_to(s * 0.34, s * 0.42)
        .line_to(s * 0.66, s * 0.42)
        .move_to(s * 0.34, s * 0.54)
        .line_to(s * 0.62, s * 0.54)
        .move_to(s * 0.34, s * 0.66)
        .line_to(s * 0.54, s * 0.66)
        .stroke();
    p
}

/// Chunky Tiny Swords device handoff icon: two overlapping slate/parchment screens
/// linked by a golden transfer arrow.
pub fn switch_device_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.075).max(1.1);
    let mut p = ink_pen(p, lw);
    // Back tablet frame (top-right).
    p = rrect(p, (s * 0.60, s * 0.44), s * 0.50, s * 0.56, s * 0.09)
        .fill_color(hex(0x4b7496))
        .fill()
        .stroke();
    p = rrect(p, (s * 0.60, s * 0.41), s * 0.36, s * 0.36, s * 0.04)
        .fill_color(hex(0xdfeff7))
        .fill();
    // Front phone frame (bottom-left).
    p = rrect(p, (s * 0.34, s * 0.60), s * 0.36, s * 0.52, s * 0.08)
        .fill_color(hex(palette::PAPER))
        .fill()
        .stroke();
    p = rrect(p, (s * 0.34, s * 0.57), s * 0.22, s * 0.32, s * 0.03)
        .fill_color(hex(0x63b2c4))
        .fill();
    // Golden handoff arrow crossing from left phone to right tablet.
    p = p
        .stroke_color(hex(palette::INK))
        .line_width((s * 0.14).max(2.2))
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(s * 0.28, s * 0.26)
        .line_to(s * 0.54, s * 0.26)
        .stroke()
        .stroke_color(hex(palette::GOLD))
        .line_width((s * 0.075).max(1.2))
        .stroke();
    let tip = [(s * 0.64, s * 0.26), (s * 0.48, s * 0.14), (s * 0.48, s * 0.38)];
    ink_pen(p, (s * 0.06).max(0.9))
        .pipe_poly(&tip)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke()
}

/// Chunky Tiny Swords circular resync/refresh arrows in ink & medieval steel-teal.
pub fn refresh_icon(p: Painter, s: f32) -> Painter {
    let c = s * 0.5;
    let r = s * 0.31;
    let outer_w = (s * 0.18).max(2.6);
    let inner_w = (s * 0.095).max(1.4);
    let mut p = p.line_cap(LineCap::Round);
    // Upper clockwise arc.
    p = p
        .stroke_color(hex(palette::INK))
        .line_width(outer_w)
        .begin_path()
        .arc(c, c, r, PI * 1.12, PI * 1.92)
        .stroke()
        .stroke_color(hex(0x4b9eb2))
        .line_width(inner_w)
        .stroke();
    // Lower clockwise arc.
    p = p
        .stroke_color(hex(palette::INK))
        .line_width(outer_w)
        .begin_path()
        .arc(c, c, r, PI * 0.12, PI * 0.92)
        .stroke()
        .stroke_color(hex(0x4b9eb2))
        .line_width(inner_w)
        .stroke();
    // Arrowheads at top-right and bottom-left.
    let top_head = [(s * 0.85, s * 0.44), (s * 0.67, s * 0.36), (s * 0.82, s * 0.22)];
    let bot_head = [(s * 0.15, s * 0.56), (s * 0.33, s * 0.64), (s * 0.18, s * 0.78)];
    let lw = (s * 0.06).max(0.9);
    p = ink_pen(p, lw).pipe_poly(&top_head).fill_color(hex(palette::GOLD)).fill().stroke();
    ink_pen(p, lw).pipe_poly(&bot_head).fill_color(hex(palette::GOLD)).fill().stroke()
}

/// Chunky Tiny Swords medieval brass speaker/horn icon for Sound effects.
pub fn sound_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.075).max(1.0);
    let bell = [
        (s * 0.14, s * 0.38),
        (s * 0.32, s * 0.38),
        (s * 0.56, s * 0.18),
        (s * 0.56, s * 0.82),
        (s * 0.32, s * 0.62),
        (s * 0.14, s * 0.62),
    ];
    let mut p = ink_pen(p, lw)
        .pipe_poly(&bell)
        .fill_style(vgrad(s * 0.18, s * 0.82, 0xffe074, 0xc98a22))
        .fill()
        .stroke();
    p = p.stroke_color(hex(palette::INK)).line_width((s * 0.085).max(1.1)).line_cap(LineCap::Round);
    p = p.begin_path().arc(s * 0.58, s * 0.50, s * 0.16, -PI * 0.34, PI * 0.34).stroke();
    p.begin_path().arc(s * 0.58, s * 0.50, s * 0.29, -PI * 0.38, PI * 0.38).stroke()
}

/// Chunky Tiny Swords medieval beamed eighth-notes icon for Music.
pub fn music_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.08).max(1.1);
    let mut p = ink_pen(p, lw);
    // Stems & top beam.
    p = p
        .stroke_color(hex(palette::INK))
        .line_width((s * 0.105).max(1.4))
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(s * 0.38, s * 0.72)
        .line_to(s * 0.38, s * 0.24)
        .line_to(s * 0.80, s * 0.16)
        .line_to(s * 0.80, s * 0.62)
        .stroke();
    // Gold beam fill bar.
    let beam = [(s * 0.38, s * 0.24), (s * 0.80, s * 0.16), (s * 0.80, s * 0.28), (s * 0.38, s * 0.36)];
    p = ink_pen(p, (s * 0.06).max(0.9))
        .pipe_poly(&beam)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    // Two plump noteheads.
    p = ellipse(p, (s * 0.28, s * 0.75), s * 0.15, s * 0.11, -0.3)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    ellipse(p, (s * 0.70, s * 0.66), s * 0.15, s * 0.11, -0.3)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke()
}

/// Chunky Tiny Swords medieval lantern icon for Tips.
pub fn tips_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.075).max(1.0);
    let mut p = ink_pen(p, lw);
    // Hanging ring.
    p = circle(p, (s * 0.50, s * 0.16), s * 0.08).stroke();
    // Lantern cap.
    let cap = [(s * 0.26, s * 0.30), (s * 0.50, s * 0.20), (s * 0.74, s * 0.30)];
    p = poly(p, &cap).fill_color(hex(palette::WOOD)).fill().stroke();
    // Glowing golden lantern glass body.
    p = rrect(p, (s * 0.50, s * 0.54), s * 0.42, s * 0.44, s * 0.08)
        .fill_style(vgrad(s * 0.32, s * 0.76, 0xfff5a8, palette::GOLD))
        .fill()
        .stroke();
    // Inner warm flame glint.
    p = circle(p, (s * 0.50, s * 0.54), s * 0.10).fill_color(hex(0xffffff)).fill();
    // Base rim.
    rrect(p, (s * 0.50, s * 0.80), s * 0.48, s * 0.11, s * 0.04)
        .fill_color(hex(palette::WOOD))
        .fill()
        .stroke()
}

/// Chunky Tiny Swords watchful eye icon for Spectator mode.
pub fn spectator_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.08).max(1.1);
    let eye_path = |p: Painter| {
        p.begin_path()
            .move_to(s * 0.10, s * 0.50)
            .quadratic_curve_to(point(px(s * 0.50), px(s * 0.12)), point(px(s * 0.90), px(s * 0.50)))
            .quadratic_curve_to(point(px(s * 0.50), px(s * 0.88)), point(px(s * 0.10), px(s * 0.50)))
            .close_path()
    };
    let mut p = ink_pen(p, lw);
    p = eye_path(p).fill_color(hex(0xfffdf6)).fill().stroke();
    p = circle(p, (s * 0.50, s * 0.50), s * 0.18)
        .fill_color(hex(0x2f8fa4))
        .fill()
        .stroke();
    p = circle(p, (s * 0.50, s * 0.50), s * 0.08).fill_color(hex(palette::INK)).fill();
    circle(p, (s * 0.44, s * 0.44), s * 0.045).fill_color(hex(0xffffff)).fill()
}

/// Chunky Tiny Swords map-and-dock layout icon for Dock position row.
pub fn dock_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.075).max(1.0);
    let mut p = ink_pen(p, lw);
    p = rrect(p, (s * 0.50, s * 0.50), s * 0.78, s * 0.66, s * 0.10)
        .fill_color(hex(palette::PAPER))
        .fill()
        .stroke();
    // Subtle sea-toned map area.
    p = rrect(p, (s * 0.50, s * 0.39), s * 0.62, s * 0.30, s * 0.04)
        .fill_color(hex(0x63b2c4))
        .fill();
    // Timber dock strip at bottom.
    rrect(p, (s * 0.50, s * 0.69), s * 0.66, s * 0.17, s * 0.04)
        .fill_color(hex(palette::WOOD))
        .fill()
        .stroke()
}

/// Compact 3-option Dock position selector glyph showing Bottom, Left, or Right placement.
pub fn dock_option_icon(p: Painter, w: f32, h: f32, side: crate::state::DockSide, active: bool) -> Painter {
    let border = if active { 0xfff8e6 } else { palette::MUTED };
    let bar = if active { palette::GOLD } else { palette::WOOD };
    let inset = 2.0;
    let fw = w - inset * 2.0;
    let fh = h - inset * 2.0;
    let mut p = rrect(p, (w * 0.5, h * 0.5), fw, fh, 2.5)
        .stroke_color(hex(border))
        .line_width(1.3)
        .stroke();
    let pad = 2.2;
    p = match side {
        crate::state::DockSide::Bottom => rrect(
            p,
            (w * 0.5, h - inset - pad - 1.6),
            fw - pad * 2.0,
            3.2,
            1.2,
        ),
        crate::state::DockSide::Left => rrect(
            p,
            (inset + pad + 2.0, h * 0.5),
            4.0,
            fh - pad * 2.0,
            1.2,
        ),
        crate::state::DockSide::Right => rrect(
            p,
            (w - inset - pad - 2.0, h * 0.5),
            4.0,
            fh - pad * 2.0,
            1.2,
        ),
    };
    p.fill_color(hex(bar)).fill()
}

/// Compact medieval arched exit gate with outward arrow for Leave / End match controls.
pub fn exit_door_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lw = (s * 0.11).max(1.2);
    let p = p
        .stroke_color(hex(color))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        // Left door frame.
        .begin_path()
        .move_to(s * 0.52, s * 0.18)
        .line_to(s * 0.22, s * 0.18)
        .line_to(s * 0.22, s * 0.82)
        .line_to(s * 0.52, s * 0.82)
        .stroke()
        // Outward arrow.
        .begin_path()
        .move_to(s * 0.44, s * 0.50)
        .line_to(s * 0.84, s * 0.50)
        .move_to(s * 0.68, s * 0.34)
        .line_to(s * 0.84, s * 0.50)
        .line_to(s * 0.68, s * 0.66)
        .stroke();
    p
}

/// Compact medieval pennant flag icon for Forfeit map action.
pub fn forfeit_flag_icon(p: Painter, s: f32, color: u32) -> Painter {
    let lw = (s * 0.11).max(1.2);
    let mut p = p
        .stroke_color(hex(color))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(s * 0.24, s * 0.84)
        .line_to(s * 0.24, s * 0.16)
        .stroke();
    let flag = [(s * 0.26, s * 0.20), (s * 0.82, s * 0.34), (s * 0.26, s * 0.52)];
    p = poly(p, &flag).fill_color(hexa(color, 0.22)).fill().stroke();
    p
}

/// Chunky Tiny Swords crossed broadswords icon for the Match mode card.
pub fn swords_icon(p: Painter, s: f32) -> Painter {
    let lw = (s * 0.065).max(1.2);
    let draw_sword = |mut p: Painter, flip: f32| -> Painter {
        let pt = |x: f32, y: f32| {
            let nx = if flip < 0.0 { 1.0 - x } else { x };
            (nx * s, y * s)
        };
        p = ink_pen(p, lw);
        // Chunky tapered steel blade.
        let blade = [pt(0.14, 0.14), pt(0.32, 0.18), pt(0.68, 0.58), pt(0.58, 0.68), pt(0.18, 0.32)];
        p = poly(p, &blade)
            .fill_style(vgrad(s * 0.14, s * 0.68, 0xf8fbff, 0x9fb2c7))
            .fill()
            .stroke();
        // Leather grip.
        let (hx0, hy0) = pt(0.64, 0.64);
        let (hx1, hy1) = pt(0.80, 0.80);
        p = p
            .stroke_color(hex(palette::INK))
            .line_width((s * 0.15).max(2.6))
            .begin_path()
            .move_to(hx0, hy0)
            .line_to(hx1, hy1)
            .stroke()
            .stroke_color(hex(0x8c5228))
            .line_width((s * 0.085).max(1.6))
            .stroke();
        // Golden crossguard.
        let (gx0, gy0) = pt(0.52, 0.74);
        let (gx1, gy1) = pt(0.74, 0.52);
        p = p
            .stroke_color(hex(palette::INK))
            .line_width((s * 0.16).max(2.8))
            .begin_path()
            .move_to(gx0, gy0)
            .line_to(gx1, gy1)
            .stroke()
            .stroke_color(hex(palette::GOLD))
            .line_width((s * 0.095).max(1.8))
            .stroke();
        // Golden pommel.
        circle(p, pt(0.82, 0.82), s * 0.075)
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(lw * 0.9)
            .stroke()
    };
    let p = draw_sword(p, 1.0);
    draw_sword(p, -1.0)
}

/// Chunky Tiny Swords golden chalice trophy icon for the Tournament mode card.
pub fn trophy_icon(p: Painter, s: f32) -> Painter {
    let at = |x: f32, y: f32| (x * s, y * s);
    let lw = (s * 0.06).max(1.2);
    let mut p = ink_pen(p, lw);
    // Bold outlined handles.
    let handles = |p: Painter| {
        p.begin_path()
            .move_to(s * 0.30, s * 0.23)
            .bezier_curve_to(
                point(px(s * 0.12), px(s * 0.22)),
                point(px(s * 0.13), px(s * 0.46)),
                point(px(s * 0.34), px(s * 0.46)),
            )
            .move_to(s * 0.70, s * 0.23)
            .bezier_curve_to(
                point(px(s * 0.88), px(s * 0.22)),
                point(px(s * 0.87), px(s * 0.46)),
                point(px(s * 0.66), px(s * 0.46)),
            )
    };
    p = handles(p)
        .stroke_color(hex(palette::INK))
        .line_width((s * 0.14).max(2.4))
        .stroke();
    p = handles(p)
        .stroke_color(hex(palette::GOLD))
        .line_width((s * 0.075).max(1.4))
        .stroke();
    // Stem.
    p = rrect(p, at(0.50, 0.64), s * 0.15, s * 0.20, s * 0.04)
        .fill_color(hex(0xd9971c))
        .fill()
        .stroke_color(hex(palette::INK))
        .line_width(lw)
        .stroke();
    // Cup chalice with bright cel-shaded highlight.
    let cup = |p: Painter| {
        p.begin_path()
            .move_to(s * 0.25, s * 0.16)
            .line_to(s * 0.75, s * 0.16)
            .bezier_curve_to(
                point(px(s * 0.74), px(s * 0.49)),
                point(px(s * 0.62), px(s * 0.59)),
                point(px(s * 0.50), px(s * 0.59)),
            )
            .bezier_curve_to(
                point(px(s * 0.38), px(s * 0.59)),
                point(px(s * 0.26), px(s * 0.49)),
                point(px(s * 0.25), px(s * 0.16)),
            )
            .close_path()
    };
    p = cup(p)
        .fill_style(vgrad(s * 0.16, s * 0.59, 0xffe885, 0xd48e17))
        .fill();
    p = rrect(p, at(0.39, 0.32), s * 0.07, s * 0.22, s * 0.03)
        .fill_color(hexa(0xffffff, 0.55))
        .fill();
    p = cup(p).stroke();
    // Wooden & gold base.
    p = rrect(p, at(0.50, 0.75), s * 0.30, s * 0.09, s * 0.03)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    rrect(p, at(0.50, 0.84), s * 0.48, s * 0.11, s * 0.04)
        .fill_color(hex(palette::WOOD))
        .fill()
        .stroke()
}

// ----- Pieces -----

fn ground_shadow(p: Painter, (x, y): (f32, f32), rx: f32) -> Painter {
    ellipse(p, (x, y), rx, rx * 0.34, 0.0).fill_color(hexa(0x101c26, 0.32)).fill()
}

/// Tiny Swords medieval corner settlements:
/// - Outpost: timber watchtower pavilion with pitched faction shingled roof & pennant.
/// Draws a faction-aware corner settlement:
/// - Human: Outpost / Town / Castle.
/// - Undead (Salt-Bound): Cairn (tide-stones + spectral lantern) / Barrow (burial mound + bone arch) /
///   Bonekeep (slate fortress + twin bone spires & spectral brazier).
pub fn building_for(
    p: Painter,
    (x, y): (f32, f32),
    kind: BuildingKind,
    faction: Faction,
    color: u32,
    u: f32,
    line: f32,
) -> Painter {
    if faction == Faction::Human {
        return building(p, (x, y), kind, color, u, line);
    }
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let slate_lit = 0x8ea0ab;
    let slate_mid = 0x5d707d;
    let slate_dark = 0x3b4a56;
    let bone = 0xf2ede0;
    let bone_shade = 0xd4cbb6;
    let glow = 0x5ef2d6;
    let dark_accent = palette::shade(color, 0.72);
    let lw = (line * 1.1).max(0.25);

    let mut p = ground_shadow(p, at(0.0, 1.2), 2.05 * u);
    p = ink_pen(p, lw);

    match kind {
        BuildingKind::Outpost => {
            // Cairn: weathered slate tide-stones, faction banner pole, and spectral sea-teal lantern.
            p = p.begin_path().move_to(x - 0.1 * u, y - 0.9 * u).line_to(x - 0.1 * u, y - 2.25 * u).stroke();
            p = poly(p, &[at(-0.1, -2.25), at(0.95, -1.98), at(0.75, -1.80), at(-0.1, -1.62)])
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Stacked cairn stones.
            p = rrect(p, at(0.0, 0.88), 2.02 * u, 0.56 * u, 0.22 * u).fill_color(hex(slate_dark)).fill().stroke();
            p = rrect(p, at(-0.04, 0.36), 1.56 * u, 0.58 * u, 0.24 * u).fill_color(hex(slate_mid)).fill().stroke();
            p = rrect(p, at(0.02, -0.14), 1.08 * u, 0.50 * u, 0.22 * u).fill_color(hex(slate_lit)).fill().stroke();
            // Bone horn/crest arching over cairn.
            p = poly(p, &[at(-0.78, 0.20), at(-1.02, -0.62), at(-0.62, -0.34), at(-0.46, 0.20)])
                .fill_color(hex(bone))
                .fill()
                .stroke();
            p = poly(p, &[at(0.78, 0.20), at(1.02, -0.62), at(0.62, -0.34), at(0.46, 0.20)])
                .fill_color(hex(bone_shade))
                .fill()
                .stroke();
            // Glowing spectral lantern niche.
            p = circle(p, at(0.0, 0.22), 0.34 * u).fill_color(hex(0x1e2c33)).fill().stroke();
            circle(p, at(0.0, 0.22), 0.19 * u).fill_color(hex(glow)).fill()
        }
        BuildingKind::Town => {
            // Barrow: vaulted stone burial hall with sloped slate roof, faction ridge banner & bone-arch entrance.
            p = rrect(p, at(0.0, 0.92), 2.38 * u, 0.42 * u, 0.12 * u).fill_color(hex(slate_dark)).fill().stroke();
            let mound = [at(-1.24, 0.82), at(-1.12, -0.22), at(0.0, -1.32), at(1.12, -0.22), at(1.24, 0.82)];
            p = poly(p, &mound).fill_color(hex(slate_mid)).fill();
            p = poly(p, &[at(0.0, -1.32), at(1.12, -0.22), at(1.24, 0.82), at(0.0, 0.82)])
                .fill_color(hex(slate_dark))
                .fill();
            p = poly(p, &mound).stroke();
            // Faction eaves trim & bone ridge crest.
            let roof = [at(-1.38, -0.14), at(0.0, -1.48), at(1.38, -0.14), at(1.02, -0.02), at(0.0, -0.96), at(-1.02, -0.02)];
            p = poly(p, &roof).fill_color(hex(color)).fill().stroke();
            p = poly(p, &[at(-0.34, -1.24), at(0.0, -1.86), at(0.34, -1.24)]).fill_color(hex(bone)).fill().stroke();
            // Glowing crypt doorway framed in ivory ribs.
            p = rrect(p, at(0.0, 0.34), 0.92 * u, 0.98 * u, 0.38 * u).fill_color(hex(bone)).fill().stroke();
            p = rrect(p, at(0.0, 0.40), 0.62 * u, 0.78 * u, 0.26 * u).fill_color(hex(0x16242b)).fill().stroke();
            circle(p, at(0.0, 0.28), 0.20 * u).fill_color(hex(glow)).fill()
        }
        BuildingKind::City => {
            // Bonekeep: towering slate citadel with twin horned bone spires, faction drapes & glowing soul-gate.
            p = rrect(p, at(0.0, 0.98), 2.74 * u, 0.42 * u, 0.10 * u).fill_color(hex(slate_dark)).fill().stroke();
            // Left & right slate towers.
            p = rrect(p, at(-0.92, -0.04), 0.86 * u, 1.88 * u, 0.10 * u).fill_color(hex(slate_lit)).fill().stroke();
            p = rrect(p, at(0.92, -0.04), 0.86 * u, 1.88 * u, 0.10 * u).fill_color(hex(slate_mid)).fill().stroke();
            // Central keep wall.
            p = rrect(p, at(0.0, 0.18), 1.48 * u, 1.48 * u, 0.10 * u).fill_color(hex(slate_mid)).fill().stroke();
            // Steep faction-colored spires topped with pale bone horns.
            for (sx, col) in [(-0.92_f32, color), (0.92_f32, dark_accent)] {
                p = poly(p, &[at(sx - 0.54, -0.94), at(sx, -2.02), at(sx + 0.54, -0.94)])
                    .fill_color(hex(col))
                    .fill()
                    .stroke();
                p = poly(p, &[at(sx - 0.18, -1.68), at(sx, -2.38), at(sx + 0.18, -1.68)])
                    .fill_color(hex(bone))
                    .fill()
                    .stroke();
            }
            // Center banner & spectral brazier.
            p = p.begin_path().move_to(x, y - 0.56 * u).line_to(x, y - 1.72 * u).stroke();
            p = poly(p, &[at(0.0, -1.72), at(0.84, -1.46), at(0.0, -1.16)]).fill_color(hex(color)).fill().stroke();
            // Arched ivory-bone gatehouse with glowing sea-teal mist.
            p = rrect(p, at(0.0, 0.36), 1.06 * u, 1.12 * u, 0.44 * u).fill_color(hex(bone)).fill().stroke();
            p = rrect(p, at(0.0, 0.44), 0.72 * u, 0.88 * u, 0.30 * u).fill_color(hex(0x132229)).fill().stroke();
            p = circle(p, at(0.0, 0.32), 0.24 * u).fill_color(hex(glow)).fill();
            // Glowing tower slits.
            p = rrect(p, at(-0.92, -0.20), 0.18 * u, 0.42 * u, 0.08 * u).fill_color(hex(glow)).fill();
            rrect(p, at(0.92, -0.20), 0.18 * u, 0.42 * u, 0.08 * u).fill_color(hex(glow)).fill()
        }
    }
}

/// - Town: stone-and-half-timber medieval cottage with chimney, faction roof & glowing window.
/// - City (Castle): stone masonry fortress with twin crenellated towers, steep faction roofs,
///   arched wooden portcullis gate & fluttering golden banner.
///
/// `u` is the piece's unit (about a ninth of its height).
pub fn building(p: Painter, (x, y): (f32, f32), kind: BuildingKind, color: u32, u: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let roof_lit = palette::lighten(color, 0.16);
    let roof_dark = palette::shade(color, 0.72);
    let stone_lit = 0xdce3ea;
    let stone_mid = 0xb8c3cf;
    let stone_dark = 0x8997a6;
    let cream = 0xf7ecd2;
    let cream_dark = 0xe0cda6;
    let timber = 0x7c4b24;
    let timber_dark = 0x523015;
    let window = 0xffe074;
    let lw = (line * 1.1).max(0.25);

    let mut p = ground_shadow(p, at(0.0, 1.2), 2.05 * u);
    p = ink_pen(p, lw);

    match kind {
        BuildingKind::Outpost => {
            // Flagpole & fluttering faction pennant above the watchtower roof.
            p = p.begin_path().move_to(x, y - 1.35 * u).line_to(x, y - 2.35 * u).stroke();
            p = poly(p, &[at(0.0, -2.35), at(1.05, -2.06), at(0.0, -1.72)])
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Stone plinth & timber watchtower body.
            p = rrect(p, at(0.0, 0.96), 2.05 * u, 0.36 * u, 0.08 * u)
                .fill_color(hex(stone_mid))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, 0.25), 1.68 * u, 1.18 * u, 0.08 * u)
                .fill_color(hex(0xb87b42))
                .fill();
            // Shaded right half of wooden tower.
            p = p.fill_color(hex(0x945e2e)).fill_rect(x + 0.08 * u, y - 0.34 * u, 0.76 * u, 1.18 * u);
            // Cross-beam timber framing.
            p = p.fill_color(hex(timber_dark)).fill_rect(x - 0.84 * u, y - 0.32 * u, 0.22 * u, 1.16 * u);
            p = p.fill_color(hex(timber_dark)).fill_rect(x + 0.62 * u, y - 0.32 * u, 0.22 * u, 1.16 * u);
            p = rrect(p, at(0.0, 0.25), 1.68 * u, 1.18 * u, 0.08 * u).stroke();
            // Warm glowing watchtower window / doorway.
            p = rrect(p, at(0.0, 0.42), 0.56 * u, 0.76 * u, 0.24 * u)
                .fill_color(hex(0x3a2414))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, 0.02), 0.36 * u, 0.32 * u, 0.08 * u)
                .fill_color(hex(window))
                .fill();
            // Overhanging Tiny Swords faction pitched roof.
            let roof = [at(-1.42, -0.14), at(0.0, -1.52), at(1.42, -0.14), at(1.16, 0.02), at(-1.16, 0.02)];
            p = poly(p, &roof).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -1.52), at(1.42, -0.14), at(1.16, 0.02), at(0.0, 0.02)])
                .fill_color(hex(roof_dark))
                .fill();
            // Bright highlight stripe along left roof slope.
            p = poly(p, &[at(-0.08, -1.32), at(-1.12, -0.18), at(-0.82, -0.18), at(-0.02, -1.04)])
                .fill_color(hex(roof_lit))
                .fill();
            poly(p, &roof).stroke()
        }
        BuildingKind::Town => {
            // Stone chimney rising behind the right roof slope.
            p = rrect(p, at(0.82, -1.02), 0.44 * u, 0.85 * u, 0.06 * u)
                .fill_color(hex(stone_mid))
                .fill()
                .stroke();
            // Stone base foundation.
            p = rrect(p, at(0.0, 1.02), 2.48 * u, 0.34 * u, 0.08 * u)
                .fill_color(hex(stone_mid))
                .fill()
                .stroke();
            // Cream half-timber cottage walls.
            let walls = [at(-1.16, -0.14), at(1.16, -0.14), at(1.16, 0.92), at(-1.16, 0.92)];
            p = poly(p, &walls).fill_color(hex(cream)).fill();
            p = poly(p, &[at(0.20, -0.14), at(1.16, -0.14), at(1.16, 0.92), at(0.20, 0.92)])
                .fill_color(hex(cream_dark))
                .fill();
            // Vertical timber corner beams.
            p = p.fill_color(hex(timber)).fill_rect(x - 1.16 * u, y - 0.14 * u, 0.22 * u, 1.06 * u);
            p = p.fill_color(hex(timber)).fill_rect(x + 0.94 * u, y - 0.14 * u, 0.22 * u, 1.06 * u);
            p = poly(p, &walls).stroke();
            // Arched wooden door + iron handle.
            p = p
                .begin_path()
                .move_to(x - 0.68 * u, y + 0.92 * u)
                .line_to(x - 0.68 * u, y + 0.34 * u)
                .arc(x - 0.36 * u, y + 0.34 * u, 0.32 * u, PI, 0.0)
                .line_to(x - 0.04 * u, y + 0.92 * u)
                .close_path()
                .fill_color(hex(timber))
                .fill()
                .stroke();
            // Glowing warm paned cottage window.
            p = rrect(p, at(0.54, 0.38), 0.56 * u, 0.52 * u, 0.08 * u)
                .fill_color(hex(window))
                .fill()
                .stroke();
            p = p
                .begin_path()
                .move_to(x + 0.54 * u, y + 0.12 * u)
                .line_to(x + 0.54 * u, y + 0.64 * u)
                .move_to(x + 0.26 * u, y + 0.38 * u)
                .line_to(x + 0.82 * u, y + 0.38 * u)
                .stroke();
            // Chunky Tiny Swords shingled gable roof in faction colour.
            let roof = [
                at(-1.58, -0.02),
                at(0.0, -1.68),
                at(1.58, -0.02),
                at(1.36, 0.12),
                at(-1.36, 0.12),
            ];
            p = poly(p, &roof).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -1.68), at(1.58, -0.02), at(1.36, 0.12), at(0.0, 0.12)])
                .fill_color(hex(roof_dark))
                .fill();
            p = poly(p, &[at(-0.08, -1.46), at(-1.28, -0.08), at(-0.92, -0.08), at(-0.02, -1.10)])
                .fill_color(hex(roof_lit))
                .fill();
            // Wooden ridge trim along roof bottom.
            p = poly(p, &roof).stroke();
            // Tiny golden roof finial.
            circle(p, at(0.0, -1.68), 0.16 * u).fill_color(hex(palette::GOLD)).fill().stroke()
        }
        BuildingKind::City => {
            // Central elevated keep rising behind the curtain wall with faction pitched turret roof.
            p = rrect(p, at(0.0, -1.10), 1.72 * u, 1.40 * u, 0.06 * u)
                .fill_color(hex(stone_mid))
                .fill()
                .stroke();
            let keep_roof = [at(-1.08, -1.66), at(0.0, -2.68), at(1.08, -1.66)];
            p = poly(p, &keep_roof).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -2.68), at(1.08, -1.66), at(0.0, -1.66)])
                .fill_color(hex(roof_dark))
                .fill();
            p = poly(p, &keep_roof).stroke();

            // Main stone castle silhouette: twin crenellated flanking towers + curtain wall.
            let shape = [
                (-2.10, 1.25),
                (-2.10, -2.18),
                (-1.66, -2.18),
                (-1.66, -1.80),
                (-1.24, -1.80),
                (-1.24, -2.18),
                (-0.82, -2.18),
                (-0.82, -0.64),
                (0.82, -0.64),
                (0.82, -2.18),
                (1.24, -2.18),
                (1.24, -1.80),
                (1.66, -1.80),
                (1.66, -2.18),
                (2.10, -2.18),
                (2.10, 1.25),
            ]
            .map(|(dx, dy)| at(dx, dy));
            p = poly(p, &shape).fill_color(hex(stone_lit)).fill();
            // Shaded right tower and right face of curtain wall.
            p = poly(p, &[at(0.82, -2.18), at(2.10, -2.18), at(2.10, 1.25), at(0.82, 1.25)])
                .fill_color(hex(stone_dark))
                .fill();
            p = poly(p, &[at(-0.82, -0.64), at(0.82, -0.64), at(0.82, 1.25), at(-0.82, 1.25)])
                .fill_color(hex(stone_mid))
                .fill();
            // Faction-colored banner strips draped on both towers for instant team readability.
            for tx in [-1.46, 1.46] {
                p = poly(
                    p,
                    &[
                        at(tx - 0.34, -1.60),
                        at(tx + 0.34, -1.60),
                        at(tx + 0.34, -0.35),
                        at(tx, -0.05),
                        at(tx - 0.34, -0.35),
                    ],
                )
                .fill_color(hex(color))
                .fill()
                .stroke();
            }
            // Subtle stone brick accent marks.
            p = p.fill_color(hexa(0xffffff, 0.45))
                .fill_rect(x - 1.88 * u, y + 0.15 * u, 0.42 * u, 0.22 * u)
                .fill_rect(x - 1.56 * u, y + 0.56 * u, 0.44 * u, 0.22 * u);
            // Outer stone castle ink outline.
            p = poly(p, &shape).stroke();
            // Flagpole & golden banner on left tower (also animated in board.rs).
            p = p.begin_path().move_to(x - 1.4 * u, y - 2.18 * u).line_to(x - 1.4 * u, y - 3.1 * u).stroke();
            p = poly(p, &[at(-1.4, -3.1), at(-0.46, -2.85), at(-1.4, -2.6)])
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            // Arched wooden & iron portcullis gate.
            p = p
                .begin_path()
                .move_to(x - 0.52 * u, y + 1.25 * u)
                .line_to(x - 0.52 * u, y + 0.34 * u)
                .arc(x, y + 0.34 * u, 0.52 * u, PI, 0.0)
                .line_to(x + 0.52 * u, y + 1.25 * u)
                .close_path()
                .fill_color(hex(0x3a2415))
                .fill()
                .stroke();
            // Gate timber plank vertical bars.
            p = p
                .stroke_color(hex(0x6e4726))
                .line_width((lw * 0.65).max(0.7))
                .begin_path()
                .move_to(x - 0.18 * u, y - 0.08 * u)
                .line_to(x - 0.18 * u, y + 1.22 * u)
                .move_to(x + 0.18 * u, y - 0.08 * u)
                .line_to(x + 0.18 * u, y + 1.22 * u)
                .stroke();
            // Glowing arched windows on towers.
            p = ink_pen(p, (lw * 0.75).max(0.8));
            for wx in [-1.46, 1.46] {
                p = rrect(p, at(wx, -1.04), 0.36 * u, 0.52 * u, 0.16 * u)
                    .fill_color(hex(window))
                    .fill()
                    .stroke();
            }
            p
        }
    }
}

/// Winter snow cap overlay drawn cleanly on rooftops/battlements of corner buildings
/// without obscuring the owner's colour. `snow` runs `0.0..=1.0`.
pub fn building_snow(mut p: Painter, (x, y): (f32, f32), kind: BuildingKind, u: f32, line: f32, snow: f32) -> Painter {
    if snow <= 0.02 {
        return p;
    }
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let cap = hexa(0xf5fbff, 0.94 * snow);
    let trim = hexa(0x88a8bd, 0.80 * snow);
    p = p.stroke_color(trim).line_width((line * 0.7).max(0.6)).line_join(LineJoin::Round);
    match kind {
        BuildingKind::Outpost => {
            poly(
                p,
                &[
                    at(-1.38, -0.14),
                    at(0.0, -1.52),
                    at(1.38, -0.14),
                    at(0.84, -0.44),
                    at(0.32, -0.78),
                    at(0.0, -0.62),
                    at(-0.32, -0.78),
                    at(-0.84, -0.44),
                ],
            )
            .fill_color(cap)
            .fill()
            .stroke()
        }
        BuildingKind::Town => {
            poly(
                p,
                &[
                    at(-1.54, -0.02),
                    at(0.0, -1.68),
                    at(1.54, -0.02),
                    at(1.04, -0.34),
                    at(0.48, -0.74),
                    at(0.0, -0.94),
                    at(-0.48, -0.74),
                    at(-1.04, -0.34),
                ],
            )
            .fill_color(cap)
            .fill()
            .stroke()
        }
        BuildingKind::City => {
            // Snow caps across tower merlons, curtain wall top and central keep peak.
            p = poly(p, &[at(-0.78, -1.96), at(0.0, -2.68), at(0.78, -1.96), at(0.0, -2.14)])
                .fill_color(cap)
                .fill()
                .stroke();
            for (x0, x1, yt) in [
                (-2.12, -1.64, -2.20),
                (-1.26, -0.80, -2.20),
                (0.80, 1.26, -2.20),
                (1.64, 2.12, -2.20),
                (-0.84, 0.84, -0.66),
            ] {
                p = rrect(p, at((x0 + x1) * 0.5, yt + 0.14), (x1 - x0) * u, 0.30 * u, 0.12 * u)
                    .fill_color(cap)
                    .fill()
                    .stroke();
            }
            p
        }
    }
}

/// Winter snow cap overlay for specialist tile buildings (Market, Armory, Archery Range, Arcanum, Siegeworks).
pub fn tile_building_snow(
    mut p: Painter,
    (x, y): (f32, f32),
    kind: TileBuildingKind,
    u: f32,
    line: f32,
    snow: f32,
) -> Painter {
    if snow <= 0.02 {
        return p;
    }
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let cap = hexa(0xf5fbff, 0.92 * snow);
    let trim = hexa(0x88a8bd, 0.75 * snow);
    p = p.stroke_color(trim).line_width((line * 0.65).max(0.6)).line_join(LineJoin::Round);
    match kind {
        TileBuildingKind::Market => {
            poly(p, &[at(-1.12, -0.68), at(1.12, -0.68), at(0.98, -1.04), at(-0.98, -1.04)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Armory => {
            poly(p, &[at(-1.02, -0.68), at(1.02, -0.68), at(0.82, -1.06), at(-0.82, -1.06)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::ArcheryRange => {
            poly(p, &[at(-1.10, -0.60), at(0.48, -0.60), at(0.32, -1.02), at(-0.94, -1.02)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Arcanum => {
            poly(p, &[at(-0.68, -0.88), at(0.0, -1.56), at(0.68, -0.88), at(0.22, -1.0), at(-0.22, -1.0)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Siegeworks => {
            poly(p, &[at(-1.02, -0.56), at(0.0, -1.20), at(1.02, -0.56), at(0.42, -0.74), at(-0.42, -0.74)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Tollhouse => {
            poly(p, &[at(-1.08, -0.64), at(1.08, -0.64), at(0.88, -1.04), at(-0.88, -1.04)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::SaltCrypt => {
            poly(p, &[at(-1.02, -0.62), at(0.0, -1.18), at(1.02, -0.62), at(0.40, -0.76), at(-0.40, -0.76)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::RuneVault => {
            poly(p, &[at(-0.66, -0.88), at(0.0, -1.56), at(0.66, -0.88), at(0.22, -1.0), at(-0.22, -1.0)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::WreckYard => {
            poly(p, &[at(-1.04, -0.54), at(0.0, -1.18), at(1.04, -0.54), at(0.44, -0.72), at(-0.44, -0.72)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
    }
}

/// Crisp Tiny Swords seasonal emblem drawn inside HUD pills and popovers.
pub fn season_icon(mut p: Painter, season: Season, (cx, cy): (f32, f32), r: f32) -> Painter {
    let lw = (r * 0.14).max(1.0);
    p = ink_pen(p, lw);
    match season {
        Season::Spring => {
            for i in 0..5 {
                let a = i as f32 * TAU / 5.0 - PI / 2.0;
                p = circle(p, (cx + a.cos() * r * 0.48, cy + a.sin() * r * 0.48), r * 0.36)
                    .fill_color(hex(0xffb7d8))
                    .fill()
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.30).fill_color(hex(palette::GOLD)).fill().stroke()
        }
        Season::Summer => {
            p = p.stroke_color(hex(0xd98614)).line_width((r * 0.22).max(1.4));
            for i in 0..8 {
                let a = i as f32 * TAU / 8.0;
                p = p
                    .begin_path()
                    .move_to(cx + a.cos() * r * 0.56, cy + a.sin() * r * 0.56)
                    .line_to(cx + a.cos() * r * 0.92, cy + a.sin() * r * 0.92)
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.48)
                .fill_color(hex(0xffda4c))
                .fill()
                .stroke_color(hex(palette::INK))
                .line_width(lw)
                .stroke()
        }
        Season::Autumn => {
            let leaf = [
                (cx, cy - r * 0.88),
                (cx + r * 0.68, cy - r * 0.15),
                (cx + r * 0.48, cy + r * 0.52),
                (cx, cy + r * 0.72),
                (cx - r * 0.48, cy + r * 0.52),
                (cx - r * 0.68, cy - r * 0.15),
            ];
            p = poly(p, &leaf)
                .fill_style(vgrad(cy - r, cy + r, 0xf79428, 0xc73c1c))
                .fill()
                .stroke();
            p.stroke_color(hex(palette::INK))
                .line_width(lw)
                .begin_path()
                .move_to(cx, cy - r * 0.45)
                .line_to(cx, cy + r * 0.92)
                .stroke()
        }
        Season::Winter => {
            p = p.stroke_color(hex(0x3a88bf)).line_width((r * 0.22).max(1.4));
            for i in 0..3 {
                let a = i as f32 * PI / 3.0;
                p = p
                    .begin_path()
                    .move_to(cx - a.cos() * r * 0.86, cy - a.sin() * r * 0.86)
                    .line_to(cx + a.cos() * r * 0.86, cy + a.sin() * r * 0.86)
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.28)
                .fill_color(hex(0xeaf8ff))
                .fill()
                .stroke_color(hex(palette::INK))
                .line_width(lw * 0.85)
                .stroke()
        }
    }
}

/// Tiny Swords Warrior (Knight): chibi steel-helmed knight with sweeping
/// faction plume, cel-shaded armor & tunic, round shield on left and raised
/// gleaming broadsword on right.
/// Animated standing Knight: planted boots, steady heroic breathe, fluttering
/// helmet plume, and counter-phase shield & broadsword sway.
pub fn knight_animated(p: Painter, (x, y): (f32, f32), color: u32, r: f32, line: f32, time: f32) -> Painter {
    let active = if time == 0.0 { 0.0 } else { 1.0 };
    let bob = active * (time * 2.8).sin() * 0.048 * r;
    let arm = active * (time * 2.8 + 1.1).sin() * 0.055 * r;
    let plume_sway = active * (time * 3.8 + 0.5).sin() * 0.065 * r;
    let base = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
    let sword = |dx: f32, dy: f32| (x + dx * r, y + dy * r + arm);
    let shield = |dx: f32, dy: f32| (x + dx * r, y + dy * r - arm * 0.7);
    let lw = (line * 1.1).max(0.25);
    let dark = palette::shade(color, 0.70);
    let lit = palette::lighten(color, 0.22);

    let mut p = ground_shadow(p, base(0.0, 1.02), 1.02 * r);
    p = ink_pen(p, lw);

    // Raised broadsword behind right arm.
    let blade = [
        sword(0.58, 0.14),
        sword(0.78, -0.82),
        sword(0.94, -1.02),
        sword(1.04, -0.78),
        sword(0.84, 0.18),
    ];
    p = poly(p, &blade)
        .fill_style(vgrad(y - r + arm, y + 0.2 * r + arm, 0xf8fbff, 0xa8bacb))
        .fill()
        .stroke();
    // Golden sword crossguard & pommel.
    p = poly(p, &[sword(0.46, 0.08), sword(0.98, 0.22), sword(0.94, 0.36), sword(0.42, 0.22)])
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();

    // Cute chunky boots planted on the ground.
    p = rrect(p, base(-0.26, 0.86), 0.36 * r, 0.28 * r, 0.10 * r)
        .fill_color(hex(0x4a311c))
        .fill()
        .stroke();
    p = rrect(p, base(0.24, 0.86), 0.36 * r, 0.28 * r, 0.10 * r)
        .fill_color(hex(0x4a311c))
        .fill()
        .stroke();

    // Faction surcoat / armored torso.
    p = rrect(p, at(0.0, 0.36), 1.08 * r, 0.90 * r, 0.30 * r)
        .fill_color(hex(color))
        .fill();
    // Shaded right torso side.
    p = rrect(p, at(0.24, 0.38), 0.56 * r, 0.82 * r, 0.20 * r)
        .fill_color(hex(dark))
        .fill();
    p = rrect(p, at(0.0, 0.36), 1.08 * r, 0.90 * r, 0.30 * r).stroke();
    // Leather belt & gold buckle.
    p = rrect(p, at(0.0, 0.54), 1.04 * r, 0.20 * r, 0.05 * r)
        .fill_color(hex(0x5c361a))
        .fill()
        .stroke();
    p = rrect(p, at(0.0, 0.54), 0.24 * r, 0.22 * r, 0.04 * r)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();

    // Sweeping faction helmet crest/plume fluttering gently behind helmet.
    let plume = [
        at(-0.08, -0.94),
        (x - 0.42 * r - plume_sway * 0.4, y - 1.24 * r + bob + plume_sway * 0.5),
        (x - 0.78 * r - plume_sway, y - 0.98 * r + bob + plume_sway * 0.6),
        (x - 0.56 * r - plume_sway * 0.5, y - 0.64 * r + bob + plume_sway * 0.3),
        at(-0.14, -0.66),
    ];
    p = poly(p, &plume).fill_color(hex(color)).fill();
    p = poly(
        p,
        &[
            at(-0.14, -0.92),
            (x - 0.42 * r - plume_sway * 0.4, y - 1.16 * r + bob + plume_sway * 0.5),
            (x - 0.62 * r - plume_sway * 0.7, y - 0.96 * r + bob + plume_sway * 0.5),
            at(-0.34, -0.84),
        ],
    )
    .fill_color(hex(lit))
    .fill();
    p = poly(p, &plume).stroke();

    // Big chibi steel dome helmet.
    p = circle(p, at(0.0, -0.34), 0.56 * r)
        .fill_style(vgrad(y - 0.9 * r + bob, y + 0.22 * r + bob, 0xf2f7fc, 0x9aaaba))
        .fill()
        .stroke();
    // Helmet specular highlight.
    p = ellipse(p, at(-0.18, -0.60), 0.16 * r, 0.09 * r, -0.4)
        .fill_color(hexa(0xffffff, 0.8))
        .fill();
    // Dark visor slot with cute fierce glinting eyes.
    p = rrect(p, at(0.04, -0.26), 0.72 * r, 0.26 * r, 0.10 * r)
        .fill_color(hex(0x181d29))
        .fill();
    p = circle(p, at(-0.10, -0.26), 0.075 * r).fill_color(hex(0xfff6d6)).fill();
    p = circle(p, at(0.20, -0.26), 0.075 * r).fill_color(hex(0xfff6d6)).fill();

    // Chunky round steel-rimmed faction shield held on the left.
    p = circle(p, shield(-0.64, 0.34), 0.44 * r)
        .fill_color(hex(0xdce5ee))
        .fill()
        .stroke();
    p = circle(p, shield(-0.64, 0.34), 0.31 * r)
        .fill_color(hex(color))
        .fill()
        .stroke();
    // Central gold boss on shield.
    circle(p, shield(-0.64, 0.34), 0.11 * r)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke()
}

/// The colours of a spell: its fill, its deep tone and its glow.
pub fn spell_colors(spell: Spell) -> (u32, u32, u32) {
    match spell {
        Spell::Frost => (0xcfeeff, 0x2478b8, 0x96dcff),
        Spell::HexWard => (0xdbeeff, 0x2a6fb8, 0x7ec8ff),
        Spell::Bounty => (0xffe88c, 0xc27b14, 0xffd447),
        Spell::Lure => (0xffd6cc, 0xb53828, 0xff8264),
        Spell::Windfall => (0xfff2c4, 0xb87308, 0xffcc42),
        Spell::Luck => (0xd0f7dc, 0x228748, 0x6ae698),
        Spell::Ward => (0xdce4ff, 0x364ca8, 0x8ea8ff),
        Spell::Mend => (0xd2f8e3, 0x1e8f4c, 0x6ae89e),
        Spell::Bolt => (0xe4dfff, 0x613bc2, 0xb8a3ff),
        Spell::Shatter => (0xffdac4, 0xc2381a, 0xff8652),
        Spell::SummonWolf => (0xe2e8f0, 0x475569, 0x94a3b8),
        Spell::SummonGiant => (0xf4e3cc, 0x824c1c, 0xdaa466),
        // Undead (Salt-Bound) spells — ghostly sea-teal, pale bone, and deep abyssal violet.
        Spell::TideReap => (0xc4f8ec, 0x0f766e, 0x5eead4),
        Spell::SeaMist => (0xd2f1f8, 0x1e607a, 0x7dd3fc),
        Spell::PressGang => (0xe7e1d3, 0x4b3f35, 0xcabca0),
        Spell::GraveHex => (0xd8f5ec, 0x1e5c58, 0x4ae0b5),
        Spell::KnitBone => (0xd8faee, 0x16806c, 0x64f0cc),
        Spell::FogShroud => (0xcce8f0, 0x1c5268, 0x76d6e6),
        Spell::Siphon => (0xe8d9ff, 0x5b2ca8, 0xb88cff),
        Spell::RuinTide => (0xd5d8ff, 0x2f3b96, 0x7d8aff),
        Spell::RaiseDead => (0xc8f4ff, 0x1a5f82, 0x67e8f9),
        Spell::RaiseSeaColossus => (0xebe5d5, 0x334155, 0x94d8c8),
    }
}

/// A six-armed snowflake of radius `r`.
pub fn snowflake(mut p: Painter, (x, y): (f32, f32), r: f32, color: u32, width: f32) -> Painter {
    p = p.stroke_color(hex(color)).line_width(width).line_cap(LineCap::Round);
    for i in 0..6 {
        let a = i as f32 * PI / 3.0 - PI / 2.0;
        let (dx, dy) = (a.cos(), a.sin());
        p = p.begin_path().move_to(x, y).line_to(x + dx * r, y + dy * r).stroke();
        let (bx, by) = (x + dx * r * 0.55, y + dy * r * 0.55);
        for side in [-1.0, 1.0] {
            let b = a + side * 0.75;
            p = p.begin_path().move_to(bx, by).line_to(bx + b.cos() * r * 0.32, by + b.sin() * r * 0.32).stroke();
        }
    }
    p
}

/// A four-pointed sparkle of radius `r`.
pub fn sparkle(p: Painter, (x, y): (f32, f32), r: f32) -> Painter {
    let k = r * 0.24;
    poly(
        p,
        &[
            (x, y - r),
            (x + k, y - k),
            (x + r, y),
            (x + k, y + k),
            (x, y + r),
            (x - k, y + k),
            (x - r, y),
            (x - k, y - k),
        ],
    )
}

/// Chunky Tiny Swords arrow centered on `pos`, pointing along `angle` (radians),
/// total length `len`, with timber shaft, gleaming steel broadhead, and
/// faction-colored feather fletching.
pub fn arrow(
    mut p: Painter,
    (x, y): (f32, f32),
    angle: f32,
    len: f32,
    fletch_color: u32,
    line: f32,
) -> Painter {
    let half = len * 0.5;
    let lw = (line * 1.15).max(0.4);
    let shaft_w = (len * 0.105).max(1.8);
    let head_len = len * 0.30;
    let head_w = len * 0.165;
    let fletch_len = len * 0.28;
    let fletch_w = len * 0.16;

    p = p.save().translate(x, y).rotate(angle);
    p = ink_pen(p, lw);

    // Twin angled feather fletchings at the tail (cream inner barb + faction outer tip).
    for side in [-1.0_f32, 1.0] {
        let f_pts = [
            (-half + fletch_len * 0.92, side * shaft_w * 0.40),
            (-half + fletch_len * 0.18, side * fletch_w),
            (-half - len * 0.04, side * fletch_w * 0.92),
            (-half + fletch_len * 0.12, side * shaft_w * 0.35),
        ];
        p = poly(p, &f_pts).fill_color(hex(fletch_color)).fill();
        let inner = [
            (-half + fletch_len * 0.80, side * shaft_w * 0.42),
            (-half + fletch_len * 0.42, side * fletch_w * 0.72),
            (-half + fletch_len * 0.28, side * shaft_w * 0.38),
        ];
        p = poly(p, &inner).fill_color(hex(0xfffaf0)).fill();
        p = poly(p, &f_pts).stroke();
    }

    // Warm wooden arrow shaft with dark ink border.
    p = rrect(p, (-head_len * 0.22, 0.0), len * 0.76, shaft_w, shaft_w * 0.45)
        .fill_color(hex(0xa86b32))
        .fill()
        .stroke();
    // Subtle sunlit top strip along shaft.
    p = p
        .fill_color(hexa(0xf4d299, 0.75))
        .fill_rect(-half + fletch_len * 0.5, -shaft_w * 0.30, len * 0.48, shaft_w * 0.26);

    // Chunky triangular steel broadhead tip with 2-tone cel shading.
    let tip_x = half;
    let base_x = half - head_len;
    let head = [
        (tip_x, 0.0),
        (base_x, -head_w),
        (base_x + head_len * 0.24, 0.0),
        (base_x, head_w),
    ];
    p = poly(p, &head).fill_color(hex(0xf2f7fc)).fill();
    p = poly(p, &[(tip_x, 0.0), (base_x + head_len * 0.24, 0.0), (base_x, head_w)])
        .fill_color(hex(0x9fb0c2))
        .fill();
    p = poly(p, &head).stroke();
    p.restore()
}

/// Tiny Swords Warrior-inspired curved crescent sword/club smear arc centered on
/// `(cx, cy)` with radius `r`, sweeping from `start_ang` through `sweep` radians
/// (positive = clockwise, negative = counter-clockwise).
#[allow(clippy::too_many_arguments)]
pub fn slash_arc(
    mut p: Painter,
    (cx, cy): (f32, f32),
    r: f32,
    start_ang: f32,
    sweep: f32,
    thickness: f32,
    accent: u32,
    alpha: f32,
) -> Painter {
    if alpha <= 0.01 || sweep.abs() <= 0.02 {
        return p;
    }
    let steps = 14usize;
    let mut outer = Vec::with_capacity(steps + 1);
    let mut inner = Vec::with_capacity(steps + 1);
    let mut core_outer = Vec::with_capacity(steps + 1);
    let mut core_inner = Vec::with_capacity(steps + 1);

    for i in 0..=steps {
        let u = i as f32 / steps as f32;
        let a = start_ang + sweep * u;
        // Taper sharply at tail (`u=0`), swell thick near leading edge (`u=0.78`), point sharply at tip (`u=1.0`).
        let profile = (u.powf(0.65) * (1.0 - u).powf(0.32) * 2.15).clamp(0.0, 1.0);
        let half_t = thickness * 0.5 * profile;
        let r_out = r + half_t;
        let r_in = (r - half_t * 1.15).max(r * 0.25);
        outer.push((cx + r_out * a.cos(), cy + r_out * a.sin()));
        inner.push((cx + r_in * a.cos(), cy + r_in * a.sin()));

        let c_out = r + half_t * 0.85;
        let c_in = r + half_t * 0.12;
        core_outer.push((cx + c_out * a.cos(), cy + c_out * a.sin()));
        core_inner.push((cx + c_in * a.cos(), cy + c_in * a.sin()));
    }

    let mut crescent = outer;
    crescent.extend(inner.into_iter().rev());
    let mut bright_rim = core_outer;
    bright_rim.extend(core_inner.into_iter().rev());

    // Bold ink shadow rim + accent body + gleaming white leading edge.
    p = poly(p, &crescent)
        .fill_color(hexa(accent, 0.86 * alpha))
        .fill()
        .stroke_color(hexa(palette::INK, 0.78 * alpha))
        .line_width((thickness * 0.13).max(1.2))
        .line_join(LineJoin::Round)
        .stroke();
    poly(p, &bright_rim).fill_color(hexa(0xffffff, 0.94 * alpha)).fill()
}

/// Triple curved feral claw-rend slashes centered at `(cx, cy)`, oriented along `angle`.
pub fn claw_slashes(
    mut p: Painter,
    (cx, cy): (f32, f32),
    angle: f32,
    span: f32,
    progress: f32,
    px1: f32,
) -> Painter {
    let fade = 1.0 - phase(progress, 0.55, 1.0);
    if fade <= 0.01 {
        return p;
    }
    let reach = ease_out(phase(progress, 0.0, 0.45));
    p = p.save().translate(cx, cy).rotate(angle);
    for (idx, offset_y) in [-0.26_f32, 0.0, 0.26].into_iter().enumerate() {
        let len = span * if idx == 1 { 1.0 } else { 0.82 };
        let x0 = -len * 0.5;
        let x1 = x0 + len * reach;
        let y0 = offset_y * span;
        let arch = -0.14 * span * reach;
        let mid_x = (x0 + x1) * 0.5;
        let w = (0.095 * span * (1.0 - progress * 0.45)).max(2.2 * px1);
        let curve = |p: Painter| {
            p.begin_path()
                .move_to(x0, y0 + 0.08 * span)
                .quadratic_curve_to(point(px(mid_x), px(y0 + arch)), point(px(x1), px(y0 - 0.05 * span)))
        };
        p = curve(p)
            .stroke_color(hexa(palette::INK, 0.78 * fade))
            .line_width(w + 2.4 * px1)
            .line_cap(LineCap::Round)
            .stroke();
        p = curve(p)
            .stroke_color(hexa(0xeef6ff, 0.95 * fade))
            .line_width(w)
            .line_cap(LineCap::Round)
            .stroke();
    }
    p.restore()
}

/// Rotating arcane rune circle (outer ring, dashed inner ring, and 6-point hex star)
/// drawn under a casting Mage or around a summoning portal.
pub fn rune_circle(
    mut p: Painter,
    (cx, cy): (f32, f32),
    r: f32,
    rot: f32,
    color: u32,
    alpha: f32,
    px1: f32,
) -> Painter {
    if alpha <= 0.01 || r <= 1.0 {
        return p;
    }
    p = p.save().translate(cx, cy).scale(1.0, 0.72).rotate(rot);
    // Soft arcane glow disc + outer & inner rings.
    p = circle(p, (0.0, 0.0), r)
        .fill_color(hexa(color, 0.14 * alpha))
        .fill()
        .stroke_color(hexa(color, 0.88 * alpha))
        .line_width((2.6 * px1).max(1.2))
        .stroke();
    p = circle(p, (0.0, 0.0), r * 0.76)
        .stroke_color(hexa(0xffffff, 0.78 * alpha))
        .line_width((1.6 * px1).max(0.9))
        .stroke();
    // Two overlaid equilateral triangles forming a 6-point arcane hexagram.
    for offset in [0.0_f32, PI / 3.0] {
        let tri: [(f32, f32); 3] = std::array::from_fn(|i| {
            let a = offset + i as f32 * TAU / 3.0;
            (r * 0.76 * a.cos(), r * 0.76 * a.sin())
        });
        p = poly(p, &tri)
            .stroke_color(hexa(color, 0.72 * alpha))
            .line_width((1.7 * px1).max(0.9))
            .stroke();
    }
    // Six glowing rune nodes around the outer perimeter.
    for i in 0..6u32 {
        let a = i as f32 * TAU / 6.0;
        p = circle(p, (r * 0.90 * a.cos(), r * 0.90 * a.sin()), (r * 0.075).max(1.5 * px1))
            .fill_color(hexa(0xffffff, 0.92 * alpha))
            .fill();
    }
    p.restore()
}

/// Crisp Tiny Swords outlined healing `+` glint matching `FX_HEAL`'s green/gold aesthetic.
pub fn heal_plus(p: Painter, (x, y): (f32, f32), r: f32, color: u32, alpha: f32, line: f32) -> Painter {
    if alpha <= 0.01 || r <= 0.5 {
        return p;
    }
    let arm = r * 0.34;
    let pts = [
        (x - arm, y - r),
        (x + arm, y - r),
        (x + arm, y - arm),
        (x + r, y - arm),
        (x + r, y + arm),
        (x + arm, y + arm),
        (x + arm, y + r),
        (x - arm, y + r),
        (x - arm, y + arm),
        (x - r, y + arm),
        (x - r, y - arm),
        (x - arm, y - arm),
    ];
    poly(p, &pts)
        .fill_color(hexa(color, alpha))
        .fill()
        .stroke_color(hexa(palette::INK, 0.8 * alpha))
        .line_width(line.max(0.9))
        .line_join(LineJoin::Round)
        .stroke()
}

/// A Tiny Swords spell medallion: gold/ink-framed round seal bearing the spell's sign.
pub fn spell_emblem(p: Painter, spell: Spell, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let (fill, deep, _) = spell_colors(spell);
    let lw = (line * 1.15).max(0.25);
    let face = CanvasGradient::radial(point(px(x - 0.3 * r), px(y - 0.35 * r)), px(0.0), point(px(x), px(y)), px(r))
        .add_color_stop(percentage(0.0), hex(0xffffff))
        .add_color_stop(percentage(0.55), hex(fill))
        .add_color_stop(percentage(1.0), hex(palette::shade(fill, 0.80)));
    let p = ink_pen(p, lw);
    let p = circle(p, (x, y), r).fill_style(face).fill().stroke();
    let p = circle(p, (x, y), r * 0.86)
        .stroke_color(hex(deep))
        .line_width((lw * 0.85).max(0.9))
        .stroke();
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let ink = hex(deep);
    let stroke = (r * 0.14).max(line);
    let segment =
        |p: Painter, a: (f32, f32), b: (f32, f32)| p.begin_path().move_to(a.0, a.1).line_to(b.0, b.1).stroke();
    match spell {
        Spell::Frost => snowflake(p, (x, y), r * 0.64, deep, (r * 0.13).max(line)),
        Spell::Bounty => {
            let mut p = p.fill_color(ink);
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                let (r0, r1) = (0.34, if i % 2 == 0 { 0.74 } else { 0.56 });
                p = poly(
                    p,
                    &[
                        at((a - 0.18).cos() * r0, (a - 0.18).sin() * r0),
                        at(a.cos() * r1, a.sin() * r1),
                        at((a + 0.18).cos() * r0, (a + 0.18).sin() * r0),
                    ],
                )
                .fill();
            }
            circle(p, (x, y), r * 0.28).fill_color(hex(0xffffff)).fill().stroke_color(ink).line_width(line).stroke()
        }
        Spell::Lure => {
            let (a, b, c, d) = (at(0.15, 0.58), at(0.15, -0.18), at(0.15, -0.56), at(-0.18, -0.50));
            let (e, f) = (at(-0.44, -0.42), at(-0.38, -0.16));
            p.stroke_color(ink)
                .line_width(stroke * 1.2)
                .begin_path()
                .move_to(a.0, a.1)
                .line_to(b.0, b.1)
                .quadratic_curve_to(point(px(c.0), px(c.1)), point(px(d.0), px(d.1)))
                .quadratic_curve_to(point(px(e.0), px(e.1)), point(px(f.0), px(f.1)))
                .stroke()
        }
        Spell::Luck => {
            let mut p = segment(p.stroke_color(ink).line_width(stroke), at(0.0, 0.05), at(0.22, 0.62));
            p = p.fill_color(ink);
            for (dx, dy) in [(-0.21, -0.21), (0.21, -0.21), (-0.21, 0.21), (0.21, 0.21)] {
                p = circle(p, at(dx, dy), r * 0.24).fill();
            }
            p
        }
        Spell::Windfall => {
            let mut p = p;
            for dy in [0.34, 0.12, -0.10] {
                p = ellipse(p, at(-0.05, dy), r * 0.40, r * 0.14, 0.0)
                    .fill_color(ink)
                    .fill()
                    .stroke_color(hex(0xffe9a0))
                    .line_width(line)
                    .stroke();
            }
            sparkle(p, at(0.40, -0.40), r * 0.24).fill_color(ink).fill()
        }
        Spell::Ward => {
            let shield = [at(-0.48, -0.52), at(0.48, -0.52), at(0.48, 0.0), at(0.0, 0.58), at(-0.48, 0.0)];
            let p = poly(p, &shield).fill_color(ink).fill();
            segment(p.stroke_color(hex(0xffffff)).line_width(stroke * 0.8), at(0.0, -0.36), at(0.0, 0.36))
        }
        Spell::HexWard => {
            let hex_pts = [
                at(0.0, -0.56),
                at(0.48, -0.28),
                at(0.48, 0.28),
                at(0.0, 0.56),
                at(-0.48, 0.28),
                at(-0.48, -0.28),
            ];
            let p = poly(p, &hex_pts).fill_color(ink).fill();
            circle(p, (x, y), r * 0.18).fill_color(hex(0xffffff)).fill()
        }
        Spell::Mend => {
            let p = rrect(p, (x, y), r * 0.34, r * 0.98, r * 0.08).fill_color(ink).fill();
            rrect(p, (x, y), r * 0.98, r * 0.34, r * 0.08).fill_color(ink).fill()
        }
        Spell::Bolt => {
            let bolt = [at(0.14, -0.64), at(-0.34, 0.04), at(0.02, 0.04), at(-0.16, 0.64), at(0.36, -0.08), at(0.02, -0.08)];
            poly(p, &bolt).fill_color(ink).fill()
        }
        Spell::Shatter => {
            let p = star(p, (x, y), r * 0.66).fill_color(ink).fill();
            circle(p, (x, y), r * 0.22).fill_color(hex(0xfff3c0)).fill()
        }
        Spell::SummonWolf => {
            let head = [at(-0.46, -0.52), at(-0.18, -0.18), at(0.18, -0.18), at(0.46, -0.52), at(0.50, 0.12), at(0.0, 0.58), at(-0.50, 0.12)];
            let p = poly(p, &head).fill_color(ink).fill();
            let p = circle(p, at(-0.18, 0.02), r * 0.09).fill_color(hex(0xffffff)).fill();
            circle(p, at(0.18, 0.02), r * 0.09).fill_color(hex(0xffffff)).fill()
        }
        Spell::SummonGiant => {
            let p = circle(p, at(0.0, -0.34), r * 0.25).fill_color(ink).fill();
            let body = [at(-0.50, -0.08), at(0.50, -0.08), at(0.34, 0.58), at(-0.34, 0.58)];
            poly(p, &body).fill_color(ink).fill()
        }
        Spell::TideReap => {
            // Crescent sea-scythe wave.
            let blade = [at(-0.52, -0.18), at(0.08, -0.60), at(0.54, -0.16), at(0.16, -0.26), at(-0.24, 0.08)];
            let p = poly(p, &blade).fill_color(ink).fill();
            segment(p.stroke_color(ink).line_width(stroke), at(0.24, -0.24), at(-0.28, 0.62))
        }
        Spell::SeaMist => {
            let mut p = p.stroke_color(ink).line_width(stroke * 1.05);
            for dy in [-0.28, 0.04, 0.36] {
                p = p
                    .begin_path()
                    .move_to(x - 0.54 * r, y + dy * r)
                    .quadratic_curve_to(point(px(x - 0.16 * r), px(y + (dy - 0.20) * r)), point(px(x), px(y + dy * r)))
                    .quadratic_curve_to(point(px(x + 0.16 * r), px(y + (dy + 0.20) * r)), point(px(x + 0.54 * r), px(y + dy * r)))
                    .stroke();
            }
            p
        }
        Spell::PressGang => {
            // Crisp chibi skull sign.
            let p = circle(p, at(0.0, -0.14), r * 0.44).fill_color(ink).fill();
            let p = rrect(p, at(0.0, 0.34), r * 0.52, r * 0.32, r * 0.08).fill_color(ink).fill();
            let p = circle(p, at(-0.16, -0.14), r * 0.11).fill_color(hex(0xffffff)).fill();
            circle(p, at(0.16, -0.14), r * 0.11).fill_color(hex(0xffffff)).fill()
        }
        Spell::GraveHex => {
            // Hexagonal necrotic ward sigil with spectral skull eyes inside.
            let hex_pts = [
                at(0.0, -0.56),
                at(0.48, -0.28),
                at(0.48, 0.28),
                at(0.0, 0.56),
                at(-0.48, 0.28),
                at(-0.48, -0.28),
            ];
            let p = poly(p, &hex_pts).fill_color(ink).fill();
            let p = circle(p, at(-0.16, -0.06), r * 0.11).fill_color(hex(0x99f6e4)).fill();
            let p = circle(p, at(0.16, -0.06), r * 0.11).fill_color(hex(0x99f6e4)).fill();
            rrect(p, at(0.0, 0.24), r * 0.28, r * 0.12, r * 0.04).fill_color(hex(0x99f6e4)).fill()
        }
        Spell::KnitBone => {
            let p = segment(p.stroke_color(ink).line_width(stroke * 1.4), at(-0.42, -0.42), at(0.42, 0.42));
            let p = segment(p, at(0.42, -0.42), at(-0.42, 0.42));
            circle(p, (x, y), r * 0.20).fill_color(hex(0xffffff)).fill()
        }
        Spell::FogShroud => {
            let shield = [at(-0.48, -0.52), at(0.48, -0.52), at(0.48, 0.0), at(0.0, 0.58), at(-0.48, 0.0)];
            let p = poly(p, &shield).fill_color(ink).fill();
            circle(p, at(0.0, -0.06), r * 0.20).fill_color(hex(0xffffff)).fill()
        }
        Spell::Siphon => {
            let drop = [at(0.0, -0.60), at(0.42, 0.08), at(0.24, 0.54), at(-0.24, 0.54), at(-0.42, 0.08)];
            let p = poly(p, &drop).fill_color(ink).fill();
            circle(p, at(-0.08, 0.10), r * 0.12).fill_color(hex(0xffffff)).fill()
        }
        Spell::RuinTide => {
            let p = star(p, (x, y), r * 0.66).fill_color(ink).fill();
            circle(p, (x, y), r * 0.22).fill_color(hex(0x99f6e4)).fill()
        }
        Spell::RaiseDead => {
            // Twin rising bone skulls emerging from teal necromantic mist.
            let p = ellipse(p, at(0.0, 0.44), r * 0.62, r * 0.20, 0.0).fill_color(hex(0x99f6e4)).fill();
            let p = circle(p, at(-0.26, -0.06), r * 0.28).fill_color(ink).fill();
            let p = circle(p, at(0.26, -0.14), r * 0.30).fill_color(ink).fill();
            let p = circle(p, at(-0.34, -0.08), r * 0.065).fill_color(hex(0xffffff)).fill();
            let p = circle(p, at(-0.18, -0.08), r * 0.065).fill_color(hex(0xffffff)).fill();
            let p = circle(p, at(0.18, -0.16), r * 0.07).fill_color(hex(0xffffff)).fill();
            circle(p, at(0.34, -0.16), r * 0.07).fill_color(hex(0xffffff)).fill()
        }
        Spell::RaiseSeaColossus => {
            let p = circle(p, at(0.0, -0.34), r * 0.28).fill_color(ink).fill();
            let body = [at(-0.56, -0.06), at(0.56, -0.06), at(0.38, 0.58), at(-0.38, 0.58)];
            let p = poly(p, &body).fill_color(ink).fill();
            circle(p, at(0.0, 0.20), r * 0.14).fill_color(hex(0x99f6e4)).fill()
        }
    }
}

/// Chunky Tiny Swords medieval grimoire: violet leather tome with gold corner
/// clasps, cream pages and bright gold star emblem.
pub fn spellbook(p: Painter, w: f32, h: f32) -> Painter {
    let (x0, y0, bw, bh) = (w * 0.18, h * 0.08, w * 0.62, h * 0.84);
    let mut p = ink_pen(p, 1.4);
    // Cream parchment page block sticking out on right.
    p = rrect(p, (x0 + bw - w * 0.01, y0 + bh / 2.0), w * 0.12, bh - h * 0.10, w * 0.03)
        .fill_color(hex(0xfff8e6))
        .fill()
        .stroke();
    // Violet leather cover.
    p = rrect(p, (x0 + bw / 2.0 - w * 0.02, y0 + bh / 2.0), bw, bh, w * 0.08)
        .fill_style(vgrad(y0, y0 + bh, 0x9b6ae6, 0x522e96))
        .fill()
        .stroke();
    // Dark leather spine.
    p = rrect(p, (x0 + w * 0.03, y0 + bh / 2.0), w * 0.10, bh, w * 0.04)
        .fill_color(hex(0x3a1f6e))
        .fill()
        .stroke();
    // Gold latch clasp.
    p = rrect(p, (x0 + bw - w * 0.03, y0 + bh * 0.50), w * 0.12, h * 0.14, w * 0.03)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    // Gold arcane star crest.
    star(p, (x0 + bw * 0.52, y0 + bh * 0.48), bh * 0.24)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke()
}

/// A teardrop of mana centered on `(x, y)`, `s` tall, filled to `fill` (0..=1)
/// from the bottom with an animated liquid surface (`wave_phase` in radians).
pub fn mana_drop(mut p: Painter, (x, y): (f32, f32), s: f32, fill: f32, wave_phase: f32, line: f32) -> Painter {
    let fill = fill.clamp(0.0, 1.0);
    let top = y - s * 0.44;
    let bot = y + s * 0.54;
    let cy = y + s * 0.16;
    let rx = s * 0.38;
    let drop_path = |p: Painter| {
        p.begin_path()
            .move_to(x, top)
            .bezier_curve_to(point(px(x), px(top)), point(px(x + rx), px(y + s * 0.02)), point(px(x + rx), px(cy)))
            .arc(x, cy, rx, 0.0, PI)
            .bezier_curve_to(point(px(x - rx), px(y + s * 0.02)), point(px(x), px(top)), point(px(x), px(top)))
            .close_path()
    };
    p = drop_path(p).fill_style(vgrad(top, bot, 0xfaf2dc, 0xd8cba8)).fill();
    if fill > 0.005 {
        p = drop_path(p.save()).clip();
        let surf_y = bot - fill * (bot - top);
        let amp = if fill > 0.04 && fill < 0.96 {
            s * 0.045 * (1.0 - (fill - 0.5).abs() * 1.4).max(0.25)
        } else {
            0.0
        };
        let liquid = vgrad(surf_y - amp, bot, 0x7fd2ff, 0x266be0);
        if fill >= 0.995 {
            p = p.fill_style(liquid).fill_rect(x - rx * 1.2, top - s * 0.05, rx * 2.4, (bot - top) + s * 0.1);
        } else {
            let left = x - rx * 1.15;
            let right = x + rx * 1.15;
            let steps = 12;
            p = p.begin_path().move_to(left, bot + s * 0.05).line_to(left, surf_y);
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let wx = left + (right - left) * u;
                let wy = surf_y + (u * TAU * 1.25 + wave_phase).sin() * amp;
                p = p.line_to(wx, wy);
            }
            p = p.line_to(right, bot + s * 0.05).close_path().fill_style(liquid).fill();
            p = p.begin_path();
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let wx = left + (right - left) * u;
                let wy = surf_y + (u * TAU * 1.25 + wave_phase).sin() * amp;
                p = if i == 0 { p.move_to(wx, wy) } else { p.line_to(wx, wy) };
            }
            p = p.stroke_color(hexa(0xe0f7ff, 0.90)).line_width((s * 0.036).max(1.2)).stroke();
            for b in 0..4u32 {
                let bx = x + (hash01(b * 31 + 7) - 0.5) * rx * 1.1;
                let rise = ((wave_phase * 0.32 + hash01(b * 17 + 3)) % 1.0 + 1.0) % 1.0;
                let by = bot - rise * (bot - surf_y).max(1.0);
                if by > surf_y + s * 0.04 {
                    p = circle(p, (bx, by), s * (0.025 + 0.018 * hash01(b * 13)))
                        .fill_color(hexa(0xe8f9ff, 0.72))
                        .fill();
                }
            }
        }
        p = p.restore();
    }
    let hi_alpha = 0.36 + 0.44 * fill;
    p = ellipse(p, (x - rx * 0.36, y + s * 0.06), rx * 0.14, rx * 0.34, 0.36)
        .fill_color(hexa(0xffffff, hi_alpha))
        .fill();
    ink_pen(p, (line * 1.15).max(1.0)).pipe_drop(drop_path)
}

trait PipeDrop {
    fn pipe_drop(self, f: impl Fn(Painter) -> Painter) -> Painter;
}
impl PipeDrop for Painter {
    fn pipe_drop(self, f: impl Fn(Painter) -> Painter) -> Painter {
        f(self).stroke()
    }
}

/// A cluster of chunky cel-shaded glowing arcane mana crystals of radius `r`.
pub fn mana_crystal(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let lw = (line * 1.15).max(0.25);
    let mut p = ground_shadow(p, at(0.0, 0.88), 0.96 * r);
    p = ink_pen(p, lw);
    // Left shard.
    let left = [at(-0.78, 0.64), at(-0.92, -0.15), at(-0.52, -0.58), at(-0.22, -0.12), at(-0.28, 0.72)];
    p = poly(p, &left)
        .fill_style(vgrad(y - 0.6 * r, y + 0.7 * r, 0x99e0ff, 0x266be0))
        .fill()
        .stroke();
    // Right shard.
    let right = [at(0.28, 0.72), at(0.22, -0.05), at(0.62, -0.46), at(0.92, 0.05), at(0.75, 0.66)];
    p = poly(p, &right)
        .fill_style(vgrad(y - 0.5 * r, y + 0.7 * r, 0x7fd2ff, 0x1e56b8))
        .fill()
        .stroke();
    // Central prism.
    let main = [at(-0.38, 0.82), at(-0.48, -0.25), at(0.0, -0.96), at(0.48, -0.25), at(0.38, 0.82)];
    p = poly(p, &main).fill_style(vgrad(y - r, y + 0.85 * r, 0xd8f6ff, 0x2e78e6)).fill();
    p = poly(p, &[at(0.0, -0.96), at(-0.48, -0.25), at(-0.14, -0.1), at(0.0, -0.45)])
        .fill_color(hexa(0xffffff, 0.68))
        .fill();
    p = poly(p, &[at(0.0, -0.96), at(0.48, -0.25), at(0.38, 0.82), at(0.06, 0.82), at(0.12, -0.12)])
        .fill_color(hexa(0x163a78, 0.28))
        .fill();
    p = poly(p, &main).stroke();
    sparkle(p, at(-0.16, -0.52), r * 0.26).fill_color(hex(0xffffff)).fill()
}

/// An unfurling Tiny Swords parchment spell scroll of half-width `r`, opened by `open` (0..=1).
pub fn scroll_art(mut p: Painter, (x, y): (f32, f32), r: f32, spell: Option<Spell>, open: f32, line: f32) -> Painter {
    let open = open.clamp(0.15, 1.0);
    let lw = (line * 1.15).max(0.25);
    let half_h = r * (0.28 + 0.58 * open);
    let half_w = r * 0.82;
    p = ground_shadow(p, (x, y + half_h + r * 0.16), r * 0.98);
    p = ink_pen(p, lw);
    p = rrect(p, (x, y), half_w * 2.0, half_h * 2.0, r * 0.08)
        .fill_style(vgrad(y - half_h, y + half_h, 0xfff8e2, 0xe8d3a2))
        .fill()
        .stroke();
    p = rrect(p, (x, y), half_w * 1.74, (half_h * 1.70).max(r * 0.2), r * 0.04)
        .stroke_color(hexa(0x9b6434, 0.45))
        .line_width(line * 0.8)
        .stroke();
    p = ink_pen(p, lw);
    for sy in [-1.0, 1.0] {
        let ry = y + sy * half_h;
        p = rrect(p, (x, ry), half_w * 2.34, r * 0.26, r * 0.12)
            .fill_style(vgrad(ry - r * 0.12, ry + r * 0.12, 0xde9e54, 0x804c20))
            .fill()
            .stroke();
        for sx in [-1.0, 1.0] {
            p = circle(p, (x + sx * half_w * 1.18, ry), r * 0.14)
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
        }
    }
    if let Some(spell) = spell {
        let em_r = r * 0.46 * phase(open, 0.35, 1.0);
        if em_r > 2.0 {
            p = spell_emblem(p, spell, (x, y), em_r, line);
        }
    }
    p
}

/// Chunky Tiny Swords iron ore rock & gleaming stacked bars of radius `r`.
pub fn iron_ore(mut p: Painter, (x, y): (f32, f32), r: f32, gleam: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let lw = (line * 1.15).max(0.25);
    p = ground_shadow(p, at(0.0, 0.82), r * 1.08);
    p = ink_pen(p, lw);
    let rock = [
        at(-0.92, 0.48),
        at(-0.78, -0.32),
        at(-0.22, -0.82),
        at(0.38, -0.70),
        at(0.88, -0.18),
        at(0.92, 0.52),
        at(0.32, 0.78),
        at(-0.42, 0.78),
    ];
    p = poly(p, &rock)
        .fill_style(vgrad(y - 0.82 * r, y + 0.78 * r, 0x909eab, 0x45505e))
        .fill()
        .stroke();
    for vein in [
        [at(-0.56, -0.18), at(-0.24, -0.52), at(0.06, -0.22), at(-0.22, 0.04)],
        [at(0.18, -0.45), at(0.56, -0.22), at(0.46, 0.14), at(0.12, -0.05)],
    ] {
        p = poly(p, &vein)
            .fill_style(vgrad(y - 0.55 * r, y + 0.2 * r, 0xf0f6fc, 0x8697aa))
            .fill()
            .stroke();
    }
    let ingot = |p: Painter, cx: f32, cy: f32| {
        let top = [
            at(cx - 0.36, cy - 0.18),
            at(cx + 0.36, cy - 0.18),
            at(cx + 0.48, cy + 0.18),
            at(cx - 0.48, cy + 0.18),
        ];
        let p = poly(p, &top)
            .fill_style(vgrad(y + (cy - 0.2) * r, y + (cy + 0.2) * r, 0xf7fbff, 0x8696a8))
            .fill()
            .stroke();
        poly(
            p,
            &[
                at(cx - 0.28, cy - 0.12),
                at(cx + 0.26, cy - 0.12),
                at(cx + 0.32, cy + 0.02),
                at(cx - 0.32, cy + 0.02),
            ],
        )
        .fill_color(hexa(0xffffff, 0.55))
        .fill()
    };
    p = ingot(p, -0.34, 0.46);
    p = ingot(p, 0.34, 0.46);
    p = ingot(p, 0.0, 0.12);
    let gx = x + (gleam - 0.5) * 1.4 * r;
    let gy = y - 0.25 * r + (gleam - 0.5) * 0.4 * r;
    let sp = (1.0 - (gleam - 0.5).abs() * 2.0).max(0.0);
    if sp > 0.05 {
        p = sparkle(p, (gx, gy), r * 0.38 * sp).fill_color(hexa(0xffffff, sp)).fill();
    }
    p
}

/// A banded Tiny Swords wooden supply crate of radius `r`.
pub fn supplies_crate(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let lw = (line * 1.15).max(0.25);
    let s = r * 1.48;
    let mut p = ground_shadow(p, (x, y + s * 0.56), s * 0.68);
    p = ink_pen(p, lw);
    p = rrect(p, (x, y + r * 0.12), s, s * 0.90, r * 0.12)
        .fill_style(vgrad(y - r * 0.32, y + r * 0.58, 0xe0a358, 0x8d5724))
        .fill()
        .stroke();
    // Diagonal brace plank.
    p = poly(
        p,
        &[
            (x - s * 0.44, y - r * 0.24),
            (x - s * 0.24, y - r * 0.24),
            (x + s * 0.44, y + r * 0.46),
            (x + s * 0.24, y + r * 0.46),
        ],
    )
    .fill_color(hex(0xc4853e))
    .fill()
    .stroke();
    // Heavy outer wooden frame border.
    p = rrect(p, (x, y + r * 0.12), s, s * 0.90, r * 0.12)
        .stroke_color(hex(palette::WOOD_DARK))
        .line_width(lw * 1.8)
        .stroke();
    p = ink_pen(p, lw);
    p = rrect(p, (x, y + r * 0.12), s, s * 0.90, r * 0.12).stroke();
    // Gold lid clasp.
    rrect(p, (x, y - r * 0.22), r * 0.40, r * 0.24, r * 0.05)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke()
}

/// Chunky serrated steel bear trap jaws of radius `r`; `snap` runs 0 (open) to 1 (snapped shut).
pub fn bear_trap(mut p: Painter, (x, y): (f32, f32), r: f32, snap: f32, line: f32) -> Painter {
    let snap = snap.clamp(0.0, 1.0);
    let lw = (line * 1.15).max(0.25);
    p = ground_shadow(p, (x, y + r * 0.44), r * 0.98);
    p = ink_pen(p, lw);
    p = ellipse(p, (x, y + r * 0.18), r * 0.86, r * 0.42, 0.0)
        .fill_style(vgrad(y - r * 0.2, y + r * 0.6, 0x677280, 0x2c323c))
        .fill()
        .stroke();
    p = ellipse(p, (x, y + r * 0.18), r * 0.30, r * 0.15, 0.0)
        .fill_color(hex(palette::DANGER))
        .fill()
        .stroke();
    let gap = r * (0.48 * (1.0 - snap) + 0.04);
    for side in [-1.0_f32, 1.0] {
        let jy = y + side * gap;
        let curve = side * r * (0.55 - 0.18 * snap);
        p = p
            .begin_path()
            .move_to(x - r * 0.85, y + r * 0.12)
            .quadratic_curve_to(point(px(x), px(jy + curve)), point(px(x + r * 0.85), px(y + r * 0.12)))
            .stroke_color(hex(palette::INK))
            .line_width(r * 0.24 + lw)
            .stroke()
            .stroke_color(hex(0xa8b5c4))
            .line_width(r * 0.18)
            .stroke();
        p = ink_pen(p, lw * 0.85);
        for i in 0..5 {
            let u = -0.6 + i as f32 * 0.3;
            let tx = x + u * r;
            let arch = (1.0 - u * u * 1.4).max(0.2);
            let base_y = y + r * 0.12 + (jy + curve * 0.55 - (y + r * 0.12)) * arch;
            let tip_y = base_y - side * r * 0.26;
            p = poly(p, &[(tx - r * 0.09, base_y), (tx + r * 0.09, base_y), (tx, tip_y)])
                .fill_color(hex(0xf0f6fc))
                .fill()
                .stroke();
        }
    }
    p
}

/// Tiny Swords Bandit / Goblin Raider: chibi cloaked outlaw in a deep peaked
/// hood, bright glowing gold eyes above a crimson mask, leather belt & stolen
/// coin sack, raising a gleaming curved dagger.
pub fn bandit(p: Painter, (x, y): (f32, f32), u: f32, line: f32) -> Painter {
    bandit_animated(p, (x, y), u, line, 0.0)
}

/// Animated standing Bandit: grounded cloak hem, shifty crouch breathe, and
/// out-of-phase glinting curved dagger.
pub fn bandit_animated(p: Painter, (x, y): (f32, f32), u: f32, line: f32, time: f32) -> Painter {
    let active = if time == 0.0 { 0.0 } else { 1.0 };
    let bob = active * (time * 3.1).sin() * 0.048 * u;
    let arm = active * (time * 3.1 + 1.2).sin() * 0.065 * u;
    let base = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u + bob);
    let pt = |dx: f32, dy: f32| point(px(x + dx * u), px(y + dy * u + bob));
    let dag = |dx: f32, dy: f32| (x + dx * u, y + dy * u + arm);
    let lw = (line * 1.15).max(0.25);
    let cloak = vgrad(y - 1.15 * u + bob, y + u, 0x5c534c, 0x2a2524);

    let mut p = ground_shadow(p, base(0.0, 1.02), 0.96 * u);
    p = ink_pen(p, lw);

    // Raised curved steel dagger behind right shoulder.
    p = poly(p, &[dag(0.56, 0.04), dag(0.72, 0.12), dag(1.08, -0.68), dag(0.84, -0.46)])
        .fill_style(vgrad(y - 0.68 * u + arm, y + 0.12 * u + arm, 0xf8fbff, 0x9aaaba))
        .fill()
        .stroke();
    let (g0, g1) = (dag(0.48, -0.06), dag(0.84, 0.12));
    p = p
        .stroke_color(hex(palette::GOLD))
        .line_width((0.12 * u).max(1.5))
        .begin_path()
        .move_to(g0.0, g0.1)
        .line_to(g1.0, g1.1)
        .stroke();
    p = ink_pen(p, lw);

    // Flaring hooded outlaw cloak (hem stays grounded while shoulders breathe).
    p = p
        .begin_path()
        .move_to(x - 0.42 * u, y - 0.25 * u + bob)
        .bezier_curve_to(pt(-0.56, 0.25), point(px(x - 0.74 * u), px(y + 0.65 * u)), point(px(x - 0.82 * u), px(y + u)))
        .line_to(x + 0.82 * u, y + u)
        .bezier_curve_to(point(px(x + 0.74 * u), px(y + 0.65 * u)), pt(0.56, 0.25), pt(0.42, -0.25))
        .close_path()
        .fill_style(cloak.clone())
        .fill()
        .stroke();

    // Leather belt, gold buckle, and bulging coin sack.
    p = poly(p, &[at(-0.58, 0.28), at(0.58, 0.28), at(0.62, 0.44), at(-0.62, 0.44)])
        .fill_color(hex(0x52311b))
        .fill()
        .stroke();
    p = rrect(p, at(0.0, 0.36), 0.18 * u, 0.16 * u, 0.03 * u)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    p = circle(p, at(-0.32, 0.64), 0.20 * u)
        .fill_style(vgrad(y + 0.44 * u + bob, y + 0.84 * u + bob, 0xd4a456, 0x825a26))
        .fill()
        .stroke();

    // Arm & gloved fist gripping the dagger.
    let (s0, s1) = (at(0.32, -0.08), dag(0.60, 0.14));
    p = p
        .stroke_color(hex(palette::INK))
        .line_width(0.24 * u + 2.0 * lw)
        .begin_path()
        .move_to(s0.0, s0.1)
        .line_to(s1.0, s1.1)
        .stroke()
        .stroke_color(hex(0x4c443e))
        .line_width(0.22 * u)
        .stroke();
    p = ink_pen(p, lw);
    p = circle(p, dag(0.64, 0.14), 0.13 * u).fill_color(hex(0xe8b98a)).fill().stroke();

    // Big chibi peaked outlaw hood.
    p = p
        .begin_path()
        .move_to(x - 0.56 * u, y - 0.16 * u + bob)
        .bezier_curve_to(pt(-0.64, -0.82), pt(-0.24, -1.14), pt(0.22, -1.20))
        .bezier_curve_to(pt(0.36, -0.96), pt(0.64, -0.74), pt(0.56, -0.16))
        .quadratic_curve_to(pt(0.0, 0.04), pt(-0.56, -0.16))
        .close_path()
        .fill_style(cloak)
        .fill()
        .stroke();

    // Shadowed hood opening, vibrant crimson scarf, and glinting gold eyes.
    p = ellipse(p, at(0.0, -0.48), 0.34 * u, 0.31 * u, 0.0).fill_color(hex(0x13161f)).fill();
    p = p
        .begin_path()
        .move_to(x - 0.30 * u, y - 0.44 * u + bob)
        .quadratic_curve_to(pt(0.0, -0.34), pt(0.30, -0.44))
        .quadratic_curve_to(pt(0.24, -0.22), pt(0.0, -0.18))
        .quadratic_curve_to(pt(-0.24, -0.22), pt(-0.30, -0.44))
        .close_path()
        .fill_color(hex(0xd93e3e))
        .fill();
    p = ellipse(p, at(-0.12, -0.56), 0.08 * u, 0.045 * u, 0.18).fill_color(hex(0xffe04a)).fill();
    ellipse(p, at(0.12, -0.56), 0.08 * u, 0.045 * u, -0.18).fill_color(hex(0xffe04a)).fill()
}

/// Tiny Swords-inspired Giant Spider: bulbous plum-obsidian abdomen with crimson
/// dorsal markings, 8 animated articulated legs with chunky dark ink outlines,
/// 4 glowing red-amber eyes, and gleaming curved mandibles.
pub fn spider(p: Painter, (x, y): (f32, f32), u: f32, line: f32, time: f32) -> Painter {
    let bob = (time * 4.2).sin() * 0.05 * u;
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u + bob);
    let lw = (line * 1.12).max(0.25);

    let mut p = ground_shadow(p, (x, y + 0.86 * u), 1.24 * u);

    // 8 articulated legs (4 left, 4 right), animated with a subtle skitter phase.
    let leg_specs: [(f32, f32, f32, f32, f32, f32); 4] = [
        // (root_y, knee_x, knee_y, foot_x, foot_y, phase)
        (-0.22, 0.78, -0.78, 1.24, -0.18, 0.0),
        (-0.04, 0.96, -0.44, 1.40, 0.34, 1.4),
        (0.12, 0.94, 0.02, 1.30, 0.78, 2.8),
        (0.26, 0.74, 0.44, 1.02, 1.02, 4.2),
    ];
    for &(ry, kx, ky, fx, fy, ph) in &leg_specs {
        for side in [-1.0_f32, 1.0_f32] {
            let step = (time * 5.4 + ph + if side < 0.0 { 0.0 } else { PI }).sin();
            let k_lift = step.max(0.0) * 0.12 * u;
            let f_lift = step.max(0.0) * 0.09 * u;
            let r_pt = (x + side * 0.30 * u, y + ry * u + bob);
            let k_pt = (x + side * kx * u, y + ky * u - k_lift + bob * 0.6);
            let f_pt = (x + side * fx * u, y + fy * u - f_lift);
            // Outer ink casing
            p = p
                .stroke_color(hex(palette::INK))
                .line_width((0.20 * u + 2.0 * lw).max(2.6))
                .line_cap(LineCap::Round)
                .line_join(LineJoin::Round)
                .begin_path()
                .move_to(r_pt.0, r_pt.1)
                .line_to(k_pt.0, k_pt.1)
                .line_to(f_pt.0, f_pt.1)
                .stroke();
            // Chitin leg fill
            p = p
                .stroke_color(hex(0x3a2a47))
                .line_width((0.14 * u).max(1.4))
                .begin_path()
                .move_to(r_pt.0, r_pt.1)
                .line_to(k_pt.0, k_pt.1)
                .line_to(f_pt.0, f_pt.1)
                .stroke();
            // Knee highlight dot
            p = circle(p, k_pt, 0.055 * u).fill_color(hex(0x6c5385)).fill();
        }
    }

    p = ink_pen(p, lw);

    // Bulbous back abdomen (raised slightly behind cephalothorax).
    let abd_grad = vgrad(y - 1.15 * u, y + 0.30 * u, 0x563d6e, 0x20152b);
    p = ellipse(p, at(0.0, -0.34), 0.72 * u, 0.62 * u, 0.0).fill_style(abd_grad).fill().stroke();
    // Glossy dorsal cel highlight + crimson hourglass emblem.
    p = ellipse(p, at(-0.22, -0.58), 0.22 * u, 0.12 * u, -0.45).fill_color(hexa(0xcab5e6, 0.32)).fill();
    p = poly(
        p,
        &[
            at(0.0, -0.66),
            at(0.18, -0.46),
            at(0.05, -0.34),
            at(0.16, -0.18),
            at(0.0, -0.08),
            at(-0.16, -0.18),
            at(-0.05, -0.34),
            at(-0.18, -0.46),
        ],
    )
    .fill_color(hex(0xd93848))
    .fill();

    // Front cephalothorax / head tucked forward.
    let head_grad = vgrad(y - 0.15 * u, y + 0.68 * u, 0x443257, 0x1a1124);
    p = ellipse(p, at(0.0, 0.24), 0.48 * u, 0.36 * u, 0.0).fill_style(head_grad).fill().stroke();

    // Curved ivory fangs / mandibles.
    for side in [-1.0_f32, 1.0_f32] {
        p = poly(
            p,
            &[
                at(side * 0.16, 0.44),
                at(side * 0.30, 0.56),
                at(side * 0.18, 0.78),
                at(side * 0.08, 0.58),
            ],
        )
        .fill_color(hex(0xf4efe1))
        .fill()
        .stroke();
    }

    // 4 gleaming crimson-amber spider eyes.
    p = circle(p, at(-0.14, 0.24), 0.11 * u).fill_color(hex(0xff3b3b)).fill().stroke();
    p = circle(p, at(0.14, 0.24), 0.11 * u).fill_color(hex(0xff3b3b)).fill().stroke();
    p = circle(p, at(-0.30, 0.18), 0.065 * u).fill_color(hex(0xffb830)).fill().stroke();
    p = circle(p, at(0.30, 0.18), 0.065 * u).fill_color(hex(0xffb830)).fill().stroke();
    // Specular eye glints
    p = circle(p, at(-0.17, 0.20), 0.035 * u).fill_color(hex(0xfff5d6)).fill();
    circle(p, at(0.11, 0.20), 0.035 * u).fill_color(hex(0xfff5d6)).fill()
}

/// Massive mossy Stone Giant / Earthshaker: carved granite monolith torso,
/// glowing amber seismic runes, mossy shoulder tufts, sunken brow eyes, and
/// heavy hovering boulder fists ready to split the earth.
pub fn stone_giant(p: Painter, (x, y): (f32, f32), u: f32, line: f32, time: f32) -> Painter {
    let rumble = (time * 2.4).sin() * 0.05 * u;
    let fist_bob = (time * 2.4 + 1.1).sin() * 0.07 * u;
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u + rumble);
    let lw = (line * 1.18).max(0.28);

    let mut p = ground_shadow(p, (x, y + 1.04 * u), 1.38 * u);
    p = ink_pen(p, lw);

    let stone_body = vgrad(y - 1.30 * u, y + 1.05 * u, 0xa8afb8, 0x525a66);
    let stone_dark = vgrad(y - 0.60 * u, y + 1.05 * u, 0x7a828f, 0x3b414c);
    let stone_light = vgrad(y - 1.35 * u, y - 0.10 * u, 0xcbd2db, 0x848d99);

    // Pillar legs planted wide.
    for side in [-1.0_f32, 1.0_f32] {
        p = poly(
            p,
            &[
                (x + side * 0.16 * u, y + 0.32 * u),
                (x + side * 0.64 * u, y + 0.36 * u),
                (x + side * 0.72 * u, y + 1.00 * u),
                (x + side * 0.18 * u, y + 1.02 * u),
            ],
        )
        .fill_style(stone_dark.clone())
        .fill()
        .stroke();
    }

    // Massive trapezoidal granite torso.
    p = poly(
        p,
        &[
            at(-0.88, -0.56),
            at(-0.56, -0.96),
            at(0.56, -0.96),
            at(0.88, -0.56),
            at(0.66, 0.44),
            at(-0.66, 0.44),
        ],
    )
    .fill_style(stone_body)
    .fill()
    .stroke();

    // Faceted chest bevel highlight + mossy shoulder plates.
    p = poly(p, &[at(-0.52, -0.90), at(0.52, -0.90), at(0.68, -0.52), at(-0.68, -0.52)])
        .fill_style(stone_light.clone())
        .fill()
        .stroke();
    // Moss tufts on top shoulders.
    p = ellipse(p, at(-0.58, -0.82), 0.28 * u, 0.13 * u, -0.25).fill_color(hex(0x4f8a3e)).fill().stroke();
    p = ellipse(p, at(0.54, -0.84), 0.24 * u, 0.11 * u, 0.22).fill_color(hex(0x5c9e47)).fill().stroke();

    // Glowing amber seismic rune cracks carved into chest.
    let rune_pulse = 0.72 + 0.28 * (time * 3.2).sin();
    p = p
        .stroke_color(hexa(0xffaa2b, rune_pulse))
        .line_width((0.11 * u).max(1.5))
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
        .begin_path()
        .move_to(x - 0.30 * u, y - 0.30 * u + rumble)
        .line_to(x, y - 0.06 * u + rumble)
        .line_to(x + 0.30 * u, y - 0.30 * u + rumble)
        .move_to(x, y - 0.06 * u + rumble)
        .line_to(x, y + 0.28 * u + rumble)
        .stroke();
    p = circle(p, at(0.0, -0.06), 0.13 * u)
        .fill_color(hexa(0xffe066, rune_pulse))
        .fill();

    // Heavy granite boulder head tucked into shoulders.
    p = ink_pen(p, lw);
    p = poly(
        p,
        &[
            at(-0.44, -1.24),
            at(0.44, -1.24),
            at(0.52, -0.78),
            at(0.32, -0.58),
            at(-0.32, -0.58),
            at(-0.52, -0.78),
        ],
    )
    .fill_style(stone_light)
    .fill()
    .stroke();
    // Shadowed eye visor & glowing amber eyes.
    p = rrect(p, at(0.0, -0.90), 0.66 * u, 0.22 * u, 0.05 * u).fill_color(hex(0x1f242c)).fill();
    p = ellipse(p, at(-0.16, -0.90), 0.10 * u, 0.06 * u, 0.10).fill_color(hex(0xffcc33)).fill();
    p = ellipse(p, at(0.16, -0.90), 0.10 * u, 0.06 * u, -0.10).fill_color(hex(0xffcc33)).fill();

    // Oversized boulder fists hanging low on each side (hovering/bobbing).
    for side in [-1.0_f32, 1.0_f32] {
        let fx = x + side * 0.96 * u;
        let fy = y + 0.18 * u + fist_bob;
        p = poly(
            p,
            &[
                (fx - 0.32 * u, fy - 0.42 * u),
                (fx + 0.32 * u, fy - 0.42 * u),
                (fx + 0.38 * u, fy + 0.18 * u),
                (fx + 0.20 * u, fy + 0.44 * u),
                (fx - 0.20 * u, fy + 0.44 * u),
                (fx - 0.38 * u, fy + 0.18 * u),
            ],
        )
        .fill_style(stone_dark.clone())
        .fill()
        .stroke();
        // Glowing knuckle crack
        p = p
            .stroke_color(hexa(0xffb833, 0.78 * rune_pulse))
            .line_width((0.065 * u).max(1.1))
            .begin_path()
            .move_to(fx - 0.16 * u, fy + 0.12 * u)
            .line_to(fx + 0.16 * u, fy + 0.12 * u)
            .stroke();
        p = ink_pen(p, lw);
    }
    p
}

/// Dispatches neutral creature rendering by `RobberKind`.
pub fn robber_piece(p: Painter, kind: RobberKind, at: (f32, f32), u: f32, line: f32, time: f32) -> Painter {
    match kind {
        RobberKind::Bandit => bandit_animated(p, at, u, line, time),
        RobberKind::Spider => spider(p, at, u * 1.08, line, time),
        RobberKind::StoneGiant => stone_giant(p, at, u * 1.24, line, time),
    }
}

/// Radial silk spider web stretched across a hex tile (shows subtle wear as HP drops).
pub fn spider_web(mut p: Painter, (x, y): (f32, f32), r: f32, line: f32, hp_ratio: f32) -> Painter {
    let ratio = hp_ratio.clamp(0.1, 1.0);
    // Soft translucent silk wash on the ground.
    p = ellipse(p, (x, y), r * 0.90, r * 0.74, 0.0)
        .fill_color(hexa(0xf4f7ff, 0.22 * ratio + 0.08))
        .fill();

    let spokes = 8usize;
    let spoke_pt = |i: usize, rad: f32| -> (f32, f32) {
        let a = i as f32 * TAU / spokes as f32 + 0.22;
        (x + a.cos() * r * rad, y + a.sin() * r * rad * 0.80)
    };

    // Subtle dark backing for crisp readability over snow/sand/grass.
    p = p
        .stroke_color(hexa(palette::INK, 0.34))
        .line_width((line * 1.9).max(2.2))
        .line_cap(LineCap::Round)
        .begin_path();
    for i in 0..spokes {
        let end = spoke_pt(i, 0.92);
        p = p.move_to(x, y).line_to(end.0, end.1);
    }
    p = p.stroke();

    // Bright silk spokes.
    p = p
        .stroke_color(hexa(0xf8fbff, 0.86))
        .line_width((line * 1.05).max(1.25))
        .begin_path();
    for i in 0..spokes {
        let end = spoke_pt(i, 0.92);
        p = p.move_to(x, y).line_to(end.0, end.1);
    }
    p = p.stroke();

    // Three concentric scalloped silk rings (skip some strands as the web gets damaged).
    let rings: [f32; 3] = [0.28, 0.56, 0.82];
    for (ri, &ring_r) in rings.iter().enumerate() {
        p = p
            .stroke_color(hexa(0xeef6ff, 0.82 - ri as f32 * 0.08))
            .line_width((line * (0.95 - ri as f32 * 0.12)).max(1.0))
            .begin_path();
        for i in 0..spokes {
            if ratio < 0.7 && (i + ri) % 4 == 0 {
                continue;
            }
            if ratio < 0.4 && (i + ri) % 2 == 1 {
                continue;
            }
            let a = spoke_pt(i, ring_r);
            let b = spoke_pt((i + 1) % spokes, ring_r);
            let mid = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
            // Sag slightly inward toward center for authentic orb-weaver curves.
            let ctrl = (x + (mid.0 - x) * 0.82, y + (mid.1 - y) * 0.82);
            p = p.move_to(a.0, a.1).quadratic_curve_to(point(px(ctrl.0), px(ctrl.1)), point(px(b.0), px(b.1)));
        }
        p = p.stroke();
    }

    // Tiny glossy dewdrop beads on the silk.
    for i in (0..spokes).step_by(2) {
        let d = spoke_pt(i, 0.56);
        p = circle(p, d, (r * 0.045).max(1.4)).fill_color(hexa(0xffffff, 0.92)).fill();
    }
    p
}

/// Silk stasis cocoon wrapped around a webbed unit, plus a crisp remaining-turns badge.
pub fn unit_cocoon(mut p: Painter, (x, y): (f32, f32), u: f32, line: f32, turns: u8) -> Painter {
    let lw = (line * 0.95).max(1.1);
    // Anchor silk strands pinning the unit to the ground.
    p = p
        .stroke_color(hexa(0xf5f9ff, 0.82))
        .line_width(lw)
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(x - 0.72 * u, y + 0.10 * u)
        .line_to(x - 1.18 * u, y + 0.88 * u)
        .move_to(x + 0.72 * u, y + 0.10 * u)
        .line_to(x + 1.18 * u, y + 0.88 * u)
        .move_to(x - 0.58 * u, y - 0.30 * u)
        .line_to(x - 1.05 * u, y + 0.56 * u)
        .move_to(x + 0.58 * u, y - 0.30 * u)
        .line_to(x + 1.05 * u, y + 0.56 * u)
        .stroke();

    // Translucent cocoon shell over the unit.
    p = ellipse(p, (x, y + 0.08 * u), 0.84 * u, 0.94 * u, 0.0)
        .fill_color(hexa(0xeef6ff, 0.50))
        .fill()
        .stroke_color(hexa(0xdce8f7, 0.92))
        .line_width(lw * 1.2)
        .stroke();

    // Crisscross silk bands wrapped tightly around the cocoon.
    p = p
        .stroke_color(hexa(0xffffff, 0.88))
        .line_width(lw * 1.1)
        .begin_path()
        .move_to(x - 0.74 * u, y - 0.24 * u)
        .line_to(x + 0.74 * u, y + 0.16 * u)
        .move_to(x + 0.74 * u, y - 0.24 * u)
        .line_to(x - 0.74 * u, y + 0.16 * u)
        .move_to(x - 0.68 * u, y + 0.22 * u)
        .line_to(x + 0.68 * u, y + 0.54 * u)
        .move_to(x + 0.68 * u, y + 0.22 * u)
        .line_to(x - 0.68 * u, y + 0.54 * u)
        .stroke();

    // Crisp stasis turn counter badge in upper-right corner.
    let bx = x + 0.68 * u;
    let by = y - 0.74 * u;
    let br = 0.36 * u;
    p = ink_pen(p, (lw * 0.9).max(1.0));
    p = circle(p, (bx, by), br).fill_color(hex(0x4c3575)).fill().stroke();
    text_at(p, &turns.to_string(), (bx, by + 0.02 * u), br * 1.35, 0xffffff, 800, 1.0)
}

/// Chunky Tiny Swords wooden treasure chest with iron bands & gold lock clasp.
pub fn chest(p: Painter, (x, y): (f32, f32), u: f32, line: f32) -> Painter {
    let lw = (line * 1.15).max(0.25);
    let at = |dx: f32, dy: f32| point(px(x + dx * u), px(y + dy * u));
    let mut p = ground_shadow(p, (x, y + 0.80 * u), 1.22 * u);
    p = ink_pen(p, lw);
    // Wooden chest box.
    p = rrect(p, (x, y + 0.24 * u), 2.16 * u, 1.02 * u, 0.14 * u)
        .fill_style(vgrad(y - 0.25 * u, y + 0.75 * u, 0xc9843e, 0x7e4a1f))
        .fill()
        .stroke();
    // Plump domed lid.
    p = p
        .begin_path()
        .move_to(x - 1.08 * u, y - 0.22 * u)
        .bezier_curve_to(at(-1.08, -1.08), at(1.08, -1.08), at(1.08, -0.22))
        .close_path()
        .fill_style(vgrad(y - 0.86 * u, y - 0.22 * u, 0xe49f52, 0x995d28))
        .fill()
        .stroke();
    // Lid specular gleam.
    p = ellipse(p, (x - 0.34 * u, y - 0.62 * u), 0.32 * u, 0.10 * u, -0.15)
        .fill_color(hexa(0xffffff, 0.32))
        .fill();
    // Side iron straps.
    for sx in [-0.72, 0.72] {
        p = rrect(p, (x + sx * u, y + 0.04 * u), 0.20 * u, 1.42 * u, 0.05 * u)
            .fill_color(hex(0x5d6a78))
            .fill()
            .stroke();
    }
    // Central gold strap & chunky gold lock clasp.
    p = rrect(p, (x, y + 0.0 * u), 0.26 * u, 1.50 * u, 0.05 * u)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke();
    p = rrect(p, (x, y - 0.14 * u), 0.48 * u, 0.48 * u, 0.08 * u)
        .fill_color(hex(0xffe066))
        .fill()
        .stroke();
    circle(p, (x, y - 0.14 * u), 0.10 * u).fill_color(hex(palette::INK)).fill()
}

/// Tiny Swords ancient stone temple shrine with carved pillars, golden trim
/// and cel-shaded sacred flame. `u` is about a third of its height.
pub fn shrine(p: Painter, (x, y): (f32, f32), u: f32, flame: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let lw = (line * 1.15).max(0.25);
    let stone = vgrad(y - 1.2 * u, y + 0.9 * u, 0xfaf5e8, 0xbec5cc);
    let mut p = ground_shadow(p, at(0.0, 0.96), 1.48 * u);
    p = ink_pen(p, lw);
    // Stepped stone plinth.
    p = rrect(p, at(0.0, 0.78), 2.58 * u, 0.34 * u, 0.08 * u).fill_color(hex(0x9ca7b3)).fill().stroke();
    p = rrect(p, at(0.0, 0.48), 2.18 * u, 0.28 * u, 0.06 * u).fill_style(stone.clone()).fill().stroke();
    // Carved columns with capitals.
    for dx in [-0.76, 0.76] {
        p = rrect(p, at(dx, -0.02), 0.34 * u, 0.84 * u, 0.05 * u).fill_style(stone.clone()).fill().stroke();
    }
    // Lintel & triangular carved pediment.
    p = rrect(p, at(0.0, -0.50), 2.30 * u, 0.24 * u, 0.05 * u).fill_color(hex(0xdce2e8)).fill().stroke();
    p = poly(p, &[at(-1.28, -0.62), at(1.28, -0.62), at(0.0, -1.22)])
        .fill_style(stone)
        .fill()
        .stroke();
    // Golden pediment triangle inlay.
    p = poly(p, &[at(-0.62, -0.74), at(0.62, -0.74), at(0.0, -1.04)])
        .fill_color(hex(palette::GOLD))
        .fill();
    // Layered sacred flame in iron brazier.
    p = p
        .begin_path()
        .move_to(x, y - 0.42 * u)
        .bezier_curve_to(
            point(px(x + 0.46 * u), px(y - 0.05 * u)),
            point(px(x + 0.34 * u), px(y + 0.22 * u)),
            point(px(x), px(y + 0.24 * u)),
        )
        .bezier_curve_to(
            point(px(x - 0.34 * u), px(y + 0.22 * u)),
            point(px(x - 0.46 * u), px(y - 0.05 * u)),
            point(px(x), px(y - 0.42 * u)),
        )
        .close_path()
        .fill_color(hex(flame))
        .fill()
        .stroke();
    // Inner bright flame core.
    p = circle(p, at(0.0, 0.04), 0.16 * u).fill_color(hexa(0xfffbe0, 0.85)).fill();
    // Dark iron brazier bowl.
    rrect(p, at(0.0, 0.30), 0.76 * u, 0.18 * u, 0.06 * u).fill_color(hex(0x4c5663)).fill().stroke()
}

/// Tiny Swords rocky mine mouth: faceted stone hill, cross-braced timber arch,
/// sparkling gold/iron ore chunks and faction pennant.
pub fn mine(p: Painter, (x, y): (f32, f32), u: f32, mark: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let lw = (line * 1.15).max(0.25);
    let mut p = ground_shadow(p, at(0.0, 0.96), 1.48 * u);
    p = ink_pen(p, lw);
    // Faceted rocky hill mound.
    let heap = [at(-1.38, 0.86), at(-1.02, -0.18), at(-0.34, -0.82), at(0.42, -0.72), at(1.06, -0.12), at(1.38, 0.86)];
    p = poly(p, &heap).fill_color(hex(0xb8c2cc)).fill();
    p = poly(p, &[at(0.10, -0.76), at(0.42, -0.72), at(1.06, -0.12), at(1.38, 0.86), at(0.24, 0.86)])
        .fill_color(hex(0x828e9b))
        .fill();
    p = poly(p, &heap).stroke();
    // Dark mine tunnel interior.
    p = rrect(p, at(0.0, 0.36), 0.96 * u, 1.02 * u, 0.14 * u).fill_color(hex(0x161922)).fill();
    // Heavy cross-braced wooden timber beams.
    let timber = hex(0x9e622e);
    for dx in [-0.50, 0.50] {
        p = rrect(p, at(dx, 0.36), 0.22 * u, 1.08 * u, 0.04 * u).fill_color(timber).fill().stroke();
    }
    p = rrect(p, at(0.0, -0.20), 1.32 * u, 0.24 * u, 0.05 * u).fill_color(hex(0xb8763a)).fill().stroke();
    // Sparkling gold/ore nuggets next to mine mouth.
    p = circle(p, at(-0.92, 0.72), 0.18 * u).fill_color(hex(palette::GOLD)).fill().stroke();
    p = circle(p, at(-0.72, 0.80), 0.14 * u).fill_color(hex(0xffe885)).fill().stroke();
    // Faction pennant planted on ridge.
    p = p.begin_path().move_to(x + 0.78 * u, y - 0.32 * u).line_to(x + 0.78 * u, y - 1.28 * u).stroke();
    poly(p, &[at(0.78, -1.28), at(1.46, -1.04), at(0.78, -0.82)])
        .fill_color(hex(mark))
        .fill()
        .stroke()
}

/// Tiny Swords plank sawmill: half-timbered shed, wooden plank roof, gleaming
/// circular saw wheel, stacked timber logs and faction pennant.
pub fn lumber_mill(p: Painter, (x, y): (f32, f32), u: f32, mark: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let lw = (line * 1.15).max(0.25);
    let mut p = ground_shadow(p, at(0.0, 0.96), 1.52 * u);
    p = ink_pen(p, lw);
    // Sawmill wooden shed.
    p = rrect(p, at(-0.20, 0.30), 1.66 * u, 1.04 * u, 0.08 * u)
        .fill_style(vgrad(y - 0.2 * u, y + 0.8 * u, 0xdba05c, 0x99602a))
        .fill()
        .stroke();
    // Chunky overhanging wooden roof.
    p = poly(p, &[at(-1.22, -0.18), at(0.82, -0.18), at(-0.20, -1.04)])
        .fill_color(hex(0x7c4822))
        .fill()
        .stroke();
    p = rrect(p, at(-0.20, 0.46), 0.48 * u, 0.72 * u, 0.06 * u).fill_color(hex(0x3a2314)).fill().stroke();
    // Gleaming circular saw wheel on right.
    p = circle(p, at(0.88, 0.34), 0.44 * u).fill_color(hex(0xe4edf5)).fill().stroke();
    p = circle(p, at(0.88, 0.34), 0.14 * u).fill_color(hex(0x52606e)).fill().stroke();
    // Stacked freshly-cut timber logs with bright cream rings.
    for (dx, dy) in [(-0.82, 0.82), (-0.28, 0.82), (-0.55, 0.54)] {
        p = circle(p, at(dx, dy), 0.22 * u).fill_color(hex(0xf4d299)).fill().stroke();
        p = circle(p, at(dx, dy), 0.08 * u).fill_color(hex(0xb87b42)).fill();
    }
    // Faction pennant on roof ridge.
    p = p.begin_path().move_to(x - 0.20 * u, y - 1.04 * u).line_to(x - 0.20 * u, y - 1.56 * u).stroke();
    poly(p, &[at(-0.20, -1.56), at(0.48, -1.34), at(-0.20, -1.12)])
        .fill_color(hex(mark))
        .fill()
        .stroke()
}

/// Pass 1 of a multi-segment road network: chunky dark ink foundation silhouette.
pub fn road_layer_outline(p: Painter, a: (f32, f32), b: (f32, f32), w: f32) -> Painter {
    p.line_cap(LineCap::Round)
        .begin_path()
        .move_to(a.0, a.1)
        .line_to(b.0, b.1)
        .stroke_color(hex(palette::INK))
        .line_width(w * 1.18)
        .stroke()
        .line_cap(LineCap::Butt)
}

/// Pass 2 of a multi-segment road network: bold player-colored road bed that
/// shows around the edges and between the chunky flagstones.
pub fn road_layer_sides(p: Painter, a: (f32, f32), b: (f32, f32), color: u32, w: f32) -> Painter {
    p.line_cap(LineCap::Round)
        .begin_path()
        .move_to(a.0, a.1)
        .line_to(b.0, b.1)
        .stroke_color(hex(color))
        .line_width(w * 0.94)
        .stroke()
        .line_cap(LineCap::Butt)
}

/// Pass 3 of a multi-segment road network: chunky cel-shaded medieval flagstones
/// laid along `a -> b` (up to `progress` in `0.0..=1.0`), with subtle hand-laid
/// variation and crisp world-scaled ink outlines.
pub fn road_layer_stones(
    mut p: Painter,
    a: (f32, f32),
    b: (f32, f32),
    seed: u32,
    w: f32,
    progress: f32,
    reversed: bool,
) -> Painter {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = dx.hypot(dy).max(1.0);
    let ang = dy.atan2(dx);
    let count = ((len / (w * 1.65)).round() as usize).clamp(2, 5);
    let pad = (w * 0.65 / len).clamp(0.10, 0.22);
    let span = (1.0 - 2.0 * pad).max(0.1);
    let slot = span * len / count as f32;
    let lw = (w * 0.11).max(0.25);

    for i in 0..count {
        let base_u = if count == 1 {
            0.5
        } else {
            pad + span * (i as f32 + 0.5) / count as f32
        };
        let build_u = if reversed { 1.0 - base_u } else { base_u };
        if build_u > progress {
            continue;
        }
        // Subtle pop-in scale when laid during `road_build_anim` (1.0 when complete).
        let pop = if progress >= 0.999 {
            1.0
        } else {
            ease_out_back(((progress - build_u) / 0.18).clamp(0.0, 1.0)).max(0.05)
        };
        let h1 = hash01(seed.wrapping_mul(37).wrapping_add(i as u32 * 13 + 3));
        let h2 = hash01(seed.wrapping_mul(53).wrapping_add(i as u32 * 19 + 7));
        let h3 = hash01(seed.wrapping_mul(71).wrapping_add(i as u32 * 29 + 11));
        let cx = a.0 + dx * base_u;
        let cy = a.1 + dy * base_u;
        let tilt = (h1 - 0.5) * 0.11;
        let sw = (slot * (0.72 + 0.10 * h2)).max(w * 0.52);
        let sh = w * (0.58 + 0.08 * h3);
        let rad = sh * 0.34;
        // Warm weathered flagstone tones that contrast cleanly with all 4 player colors.
        let top_col = if (seed as usize + i) % 3 == 0 { 0xbda98e } else { 0xae9a7f };
        let shade_col = palette::shade(top_col, 0.74);
        let lit_col = palette::lighten(top_col, 0.24);

        p = p.save().translate(cx, cy).rotate(ang + tilt).scale(pop, pop);
        // Chunky stone shadow base + sunlit top bevel + ink outline.
        p = rrect(p, (0.0, 0.0), sw, sh, rad).fill_color(hex(shade_col)).fill();
        p = rrect(p, (0.0, -sh * 0.10), sw * 0.90, sh * 0.72, rad * 0.85)
            .fill_color(hex(top_col))
            .fill();
        p = rrect(p, (-sw * 0.12, -sh * 0.22), sw * 0.48, sh * 0.24, sh * 0.12)
            .fill_color(hexa(lit_col, 0.75))
            .fill();
        p = rrect(p, (0.0, 0.0), sw, sh, rad)
            .stroke_color(hex(palette::INK))
            .line_width(lw)
            .line_join(LineJoin::Round)
            .stroke();
        p = p.restore();
    }
    p
}

/// A chunky cel-shaded medieval flagstone road from `a` to `b`, `w` wide,
/// with faction-colored trim framing the stones.
pub fn road(p: Painter, a: (f32, f32), b: (f32, f32), color: u32, w: f32) -> Painter {
    let p = road_layer_outline(p, a, b, w);
    let p = road_layer_sides(p, a, b, color, w);
    road_layer_stones(p, a, b, 0, w, 1.0, false)
}

/// Draws a chunky Tiny Swords Final Stand golden defensive shield badge centered at `(x, y)`.
pub fn final_stand_shield(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let pts = [at(0.0, -1.0), at(0.86, -0.64), at(0.76, 0.24), at(0.0, 1.0), at(-0.76, 0.24), at(-0.86, -0.64)];
    let p = ink_pen(p, (line * 1.15).max(1.0));
    let p = poly(p, &pts)
        .fill_style(vgrad(y - r, y + r, 0xffe478, 0xd48e1a))
        .fill()
        .stroke();
    poly(p, &[at(0.0, -0.60), at(0.44, -0.38), at(0.38, 0.14), at(0.0, 0.56), at(-0.38, 0.14), at(-0.44, -0.38)])
        .fill_color(hexa(0xffffff, 0.55))
        .fill()
}

/// Draws any Tiny Swords chibi unit piece centered at `(x, y)` with radius `r`.
pub fn unit_piece(p: Painter, (x, y): (f32, f32), kind: UnitKind, color: u32, r: f32, line: f32) -> Painter {
    unit_piece_animated(p, (x, y), kind, color, r, line, 0.0)
}

/// Draws any Tiny Swords chibi unit piece with a tailored living standing/idle animation
/// (grounded feet/wheels + breathing bob + secondary prop/cape/weapon/magic motion).
pub fn unit_piece_animated(
    p: Painter,
    (x, y): (f32, f32),
    kind: UnitKind,
    color: u32,
    r: f32,
    line: f32,
    time: f32,
) -> Painter {
    let active = if time == 0.0 { 0.0 } else { 1.0 };
    let base = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let lw = (line * 1.1).max(0.25);
    let dark = palette::shade(color, 0.70);
    let lit = palette::lighten(color, 0.20);
    let skin = 0xf7d0ad;

    match kind {
        UnitKind::Knight => knight_animated(p, (x, y), color, r, line, time),
        UnitKind::Archer => {
            // Planted boots, steady archer breathe, swaying feather, taut bow draw.
            let bob = active * (time * 3.0).sin() * 0.046 * r;
            let draw = active * (time * 2.4 + 0.8).sin() * 0.055 * r;
            let feather = active * (time * 4.0).sin() * 0.05 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.98), r * 1.0);
            p = ink_pen(p, lw);
            // Quiver poking behind left shoulder.
            p = poly(p, &[at(-0.78, -0.26), at(-0.50, -0.34), at(-0.32, 0.30), at(-0.62, 0.34)])
                .fill_color(hex(0x7c4a24))
                .fill()
                .stroke();
            // Boots planted.
            p = rrect(p, base(-0.28, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x4a311c)).fill().stroke();
            p = rrect(p, base(0.18, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x4a311c)).fill().stroke();
            // Ranger cloak / tunic.
            let cloak = [base(-0.64, 0.84), at(-0.48, -0.04), at(0.34, -0.04), base(0.46, 0.84)];
            p = poly(p, &cloak).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -0.04), at(0.34, -0.04), base(0.46, 0.84), base(0.06, 0.84)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &cloak).stroke();
            // Big chibi head + determined eyes.
            p = circle(p, at(-0.08, -0.38), r * 0.44).fill_color(hex(skin)).fill().stroke();
            p = circle(p, at(-0.02, -0.34), r * 0.065).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.20, -0.34), r * 0.065).fill_color(hex(palette::INK)).fill();
            // Pointed Tiny Swords ranger hood + swaying gold feather plume.
            let hood = [
                at(-0.56, -0.18),
                at(-0.54, -0.74),
                at(-0.04, -1.08),
                at(0.38, -0.66),
                at(0.30, -0.48),
                at(-0.18, -0.52),
                at(-0.34, -0.16),
            ];
            p = poly(p, &hood).fill_color(hex(color)).fill().stroke();
            p = poly(
                p,
                &[at(-0.34, -0.82), (x - 0.78 * r - feather, y - 1.08 * r + bob + feather * 0.5), at(-0.38, -0.58)],
            )
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke();
            // Chunky wooden recurve bow on right, breathing & flexing gently.
            let by = y + bob * 0.8;
            let bow = |p: Painter| {
                p.begin_path()
                    .move_to(x + 0.34 * r, by - 0.86 * r)
                    .quadratic_curve_to(point(px(x + 1.12 * r + draw * 0.4), px(by)), point(px(x + 0.34 * r), px(by + 0.86 * r)))
            };
            p = bow(p).stroke_color(hex(palette::INK)).line_width((lw * 2.5).max(3.2)).stroke();
            p = bow(p).stroke_color(hex(0x9e622e)).line_width((lw * 1.4).max(1.8)).stroke();
            // Taut cream bowstring pulling slightly.
            p = p
                .stroke_color(hex(0xfffaf0))
                .line_width((lw * 0.7).max(1.0))
                .begin_path()
                .move_to(x + 0.34 * r, by - 0.84 * r)
                .line_to(x + 0.14 * r - draw, by)
                .line_to(x + 0.34 * r, by + 0.84 * r)
                .stroke();
            // Arrow shaft + bright steel arrowhead sliding subtly with bowstring.
            p = p
                .stroke_color(hex(0x523015))
                .line_width((lw * 1.1).max(1.4))
                .begin_path()
                .move_to(x + 0.08 * r - draw, by)
                .line_to(x + 1.00 * r - draw * 0.8, by)
                .stroke();
            p = ink_pen(p, lw * 0.85);
            poly(
                p,
                &[
                    (x + 0.84 * r - draw * 0.8, by - 0.20 * r),
                    (x + 1.22 * r - draw * 0.8, by),
                    (x + 0.84 * r - draw * 0.8, by + 0.20 * r),
                ],
            )
            .fill_color(hex(0xf0f6fc))
            .fill()
            .stroke()
        }
        UnitKind::Scout => {
            // Nimble eager bounce, billowing cape, bobbing feather, scanning spyglass.
            let bob = active * (time * 3.8).sin() * 0.055 * r;
            let cape = active * (time * 4.2 + 0.7).sin() * 0.08 * r;
            let scan = active * (time * 2.2 + 1.0).sin() * 0.07 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.96), r * 0.96);
            p = ink_pen(p, lw);
            // Sweeping cape billowing behind.
            p = poly(
                p,
                &[
                    at(-0.34, -0.08),
                    (x - 0.88 * r - cape, y + 0.76 * r + cape * 0.35),
                    (x - 0.42 * r - cape * 0.5, y + 0.84 * r),
                    at(0.0, 0.10),
                ],
            )
            .fill_color(hex(dark))
            .fill()
            .stroke();
            // Boots planted.
            p = rrect(p, base(-0.22, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x4a311c)).fill().stroke();
            p = rrect(p, base(0.24, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x4a311c)).fill().stroke();
            // Faction tunic.
            let tunic = [base(-0.56, 0.82), at(-0.40, -0.06), at(0.42, -0.06), base(0.54, 0.82)];
            p = poly(p, &tunic).fill_color(hex(color)).fill().stroke();
            // Bright gold scarf.
            p = poly(p, &[at(-0.44, -0.04), at(0.46, -0.04), at(0.32, 0.22), at(-0.52, 0.22)])
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            // Chibi head & eyes.
            p = circle(p, at(0.0, -0.38), r * 0.43).fill_color(hex(skin)).fill().stroke();
            p = circle(p, at(-0.04, -0.34), r * 0.065).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.20, -0.34), r * 0.065).fill_color(hex(palette::INK)).fill();
            // Jaunty tilted scout cap + waving cream feather plume.
            p = poly(p, &[at(-0.56, -0.44), at(-0.12, -0.96), at(0.54, -0.64), at(0.38, -0.42)])
                .fill_color(hex(dark))
                .fill()
                .stroke();
            p = poly(
                p,
                &[at(-0.28, -0.78), (x - 0.88 * r - cape * 0.7, y - 1.10 * r + bob + cape * 0.4), at(-0.38, -0.56)],
            )
            .fill_color(hex(0xfff3a8))
            .fill()
            .stroke();
            // Brass spyglass gently scanning the horizon.
            p = poly(
                p,
                &[
                    at(0.26, -0.14),
                    (x + 1.08 * r, y - 0.46 * r + bob + scan),
                    (x + 1.16 * r, y - 0.20 * r + bob + scan),
                    at(0.34, 0.08),
                ],
            )
            .fill_color(hex(0xe8a828))
            .fill()
            .stroke();
            circle(p, (x + 1.12 * r, y - 0.33 * r + bob + scan), r * 0.14)
                .fill_color(hex(0x8ee2ff))
                .fill()
                .stroke()
        }
        UnitKind::Villager => {
            // Sturdy cheerful breathe, straw hat bob, wooden mallet gently hefting over shoulder.
            let bob = active * (time * 3.1).sin() * 0.048 * r;
            let heft = active * (time * 3.1 + 1.0).sin() * 0.075 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.98), r * 0.98);
            p = ink_pen(p, lw);
            // Wooden mallet / hammer gently hefting over right shoulder.
            p = p
                .stroke_color(hex(palette::INK))
                .line_width(0.20 * r + lw)
                .begin_path()
                .move_to(x + 0.30 * r, y + 0.36 * r + bob)
                .line_to(x + 0.84 * r, y - 0.56 * r + heft)
                .stroke()
                .stroke_color(hex(0x8f5626))
                .line_width(0.14 * r)
                .stroke();
            p = ink_pen(p, lw);
            p = rrect(p, (x + 0.84 * r, y - 0.58 * r + heft), 0.50 * r, 0.34 * r, 0.08 * r)
                .fill_color(hex(0xb8c6d4))
                .fill()
                .stroke();
            // Boots planted.
            p = rrect(p, base(-0.24, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x52341c)).fill().stroke();
            p = rrect(p, base(0.24, 0.84), 0.30 * r, 0.24 * r, 0.08 * r).fill_color(hex(0x52341c)).fill().stroke();
            // Faction tunic & brown apron.
            let tunic = [base(-0.62, 0.82), at(-0.44, -0.04), at(0.44, -0.04), base(0.62, 0.82)];
            p = poly(p, &tunic).fill_color(hex(color)).fill().stroke();
            p = rrect(p, at(0.0, 0.44), 0.54 * r, 0.66 * r, 0.10 * r)
                .fill_color(hex(0x966032))
                .fill()
                .stroke();
            // Cute chibi head & smiling eyes.
            p = circle(p, at(0.0, -0.36), r * 0.44).fill_color(hex(skin)).fill().stroke();
            p = circle(p, at(-0.14, -0.32), r * 0.065).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.14, -0.32), r * 0.065).fill_color(hex(palette::INK)).fill();
            // Wide straw peasant hat with faction ribbon band.
            p = ellipse(p, at(0.0, -0.60), r * 0.74, r * 0.20, 0.0)
                .fill_color(hex(0xf2c968))
                .fill()
                .stroke();
            p = poly(p, &[at(-0.40, -0.60), at(0.0, -1.04), at(0.40, -0.60)])
                .fill_color(hex(0xe2b34c))
                .fill()
                .stroke();
            rrect(p, at(0.0, -0.64), 0.74 * r, 0.13 * r, 0.05 * r)
                .fill_color(hex(color))
                .fill()
                .stroke()
        }
        UnitKind::Mage => {
            // Slow arcane breathe, swaying hat tip, hovering & pulsing crystal orb.
            let bob = active * (time * 2.5).sin() * 0.046 * r;
            let orb_bob = active * (time * 3.4 + 0.9).sin() * 0.075 * r;
            let pulse = 0.78 + 0.22 * active * (time * 4.0).sin();
            let tip_sway = active * (time * 2.5 + 0.6).sin() * 0.055 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 1.00), r * 1.04);
            p = ink_pen(p, lw);
            // Flowing faction robe with grounded gold hem trim.
            let robe = [base(-0.74, 0.90), at(-0.42, -0.08), at(0.40, -0.08), base(0.70, 0.90)];
            p = poly(p, &robe).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.04, -0.08), at(0.40, -0.08), base(0.70, 0.90), base(0.12, 0.90)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &[base(-0.70, 0.74), base(0.66, 0.74), base(0.70, 0.90), base(-0.74, 0.90)])
                .fill_color(hex(palette::GOLD))
                .fill();
            p = poly(p, &robe).stroke();
            // Shadowed face under hat brim with glowing cyan eyes.
            p = circle(p, at(0.0, -0.22), r * 0.36).fill_color(hex(0x1b2030)).fill().stroke();
            p = circle(p, at(-0.12, -0.20), r * 0.075).fill_color(hexa(0x8ce8ff, pulse)).fill();
            p = circle(p, at(0.12, -0.20), r * 0.075).fill_color(hexa(0x8ce8ff, pulse)).fill();
            // Pointed faction wizard hat with gold band.
            p = ellipse(p, at(0.0, -0.40), r * 0.76, r * 0.20, 0.0)
                .fill_color(hex(dark))
                .fill()
                .stroke();
            let cone = [at(-0.46, -0.40), (x + 0.12 * r + tip_sway, y - 1.24 * r + bob), at(0.46, -0.40)];
            p = poly(p, &cone).fill_color(hex(color)).fill();
            p = poly(
                p,
                &[at(-0.42, -0.40), (x - 0.08 * r + tip_sway * 0.7, y - 1.02 * r + bob), at(-0.18, -0.40)],
            )
            .fill_color(hex(lit))
            .fill();
            p = poly(p, &cone).stroke();
            p = rrect(p, at(0.0, -0.46), 0.78 * r, 0.14 * r, 0.05 * r)
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            // Gnarled wooden staff + hovering glowing cyan crystal orb on right.
            p = p
                .stroke_color(hex(palette::INK))
                .line_width((lw * 2.3).max(3.0))
                .begin_path()
                .move_to(x + 0.76 * r, y + 0.88 * r)
                .line_to(x + 0.76 * r, y - 0.56 * r + bob * 0.7)
                .stroke()
                .stroke_color(hex(0x854e24))
                .line_width((lw * 1.2).max(1.5))
                .stroke();
            p = ink_pen(p, lw * 0.95);
            let orb_c = (x + 0.76 * r, y - 0.72 * r + orb_bob);
            p = circle(p, orb_c, r * (0.32 + 0.08 * pulse)).fill_color(hexa(0x8ce8ff, 0.34 * pulse)).fill();
            p = circle(p, orb_c, r * 0.25)
                .fill_style(vgrad(orb_c.1 - 0.24 * r, orb_c.1 + 0.24 * r, 0xe8fbff, 0x2e82e6))
                .fill()
                .stroke();
            circle(p, (orb_c.0 - 0.08 * r, orb_c.1 - 0.08 * r), r * 0.075).fill_color(hex(0xffffff)).fill()
        }
        UnitKind::BatteringRam => {
            // Grounded spoked wheels, timber canopy creaking slightly, suspended ram log swaying in its chains!
            let creak = active * (time * 2.1).sin() * 0.032 * r;
            let swing = active * (time * 2.8 + 0.7).sin() * 0.085 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + creak);
            let mut p = ground_shadow(p, base(0.0, 0.94), r * 1.26);
            p = ink_pen(p, lw);
            // Sloped shingled timber roof canopy.
            let roof = [at(-1.00, 0.44), at(-0.68, -0.66), at(0.68, -0.66), at(1.00, 0.44)];
            p = poly(p, &roof)
                .fill_style(vgrad(y - 0.66 * r + creak, y + 0.44 * r + creak, 0xb8783a, 0x6b3f18))
                .fill()
                .stroke();
            // Faction war banner draped across canopy.
            p = rrect(p, at(0.0, -0.18), r * 1.24, r * 0.38, r * 0.09)
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Iron-sheathed ram beam gently swaying forward & back on its rope sling.
            p = rrect(p, (x + 0.24 * r + swing, y + 0.28 * r + creak * 0.5), r * 1.56, r * 0.34, r * 0.08)
                .fill_color(hex(0x8c5626))
                .fill()
                .stroke();
            // Fierce iron ram head cap.
            p = rrect(p, (x + 0.96 * r + swing, y + 0.28 * r + creak * 0.5), r * 0.40, r * 0.44, r * 0.12)
                .fill_style(vgrad(y + 0.06 * r, y + 0.50 * r, 0xf2f7fc, 0x8e9fae))
                .fill()
                .stroke();
            // Heavy spoked wooden wheels planted on the ground.
            for wx in [-0.52, 0.48] {
                p = circle(p, base(wx, 0.64), r * 0.32).fill_color(hex(0x6e4320)).fill().stroke();
                p = circle(p, base(wx, 0.64), r * 0.12).fill_color(hex(0xc4d0dc)).fill().stroke();
            }
            p
        }
        UnitKind::Wolf => {
            // Planted paws, alert panting chest heave, wagging bushy tail, perking head.
            let bob = active * (time * 4.2).sin() * 0.048 * r;
            let wag = active * (time * 6.5).sin() * 0.12 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.90), r * 1.04);
            p = ink_pen(p, lw);
            // Bushy tail wagging behind on left.
            p = poly(
                p,
                &[
                    at(-0.46, 0.32),
                    (x - 1.04 * r - wag * 0.4, y - 0.02 * r + bob - wag),
                    (x - 0.92 * r - wag * 0.3, y + 0.46 * r + bob - wag * 0.5),
                    at(-0.42, 0.58),
                ],
            )
            .fill_color(hex(0x8c9aa8))
            .fill()
            .stroke();
            // Paws planted.
            p = rrect(p, base(-0.34, 0.78), 0.34 * r, 0.26 * r, 0.10 * r).fill_color(hex(0xdce5ee)).fill().stroke();
            p = rrect(p, base(0.32, 0.78), 0.34 * r, 0.26 * r, 0.10 * r).fill_color(hex(0xdce5ee)).fill().stroke();
            // Muscular crouching body.
            p = ellipse(p, at(-0.04, 0.34), 0.70 * r, 0.46 * r, 0.0)
                .fill_color(hex(0xa8b6c4))
                .fill()
                .stroke();
            // Faction war bandana around neck.
            p = poly(p, &[at(-0.44, -0.02), at(0.46, -0.02), at(0.32, 0.34), at(-0.24, 0.42)])
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Big fierce chibi wolf head with spiky cheeks & pointed ears.
            let head = [
                at(-0.56, -0.22),
                at(-0.58, -0.86),
                at(-0.20, -0.52),
                at(0.20, -0.52),
                at(0.58, -0.86),
                at(0.56, -0.22),
                at(0.68, 0.02),
                at(0.0, 0.26),
                at(-0.68, 0.02),
            ];
            p = poly(p, &head).fill_color(hex(0xdbe4ee)).fill().stroke();
            // Bright snout patch & dark nose.
            p = ellipse(p, at(0.0, 0.06), 0.26 * r, 0.16 * r, 0.0).fill_color(hex(0xf7fafc)).fill();
            p = circle(p, at(0.0, 0.08), 0.09 * r).fill_color(hex(palette::INK)).fill();
            // Fierce golden eyes.
            p = circle(p, at(-0.22, -0.20), 0.09 * r).fill_color(hex(0xffc938)).fill().stroke();
            circle(p, at(0.22, -0.20), 0.09 * r).fill_color(hex(0xffc938)).fill().stroke()
        }
        UnitKind::Giant => {
            // Heavy Stone-Giant-style slow titanic rumble + out-of-phase club heft!
            let bob = active * (time * 2.2).sin() * 0.052 * r;
            let club = active * (time * 2.2 + 1.1).sin() * 0.08 * r;
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 1.06), r * 1.32);
            p = ink_pen(p, lw * 1.05);
            // Stumpy boots/feet planted.
            p = rrect(p, base(-0.36, 0.88), 0.46 * r, 0.30 * r, 0.10 * r).fill_color(hex(0x4a311c)).fill().stroke();
            p = rrect(p, base(0.36, 0.88), 0.46 * r, 0.30 * r, 0.10 * r).fill_color(hex(0x4a311c)).fill().stroke();
            // Broad cel-shaded torso & shoulders.
            let shoulders = [
                at(-0.88, 0.86),
                at(-1.00, -0.22),
                at(-0.52, -0.70),
                at(0.52, -0.70),
                at(1.00, -0.22),
                at(0.88, 0.86),
            ];
            p = poly(p, &shoulders)
                .fill_style(vgrad(y - 0.70 * r + bob, y + 0.86 * r + bob, 0xd9a672, 0x8f5d32))
                .fill()
                .stroke();
            // Bold faction war sash & belt.
            p = poly(p, &[at(-0.62, -0.56), at(-0.14, -0.56), at(0.62, 0.84), at(0.14, 0.84)])
                .fill_color(hex(color))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, 0.62), 1.62 * r, 0.26 * r, 0.06 * r)
                .fill_color(hex(0x4f3018))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, 0.62), 0.32 * r, 0.28 * r, 0.05 * r)
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            // Head + iron-banded horned helmet brow.
            p = circle(p, at(0.0, -0.78), r * 0.42).fill_color(hex(0xe4b482)).fill().stroke();
            // Horns.
            p = poly(p, &[at(-0.34, -0.94), at(-0.72, -1.24), at(-0.24, -1.08)])
                .fill_color(hex(0xfff6e0))
                .fill()
                .stroke();
            p = poly(p, &[at(0.34, -0.94), at(0.72, -1.24), at(0.24, -1.08)])
                .fill_color(hex(0xfff6e0))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, -0.96), 0.82 * r, 0.18 * r, 0.06 * r)
                .fill_color(hex(0x7c8a99))
                .fill()
                .stroke();
            // Fierce eyes.
            p = circle(p, at(-0.14, -0.74), r * 0.065).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.14, -0.74), r * 0.065).fill_color(hex(palette::INK)).fill();
            // Heavy iron-studded wooden club hefting out of phase on right.
            p = rrect(p, (x + 0.94 * r, y + 0.02 * r + club), r * 0.36, r * 1.44, r * 0.16)
                .fill_style(vgrad(y - 0.7 * r + club, y + 0.7 * r + club, 0x8f5626, 0x4f2c12))
                .fill()
                .stroke();
            p = rrect(p, (x + 0.94 * r, y - 0.44 * r + club), r * 0.42, r * 0.18, r * 0.05)
                .fill_color(hex(0xc4d0dc))
                .fill()
                .stroke();
            circle(p, (x + 0.94 * r, y - 0.14 * r + club), r * 0.08).fill_color(hex(0xe4edf5)).fill().stroke()
        }
        // ----- Undead (The Salt-Bound) Units -----
        UnitKind::Thrall => {
            // Grounded robe hem, eerie slow sway, pulsing sea-teal eyes, rocking driftwood mallet.
            let bob = active * (time * 2.6).sin() * 0.045 * r;
            let heft = active * (time * 2.6 + 1.1).sin() * 0.07 * r;
            let pulse = 0.76 + 0.24 * active * (time * 3.5).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.96), r * 0.94);
            p = ink_pen(p, lw);
            let robe = [base(-0.58, 0.86), at(-0.46, -0.06), at(0.46, -0.06), base(0.58, 0.86)];
            p = poly(p, &robe).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.02, -0.06), at(0.46, -0.06), base(0.58, 0.86), base(0.06, 0.86)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &robe).stroke();
            // Pale skull face tucked under weathered hood.
            p = circle(p, at(0.0, -0.36), r * 0.42).fill_color(hex(0xebe5d5)).fill().stroke();
            p = poly(
                p,
                &[
                    at(-0.54, -0.16),
                    at(-0.46, -0.78),
                    at(0.0, -1.02),
                    at(0.46, -0.78),
                    at(0.54, -0.16),
                    at(0.32, -0.44),
                    at(-0.32, -0.44),
                ],
            )
            .fill_color(hex(0x3a4b57))
            .fill()
            .stroke();
            p = circle(p, at(-0.14, -0.34), r * 0.075).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.14, -0.34), r * 0.075).fill_color(hexa(0x5ef2d6, pulse)).fill();
            // Driftwood repair mallet rocking gently.
            p = p
                .stroke_color(hex(0x6b5340))
                .line_width((lw * 1.4).max(1.8))
                .begin_path()
                .move_to(x + 0.48 * r, y + 0.68 * r + bob)
                .line_to(x + 0.82 * r, y - 0.50 * r + heft)
                .stroke();
            p = ink_pen(p, lw * 0.9);
            rrect(p, (x + 0.84 * r, y - 0.52 * r + heft), 0.56 * r, 0.30 * r, 0.08 * r)
                .fill_color(hex(0x94a3b0))
                .fill()
                .stroke()
        }
        UnitKind::LanternShade => {
            // Spectral float (entire wisp hovers above its shadow!) + swaying pulsing lantern.
            let hover = active * (time * 3.0).sin() * 0.095 * r;
            let lant = active * (time * 3.0 + 1.2).sin() * 0.08 * r;
            let pulse = 0.72 + 0.28 * active * (time * 4.2).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + hover);
            let shadow_s = 1.0 - active * (time * 3.0).sin() * 0.09;
            let mut p = ground_shadow(p, base(0.0, 1.02), r * 0.80 * shadow_s);
            p = ink_pen(p, lw);
            let wisp = [
                at(0.0, -0.96),
                at(0.56, -0.26),
                at(0.46, 0.72),
                at(0.16, 0.48),
                at(0.0, 0.86),
                at(-0.20, 0.48),
                at(-0.48, 0.72),
                at(-0.56, -0.26),
            ];
            p = poly(p, &wisp).fill_color(hex(color)).fill().stroke();
            p = circle(p, at(-0.14, -0.32), r * 0.085).fill_color(hexa(0x7efce4, pulse)).fill();
            p = circle(p, at(0.14, -0.32), r * 0.085).fill_color(hexa(0x7efce4, pulse)).fill();
            // Glowing brass-and-mist harbor lantern bobbing out of phase.
            let lc = (x + 0.74 * r, y + 0.04 * r + lant);
            p = circle(p, lc, r * (0.30 + 0.10 * pulse)).fill_color(hexa(0x5ef2d6, 0.36 * pulse)).fill();
            p = rrect(p, lc, 0.36 * r, 0.48 * r, 0.10 * r)
                .fill_color(hex(0x5ef2d6))
                .fill()
                .stroke();
            rrect(p, (lc.0, lc.1 - 0.28 * r), 0.44 * r, 0.14 * r, 0.05 * r)
                .fill_color(hex(0x3a4854))
                .fill()
                .stroke()
        }
        UnitKind::Skeleton => {
            // Lively bony bob, rocking buckler & notched cutlass, flickering teal eyes.
            let bob = active * (time * 3.6).sin() * 0.052 * r;
            let arm = active * (time * 3.6 + 1.2).sin() * 0.068 * r;
            let pulse = 0.75 + 0.25 * active * (time * 5.0).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.98), r * 0.98);
            p = ink_pen(p, lw);
            // Ivory ribcage torso over dark tunic.
            p = rrect(p, at(0.0, 0.30), 0.92 * r, 0.88 * r, 0.22 * r).fill_color(hex(0x28343d)).fill().stroke();
            for dy in [0.06, 0.26, 0.46] {
                p = rrect(p, at(0.0, dy), 0.64 * r, 0.11 * r, 0.04 * r).fill_color(hex(0xf2ede0)).fill();
            }
            // Round faction buckler on left swaying opposite cutlass.
            p = circle(p, (x - 0.62 * r, y + 0.28 * r - arm * 0.7), r * 0.42).fill_color(hex(color)).fill().stroke();
            p = circle(p, (x - 0.62 * r, y + 0.28 * r - arm * 0.7), r * 0.18).fill_color(hex(0xe8e2d2)).fill().stroke();
            // Notched cutlass on right.
            p = poly(
                p,
                &[
                    (x + 0.56 * r, y + 0.30 * r + arm),
                    (x + 0.98 * r, y - 0.78 * r + arm),
                    (x + 1.16 * r, y - 0.58 * r + arm),
                    (x + 0.76 * r, y + 0.36 * r + arm),
                ],
            )
            .fill_color(hex(0xdce6f0))
            .fill()
            .stroke();
            // Chibi skull + jaw + sea-teal eyes.
            p = circle(p, at(0.0, -0.44), r * 0.48).fill_color(hex(0xf5f1e6)).fill().stroke();
            p = rrect(p, at(0.0, -0.06), 0.48 * r, 0.22 * r, 0.06 * r).fill_color(hex(0xe8e2d2)).fill().stroke();
            p = circle(p, at(-0.17, -0.44), r * 0.11).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.17, -0.44), r * 0.11).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(-0.17, -0.44), r * 0.055).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.17, -0.44), r * 0.055).fill_color(hexa(0x5ef2d6, pulse)).fill();
            // Faction headband / tattered helm band.
            rrect(p, at(0.0, -0.76), 0.78 * r, 0.18 * r, 0.06 * r).fill_color(hex(color)).fill().stroke()
        }
        UnitKind::Necromancer => {
            // Grounded dark robe hem, slow ominous breathe, pulsing hovering soul orb.
            let bob = active * (time * 2.4).sin() * 0.048 * r;
            let orb_bob = active * (time * 3.2 + 0.9).sin() * 0.08 * r;
            let pulse = 0.74 + 0.26 * active * (time * 3.8).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.98), r * 1.0);
            p = ink_pen(p, lw);
            let robe = [base(-0.68, 0.88), at(-0.46, -0.06), at(0.46, -0.06), base(0.66, 0.88)];
            p = poly(p, &robe).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -0.06), at(0.46, -0.06), base(0.66, 0.88), base(0.08, 0.88)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &robe).stroke();
            // Bone collar mantle.
            p = poly(p, &[at(-0.56, 0.08), at(0.0, 0.34), at(0.56, 0.08), at(0.40, -0.10), at(-0.40, -0.10)])
                .fill_color(hex(0xebe5d5))
                .fill()
                .stroke();
            // Shadowed cowl with twin bone horns & glowing violet-teal eyes.
            p = circle(p, at(0.0, -0.42), r * 0.44).fill_color(hex(0x1f2b33)).fill().stroke();
            p = poly(p, &[at(-0.34, -0.76), at(-0.72, -1.20), at(-0.14, -0.84)])
                .fill_color(hex(0xf2ede0))
                .fill()
                .stroke();
            p = poly(p, &[at(0.34, -0.76), at(0.72, -1.20), at(0.14, -0.84)])
                .fill_color(hex(0xf2ede0))
                .fill()
                .stroke();
            p = circle(p, at(-0.15, -0.40), r * 0.085).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.15, -0.40), r * 0.085).fill_color(hexa(0x5ef2d6, pulse)).fill();
            // Gnarled driftwood staff topped with glowing hovering soul orb.
            p = p
                .stroke_color(hex(0x5a4636))
                .line_width((lw * 1.4).max(1.8))
                .begin_path()
                .move_to(x + 0.72 * r, y + 0.86 * r)
                .line_to(x + 0.78 * r, y - 0.68 * r + bob * 0.6)
                .stroke();
            p = ink_pen(p, lw * 0.85);
            let oc = (x + 0.78 * r, y - 0.78 * r + orb_bob);
            p = circle(p, oc, r * (0.30 + 0.10 * pulse)).fill_color(hexa(0x5ef2d6, 0.36 * pulse)).fill();
            circle(p, oc, r * 0.22).fill_color(hex(0x7efce4)).fill().stroke()
        }
        UnitKind::BoneCatapult => {
            // Grounded wheels, creaking bone arm rocking slightly, pulsing cursed stone payload.
            let creak = active * (time * 2.2).sin() * 0.03 * r;
            let arm_rock = active * (time * 2.6 + 0.8).sin() * 0.075 * r;
            let pulse = 0.76 + 0.24 * active * (time * 3.8).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + creak);
            let mut p = ground_shadow(p, base(0.0, 0.94), r * 1.15);
            p = ink_pen(p, lw);
            // Catapult chassis.
            p = rrect(p, at(0.0, 0.32), 1.72 * r, 0.56 * r, 0.14 * r)
                .fill_color(hex(0x5c493a))
                .fill()
                .stroke();
            // Faction side-banner trim.
            p = rrect(p, at(0.0, 0.28), 1.24 * r, 0.26 * r, 0.06 * r)
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Curved pale bone throwing arm gently rocking.
            p = poly(
                p,
                &[
                    at(-0.18, 0.18),
                    (x + 0.68 * r + arm_rock * 0.5, y - 0.78 * r + creak + arm_rock),
                    (x + 0.84 * r + arm_rock * 0.5, y - 0.60 * r + creak + arm_rock),
                    at(0.06, 0.22),
                ],
            )
            .fill_color(hex(0xf2ede0))
            .fill()
            .stroke();
            // Glowing cursed sea-stone payload pulsing in sling.
            let sc = (x + 0.84 * r + arm_rock * 0.5, y - 0.78 * r + creak + arm_rock);
            p = circle(p, sc, r * (0.34 + 0.07 * pulse)).fill_color(hexa(0x5ef2d6, 0.28 * pulse)).fill();
            p = circle(p, sc, r * 0.30).fill_color(hex(0x5ef2d6)).fill().stroke();
            // Twin spoked wheels planted.
            for dx in [-0.54, 0.54] {
                p = circle(p, base(dx, 0.68), r * 0.32).fill_color(hex(0x3a4854)).fill().stroke();
                p = circle(p, base(dx, 0.68), r * 0.13).fill_color(hex(0xebe5d5)).fill();
            }
            p
        }
        UnitKind::RisenCrewman => {
            // Bobbing out of pulsing sea-teal mist with rusted cutlass swaying out of phase.
            let bob = active * (time * 3.2).sin() * 0.062 * r;
            let arm = active * (time * 3.2 + 1.1).sin() * 0.07 * r;
            let pulse = 0.75 + 0.25 * active * (time * 4.0).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.92), r * 0.85);
            p = ink_pen(p, lw);
            p = ellipse(p, base(0.0, 0.72), r * (0.64 + 0.06 * pulse), r * 0.26, 0.0)
                .fill_color(hexa(0x5ef2d6, 0.45 * pulse))
                .fill();
            p = rrect(p, at(0.0, 0.26), 0.78 * r, 0.74 * r, 0.18 * r).fill_color(hex(color)).fill().stroke();
            p = circle(p, at(0.0, -0.34), r * 0.42).fill_color(hex(0xebe5d5)).fill().stroke();
            p = circle(p, at(-0.14, -0.34), r * 0.08).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.14, -0.34), r * 0.08).fill_color(hexa(0x5ef2d6, pulse)).fill();
            poly(
                p,
                &[
                    (x + 0.46 * r, y + 0.24 * r + arm),
                    (x + 0.86 * r, y - 0.50 * r + arm),
                    (x + 0.98 * r, y - 0.34 * r + arm),
                    (x + 0.62 * r, y + 0.34 * r + arm),
                ],
            )
            .fill_color(hex(0xc4d0dc))
            .fill()
            .stroke()
        }
        UnitKind::BoneSlinger => {
            // Skeletal archer breathe, bone-bow & glowing teal bolt flexing taut, flickering eyes.
            let bob = active * (time * 3.1).sin() * 0.048 * r;
            let draw = active * (time * 2.5 + 0.9).sin() * 0.058 * r;
            let pulse = 0.75 + 0.25 * active * (time * 4.4).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 0.98), r * 0.96);
            p = ink_pen(p, lw);
            // Bone-quiver behind left shoulder.
            p = poly(p, &[at(-0.78, -0.26), at(-0.50, -0.34), at(-0.34, 0.30), at(-0.62, 0.34)])
                .fill_color(hex(0x3a4854))
                .fill()
                .stroke();
            p = circle(p, at(-0.68, -0.38), r * 0.10).fill_color(hex(0xf2ede0)).fill().stroke();
            p = circle(p, at(-0.54, -0.42), r * 0.10).fill_color(hex(0xf2ede0)).fill().stroke();
            // Tattered faction ranger cloak over dark tunic & exposed ribs (grounded hem).
            let cloak = [base(-0.64, 0.86), at(-0.46, -0.04), at(0.34, -0.04), base(0.46, 0.86)];
            p = poly(p, &cloak).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -0.04), at(0.34, -0.04), base(0.46, 0.86), base(0.06, 0.86)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &cloak).stroke();
            for dy in [0.16, 0.36] {
                p = rrect(p, at(-0.08, dy), 0.44 * r, 0.09 * r, 0.03 * r).fill_color(hex(0xf2ede0)).fill();
            }
            // Skull face inside tattered cowl + sea-teal eyes.
            p = circle(p, at(-0.06, -0.38), r * 0.43).fill_color(hex(0xf5f1e6)).fill().stroke();
            p = circle(p, at(-0.02, -0.36), r * 0.095).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(0.20, -0.36), r * 0.095).fill_color(hex(palette::INK)).fill();
            p = circle(p, at(-0.02, -0.36), r * 0.05).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.20, -0.36), r * 0.05).fill_color(hexa(0x5ef2d6, pulse)).fill();
            let hood = [
                at(-0.56, -0.16),
                at(-0.54, -0.74),
                at(-0.04, -1.08),
                at(0.36, -0.66),
                at(0.28, -0.50),
                at(-0.18, -0.56),
                at(-0.34, -0.18),
            ];
            p = poly(p, &hood).fill_color(hex(color)).fill().stroke();
            // Curved ivory bone rib-bow on right.
            let by = y + bob * 0.8;
            let bow = |p: Painter| {
                p.begin_path()
                    .move_to(x + 0.36 * r, by - 0.86 * r)
                    .quadratic_curve_to(point(px(x + 1.12 * r + draw * 0.4), px(by)), point(px(x + 0.36 * r), px(by + 0.86 * r)))
            };
            p = bow(p).stroke_color(hex(palette::INK)).line_width((lw * 2.5).max(3.2)).stroke();
            p = bow(p).stroke_color(hex(0xf2ede0)).line_width((lw * 1.4).max(1.8)).stroke();
            // Spectral teal bowstring.
            p = p
                .stroke_color(hex(0x7efce4))
                .line_width((lw * 0.7).max(1.0))
                .begin_path()
                .move_to(x + 0.36 * r, by - 0.84 * r)
                .line_to(x + 0.14 * r - draw, by)
                .line_to(x + 0.36 * r, by + 0.84 * r)
                .stroke();
            // Bone-shaft bolt + glowing teal shard tip.
            p = p
                .stroke_color(hex(0xebe5d5))
                .line_width((lw * 1.1).max(1.4))
                .begin_path()
                .move_to(x + 0.08 * r - draw, by)
                .line_to(x + 0.98 * r - draw * 0.8, by)
                .stroke();
            p = ink_pen(p, lw * 0.85);
            poly(
                p,
                &[
                    (x + 0.84 * r - draw * 0.8, by - 0.20 * r),
                    (x + 1.22 * r - draw * 0.8, by),
                    (x + 0.84 * r - draw * 0.8, by + 0.20 * r),
                ],
            )
            .fill_color(hex(0x5ef2d6))
            .fill()
            .stroke()
        }
        UnitKind::SeaColossus => {
            // Titanic rumble (matching Stone Giant!), pulsing sea-teal ribcage core & hefting anchor-club.
            let bob = active * (time * 2.2).sin() * 0.054 * r;
            let club = active * (time * 2.2 + 1.1).sin() * 0.08 * r;
            let pulse = 0.72 + 0.28 * active * (time * 3.4).sin();
            let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r + bob);
            let mut p = ground_shadow(p, base(0.0, 1.06), r * 1.24);
            p = ink_pen(p, lw);
            let torso = [
                base(-0.88, 0.88),
                at(-0.98, -0.36),
                at(-0.46, -0.78),
                at(0.46, -0.78),
                at(0.98, -0.36),
                base(0.88, 0.88),
            ];
            p = poly(p, &torso).fill_color(hex(0x465866)).fill().stroke();
            // Faction shoulder plates.
            p = circle(p, at(-0.74, -0.34), r * 0.34).fill_color(hex(color)).fill().stroke();
            p = circle(p, at(0.74, -0.34), r * 0.34).fill_color(hex(dark)).fill().stroke();
            // Glowing pulsing sea-teal core framed by ivory ribs.
            p = circle(p, at(0.0, 0.16), r * (0.36 + 0.06 * pulse))
                .fill_color(hexa(0x5ef2d6, 0.30 * pulse))
                .fill();
            p = circle(p, at(0.0, 0.16), r * 0.36).fill_color(hex(0x5ef2d6)).fill().stroke();
            for dy in [-0.04, 0.16, 0.36] {
                p = rrect(p, at(0.0, dy), 0.96 * r, 0.12 * r, 0.04 * r).fill_color(hex(0xf2ede0)).fill().stroke();
            }
            // Horned skull crown.
            p = circle(p, at(0.0, -0.78), r * 0.40).fill_color(hex(0xf5f1e6)).fill().stroke();
            p = circle(p, at(-0.14, -0.78), r * 0.085).fill_color(hexa(0x5ef2d6, pulse)).fill();
            p = circle(p, at(0.14, -0.78), r * 0.085).fill_color(hexa(0x5ef2d6, pulse)).fill();
            // Massive anchor-club hefting slowly on right.
            p = rrect(p, (x + 0.96 * r, y + 0.04 * r + club), r * 0.34, r * 1.40, r * 0.12)
                .fill_color(hex(0x3a4954))
                .fill()
                .stroke();
            rrect(p, (x + 0.96 * r, y - 0.46 * r + club), r * 0.56, r * 0.20, r * 0.06)
                .fill_color(hex(0x94a8b8))
                .fill()
                .stroke()
        }
    }
}

/// Draws 1 or 2 crisp gold veterancy stars on a promoted unit (`level >= 2`).
pub fn veterancy_stars(mut p: Painter, (x, y): (f32, f32), level: u8, r: f32, line: f32) -> Painter {
    if level < 2 {
        return p;
    }
    let count = if level >= 3 { 2 } else { 1 };
    let spacing = r * 1.65;
    let start_x = x - (count as f32 - 1.0) * spacing * 0.5;
    p = ink_pen(p, (line * 1.1).max(0.9));
    for i in 0..count {
        let cx = start_x + i as f32 * spacing;
        p = star(p, (cx, y), r).fill_color(hex(palette::GOLD)).fill().stroke();
    }
    p
}

/// Tiny Swords specialist tile buildings drawn on a hex tile: stone bases,
/// half-timbered walls, vibrant faction roofs & distinct silhouette props.
pub fn tile_building(
    p: Painter,
    (x, y): (f32, f32),
    kind: TileBuildingKind,
    color: u32,
    active: bool,
    u: f32,
    line: f32,
) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let lw = (line * 1.1).max(0.25);
    let mut p = ground_shadow(p, at(0.0, 1.06), u * 1.42);
    p = ink_pen(p, lw);
    let accent = if active { color } else { palette::shade(color, 0.62) };
    let accent_dark = palette::shade(accent, 0.72);

    match kind {
        TileBuildingKind::Market => {
            // Timber market stall with goods counter, scalloped striped faction awning & gold coin crest.
            p = rrect(p, at(0.0, 0.38), 2.02 * u, 1.08 * u, 0.10 * u)
                .fill_style(vgrad(y - 0.16 * u, y + 0.92 * u, 0xd89c54, 0x855222))
                .fill()
                .stroke();
            // Wooden stall counter shelf.
            p = rrect(p, at(0.0, 0.02), 2.16 * u, 0.24 * u, 0.06 * u)
                .fill_color(hex(0xb57536))
                .fill()
                .stroke();
            // Striped awning canopy.
            let canopy = [at(-1.28, -0.18), at(1.28, -0.18), at(1.00, -1.02), at(-1.00, -1.02)];
            p = poly(p, &canopy).fill_color(hex(accent)).fill();
            for dx in [-0.66, 0.0, 0.66] {
                p = poly(
                    p,
                    &[
                        at(dx - 0.20, -0.18),
                        at(dx + 0.20, -0.18),
                        at(dx * 0.8 + 0.15, -1.02),
                        at(dx * 0.8 - 0.15, -1.02),
                    ],
                )
                .fill_color(hexa(0xfffaf0, if active { 0.94 } else { 0.55 }))
                .fill();
            }
            p = poly(p, &canopy).stroke();
            // Hanging gold coin emblem on front.
            circle(p, at(0.0, 0.46), 0.36 * u)
                .fill_color(hex(if active { palette::GOLD } else { 0x9b927d }))
                .fill()
                .stroke()
        }
        TileBuildingKind::Armory => {
            // Tiny Swords stone smithy/barracks with chimney, faction roof, glowing forge & crossed blades.
            p = rrect(p, at(0.76, -1.06), 0.38 * u, 0.66 * u, 0.06 * u)
                .fill_color(hex(0x8c9aa8))
                .fill()
                .stroke();
            p = rrect(p, at(0.0, 0.28), 1.98 * u, 1.24 * u, 0.12 * u)
                .fill_style(vgrad(y - 0.34 * u, y + 0.90 * u, 0xc8d2dc, 0x7c8a99))
                .fill()
                .stroke();
            // Steep faction pitched roof.
            let roof = [at(-1.20, -0.32), at(1.20, -0.32), at(0.84, -1.06), at(-0.84, -1.06)];
            p = poly(p, &roof).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.15, -1.06), at(0.84, -1.06), at(1.20, -0.32), at(0.15, -0.32)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &roof).stroke();
            // Glowing warm forge arch + crossed bright steel blades.
            p = rrect(p, at(0.0, 0.46), 0.82 * u, 0.72 * u, 0.28 * u)
                .fill_color(hex(if active { 0xf58426 } else { 0x454d58 }))
                .fill()
                .stroke();
            p.stroke_color(hex(0xf8fbff))
                .line_width((lw * 1.25).max(1.5))
                .begin_path()
                .move_to(x - 0.36 * u, y + 0.18 * u)
                .line_to(x + 0.36 * u, y + 0.76 * u)
                .move_to(x + 0.36 * u, y + 0.18 * u)
                .line_to(x - 0.36 * u, y + 0.76 * u)
                .stroke()
        }
        TileBuildingKind::ArcheryRange => {
            // Timber Tiny Swords archer pavilion on left + bullseye straw target on tripod on right.
            p = rrect(p, at(-0.36, 0.28), 1.30 * u, 1.18 * u, 0.10 * u)
                .fill_style(vgrad(y - 0.32 * u, y + 0.88 * u, 0xd49650, 0x855022))
                .fill()
                .stroke();
            let roof = [at(-1.18, -0.28), at(0.50, -0.28), at(0.34, -1.02), at(-1.00, -1.02)];
            p = poly(p, &roof).fill_color(hex(accent)).fill().stroke();
            // Target tripod legs.
            p = p
                .stroke_color(hex(palette::WOOD_DARK))
                .line_width((lw * 1.2).max(1.4))
                .begin_path()
                .move_to(x + 0.62 * u, y + 0.20 * u)
                .line_to(x + 0.36 * u, y + 0.96 * u)
                .move_to(x + 0.62 * u, y + 0.20 * u)
                .line_to(x + 0.88 * u, y + 0.96 * u)
                .stroke();
            p = ink_pen(p, lw);
            // Crisp concentric bullseye target (cream / crimson / gold).
            let tc = at(0.62, 0.16);
            p = circle(p, tc, 0.56 * u).fill_color(hex(0xfffaf0)).fill().stroke();
            p = circle(p, tc, 0.36 * u).fill_color(hex(0xd93e3e)).fill();
            circle(p, tc, 0.16 * u)
                .fill_color(hex(if active { palette::GOLD } else { 0x9b927d }))
                .fill()
        }
        TileBuildingKind::Arcanum => {
            // Tall Tiny Swords wizard spire with stone body, steep faction witch-roof & glowing rune star.
            let tower = [at(-0.88, 0.96), at(-0.62, -0.58), at(0.62, -0.58), at(0.88, 0.96)];
            p = poly(p, &tower)
                .fill_style(vgrad(y - 0.58 * u, y + 0.96 * u, 0xd2d8e8, 0x766c9e))
                .fill()
                .stroke();
            let spire = [at(-0.96, -0.56), at(0.0, -1.58), at(0.96, -0.56)];
            p = poly(p, &spire).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.0, -1.58), at(0.96, -0.56), at(0.0, -0.56)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &spire).stroke();
            // Floating arcane orb above spire peak.
            if active {
                p = circle(p, at(0.0, -1.78), 0.16 * u).fill_color(hex(0x8ce8ff)).fill().stroke();
            }
            // Golden arcane star emblem on tower face.
            star(p, at(0.0, 0.20), 0.44 * u)
                .fill_color(hex(if active { 0xffe46b } else { 0x9c9684 }))
                .fill()
                .stroke()
        }
        TileBuildingKind::Siegeworks => {
            // Heavy half-timbered workshop with faction gabled roof & large spoked iron-rimmed wheel.
            p = rrect(p, at(0.0, 0.28), 2.06 * u, 1.20 * u, 0.10 * u)
                .fill_style(vgrad(y - 0.34 * u, y + 0.88 * u, 0xd49650, 0x855022))
                .fill()
                .stroke();
            let roof = [at(-1.24, -0.30), at(0.0, -1.18), at(1.24, -0.30)];
            p = poly(p, &roof).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.0, -1.18), at(1.24, -0.30), at(0.0, -0.30)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &roof).stroke();
            // Spoked siege wheel emblem.
            p = circle(p, at(0.0, 0.34), 0.46 * u).fill_color(hex(0xe4edf5)).fill().stroke();
            p = circle(p, at(0.0, 0.34), 0.26 * u).fill_color(hex(0x855022)).fill().stroke();
            circle(p, at(0.0, 0.34), 0.10 * u).fill_color(hex(palette::GOLD)).fill()
        }
        // ----- Undead (Salt-Bound) Special Tile Buildings -----
        TileBuildingKind::Tollhouse => {
            // Weathered driftwood harbor tollhouse with faction canopy & hanging spectral lantern.
            p = rrect(p, at(0.0, 0.34), 2.02 * u, 1.12 * u, 0.10 * u)
                .fill_style(vgrad(y - 0.20 * u, y + 0.90 * u, 0x6f7f8c, 0x3b4852))
                .fill()
                .stroke();
            let roof = [at(-1.26, -0.20), at(1.26, -0.20), at(0.96, -1.04), at(-0.96, -1.04)];
            p = poly(p, &roof).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.10, -1.04), at(0.96, -1.04), at(1.26, -0.20), at(0.10, -0.20)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &roof).stroke();
            // Glowing sea-teal soul-lantern emblem.
            p = circle(p, at(0.0, 0.38), 0.42 * u).fill_color(hex(0x16242b)).fill().stroke();
            circle(p, at(0.0, 0.38), 0.24 * u)
                .fill_color(hex(if active { 0x5ef2d6 } else { 0x6d7d87 }))
                .fill()
        }
        TileBuildingKind::SaltCrypt => {
            // Salt-encrusted slate mausoleum with peaked faction roof, glowing wraith arch & crystalline salt spires.
            p = rrect(p, at(0.0, 0.30), 1.98 * u, 1.20 * u, 0.12 * u)
                .fill_style(vgrad(y - 0.30 * u, y + 0.90 * u, 0x8aa1ae, 0x435663))
                .fill()
                .stroke();
            let roof = [at(-1.20, -0.28), at(0.0, -1.18), at(1.20, -0.28)];
            p = poly(p, &roof).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.0, -1.18), at(1.20, -0.28), at(0.0, -0.28)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &roof).stroke();
            // Salt-crystal shards flanking the crypt.
            p = poly(p, &[at(-1.05, 0.84), at(-0.92, -0.02), at(-0.72, 0.84)])
                .fill_color(hex(0xe6f7f5))
                .fill()
                .stroke();
            p = poly(p, &[at(0.72, 0.84), at(0.92, -0.02), at(1.05, 0.84)])
                .fill_color(hex(0xccebe7))
                .fill()
                .stroke();
            // Spectral wraith doorway arch.
            p = rrect(p, at(0.0, 0.44), 0.86 * u, 0.78 * u, 0.34 * u)
                .fill_color(hex(if active { 0x103c42 } else { 0x2c363e }))
                .fill()
                .stroke();
            // Glowing wraith wisp inside the crypt arch.
            circle(p, at(0.0, 0.36), 0.24 * u)
                .fill_color(hex(if active { 0x7efce4 } else { 0x7b8994 }))
                .fill()
        }
        TileBuildingKind::RuneVault => {
            // Dark slate obelisk spire with faction banner trim, floating soul-flame & glowing rune.
            let tower = [at(-0.74, 0.88), at(-0.56, -0.78), at(0.56, -0.78), at(0.74, 0.88)];
            p = poly(p, &tower)
                .fill_style(vgrad(y - 0.78 * u, y + 0.88 * u, 0x5c6e7c, 0x2c3944))
                .fill()
                .stroke();
            let spire = [at(-0.76, -0.74), at(0.0, -1.62), at(0.76, -0.74)];
            p = poly(p, &spire).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.0, -1.62), at(0.76, -0.74), at(0.0, -0.74)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &spire).stroke();
            if active {
                p = circle(p, at(0.0, -1.84), 0.20 * u).fill_color(hex(0x5ef2d6)).fill().stroke();
            }
            // Glowing rune diamond on obelisk face.
            poly(p, &[at(0.0, -0.26), at(0.32, 0.20), at(0.0, 0.66), at(-0.32, 0.20)])
                .fill_color(hex(if active { 0x5ef2d6 } else { 0x7c8a96 }))
                .fill()
                .stroke()
        }
        TileBuildingKind::WreckYard => {
            // Driftwood ship-rib siege yard with faction roof & bone catapult wheel.
            p = rrect(p, at(0.0, 0.28), 2.04 * u, 1.18 * u, 0.10 * u)
                .fill_style(vgrad(y - 0.32 * u, y + 0.88 * u, 0x6e5d4f, 0x3f342c))
                .fill()
                .stroke();
            let roof = [at(-1.24, -0.28), at(0.0, -1.16), at(1.24, -0.28)];
            p = poly(p, &roof).fill_color(hex(accent)).fill();
            p = poly(p, &[at(0.0, -1.16), at(1.24, -0.28), at(0.0, -0.28)])
                .fill_color(hex(accent_dark))
                .fill();
            p = poly(p, &roof).stroke();
            // Bone-rimmed catapult wheel + glowing core.
            p = circle(p, at(0.0, 0.34), 0.46 * u).fill_color(hex(0xf2ede0)).fill().stroke();
            p = circle(p, at(0.0, 0.34), 0.24 * u).fill_color(hex(0x283842)).fill().stroke();
            circle(p, at(0.0, 0.34), 0.11 * u)
                .fill_color(hex(if active { 0x5ef2d6 } else { 0x7c8a96 }))
                .fill()
        }
    }
}

/// Chunky Tiny Swords HP progress bar centered at `(cx, cy)`.
pub fn hp_bar(p: Painter, (cx, cy): (f32, f32), hp: u32, max_hp: u32, w: f32, h: f32) -> Painter {
    if max_hp == 0 {
        return p;
    }
    let r = h * 0.5;
    let stroke = (h * 0.25).max(0.8);
    let mut p = rrect(p, (cx, cy), w, h, r)
        .fill_color(hex(0x1f2430))
        .fill();
    let frac = (hp.min(max_hp) as f32) / (max_hp as f32);
    if hp > 0 && frac > 0.0 {
        let pad = (h * 0.14).max(0.4);
        let inner_h = (h - pad * 2.0).max(1.0);
        let inner_max_w = (w - pad * 2.0).max(inner_h);
        let fill_w = (inner_max_w * frac).max(inner_h.min(inner_max_w));
        let fill_x = (cx - inner_max_w * 0.5) + fill_w * 0.5;
        let fill_col = if (hp == 1 && max_hp > 1) || frac <= 0.30 {
            0xe03e3e
        } else if frac <= 0.60 {
            0xf7a828
        } else {
            0x44c759
        };
        p = rrect(p, (fill_x, cy), fill_w, inner_h, inner_h * 0.5)
            .fill_color(hex(fill_col))
            .fill();
        // Top gloss highlight along the bar fill.
        p = rrect(p, (fill_x, cy - inner_h * 0.22), (fill_w - inner_h * 0.2).max(1.0), inner_h * 0.28, inner_h * 0.14)
            .fill_color(hexa(0xffffff, 0.32))
            .fill();
    }
    rrect(p, (cx, cy), w, h, r)
        .stroke_color(hex(palette::INK))
        .line_width(stroke)
        .stroke()
}

/// Dark charcoal background for the compact unit movement badge.
pub const MOVEMENT_BADGE_BG: u32 = 0x202228;
/// Bold gold accent for active remaining movement points (> 0).
pub const MOVEMENT_BADGE_GOLD: u32 = palette::GOLD;
/// Muted gray accent when remaining movement points reach zero.
pub const MOVEMENT_BADGE_ZERO: u32 = 0x8c929c;

/// Small crisp right-facing boot silhouette centered at `(x, y)` with size `s`.
pub fn boot_icon(p: Painter, (x, y): (f32, f32), s: f32, color: u32) -> Painter {
    let pt = |dx: f32, dy: f32| point(px(x + dx * s), px(y + dy * s));
    p.begin_path()
        .move_to(x - 0.38 * s, y - 0.44 * s)
        .line_to(x + 0.08 * s, y - 0.44 * s)
        .line_to(x + 0.04 * s, y - 0.26 * s)
        .line_to(x + 0.04 * s, y - 0.02 * s)
        .quadratic_curve_to(pt(0.18, 0.04), pt(0.36, 0.14))
        .quadratic_curve_to(pt(0.46, 0.24), pt(0.40, 0.42))
        .line_to(x - 0.02 * s, y + 0.42 * s)
        .line_to(x - 0.06 * s, y + 0.34 * s)
        .line_to(x - 0.14 * s, y + 0.34 * s)
        .line_to(x - 0.16 * s, y + 0.42 * s)
        .line_to(x - 0.36 * s, y + 0.42 * s)
        .line_to(x - 0.34 * s, y - 0.26 * s)
        .close_path()
        .fill_color(hex(color))
        .fill()
}

/// Compact boot-only indicator centered at `(cx, cy)` in world units proportional
/// to unit radius `ur`, shown on unselected friendly units with movement points left.
pub fn movement_boot_badge(p: Painter, (cx, cy): (f32, f32), ur: f32) -> Painter {
    let size = 0.76 * ur;
    let r = 0.22 * ur;
    let border_w = 0.085 * ur;

    let p = rrect(p, (cx, cy), size, size, r)
        .fill_color(hex(MOVEMENT_BADGE_BG))
        .fill()
        .stroke_color(hex(MOVEMENT_BADGE_GOLD))
        .line_width(border_w)
        .stroke();

    boot_icon(p, (cx, cy), 0.48 * ur, MOVEMENT_BADGE_GOLD)
}

/// Compact movement-point badge centered at `(cx, cy)` in world units proportional
/// to unit radius `ur`, displaying a small boot icon and remaining movement points.
/// Uses gold accents when `mp > 0` and muted gray when `mp == 0`.
pub fn movement_badge(p: Painter, (cx, cy): (f32, f32), mp: u32, ur: f32, px1: f32) -> Painter {
    let w = 1.40 * ur;
    let h = 0.76 * ur;
    let r = 0.22 * ur;
    let border_w = 0.085 * ur;
    let accent = if mp > 0 { MOVEMENT_BADGE_GOLD } else { MOVEMENT_BADGE_ZERO };

    let mut p = rrect(p, (cx, cy), w, h, r)
        .fill_color(hex(MOVEMENT_BADGE_BG))
        .fill()
        .stroke_color(hex(accent))
        .line_width(border_w)
        .stroke();

    p = boot_icon(p, (cx - 0.28 * ur, cy), 0.48 * ur, accent);

    let font_size = if mp >= 10 { 0.48 * ur } else { 0.56 * ur };
    text_at(p, &mp.to_string(), (cx + 0.28 * ur, cy + 0.02 * ur), font_size, accent, 800, px1)
}

/// Rich ("2×") tile indicator badge: chunky emerald medallion with gold rim & "2×".
pub fn rich_badge(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let lw = (line * 1.15).max(0.25);
    let mut p = circle(p, (x, y + r * 0.10), r * 1.04)
        .fill_color(hexa(0x0b1f26, 0.34))
        .fill();
    p = ink_pen(p, lw);
    p = circle(p, (x, y), r)
        .fill_style(vgrad(y - r, y + r, 0x4ee088, 0x1a8f54))
        .fill()
        .stroke();
    p = circle(p, (x, y), r * 0.82)
        .stroke_color(hex(palette::GOLD))
        .line_width((lw * 0.75).max(0.8))
        .stroke();
    text_at(p, "2×", (x, y + r * 0.04), r * 1.08, 0xfffef5, 900, 1.0)
}

/// What a tray button shows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Glyph {
    Road,
    Building(BuildingKind),
    FactionBuilding(BuildingKind, Faction),
    Unit(UnitKind),
    TileBuilding(TileBuildingKind),
    Spell(Spell),
    Spellbook,
    Trade,
    Hold,
    Chest,
    Shrine,
    Creature(RobberKind),
    SpiderWeb,
}

/// Draws a Fallen Bones battlefield pile (crossed ivory bones, weathered skull & faint teal glow).
pub fn bone_pile(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let lw = line.max(1.0);
    let mut p = ground_shadow(p, (x, y + 0.42 * r), r * 1.1);
    p = circle(p, (x, y + 0.08 * r), r * 0.92).fill_color(hexa(0x5ef2d6, 0.22)).fill();
    // Crossed ivory bones underneath.
    p = p
        .stroke_color(hex(palette::INK))
        .line_width((lw * 2.2).max(2.6))
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(x - 0.72 * r, y - 0.18 * r)
        .line_to(x + 0.72 * r, y + 0.42 * r)
        .move_to(x + 0.72 * r, y - 0.18 * r)
        .line_to(x - 0.72 * r, y + 0.42 * r)
        .stroke();
    p = p
        .stroke_color(hex(0xf2ede0))
        .line_width((lw * 1.25).max(1.5))
        .begin_path()
        .move_to(x - 0.72 * r, y - 0.18 * r)
        .line_to(x + 0.72 * r, y + 0.42 * r)
        .move_to(x + 0.72 * r, y - 0.18 * r)
        .line_to(x - 0.72 * r, y + 0.42 * r)
        .stroke();
    // Weathered skull resting atop the bones.
    p = ink_pen(p, lw * 0.9);
    p = circle(p, (x, y - 0.12 * r), r * 0.46).fill_color(hex(0xf5f1e6)).fill().stroke();
    p = circle(p, (x - 0.16 * r, y - 0.12 * r), r * 0.10).fill_color(hex(0x1f2933)).fill();
    circle(p, (x + 0.16 * r, y - 0.12 * r), r * 0.10).fill_color(hex(0x1f2933)).fill()
}

/// `glyph` drawn to fit a `w` × `h` box at the origin, in `color`.
pub fn glyph(p: Painter, glyph: Glyph, color: u32, w: f32, h: f32) -> Painter {
    let c = (w / 2.0, h / 2.0);
    match glyph {
        Glyph::Road => road(p, (w * 0.18, h * 0.75), (w * 0.82, h * 0.25), color, h * 0.28),
        Glyph::Building(kind) => {
            let u = h / if kind == BuildingKind::City { 6.2 } else { 4.8 };
            let y = if kind == BuildingKind::City { h * 0.60 } else { h * 0.54 };
            building(p, (c.0, y), kind, color, u, 1.25)
        }
        Glyph::FactionBuilding(kind, faction) => {
            let u = h / if kind == BuildingKind::City { 6.2 } else { 4.8 };
            let y = if kind == BuildingKind::City { h * 0.60 } else { h * 0.54 };
            building_for(p, (c.0, y), kind, faction, color, u, 1.25)
        }
        Glyph::Unit(kind) => unit_piece(p, (c.0, h * 0.54), kind, color, h * 0.34, 1.25),
        Glyph::TileBuilding(kind) => tile_building(p, (c.0, h * 0.58), kind, color, true, h * 0.28, 1.15),
        Glyph::Spell(spell) => spell_emblem(p, spell, c, h * 0.44, 1.25),
        Glyph::Spellbook => spellbook(p, w, h),
        Glyph::Chest => chest(p, (c.0, h * 0.56), h * 0.40, 1.25),
        Glyph::Shrine => shrine(p, (c.0, h * 0.58), h * 0.27, palette::GOLD, 1.25),
        Glyph::Creature(kind) => robber_piece(p, kind, (c.0, h * 0.56), h * 0.30, 1.2, 0.0),
        Glyph::SpiderWeb => spider_web(p, c, h * 0.44, 1.2, 1.0),
        Glyph::Trade => {
            let arrow = |p: Painter, y: f32, dir: f32, col: u32| {
                let (x0, x1) = if dir > 0.0 { (w * 0.18, w * 0.82) } else { (w * 0.82, w * 0.18) };
                let p = p
                    .stroke_color(hex(palette::INK))
                    .line_width(h * 0.20)
                    .line_cap(LineCap::Round)
                    .begin_path()
                    .move_to(x0, y)
                    .line_to(x1 - dir * h * 0.14, y)
                    .stroke()
                    .stroke_color(hex(col))
                    .line_width(h * 0.12)
                    .stroke();
                ink_pen(p, 1.1)
                    .pipe_poly(&[(x1, y), (x1 - dir * h * 0.28, y - h * 0.18), (x1 - dir * h * 0.28, y + h * 0.18)])
                    .fill_color(hex(col))
                    .fill()
                    .stroke()
            };
            let p = arrow(p, h * 0.33, 1.0, 0x2d7de0);
            arrow(p, h * 0.68, -1.0, palette::GO)
        }
        Glyph::Hold => {
            let r = h * 0.40;
            let bar_x = r * 0.34;
            let bar_y = r * 0.44;
            let p = circle(p, c, r)
                .fill_color(hexa(color, 0.18))
                .fill()
                .stroke_color(hex(color))
                .line_width((h * 0.09).max(1.5))
                .stroke();
            p.stroke_color(hex(color))
                .line_width((h * 0.13).max(2.0))
                .line_cap(LineCap::Round)
                .begin_path()
                .move_to(c.0 - bar_x, c.1 - bar_y)
                .line_to(c.0 - bar_x, c.1 + bar_y)
                .move_to(c.0 + bar_x, c.1 - bar_y)
                .line_to(c.0 + bar_x, c.1 + bar_y)
                .stroke()
        }
    }
}

trait PipePoly {
    fn pipe_poly(self, pts: &[(f32, f32)]) -> Painter;
}
impl PipePoly for Painter {
    fn pipe_poly(self, pts: &[(f32, f32)]) -> Painter {
        poly(self, pts)
    }
}
