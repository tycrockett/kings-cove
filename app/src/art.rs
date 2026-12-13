//! Drawings shared by the board, the HUD and the effects layer: resource
//! icons, pieces and text, plus the easing curves the animations use.
//! Every function draws around a center in the painter's current units;
//! `line` is the stroke width in those units.

use std::f32::consts::{PI, TAU};

use kings_cove_engine::{BuildingKind, Resource, Season, Spell, TileBuildingKind, UnitKind};
use nsh_core::{
    canvas::{CanvasGradient, CanvasTextAlign, CanvasTextBaseline, LineCap},
    prelude::*,
};

use crate::palette::{self, hex, hexa};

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
    p.shadow(hexa(0x000000, alpha), px(blur), point(px(0.0), px(dy)))
}

pub fn no_shadow(p: Painter) -> Painter {
    p.shadow(hexa(0x000000, 0.0), px(0.0), point(px(0.0), px(0.0)))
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

// ----- Resource icons -----

/// A resource's tile-shaped badge with its emblem, `s` across.
pub fn resource_icon(p: Painter, r: Resource, (x, y): (f32, f32), s: f32, line: f32) -> Painter {
    let base = palette::resource(r);
    let h = s / 2.0;
    let mut p = rrect(p, (x, y), s, s, s * 0.26)
        .fill_style(vgrad(y - h, y + h, palette::lighten(base, 0.28), palette::shade(base, 0.8)))
        .fill()
        .stroke_color(hex(palette::shade(base, 0.5)))
        .line_width(line)
        .stroke();
    let u = h * 0.74;
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let ink = hexa(0xfffbf0, 0.97);
    let dark = hexa(palette::shade(base, 0.45), 0.45);
    match r {
        Resource::Wood => {
            p = p.fill_color(ink).fill_rect(x - 0.13 * u, y + 0.5 * u, 0.26 * u, 0.36 * u);
            for (top, half, bottom) in [(-0.9, 0.42, -0.28), (-0.55, 0.58, 0.12), (-0.18, 0.76, 0.56)] {
                p = poly(p, &[at(0.0, top), at(half, bottom), at(-half, bottom)]).fill();
            }
            poly(p, &[at(0.0, -0.9), at(0.76, 0.56), at(0.0, 0.56)]).fill_color(dark).fill()
        }
        Resource::Stone => {
            p = poly(p, &[at(-0.05, 0.75), at(0.45, -0.1), at(0.92, 0.75)]).fill_color(hexa(0xfffbf0, 0.75)).fill();
            p = poly(p, &[at(-0.9, 0.75), at(-0.12, -0.78), at(0.62, 0.75)]).fill_color(ink).fill();
            p = poly(p, &[at(-0.12, -0.78), at(0.62, 0.75), at(0.12, 0.75)]).fill_color(dark).fill();
            poly(p, &[at(-0.12, -0.78), at(-0.36, -0.3), at(-0.12, -0.38), at(0.12, -0.3)])
                .fill_color(hex(0xffffff))
                .fill()
        }
        Resource::Food => {
            p = p
                .stroke_color(ink)
                .line_width(0.12 * u)
                .begin_path()
                .move_to(x, y + 0.9 * u)
                .line_to(x, y - 0.55 * u)
                .stroke()
                .fill_color(ink);
            for k in 0..4 {
                let gy = y + (-0.5 + k as f32 * 0.32) * u;
                p = ellipse(p, (x - 0.2 * u, gy), 0.14 * u, 0.27 * u, -0.55).fill();
                p = ellipse(p, (x + 0.2 * u, gy), 0.14 * u, 0.27 * u, 0.55).fill();
            }
            ellipse(p, (x, y - 0.8 * u), 0.13 * u, 0.25 * u, 0.0).fill()
        }
        Resource::Iron => {
            let bar = |p: Painter, cx: f32, cy: f32| {
                let p = poly(
                    p,
                    &[
                        at(cx - 0.62, cy + 0.3),
                        at(cx + 0.62, cy + 0.3),
                        at(cx + 0.42, cy - 0.2),
                        at(cx - 0.42, cy - 0.2),
                    ],
                )
                .fill_color(ink)
                .fill();
                poly(
                    p,
                    &[
                        at(cx + 0.62, cy + 0.3),
                        at(cx + 0.42, cy - 0.2),
                        at(cx + 0.3, cy - 0.2),
                        at(cx + 0.45, cy + 0.3),
                    ],
                )
                .fill_color(dark)
                .fill()
            };
            p = bar(p, -0.36, 0.42);
            p = bar(p, 0.36, 0.42);
            bar(p, 0.0, -0.16)
        }
        Resource::Mana => {
            // Arcane teardrop gem inside the resource badge.
            let drop = [
                at(0.0, -0.88),
                at(0.56, 0.14),
                at(0.46, 0.62),
                at(0.0, 0.84),
                at(-0.46, 0.62),
                at(-0.56, 0.14),
            ];
            let p = poly(p, &drop).fill_color(ink).fill();
            poly(p, &[at(0.0, -0.88), at(0.56, 0.14), at(0.46, 0.62), at(0.0, 0.84)])
                .fill_color(hexa(0x8fd8ff, 0.55))
                .fill()
        }
    }
}

// ----- Backgrounds -----

/// A `w` × `h` sea of hexagonal water tiles, muted and darkened toward the
/// edges so the title and main menu actions read calmly above it. It never
/// moves, so it is drawn once per size.
pub fn water_tiles(p: Painter, w: f32, h: f32) -> Painter {
    const R: f32 = 34.0;
    let (dx, dy) = (R * 3f32.sqrt(), R * 1.5);
    let mut p = p.fill_color(hex(0x102832)).fill_rect(0.0, 0.0, w, h);
    for row in -1..(h / dy) as i32 + 2 {
        for col in -1..(w / dx) as i32 + 2 {
            let c = (col as f32 * dx + if row % 2 != 0 { dx / 2.0 } else { 0.0 }, row as f32 * dy);
            let seed = (row + 1) as u32 * 131 + (col + 1) as u32;
            let top = palette::lighten(0x215060, 0.12 * hash01(seed));
            p = poly(p, &hex_points(c, R * 0.93))
                .fill_style(vgrad(c.1 - R, c.1 + R, top, palette::shade(top, 0.78)))
                .fill()
                .stroke_color(hexa(0x8fd3d0, 0.16))
                .line_width(1.2)
                .stroke();
            p = p.stroke_color(hexa(0xffffff, 0.08)).line_width(1.3);
            for i in 0..2 {
                let at = (c.0 + (hash01(seed * 7 + i) - 0.5) * R * 0.9, c.1 + (hash01(seed * 11 + i) - 0.5) * R * 0.8);
                let r = R * (0.14 + 0.08 * hash01(seed * 13 + i));
                p = p.begin_path().arc(at.0, at.1, r, PI * 1.15, PI * 1.85).stroke();
                p = p.begin_path().arc(at.0 + r * 1.3, at.1 + r * 0.1, r * 0.8, PI * 1.2, PI * 1.8).stroke();
            }
        }
    }
    let middle = point(px(w / 2.0), px(h * 0.42));
    let edges = CanvasGradient::radial(middle, px(0.0), middle, px(w.max(h) * 0.85))
        .add_color_stop(percentage(0.0), hexa(0x0b1f27, 0.24))
        .add_color_stop(percentage(0.5), hexa(0x0b1f27, 0.36))
        .add_color_stop(percentage(1.0), hexa(0x0b1f27, 0.72));
    p.fill_style(edges).fill_rect(0.0, 0.0, w, h)
}

/// Minimal user silhouette icon for the home screen profile button.
pub fn profile_icon(p: Painter, s: f32, color: u32) -> Painter {
    let p = p.stroke_color(hex(color)).line_width(s * 0.085).line_cap(LineCap::Round);
    let p = circle(p, (s * 0.5, s * 0.34), s * 0.16).stroke();
    p.begin_path().arc(s * 0.5, s * 0.91, s * 0.33, PI * 1.14, PI * 1.86).stroke()
}

/// Minimal gear icon for the home screen settings button.
pub fn gear_icon(p: Painter, s: f32, color: u32) -> Painter {
    let c = s * 0.5;
    let mut p = p.stroke_color(hex(color)).line_width(s * 0.085).line_cap(LineCap::Round);
    p = circle(p, (c, c), s * 0.13).stroke();
    p = circle(p, (c, c), s * 0.27).stroke();
    p = p.line_width(s * 0.105);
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

/// Tasteful medieval gold crown emblem for the hosting unlock dialog.
pub fn crown_icon(p: Painter, w: f32, h: f32) -> Painter {
    let at = |x: f32, y: f32| (x * w, y * h);
    let body = [
        at(0.14, 0.80),
        at(0.08, 0.34),
        at(0.32, 0.54),
        at(0.50, 0.20),
        at(0.68, 0.54),
        at(0.92, 0.34),
        at(0.86, 0.80),
    ];
    let stroke = hex(palette::shade(palette::GOLD, 0.58));
    let mut p = poly(p, &body)
        .fill_style(vgrad(h * 0.18, h * 0.84, palette::lighten(palette::GOLD, 0.2), palette::shade(palette::GOLD, 0.84)))
        .fill()
        .stroke_color(stroke)
        .line_width(1.2)
        .stroke();
    // Base band.
    p = rrect(p, (w * 0.5, h * 0.83), w * 0.74, h * 0.13, h * 0.06)
        .fill_color(hex(palette::shade(palette::GOLD, 0.82)))
        .fill()
        .stroke_color(stroke)
        .line_width(1.1)
        .stroke();
    // Three subtle crown finials.
    for (fx, fy, r) in [(0.08, 0.29, 0.065), (0.50, 0.15, 0.08), (0.92, 0.29, 0.065)] {
        p = circle(p, at(fx, fy), h * r)
            .fill_color(hex(palette::lighten(palette::GOLD, 0.25)))
            .fill()
            .stroke_color(stroke)
            .line_width(1.0)
            .stroke();
    }
    p
}

/// Minimal checkmark icon for concise benefit checklists.
pub fn check_icon(p: Painter, s: f32, color: u32) -> Painter {
    p.stroke_color(hex(color))
        .line_width(s * 0.14)
        .line_cap(LineCap::Round)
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
        .line_width(s * 0.115)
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
        .line_width(s * 0.125)
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(s * 0.36, s * 0.22)
        .line_to(s * 0.66, s * 0.50)
        .line_to(s * 0.36, s * 0.78)
        .stroke()
}

/// Gold-toned crossed swords icon for the Match mode card.
pub fn swords_icon(p: Painter, s: f32) -> Painter {
    let blade_stroke = hex(palette::shade(palette::GOLD, 0.58));
    let guard_color = hex(palette::shade(palette::GOLD, 0.70));
    let draw_sword = |mut p: Painter, flip: f32| -> Painter {
        let pt = |x: f32, y: f32| {
            let nx = if flip < 0.0 { 1.0 - x } else { x };
            (nx * s, y * s)
        };
        // Tapered blade from upper-left tip down toward lower-right hilt.
        let blade = [pt(0.18, 0.16), pt(0.30, 0.20), pt(0.68, 0.62), pt(0.62, 0.68), pt(0.20, 0.30)];
        p = poly(p, &blade)
            .fill_style(vgrad(s * 0.16, s * 0.70, palette::lighten(palette::GOLD, 0.22), palette::shade(palette::GOLD, 0.84)))
            .fill()
            .stroke_color(blade_stroke)
            .line_width((s * 0.048).max(1.0))
            .stroke();
        // Grip and pommel.
        let (hx0, hy0) = pt(0.66, 0.66);
        let (hx1, hy1) = pt(0.80, 0.80);
        p = p
            .stroke_color(blade_stroke)
            .line_width((s * 0.095).max(1.8))
            .line_cap(LineCap::Round)
            .begin_path()
            .move_to(hx0, hy0)
            .line_to(hx1, hy1)
            .stroke();
        // Crossguard perpendicular to the blade.
        let (gx0, gy0) = pt(0.56, 0.74);
        let (gx1, gy1) = pt(0.74, 0.56);
        p = p
            .stroke_color(guard_color)
            .line_width((s * 0.10).max(2.0))
            .line_cap(LineCap::Round)
            .begin_path()
            .move_to(gx0, gy0)
            .line_to(gx1, gy1)
            .stroke();
        circle(p, pt(0.82, 0.82), s * 0.065)
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke_color(blade_stroke)
            .line_width((s * 0.042).max(0.9))
            .stroke()
    };
    let p = draw_sword(p, 1.0);
    draw_sword(p, -1.0)
}

/// Gold-toned trophy cup icon for the Tournament mode card.
pub fn trophy_icon(p: Painter, s: f32) -> Painter {
    let at = |x: f32, y: f32| (x * s, y * s);
    let stroke = hex(palette::shade(palette::GOLD, 0.58));
    let lw = (s * 0.052).max(1.1);
    let handle_lw = (s * 0.072).max(1.5);
    // Curved left & right handles behind the cup.
    let mut p = p
        .stroke_color(hex(palette::shade(palette::GOLD, 0.72)))
        .line_width(handle_lw)
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(s * 0.30, s * 0.23)
        .bezier_curve_to(
            point(px(s * 0.13), px(s * 0.23)),
            point(px(s * 0.14), px(s * 0.45)),
            point(px(s * 0.33), px(s * 0.45)),
        )
        .move_to(s * 0.70, s * 0.23)
        .bezier_curve_to(
            point(px(s * 0.87), px(s * 0.23)),
            point(px(s * 0.86), px(s * 0.45)),
            point(px(s * 0.67), px(s * 0.45)),
        )
        .stroke();
    // Stem.
    p = p
        .stroke_color(hex(palette::shade(palette::GOLD, 0.76)))
        .line_width((s * 0.11).max(2.2))
        .begin_path()
        .move_to(s * 0.50, s * 0.55)
        .line_to(s * 0.50, s * 0.73)
        .stroke();
    // Cup chalice.
    p = p
        .begin_path()
        .move_to(s * 0.27, s * 0.17)
        .line_to(s * 0.73, s * 0.17)
        .bezier_curve_to(
            point(px(s * 0.72), px(s * 0.48)),
            point(px(s * 0.62), px(s * 0.58)),
            point(px(s * 0.50), px(s * 0.58)),
        )
        .bezier_curve_to(
            point(px(s * 0.38), px(s * 0.58)),
            point(px(s * 0.28), px(s * 0.48)),
            point(px(s * 0.27), px(s * 0.17)),
        )
        .close_path()
        .fill_style(vgrad(s * 0.17, s * 0.58, palette::lighten(palette::GOLD, 0.22), palette::shade(palette::GOLD, 0.84)))
        .fill()
        .stroke_color(stroke)
        .line_width(lw)
        .stroke();
    // Pedestal collar & base.
    p = rrect(p, at(0.50, 0.75), s * 0.28, s * 0.08, s * 0.03)
        .fill_color(hex(palette::shade(palette::GOLD, 0.85)))
        .fill()
        .stroke_color(stroke)
        .line_width(lw * 0.9)
        .stroke();
    rrect(p, at(0.50, 0.83), s * 0.44, s * 0.09, s * 0.035)
        .fill_color(hex(palette::shade(palette::GOLD, 0.76)))
        .fill()
        .stroke_color(stroke)
        .line_width(lw * 0.9)
        .stroke()
}

// ----- Pieces -----

fn ground_shadow(p: Painter, (x, y): (f32, f32), rx: f32) -> Painter {
    ellipse(p, (x, y), rx, rx * 0.32, 0.0).fill_color(hexa(0x000000, 0.28)).fill()
}

/// Outpost: a tent with a pennant. Town: a house. City: a castle. `u` is
/// the piece's unit (about a ninth of its height).
pub fn building(p: Painter, (x, y): (f32, f32), kind: BuildingKind, color: u32, u: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let dark = palette::shade(color, 0.72);
    let ink = hex(palette::INK);
    let window = hex(0xffe39a);
    let mut p = ground_shadow(p, at(0.0, 1.15), 1.9 * u);
    p = p.stroke_color(ink).line_width(line);
    match kind {
        BuildingKind::Outpost => {
            p = p.begin_path().move_to(x, y - 1.3 * u).line_to(x, y - 2.2 * u).stroke();
            p = poly(p, &[at(0.0, -2.2), at(0.95, -1.9), at(0.0, -1.6)]).fill_color(hex(color)).fill().stroke();
            let tent = [at(0.0, -1.35), at(1.35, 1.05), at(-1.35, 1.05)];
            p = poly(p, &tent).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.0, -1.35), at(1.35, 1.05), at(0.0, 1.05)]).fill_color(hex(dark)).fill();
            p = poly(p, &tent).stroke();
            poly(p, &[at(0.0, 0.0), at(0.5, 1.05), at(-0.5, 1.05)]).fill_color(ink).fill()
        }
        BuildingKind::Town => {
            let walls = [at(-1.15, -0.15), at(1.15, -0.15), at(1.15, 1.1), at(-1.15, 1.1)];
            p = poly(p, &walls).fill_color(hex(color)).fill().stroke();
            p = poly(p, &[at(-1.45, -0.05), at(0.0, -1.55), at(1.45, -0.05)]).fill_color(hex(dark)).fill().stroke();
            p = p.fill_color(ink).fill_rect(x - 0.3 * u, y + 0.35 * u, 0.6 * u, 0.75 * u);
            p.fill_color(window).fill_rect(x + 0.48 * u, y + 0.2 * u, 0.42 * u, 0.4 * u)
        }
        BuildingKind::City => {
            let shape = [
                (-2.0, 1.25),
                (-2.0, -2.2),
                (-1.6, -2.2),
                (-1.6, -1.85),
                (-1.2, -1.85),
                (-1.2, -2.2),
                (-0.8, -2.2),
                (-0.8, -0.6),
                (0.8, -0.6),
                (0.8, -2.2),
                (1.2, -2.2),
                (1.2, -1.85),
                (1.6, -1.85),
                (1.6, -2.2),
                (2.0, -2.2),
                (2.0, 1.25),
            ]
            .map(|(dx, dy)| at(dx, dy));
            p = poly(p, &shape).fill_color(hex(color)).fill();
            p = poly(p, &[at(0.8, -0.6), at(0.8, 1.25), at(2.0, 1.25), at(2.0, -2.2), at(0.8, -2.2)])
                .fill_color(hex(dark))
                .fill();
            p = poly(p, &shape).stroke();
            p = p.begin_path().move_to(x - 1.4 * u, y - 2.2 * u).line_to(x - 1.4 * u, y - 3.1 * u).stroke();
            p = poly(p, &[at(-1.4, -3.1), at(-0.5, -2.85), at(-1.4, -2.6)])
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            p = p
                .begin_path()
                .move_to(x - 0.45 * u, y + 1.25 * u)
                .line_to(x - 0.45 * u, y + 0.35 * u)
                .arc(x, y + 0.35 * u, 0.45 * u, PI, 0.0)
                .line_to(x + 0.45 * u, y + 1.25 * u)
                .close_path()
                .fill_color(ink)
                .fill();
            p.fill_color(window).fill_rect(x - 1.6 * u, y - 1.3 * u, 0.4 * u, 0.55 * u).fill_rect(
                x + 1.2 * u,
                y - 1.3 * u,
                0.4 * u,
                0.55 * u,
            )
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
    let cap = hexa(0xf4f9fc, 0.94 * snow);
    let trim = hexa(0x9fb8c9, 0.75 * snow);
    p = p.stroke_color(trim).line_width((line * 0.7).max(0.6));
    match kind {
        BuildingKind::Outpost => {
            poly(p, &[at(0.0, -1.38), at(0.88, 0.15), at(0.28, -0.05), at(0.0, 0.1), at(-0.28, -0.05), at(-0.88, 0.15)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        BuildingKind::Town => {
            poly(
                p,
                &[
                    at(-1.46, -0.06),
                    at(0.0, -1.58),
                    at(1.46, -0.06),
                    at(1.05, -0.22),
                    at(0.55, -0.58),
                    at(0.0, -0.82),
                    at(-0.55, -0.58),
                    at(-1.05, -0.22),
                ],
            )
            .fill_color(cap)
            .fill()
            .stroke()
        }
        BuildingKind::City => {
            // Snow caps across left/right tower merlons and central curtain wall top.
            for (x0, x1, yt) in [
                (-2.02, -1.58, -2.22),
                (-1.22, -0.78, -2.22),
                (0.78, 1.22, -2.22),
                (1.58, 2.02, -2.22),
                (-0.82, 0.82, -0.62),
            ] {
                p = rrect(p, at((x0 + x1) * 0.5, yt + 0.14), (x1 - x0) * u, 0.32 * u, 0.12 * u)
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
    let cap = hexa(0xf4f9fc, 0.92 * snow);
    let trim = hexa(0x9fb8c9, 0.72 * snow);
    p = p.stroke_color(trim).line_width((line * 0.65).max(0.6));
    match kind {
        TileBuildingKind::Market => {
            poly(p, &[at(-1.05, -0.62), at(1.05, -0.62), at(0.96, -0.98), at(-0.96, -0.98)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Armory => {
            poly(p, &[at(-0.92, -0.68), at(0.92, -0.68), at(0.76, -1.02), at(-0.76, -1.02)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::ArcheryRange => {
            poly(p, &[at(-1.02, -0.58), at(0.45, -0.58), at(0.32, -0.96), at(-0.92, -0.96)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Arcanum => {
            poly(p, &[at(-0.62, -0.84), at(0.0, -1.48), at(0.62, -0.84), at(0.2, -0.96), at(-0.2, -0.96)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
        TileBuildingKind::Siegeworks => {
            poly(p, &[at(-0.92, -0.52), at(0.0, -1.12), at(0.92, -0.52), at(0.4, -0.68), at(-0.4, -0.68)])
                .fill_color(cap)
                .fill()
                .stroke()
        }
    }
}

/// Crisp seasonal emblem drawn inside HUD pills and popovers.
pub fn season_icon(mut p: Painter, season: Season, (cx, cy): (f32, f32), r: f32) -> Painter {
    match season {
        Season::Spring => {
            // Fresh blossom with 5 soft petals & golden center.
            for i in 0..5 {
                let a = i as f32 * TAU / 5.0 - PI / 2.0;
                p = circle(p, (cx + a.cos() * r * 0.48, cy + a.sin() * r * 0.48), r * 0.36)
                    .fill_color(hex(0xffb7d5))
                    .fill()
                    .stroke_color(hex(0xd16d9a))
                    .line_width((r * 0.1).max(0.8))
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.28).fill_color(hex(palette::GOLD)).fill()
        }
        Season::Summer => {
            // Radiant golden sun with 8 rays.
            p = p.stroke_color(hex(0xe89b1a)).line_width((r * 0.18).max(1.2));
            for i in 0..8 {
                let a = i as f32 * TAU / 8.0;
                p = p
                    .begin_path()
                    .move_to(cx + a.cos() * r * 0.55, cy + a.sin() * r * 0.55)
                    .line_to(cx + a.cos() * r * 0.92, cy + a.sin() * r * 0.92)
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.46)
                .fill_color(hex(0xffd24c))
                .fill()
                .stroke_color(hex(0xb86d0b))
                .line_width((r * 0.1).max(0.8))
                .stroke()
        }
        Season::Autumn => {
            // Warm orange-red autumn leaf with central vein.
            let leaf = [
                (cx, cy - r * 0.88),
                (cx + r * 0.65, cy - r * 0.15),
                (cx + r * 0.48, cy + r * 0.52),
                (cx, cy + r * 0.72),
                (cx - r * 0.48, cy + r * 0.52),
                (cx - r * 0.65, cy - r * 0.15),
            ];
            p = poly(p, &leaf)
                .fill_style(vgrad(cy - r, cy + r, 0xf28b29, 0xb8351c))
                .fill()
                .stroke_color(hex(0x6e2010))
                .line_width((r * 0.1).max(0.8))
                .stroke();
            p.stroke_color(hex(0x6e2010))
                .line_width((r * 0.12).max(0.9))
                .begin_path()
                .move_to(cx, cy - r * 0.55)
                .line_to(cx, cy + r * 0.92)
                .stroke()
        }
        Season::Winter => {
            // Crisp 6-spoke snowflake.
            p = p.stroke_color(hex(0x5ea6d6)).line_width((r * 0.18).max(1.2));
            for i in 0..3 {
                let a = i as f32 * PI / 3.0;
                p = p
                    .begin_path()
                    .move_to(cx - a.cos() * r * 0.86, cy - a.sin() * r * 0.86)
                    .line_to(cx + a.cos() * r * 0.86, cy + a.sin() * r * 0.86)
                    .stroke();
            }
            circle(p, (cx, cy), r * 0.24).fill_color(hex(0xe8f6ff)).fill()
        }
    }
}

/// A knight: a shield bearing a sword.
pub fn knight(p: Painter, (x, y): (f32, f32), color: u32, r: f32, line: f32) -> Painter {
    let p = ground_shadow(p, (x, y + 1.05 * r), 0.95 * r);
    let shield = [
        (x - 0.85 * r, y - 0.9 * r),
        (x + 0.85 * r, y - 0.9 * r),
        (x + 0.85 * r, y + 0.05 * r),
        (x + 0.6 * r, y + 0.55 * r),
        (x, y + 1.0 * r),
        (x - 0.6 * r, y + 0.55 * r),
        (x - 0.85 * r, y + 0.05 * r),
    ];
    let p = poly(p, &shield)
        .fill_style(vgrad(y - r, y + r, palette::lighten(color, 0.25), palette::shade(color, 0.78)))
        .fill()
        .stroke_color(hex(palette::INK))
        .line_width(line)
        .stroke();
    p.stroke_color(hex(palette::ink_on(color)))
        .line_width(0.16 * r)
        .begin_path()
        .move_to(x, y - 0.6 * r)
        .line_to(x, y + 0.55 * r)
        .stroke()
        .begin_path()
        .move_to(x - 0.32 * r, y - 0.2 * r)
        .line_to(x + 0.32 * r, y - 0.2 * r)
        .stroke()
}

/// The colours of a spell: its fill, its deep tone and its glow.
pub fn spell_colors(spell: Spell) -> (u32, u32, u32) {
    match spell {
        Spell::Frost => (0xcfeeff, 0x2f7fb8, 0x9fdcff),
        Spell::Bounty => (0xffe58a, 0xb7791f, 0xffd447),
        Spell::Lure => (0xffd9d0, 0xa33a2a, 0xff8a6a),
        Spell::Windfall => (0xfff0c8, 0xa86b00, 0xffc94a),
        Spell::Luck => (0xd2f5dc, 0x1f7a44, 0x6fe09a),
        Spell::Ward => (0xdfe6ff, 0x34479e, 0x8fa8ff),
        Spell::Mend => (0xd5f7e3, 0x1e8449, 0x6ce39f),
        Spell::Bolt => (0xe5e0ff, 0x5c3cb8, 0xb8a3ff),
        Spell::Shatter => (0xffdcc8, 0xb5351b, 0xff8855),
        Spell::SummonWolf => (0xe2e8f0, 0x475569, 0x94a3b8),
        Spell::SummonGiant => (0xf3e4d0, 0x7c4a1d, 0xd8a468),
    }
}

/// A six-armed snowflake of radius `r`.
pub fn snowflake(mut p: Painter, (x, y): (f32, f32), r: f32, color: u32, width: f32) -> Painter {
    p = p.stroke_color(hex(color)).line_width(width);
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
    let k = r * 0.22;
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

/// A spell's emblem: a round seal in the spell's colours bearing its sign.
pub fn spell_emblem(p: Painter, spell: Spell, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let (fill, deep, _) = spell_colors(spell);
    let face = CanvasGradient::radial(point(px(x - 0.3 * r), px(y - 0.35 * r)), px(0.0), point(px(x), px(y)), px(r))
        .add_color_stop(percentage(0.0), hex(0xffffff))
        .add_color_stop(percentage(0.5), hex(fill))
        .add_color_stop(percentage(1.0), hex(palette::shade(fill, 0.8)));
    let p = circle(p, (x, y), r).fill_style(face).fill().stroke_color(hex(deep)).line_width(line).stroke();
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let ink = hex(deep);
    let stroke = (r * 0.14).max(line);
    let segment =
        |p: Painter, a: (f32, f32), b: (f32, f32)| p.begin_path().move_to(a.0, a.1).line_to(b.0, b.1).stroke();
    match spell {
        Spell::Frost => snowflake(p, (x, y), r * 0.68, deep, (r * 0.13).max(line)),
        Spell::Bounty => {
            let mut p = p.fill_color(ink);
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                let (r0, r1) = (0.36, if i % 2 == 0 { 0.78 } else { 0.6 });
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
            circle(p, (x, y), r * 0.3).fill_color(hex(0xffffff)).fill().stroke_color(ink).line_width(line).stroke()
        }
        Spell::Lure => {
            let (a, b, c, d) = (at(0.15, 0.62), at(0.15, -0.18), at(0.15, -0.58), at(-0.18, -0.52));
            let (e, f) = (at(-0.46, -0.44), at(-0.4, -0.16));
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
            let mut p = segment(p.stroke_color(ink).line_width(stroke), at(0.0, 0.05), at(0.22, 0.66));
            p = p.fill_color(ink);
            for (dx, dy) in [(-0.22, -0.22), (0.22, -0.22), (-0.22, 0.22), (0.22, 0.22)] {
                p = circle(p, at(dx, dy), r * 0.25).fill();
            }
            p
        }
        Spell::Windfall => {
            let mut p = p;
            for dy in [0.36, 0.14, -0.08] {
                p = ellipse(p, at(-0.05, dy), r * 0.42, r * 0.15, 0.0)
                    .fill_color(ink)
                    .fill()
                    .stroke_color(hex(0xffe9a0))
                    .line_width(line)
                    .stroke();
            }
            sparkle(p, at(0.42, -0.42), r * 0.26).fill_color(ink).fill()
        }
        Spell::Ward => {
            let shield = [at(-0.5, -0.55), at(0.5, -0.55), at(0.5, 0.0), at(0.0, 0.62), at(-0.5, 0.0)];
            let p = poly(p, &shield).fill_color(ink).fill();
            segment(p.stroke_color(hex(0xffffff)).line_width(stroke * 0.8), at(0.0, -0.4), at(0.0, 0.38))
        }
        Spell::Mend => {
            let p = rrect(p, (x, y), r * 0.36, r * 1.05, r * 0.08).fill_color(ink).fill();
            rrect(p, (x, y), r * 1.05, r * 0.36, r * 0.08).fill_color(ink).fill()
        }
        Spell::Bolt => {
            let bolt = [at(0.15, -0.68), at(-0.35, 0.04), at(0.02, 0.04), at(-0.18, 0.68), at(0.38, -0.08), at(0.02, -0.08)];
            poly(p, &bolt).fill_color(ink).fill()
        }
        Spell::Shatter => {
            let p = star(p, (x, y), r * 0.7).fill_color(ink).fill();
            circle(p, (x, y), r * 0.22).fill_color(hex(0xfff3c0)).fill()
        }
        Spell::SummonWolf => {
            let head = [at(-0.48, -0.55), at(-0.18, -0.18), at(0.18, -0.18), at(0.48, -0.55), at(0.52, 0.12), at(0.0, 0.62), at(-0.52, 0.12)];
            let p = poly(p, &head).fill_color(ink).fill();
            let p = circle(p, at(-0.2, 0.02), r * 0.09).fill_color(hex(0xffffff)).fill();
            circle(p, at(0.2, 0.02), r * 0.09).fill_color(hex(0xffffff)).fill()
        }
        Spell::SummonGiant => {
            let p = circle(p, at(0.0, -0.35), r * 0.26).fill_color(ink).fill();
            let body = [at(-0.52, -0.08), at(0.52, -0.08), at(0.36, 0.62), at(-0.36, 0.62)];
            poly(p, &body).fill_color(ink).fill()
        }
    }
}

/// A spellbook: a violet cover with a gold star and the pages' edge.
pub fn spellbook(p: Painter, w: f32, h: f32) -> Painter {
    let (x0, y0, bw, bh) = (w * 0.2, h * 0.08, w * 0.6, h * 0.84);
    let p = p.fill_color(hex(0xfffaf0)).fill_rect(x0 + bw - w * 0.05, y0 + h * 0.06, w * 0.07, bh - h * 0.12);
    let p = rrect(p, (x0 + bw / 2.0 - w * 0.02, y0 + bh / 2.0), bw, bh, w * 0.06)
        .fill_style(vgrad(y0, y0 + bh, 0x8a5cd0, 0x4b2a86))
        .fill()
        .stroke_color(hex(palette::INK))
        .line_width(1.2)
        .stroke();
    let p = p.fill_color(hex(0x3a1f6a)).fill_rect(x0 - w * 0.02, y0, w * 0.06, bh);
    star(p, (x0 + bw / 2.0, y0 + bh * 0.46), bh * 0.24)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke_color(hex(0x8a5a10))
        .line_width(1.0)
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
    // Hollow glass / parchment interior.
    p = drop_path(p).fill_style(vgrad(top, bot, 0xf2ede0, 0xd4ccb8)).fill();
    if fill > 0.005 {
        p = drop_path(p.save()).clip();
        let surf_y = bot - fill * (bot - top);
        let amp = if fill > 0.04 && fill < 0.96 {
            s * 0.045 * (1.0 - (fill - 0.5).abs() * 1.4).max(0.25)
        } else {
            0.0
        };
        let liquid = vgrad(surf_y - amp, bot, 0x76c4ff, 0x2663c7);
        if fill >= 0.995 {
            p = p.fill_style(liquid).fill_rect(x - rx * 1.2, top - s * 0.05, rx * 2.4, (bot - top) + s * 0.1);
        } else {
            // Wavy liquid surface from left to right.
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
            // Bright foam/meniscus crest along the top of the liquid.
            p = p.begin_path();
            for i in 0..=steps {
                let u = i as f32 / steps as f32;
                let wx = left + (right - left) * u;
                let wy = surf_y + (u * TAU * 1.25 + wave_phase).sin() * amp;
                p = if i == 0 { p.move_to(wx, wy) } else { p.line_to(wx, wy) };
            }
            p = p.stroke_color(hexa(0xd8f3ff, 0.85)).line_width((s * 0.032).max(1.2)).stroke();
            // Rising bubbles inside the filling liquid.
            for b in 0..4u32 {
                let bx = x + (hash01(b * 31 + 7) - 0.5) * rx * 1.1;
                let rise = ((wave_phase * 0.32 + hash01(b * 17 + 3)) % 1.0 + 1.0) % 1.0;
                let by = bot - rise * (bot - surf_y).max(1.0);
                if by > surf_y + s * 0.04 {
                    p = circle(p, (bx, by), s * (0.025 + 0.018 * hash01(b * 13)))
                        .fill_color(hexa(0xe3f6ff, 0.65))
                        .fill();
                }
            }
        }
        p = p.restore();
    }
    // Specular highlight along the upper-left curve.
    let hi_alpha = 0.3 + 0.4 * fill;
    p = ellipse(p, (x - rx * 0.36, y + s * 0.06), rx * 0.14, rx * 0.34, 0.36)
        .fill_color(hexa(0xffffff, hi_alpha))
        .fill();
    drop_path(p).stroke_color(hex(0x22508a)).line_width(line).stroke()
}

/// A cluster of faceted glowing arcane mana crystals of radius `r`.
pub fn mana_crystal(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let ink = hex(0x1b3d73);
    let p = ground_shadow(p, at(0.0, 0.88), 0.9 * r);
    // Left side crystal shard.
    let left = [at(-0.78, 0.62), at(-0.92, -0.15), at(-0.52, -0.58), at(-0.22, -0.12), at(-0.28, 0.72)];
    let p = poly(p, &left)
        .fill_style(vgrad(y - 0.6 * r, y + 0.7 * r, 0x8fd8ff, 0x2a66c9))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // Right side crystal shard.
    let right = [at(0.28, 0.72), at(0.22, -0.05), at(0.62, -0.46), at(0.92, 0.05), at(0.75, 0.66)];
    let p = poly(p, &right)
        .fill_style(vgrad(y - 0.5 * r, y + 0.7 * r, 0x76c4ff, 0x2052a8))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // Main central prism.
    let main = [at(-0.38, 0.82), at(-0.46, -0.25), at(0.0, -0.96), at(0.46, -0.25), at(0.38, 0.82)];
    let p = poly(p, &main).fill_style(vgrad(y - r, y + 0.85 * r, 0xc7f0ff, 0x2e72dc)).fill();
    // Lit left facet & shaded right facet.
    let p = poly(p, &[at(0.0, -0.96), at(-0.46, -0.25), at(-0.14, -0.1), at(0.0, -0.45)])
        .fill_color(hexa(0xffffff, 0.58))
        .fill();
    let p = poly(p, &[at(0.0, -0.96), at(0.46, -0.25), at(0.38, 0.82), at(0.06, 0.82), at(0.12, -0.12)])
        .fill_color(hexa(0x173c7a, 0.28))
        .fill();
    let p = poly(p, &main).stroke_color(ink).line_width(line * 1.1).stroke();
    sparkle(p, at(-0.16, -0.52), r * 0.24).fill_color(hex(0xffffff)).fill()
}

/// An unfurling parchment spell scroll of half-width `r`, opened by `open` (0..=1),
/// revealing `spell`'s emblem in the center.
pub fn scroll_art(mut p: Painter, (x, y): (f32, f32), r: f32, spell: Option<Spell>, open: f32, line: f32) -> Painter {
    let open = open.clamp(0.15, 1.0);
    let ink = hex(palette::INK);
    let half_h = r * (0.28 + 0.58 * open);
    let half_w = r * 0.82;
    p = ground_shadow(p, (x, y + half_h + r * 0.16), r * 0.95);
    // Parchment body.
    p = rrect(p, (x, y), half_w * 2.0, half_h * 2.0, r * 0.08)
        .fill_style(vgrad(y - half_h, y + half_h, 0xfff8e4, 0xe8d5a8))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // Decorative gold rune border lines.
    p = rrect(p, (x, y), half_w * 1.76, (half_h * 1.72).max(r * 0.2), r * 0.04)
        .stroke_color(hexa(0xb8860b, 0.45))
        .line_width(line * 0.7)
        .stroke();
    // Top and bottom rolled wooden rods.
    for sy in [-1.0, 1.0] {
        let ry = y + sy * half_h;
        p = rrect(p, (x, ry), half_w * 2.32, r * 0.24, r * 0.12)
            .fill_style(vgrad(ry - r * 0.12, ry + r * 0.12, 0xd89f5c, 0x7b4e22))
            .fill()
            .stroke_color(ink)
            .line_width(line)
            .stroke();
        for sx in [-1.0, 1.0] {
            p = circle(p, (x + sx * half_w * 1.18, ry), r * 0.13)
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke_color(ink)
                .line_width(line * 0.8)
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

/// Gleaming iron ore nuggets & ingots of radius `r`, with a metallic sheen at `gleam` (0..=1).
pub fn iron_ore(mut p: Painter, (x, y): (f32, f32), r: f32, gleam: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let ink = hex(palette::INK);
    p = ground_shadow(p, at(0.0, 0.8), r * 1.05);
    // Craggy dark ore rock behind the ingots.
    let rock = [
        at(-0.92, 0.48),
        at(-0.78, -0.32),
        at(-0.22, -0.82),
        at(0.38, -0.7),
        at(0.88, -0.18),
        at(0.92, 0.52),
        at(0.32, 0.78),
        at(-0.42, 0.78),
    ];
    p = poly(p, &rock)
        .fill_style(vgrad(y - 0.82 * r, y + 0.78 * r, 0x8a95a2, 0x3b444f))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // Bright metallic ore veins embedded in the stone.
    for vein in [
        [at(-0.56, -0.18), at(-0.24, -0.52), at(0.06, -0.22), at(-0.22, 0.04)],
        [at(0.18, -0.45), at(0.56, -0.22), at(0.46, 0.14), at(0.12, -0.05)],
    ] {
        p = poly(p, &vein)
            .fill_style(vgrad(y - 0.55 * r, y + 0.2 * r, 0xe8eff7, 0x7b8999))
            .fill()
            .stroke_color(ink)
            .line_width(line * 0.75)
            .stroke();
    }
    // Two forged iron bars stacked in front.
    let ingot = |p: Painter, cx: f32, cy: f32| {
        let top = [
            at(cx - 0.36, cy - 0.18),
            at(cx + 0.36, cy - 0.18),
            at(cx + 0.48, cy + 0.18),
            at(cx - 0.48, cy + 0.18),
        ];
        let p = poly(p, &top)
            .fill_style(vgrad(y + (cy - 0.2) * r, y + (cy + 0.2) * r, 0xf2f6fa, 0x7f8e9e))
            .fill()
            .stroke_color(ink)
            .line_width(line)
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
        .fill_color(hexa(0xffffff, 0.45))
        .fill()
    };
    p = ingot(p, -0.34, 0.46);
    p = ingot(p, 0.34, 0.46);
    p = ingot(p, 0.0, 0.12);
    // Gleam sparkle sweeping across.
    let gx = x + (gleam - 0.5) * 1.4 * r;
    let gy = y - 0.25 * r + (gleam - 0.5) * 0.4 * r;
    let sp = (1.0 - (gleam - 0.5).abs() * 2.0).max(0.0);
    if sp > 0.05 {
        p = sparkle(p, (gx, gy), r * 0.36 * sp).fill_color(hexa(0xffffff, sp)).fill();
    }
    p
}

/// A banded wooden supply crate of radius `r`, for the Supplies item reveal.
pub fn supplies_crate(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let ink = hex(palette::INK);
    let s = r * 1.45;
    let p = ground_shadow(p, (x, y + s * 0.56), s * 0.65);
    let p = rrect(p, (x, y + r * 0.12), s, s * 0.88, r * 0.1)
        .fill_style(vgrad(y - r * 0.32, y + r * 0.58, 0xd49a56, 0x845224))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // Plank seams.
    let p = p
        .stroke_color(hexa(0x4a2c12, 0.65))
        .line_width(line * 0.85)
        .begin_path()
        .move_to(x - s * 0.46, y + r * 0.12)
        .line_to(x + s * 0.46, y + r * 0.12)
        .stroke()
        .begin_path()
        .move_to(x - s * 0.46, y - r * 0.16)
        .line_to(x + s * 0.46, y + r * 0.4)
        .stroke();
    // Iron corner bands.
    let p = rrect(p, (x, y + r * 0.12), s * 1.04, s * 0.92, r * 0.1)
        .stroke_color(hex(0x4f5a66))
        .line_width(line * 1.6)
        .stroke();
    // Gold lid clasp.
    rrect(p, (x, y - r * 0.22), r * 0.36, r * 0.22, r * 0.04)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke_color(ink)
        .line_width(line * 0.8)
        .stroke()
}

/// Serrated steel bear trap jaws of radius `r`; `snap` runs 0 (open) to 1 (snapped shut).
pub fn bear_trap(mut p: Painter, (x, y): (f32, f32), r: f32, snap: f32, line: f32) -> Painter {
    let snap = snap.clamp(0.0, 1.0);
    let ink = hex(palette::INK);
    p = ground_shadow(p, (x, y + r * 0.42), r * 0.95);
    // Base ring & trigger plate.
    p = ellipse(p, (x, y + r * 0.18), r * 0.86, r * 0.42, 0.0)
        .fill_style(vgrad(y - r * 0.2, y + r * 0.6, 0x5c646e, 0x262a30))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    p = ellipse(p, (x, y + r * 0.18), r * 0.3, r * 0.15, 0.0)
        .fill_color(hex(palette::DANGER))
        .fill()
        .stroke_color(ink)
        .line_width(line * 0.8)
        .stroke();
    // Upper and lower toothed jaws closing together as `snap` -> 1.
    let gap = r * (0.48 * (1.0 - snap) + 0.04);
    for side in [-1.0_f32, 1.0] {
        let jy = y + side * gap;
        let curve = side * r * (0.55 - 0.18 * snap);
        p = p
            .begin_path()
            .move_to(x - r * 0.85, y + r * 0.12)
            .quadratic_curve_to(point(px(x), px(jy + curve)), point(px(x + r * 0.85), px(y + r * 0.12)))
            .stroke_color(ink)
            .line_width(r * 0.22 + line)
            .stroke()
            .stroke_color(hex(0x9aa4b0))
            .line_width(r * 0.18)
            .stroke();
        // Jagged teeth pointing inward.
        for i in 0..5 {
            let u = -0.6 + i as f32 * 0.3;
            let tx = x + u * r;
            let arch = (1.0 - u * u * 1.4).max(0.2);
            let base_y = y + r * 0.12 + (jy + curve * 0.55 - (y + r * 0.12)) * arch;
            let tip_y = base_y - side * r * 0.26;
            p = poly(p, &[(tx - r * 0.08, base_y), (tx + r * 0.08, base_y), (tx, tip_y)])
                .fill_color(hex(0xe2e8f0))
                .fill()
                .stroke_color(ink)
                .line_width(line * 0.7)
                .stroke();
        }
    }
    p
}

/// A bandit: a cloaked outlaw in a deep, peaked hood, the face lost in its
/// shadow but for two glinting eyes over a scarf, a dagger raised in one
/// hand and a purse of stolen coin at the belt.
pub fn bandit(p: Painter, (x, y): (f32, f32), u: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let pt = |dx: f32, dy: f32| point(px(x + dx * u), px(y + dy * u));
    let ink = hex(palette::INK);
    let cloak = vgrad(y - 1.15 * u, y + u, 0x6a5c50, 0x2a221c);
    let p = ground_shadow(p, at(0.0, 1.0), 0.9 * u);
    // The dagger, raised behind the shoulder, its guard above the fist.
    let p = poly(p, &[at(0.57, 0.0), at(0.67, 0.07), at(1.02, -0.62)])
        .fill_style(vgrad(y - 0.62 * u, y + 0.07 * u, 0xf4f6f8, 0x9aa3ad))
        .fill()
        .stroke_color(ink)
        .line_width(line * 0.8)
        .stroke();
    let (g0, g1) = (at(0.52, -0.1), at(0.78, 0.06));
    let p = p
        .stroke_color(hex(0xc9a227))
        .line_width(0.08 * u)
        .begin_path()
        .move_to(g0.0, g0.1)
        .line_to(g1.0, g1.1)
        .stroke();
    // The cloak, flaring to the ground.
    let p = p
        .begin_path()
        .move_to(x - 0.36 * u, y - 0.3 * u)
        .bezier_curve_to(pt(-0.5, 0.2), pt(-0.7, 0.6), pt(-0.78, 1.0))
        .line_to(x + 0.78 * u, y + u)
        .bezier_curve_to(pt(0.7, 0.6), pt(0.5, 0.2), pt(0.36, -0.3))
        .close_path()
        .fill_style(cloak.clone())
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // A belt, with a purse of coin hanging from it.
    let p = poly(p, &[at(-0.53, 0.3), at(0.53, 0.3), at(0.56, 0.42), at(-0.56, 0.42)]).fill_color(hex(0x4a3020)).fill();
    let p = rrect(p, at(0.0, 0.36), 0.14 * u, 0.13 * u, 0.02 * u).fill_color(hex(0xc9a227)).fill();
    let p = circle(p, at(-0.3, 0.6), 0.17 * u)
        .fill_style(vgrad(y + 0.43 * u, y + 0.77 * u, 0xb08a52, 0x6e5230))
        .fill()
        .stroke_color(ink)
        .line_width(line * 0.8)
        .stroke();
    let p = circle(p, at(-0.3, 0.45), 0.05 * u).fill_color(hex(0x4a3020)).fill();
    // The arm from the shoulder to the fist round the dagger's grip.
    let (s0, s1) = (at(0.28, -0.12), at(0.56, 0.12));
    let p = p
        .stroke_color(ink)
        .line_width(0.22 * u + 2.0 * line)
        .line_cap(LineCap::Round)
        .begin_path()
        .move_to(s0.0, s0.1)
        .line_to(s1.0, s1.1)
        .stroke()
        .stroke_color(hex(0x4e433a))
        .line_width(0.22 * u)
        .stroke()
        .line_cap(LineCap::Butt);
    let p = circle(p, at(0.62, 0.13), 0.11 * u)
        .fill_color(hex(0xd7a77a))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // The hood: peaked, the peak falling back.
    let p = p
        .begin_path()
        .move_to(x - 0.5 * u, y - 0.2 * u)
        .bezier_curve_to(pt(-0.58, -0.78), pt(-0.22, -1.08), pt(0.18, -1.15))
        .bezier_curve_to(pt(0.3, -0.95), pt(0.58, -0.72), pt(0.5, -0.2))
        .quadratic_curve_to(pt(0.0, -0.02), pt(-0.5, -0.2))
        .close_path()
        .fill_style(cloak)
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // The face, lost in the hood's shadow inside its lit rim: glinting eyes
    // over a scarf.
    let p = ellipse(p, at(0.0, -0.5), 0.31 * u, 0.29 * u, 0.0).fill_color(hex(0x9a8a7a)).fill();
    let p = ellipse(p, at(0.0, -0.5), 0.27 * u, 0.25 * u, 0.0).fill_color(hex(0x120d0a)).fill();
    let p = p
        .begin_path()
        .move_to(x - 0.27 * u, y - 0.47 * u)
        .quadratic_curve_to(pt(0.0, -0.38), pt(0.27, -0.47))
        .quadratic_curve_to(pt(0.22, -0.28), pt(0.0, -0.25))
        .quadratic_curve_to(pt(-0.22, -0.28), pt(-0.27, -0.47))
        .close_path()
        .fill_color(hex(0x8f2a20))
        .fill();
    let p = ellipse(p, at(-0.1, -0.56), 0.065 * u, 0.035 * u, 0.15).fill_color(hex(0xffd34d)).fill();
    ellipse(p, at(0.1, -0.56), 0.065 * u, 0.035 * u, -0.15).fill_color(hex(0xffd34d)).fill()
}

/// A treasure chest: an item nobody has found yet.
pub fn chest(p: Painter, (x, y): (f32, f32), u: f32, line: f32) -> Painter {
    let ink = hex(palette::INK);
    let at = |dx: f32, dy: f32| point(px(x + dx * u), px(y + dy * u));
    let p = ground_shadow(p, (x, y + 0.78 * u), 1.15 * u);
    let p = rrect(p, (x, y + 0.25 * u), 2.1 * u, 0.95 * u, 0.1 * u)
        .fill_style(vgrad(y - 0.2 * u, y + 0.7 * u, 0xb7793f, 0x7a4a22))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke();
    // A low domed lid, as wide as the chest.
    let p = p
        .begin_path()
        .move_to(x - 1.05 * u, y - 0.22 * u)
        .bezier_curve_to(at(-1.05, -1.0), at(1.05, -1.0), at(1.05, -0.22))
        .close_path()
        .fill_style(vgrad(y - 0.8 * u, y - 0.22 * u, 0xd08a48, 0x8f5a2b))
        .fill()
        .stroke();
    let p = p.fill_color(hex(palette::GOLD)).fill_rect(x - 0.12 * u, y - 0.8 * u, 0.24 * u, 1.52 * u);
    rrect(p, (x, y - 0.15 * u), 0.42 * u, 0.42 * u, 0.06 * u)
        .fill_color(hex(palette::GOLD))
        .fill()
        .stroke_color(ink)
        .line_width(line)
        .stroke()
}

/// A little stone temple, its flame `flame`: a shrine. `u` is about a
/// third of its height.
pub fn shrine(p: Painter, (x, y): (f32, f32), u: f32, flame: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let stone = vgrad(y - 1.1 * u, y + 0.9 * u, 0xfbf7ec, 0xc2b9a3);
    let ink = hex(0x4f4a3e);
    let mut p = ground_shadow(p, at(0.0, 0.95), 1.4 * u).stroke_color(ink).line_width(line);
    // Two steps, two columns, a lintel and a pediment.
    p = rrect(p, at(0.0, 0.78), 2.5 * u, 0.32 * u, 0.06 * u).fill_style(stone.clone()).fill().stroke();
    p = rrect(p, at(0.0, 0.5), 2.1 * u, 0.28 * u, 0.05 * u).fill_style(stone.clone()).fill().stroke();
    for dx in [-0.75, 0.75] {
        p = rrect(p, at(dx, -0.02), 0.3 * u, 0.82 * u, 0.04 * u).fill_style(stone.clone()).fill().stroke();
    }
    p = rrect(p, at(0.0, -0.5), 2.2 * u, 0.22 * u, 0.04 * u).fill_style(stone.clone()).fill().stroke();
    p = poly(p, &[at(-1.2, -0.62), at(1.2, -0.62), at(0.0, -1.15)]).fill_style(stone).fill().stroke();
    // The flame in its bowl, between the columns.
    p = p
        .begin_path()
        .move_to(x, y - 0.38 * u)
        .bezier_curve_to(
            point(px(x + 0.42 * u), px(y - 0.05 * u)),
            point(px(x + 0.3 * u), px(y + 0.2 * u)),
            point(px(x), px(y + 0.22 * u)),
        )
        .bezier_curve_to(
            point(px(x - 0.3 * u), px(y + 0.2 * u)),
            point(px(x - 0.42 * u), px(y - 0.05 * u)),
            point(px(x), px(y - 0.38 * u)),
        )
        .close_path()
        .fill_color(hex(flame))
        .fill()
        .stroke();
    rrect(p, at(0.0, 0.3), 0.7 * u, 0.16 * u, 0.05 * u).fill_color(hex(0x6b6658)).fill().stroke()
}

/// A timbered mine mouth in a heap of rock, its pennant `mark`: a mine. `u`
/// is about a third of its height.
pub fn mine(p: Painter, (x, y): (f32, f32), u: f32, mark: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let ink = hex(0x3d3a33);
    let mut p = ground_shadow(p, at(0.0, 0.95), 1.4 * u).stroke_color(ink).line_width(line);
    let heap = [at(-1.3, 0.85), at(-0.9, -0.2), at(-0.3, -0.75), at(0.4, -0.65), at(1.0, -0.1), at(1.3, 0.85)];
    p = poly(p, &heap).fill_style(vgrad(y - 0.8 * u, y + 0.9 * u, 0xb3ada0, 0x6f6a5e)).fill().stroke();
    // The dark mouth, framed in timber.
    p = rrect(p, at(0.0, 0.35), 0.9 * u, 1.0 * u, 0.12 * u).fill_color(hex(0x1f1d19)).fill();
    let timber = hex(0x8a5a2b);
    for dx in [-0.48, 0.48] {
        p = rrect(p, at(dx, 0.35), 0.18 * u, 1.05 * u, 0.03 * u).fill_color(timber).fill().stroke();
    }
    p = rrect(p, at(0.0, -0.18), 1.2 * u, 0.2 * u, 0.03 * u).fill_color(timber).fill().stroke();
    // A pennant on the heap.
    p = p.begin_path().move_to(x + 0.75 * u, y - 0.3 * u).line_to(x + 0.75 * u, y - 1.2 * u).stroke();
    poly(p, &[at(0.75, -1.2), at(1.35, -1.0), at(0.75, -0.8)]).fill_color(hex(mark)).fill().stroke()
}

/// A plank sawmill by a stack of logs, its pennant `mark`: a lumber mill.
/// `u` is about a third of its height.
pub fn lumber_mill(p: Painter, (x, y): (f32, f32), u: f32, mark: u32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * u, y + dy * u);
    let ink = hex(0x3d3a33);
    let mut p = ground_shadow(p, at(0.0, 0.95), 1.45 * u).stroke_color(ink).line_width(line);
    // The shed and its roof.
    p = rrect(p, at(-0.2, 0.3), 1.6 * u, 1.0 * u, 0.06 * u)
        .fill_style(vgrad(y - 0.2 * u, y + 0.8 * u, 0xc98f55, 0x8f5a2b))
        .fill()
        .stroke();
    p = poly(p, &[at(-1.15, -0.2), at(0.75, -0.2), at(-0.2, -1.0)]).fill_color(hex(0x6b4423)).fill().stroke();
    p = rrect(p, at(-0.2, 0.45), 0.45 * u, 0.7 * u, 0.04 * u).fill_color(hex(0x3b2614)).fill();
    // The saw blade at its side.
    p = circle(p, at(0.85, 0.35), 0.42 * u).fill_color(hex(0xd9dde2)).fill().stroke();
    p = circle(p, at(0.85, 0.35), 0.1 * u).fill_color(ink).fill();
    // Logs stacked in front.
    for (dx, dy) in [(-0.75, 0.8), (-0.25, 0.8), (-0.5, 0.55)] {
        p = circle(p, at(dx, dy), 0.2 * u).fill_color(hex(0xe2b47a)).fill().stroke();
    }
    // A pennant on the roof.
    p = p.begin_path().move_to(x - 0.2 * u, y - 1.0 * u).line_to(x - 0.2 * u, y - 1.5 * u).stroke();
    poly(p, &[at(-0.2, -1.5), at(0.4, -1.3), at(-0.2, -1.1)]).fill_color(hex(mark)).fill().stroke()
}

/// A road from `a` to `b`, `w` wide.
pub fn road(p: Painter, a: (f32, f32), b: (f32, f32), color: u32, w: f32) -> Painter {
    let seg = |p: Painter| p.begin_path().move_to(a.0, a.1).line_to(b.0, b.1);
    let p = seg(p).stroke_color(hex(palette::INK)).line_width(w).stroke();
    let p = seg(p).stroke_color(hex(color)).line_width(w * 0.66).stroke();
    seg(p).stroke_color(hexa(0xffffff, 0.28)).line_width(w * 0.18).stroke()
}

/// Draws a small Final Stand defensive shield badge centered at `(x, y)`.
pub fn final_stand_shield(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let pts = [at(0.0, -1.0), at(0.85, -0.65), at(0.75, 0.25), at(0.0, 1.0), at(-0.75, 0.25), at(-0.85, -0.65)];
    let p = poly(p, &pts)
        .fill_style(vgrad(y - r, y + r, palette::GOLD, 0xc88a1e))
        .fill()
        .stroke_color(hex(0x5a3a08))
        .line_width(line)
        .stroke();
    poly(p, &[at(0.0, -0.62), at(0.42, -0.4), at(0.36, 0.14), at(0.0, 0.58), at(-0.36, 0.14), at(-0.42, -0.4)])
        .fill_color(hexa(0xffffff, 0.45))
        .fill()
}

/// Draws any v2 unit piece centered at `(x, y)` with radius `r`.
pub fn unit_piece(p: Painter, (x, y): (f32, f32), kind: UnitKind, color: u32, r: f32, line: f32) -> Painter {
    let at = |dx: f32, dy: f32| (x + dx * r, y + dy * r);
    let ink = hex(palette::INK);
    match kind {
        UnitKind::Knight => knight(p, (x, y), color, r, line),
        UnitKind::Archer => {
            // Hooded ranger cloak + curved wooden longbow with taut bowstring & nocked arrow.
            let p = ground_shadow(p, at(0.0, 0.96), r * 0.98);
            let cloak = [at(-0.72, 0.9), at(-0.46, -0.18), at(0.28, -0.18), at(0.5, 0.9)];
            let p = poly(p, &cloak)
                .fill_style(vgrad(y - 0.2 * r, y + 0.92 * r, palette::lighten(color, 0.12), palette::shade(color, 0.68)))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            // Face + ranger hood.
            let p = circle(p, at(-0.08, -0.4), r * 0.32).fill_color(hex(0xf3d2b3)).fill().stroke();
            let p = poly(
                p,
                &[at(-0.46, -0.22), at(-0.42, -0.74), at(-0.02, -1.02), at(0.3, -0.62), at(-0.06, -0.56)],
            )
            .fill_color(hex(color))
            .fill()
            .stroke();
            // Curved wooden bow arc on the right.
            let p = p
                .stroke_color(hex(0x7c4a1d))
                .line_width((line * 1.65).max(2.0))
                .begin_path()
                .move_to(x + 0.32 * r, y - 0.82 * r)
                .quadratic_curve_to(point(px(x + 1.05 * r), px(y)), point(px(x + 0.32 * r), px(y + 0.82 * r)))
                .stroke();
            // Taut bowstring.
            let p = p
                .stroke_color(hex(0xf8fafc))
                .line_width((line * 0.65).max(0.9))
                .begin_path()
                .move_to(x + 0.32 * r, y - 0.82 * r)
                .line_to(x + 0.12 * r, y)
                .line_to(x + 0.32 * r, y + 0.82 * r)
                .stroke();
            // Nocked arrow shaft + steel arrowhead.
            let p = p
                .stroke_color(hex(0x4b3219))
                .line_width((line * 1.1).max(1.3))
                .begin_path()
                .move_to(x + 0.08 * r, y)
                .line_to(x + 0.98 * r, y)
                .stroke();
            poly(p, &[at(0.84, -0.18), at(1.16, 0.0), at(0.84, 0.18)])
                .fill_color(hex(0xe2e8f0))
                .fill()
                .stroke_color(ink)
                .line_width((line * 0.7).max(0.8))
                .stroke()
        }
        UnitKind::Scout => {
            // Nimble explorer: feathered cap, swept cloak, and brass spyglass.
            let p = ground_shadow(p, at(0.0, 0.94), r * 0.92);
            let cloak = [at(-0.76, 0.88), at(-0.36, -0.15), at(0.42, -0.15), at(0.56, 0.88)];
            let p = poly(p, &cloak)
                .fill_style(vgrad(y - 0.15 * r, y + 0.9 * r, palette::lighten(color, 0.22), palette::shade(color, 0.7)))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            // Scarf trim.
            let p = poly(p, &[at(-0.38, -0.08), at(0.44, -0.08), at(0.32, 0.16), at(-0.46, 0.16)])
                .fill_color(hex(palette::GOLD))
                .fill()
                .stroke();
            // Face + tilted explorer cap with feather plume.
            let p = circle(p, at(0.0, -0.38), r * 0.31).fill_color(hex(0xf3d2b3)).fill().stroke();
            let p = poly(
                p,
                &[at(-0.48, -0.44), at(-0.1, -0.88), at(0.46, -0.62), at(0.34, -0.42)],
            )
            .fill_color(hex(palette::shade(color, 0.78)))
            .fill()
            .stroke();
            // Feather plume.
            let p = poly(p, &[at(-0.26, -0.76), at(-0.78, -1.06), at(-0.34, -0.58)])
                .fill_color(hex(0xfff1a8))
                .fill()
                .stroke_color(ink)
                .line_width((line * 0.75).max(0.9))
                .stroke();
            // Brass spyglass held forward.
            let p = poly(p, &[at(0.28, -0.16), at(1.06, -0.44), at(1.12, -0.22), at(0.34, 0.04)])
                .fill_color(hex(0xd99b26))
                .fill()
                .stroke_color(ink)
                .line_width((line * 0.8).max(0.9))
                .stroke();
            circle(p, at(1.08, -0.33), r * 0.12)
                .fill_color(hex(0x9fdcff))
                .fill()
                .stroke()
        }
        UnitKind::Villager => {
            // Simple tunic + straw/cloth hat + tool silhouette.
            let p = ground_shadow(p, at(0.0, 0.95), r * 0.95);
            let tunic = [at(-0.65, 0.88), at(-0.42, -0.1), at(0.42, -0.1), at(0.65, 0.88)];
            let p = poly(p, &tunic)
                .fill_style(vgrad(y - 0.1 * r, y + 0.9 * r, palette::lighten(color, 0.2), palette::shade(color, 0.78)))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            let p = circle(p, at(0.0, -0.35), r * 0.34).fill_color(hex(0xf3d2b3)).fill().stroke();
            // Wide brimmed hat.
            let p = ellipse(p, at(0.0, -0.58), r * 0.65, r * 0.16, 0.0)
                .fill_color(hex(0xd4a45a))
                .fill()
                .stroke();
            poly(p, &[at(-0.34, -0.58), at(0.0, -0.96), at(0.34, -0.58)])
                .fill_color(hex(0xc49042))
                .fill()
                .stroke()
        }
        UnitKind::Mage => {
            // Flowing robe + pointed wizard hat + glowing staff orb.
            let p = ground_shadow(p, at(0.0, 0.98), r * 1.0);
            let robe = [at(-0.72, 0.92), at(-0.38, -0.12), at(0.38, -0.12), at(0.72, 0.92)];
            let p = poly(p, &robe)
                .fill_style(vgrad(y - 0.1 * r, y + 0.95 * r, color, palette::shade(color, 0.65)))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            // Pointed hat.
            let p = ellipse(p, at(0.0, -0.32), r * 0.66, r * 0.16, 0.0)
                .fill_color(hex(palette::shade(color, 0.72)))
                .fill()
                .stroke();
            let p = poly(p, &[at(-0.42, -0.32), at(0.08, -1.12), at(0.42, -0.32)])
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Glowing staff on right.
            let p = p
                .stroke_color(hex(0x6b4423))
                .line_width((line * 1.4).max(1.5))
                .begin_path()
                .move_to(x + 0.7 * r, y + 0.85 * r)
                .line_to(x + 0.7 * r, y - 0.55 * r)
                .stroke();
            circle(p, at(0.7, -0.68), r * 0.24)
                .fill_color(hex(0x9fdcff))
                .fill()
                .stroke_color(hex(0x3a2a8c))
                .line_width(line * 0.8)
                .stroke()
        }
        UnitKind::BatteringRam => {
            // Wheeled timber roof + iron-capped ram beam.
            let p = ground_shadow(p, at(0.0, 0.92), r * 1.2);
            let roof = [at(-0.95, 0.45), at(-0.65, -0.58), at(0.65, -0.58), at(0.95, 0.45)];
            let p = poly(p, &roof)
                .fill_style(vgrad(y - 0.6 * r, y + 0.5 * r, 0x9c6633, 0x633c18))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            // Player banner stripe.
            let p = rrect(p, at(0.0, -0.18), r * 1.15, r * 0.34, r * 0.08)
                .fill_color(hex(color))
                .fill()
                .stroke();
            // Iron-tipped ram log protruding right.
            let p = rrect(p, at(0.25, 0.28), r * 1.5, r * 0.3, r * 0.08)
                .fill_color(hex(0x7c5025))
                .fill()
                .stroke();
            let p = rrect(p, at(0.92, 0.28), r * 0.32, r * 0.38, r * 0.08)
                .fill_color(hex(0xd4dce6))
                .fill()
                .stroke();
            // Wheels.
            let p = circle(p, at(-0.48, 0.62), r * 0.28).fill_color(hex(0x4a3118)).fill().stroke();
            circle(p, at(0.48, 0.62), r * 0.28).fill_color(hex(0x4a3118)).fill().stroke()
        }
        UnitKind::Wolf => {
            // Swift lupine head badge in player tint.
            let p = ground_shadow(p, at(0.0, 0.88), r * 0.95);
            let p = circle(p, (x, y), r * 0.85)
                .fill_color(hex(color))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            let wolf = [
                at(-0.55, -0.65),
                at(-0.18, -0.22),
                at(0.18, -0.22),
                at(0.55, -0.65),
                at(0.58, 0.12),
                at(0.0, 0.65),
                at(-0.58, 0.12),
            ];
            let p = poly(p, &wolf).fill_color(hex(0xe2e8f0)).fill().stroke();
            let p = circle(p, at(-0.2, 0.02), r * 0.1).fill_color(hex(0x1f2937)).fill();
            circle(p, at(0.2, 0.02), r * 0.1).fill_color(hex(0x1f2937)).fill()
        }
        UnitKind::Giant => {
            // Broad-shouldered towering colossus + club.
            let p = ground_shadow(p, at(0.0, 1.05), r * 1.25);
            let shoulders = [
                at(-0.88, 0.92),
                at(-0.95, -0.22),
                at(-0.48, -0.68),
                at(0.48, -0.68),
                at(0.95, -0.22),
                at(0.88, 0.92),
            ];
            let p = poly(p, &shoulders)
                .fill_style(vgrad(y - 0.7 * r, y + 0.95 * r, 0xc79563, 0x7a5029))
                .fill()
                .stroke_color(ink)
                .line_width(line * 1.1)
                .stroke();
            // Player sash.
            let p = poly(p, &[at(-0.62, -0.5), at(-0.18, -0.5), at(0.55, 0.85), at(0.12, 0.85)])
                .fill_color(hex(color))
                .fill();
            // Head + horned brow.
            let p = circle(p, at(0.0, -0.78), r * 0.36).fill_color(hex(0xd6a777)).fill().stroke();
            // Heavy club on right.
            rrect(p, at(0.88, 0.05), r * 0.3, r * 1.35, r * 0.14)
                .fill_color(hex(0x5c381a))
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
    for i in 0..count {
        let cx = start_x + i as f32 * spacing;
        let mut pts = [(0.0f32, 0.0f32); 10];
        for (k, slot) in pts.iter_mut().enumerate() {
            let ang = -std::f32::consts::FRAC_PI_2 + k as f32 * std::f32::consts::PI / 5.0;
            let rad = if k % 2 == 0 { r } else { r * 0.44 };
            *slot = (cx + rad * ang.cos(), y + rad * ang.sin());
        }
        p = poly(p, &pts)
            .fill_color(hex(palette::GOLD))
            .fill()
            .stroke_color(hex(palette::INK))
            .line_width(line)
            .stroke();
    }
    p
}

/// Specialist tile building drawn on a hex tile.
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
    let ink = hex(palette::INK);
    let p = ground_shadow(p, at(0.0, 1.05), u * 1.35).stroke_color(ink).line_width(line);
    let accent = if active { color } else { palette::shade(color, 0.65) };
    match kind {
        TileBuildingKind::Market => {
            // Timber trading stall + striped awning + golden coin emblem.
            let p = rrect(p, at(0.0, 0.35), 1.95 * u, 1.05 * u, 0.1 * u)
                .fill_style(vgrad(y - 0.2 * u, y + 0.9 * u, 0xc98f55, 0x7d4e24))
                .fill()
                .stroke();
            // Striped awning canopy.
            let p = poly(p, &[at(-1.2, -0.2), at(1.2, -0.2), at(0.95, -0.95), at(-0.95, -0.95)])
                .fill_color(hex(accent))
                .fill()
                .stroke();
            let mut p = p;
            for dx in [-0.65, 0.0, 0.65] {
                p = poly(
                    p,
                    &[
                        at(dx - 0.18, -0.2),
                        at(dx + 0.18, -0.2),
                        at(dx * 0.8 + 0.14, -0.95),
                        at(dx * 0.8 - 0.14, -0.95),
                    ],
                )
                .fill_color(hexa(0xfffaf0, if active { 0.92 } else { 0.5 }))
                .fill();
            }
            // Golden coin crest on stall front.
            circle(p, at(0.0, 0.38), 0.36 * u)
                .fill_color(hex(if active { palette::GOLD } else { 0x9b927d }))
                .fill()
                .stroke()
        }
        TileBuildingKind::Armory => {
            // Stone forge + anvil crest.
            let p = rrect(p, at(0.0, 0.25), 1.9 * u, 1.2 * u, 0.12 * u)
                .fill_style(vgrad(y - 0.4 * u, y + 0.9 * u, 0x9ca3af, 0x525866))
                .fill()
                .stroke();
            let p = poly(p, &[at(-1.1, -0.35), at(1.1, -0.35), at(0.75, -1.0), at(-0.75, -1.0)])
                .fill_color(hex(accent))
                .fill()
                .stroke();
            // Crossed blade emblem.
            let p = p
                .stroke_color(hex(0xffffff))
                .line_width((line * 1.3).max(1.4))
                .begin_path()
                .move_to(x - 0.42 * u, y - 0.05 * u)
                .line_to(x + 0.42 * u, y + 0.6 * u)
                .move_to(x + 0.42 * u, y - 0.05 * u)
                .line_to(x - 0.42 * u, y + 0.6 * u)
                .stroke();
            p
        }
        TileBuildingKind::ArcheryRange => {
            // Timber firing shelter on left + classic bullseye target on wooden easel on right.
            let p = rrect(p, at(-0.34, 0.25), 1.25 * u, 1.15 * u, 0.08 * u)
                .fill_style(vgrad(y - 0.35 * u, y + 0.9 * u, 0xb87d43, 0x73441b))
                .fill()
                .stroke();
            let p = poly(p, &[at(-1.12, -0.3), at(0.48, -0.3), at(0.32, -0.95), at(-0.96, -0.95)])
                .fill_color(hex(accent))
                .fill()
                .stroke();
            // Target tripod legs on right.
            let p = p
                .stroke_color(hex(0x5c381a))
                .line_width((line * 1.2).max(1.3))
                .begin_path()
                .move_to(x + 0.56 * u, y + 0.2 * u)
                .line_to(x + 0.32 * u, y + 0.95 * u)
                .move_to(x + 0.56 * u, y + 0.2 * u)
                .line_to(x + 0.82 * u, y + 0.95 * u)
                .stroke();
            // Concentric archery bullseye target (white / red / gold).
            let tc = at(0.58, 0.16);
            let p = circle(p, tc, 0.54 * u)
                .fill_color(hex(0xfffaf0))
                .fill()
                .stroke_color(ink)
                .line_width(line)
                .stroke();
            let p = circle(p, tc, 0.35 * u).fill_color(hex(0xd93b30)).fill();
            circle(p, tc, 0.16 * u)
                .fill_color(hex(if active { palette::GOLD } else { 0x9b927d }))
                .fill()
        }
        TileBuildingKind::Arcanum => {
            // Arcane spire + glowing violet crystal.
            let p = poly(p, &[at(-0.85, 0.95), at(-0.6, -0.6), at(0.6, -0.6), at(0.85, 0.95)])
                .fill_style(vgrad(y - 0.6 * u, y + 0.95 * u, 0x8b6ad6, 0x4b2a86))
                .fill()
                .stroke();
            let p = poly(p, &[at(-0.85, -0.6), at(0.0, -1.45), at(0.85, -0.6)])
                .fill_color(hex(accent))
                .fill()
                .stroke();
            star(p, at(0.0, 0.18), 0.45 * u)
                .fill_color(hex(if active { 0xffe066 } else { 0x9c9684 }))
                .fill()
                .stroke()
        }
        TileBuildingKind::Siegeworks => {
            // Heavy timber workshop + gear/wheel.
            let p = rrect(p, at(0.0, 0.25), 2.0 * u, 1.2 * u, 0.1 * u)
                .fill_style(vgrad(y - 0.35 * u, y + 0.9 * u, 0xb87d43, 0x73441b))
                .fill()
                .stroke();
            let p = poly(p, &[at(-1.15, -0.35), at(0.0, -1.1), at(1.15, -0.35)])
                .fill_color(hex(accent))
                .fill()
                .stroke();
            let p = circle(p, at(0.0, 0.32), 0.42 * u).fill_color(hex(0xd9dde2)).fill().stroke();
            circle(p, at(0.0, 0.32), 0.15 * u).fill_color(hex(0x3b2614)).fill()
        }
    }
}

/// Compact, minimal HP progress bar centered at `(cx, cy)`.
pub fn hp_bar(p: Painter, (cx, cy): (f32, f32), hp: u32, max_hp: u32, w: f32, h: f32) -> Painter {
    if max_hp == 0 {
        return p;
    }
    let r = h * 0.5;
    let stroke = (h * 0.22).max(0.7);
    let mut p = rrect(p, (cx, cy), w, h, r)
        .fill_color(hex(0x231e18))
        .fill();
    let frac = (hp.min(max_hp) as f32) / (max_hp as f32);
    if hp > 0 && frac > 0.0 {
        let pad = (h * 0.14).max(0.4);
        let inner_h = (h - pad * 2.0).max(1.0);
        let inner_max_w = (w - pad * 2.0).max(inner_h);
        let fill_w = (inner_max_w * frac).max(inner_h.min(inner_max_w));
        let fill_x = (cx - inner_max_w * 0.5) + fill_w * 0.5;
        let fill_col = if (hp == 1 && max_hp > 1) || frac <= 0.30 {
            0xd93829
        } else if frac <= 0.60 {
            0xf59e0b
        } else {
            0x34c759
        };
        p = rrect(p, (fill_x, cy), fill_w, inner_h, inner_h * 0.5)
            .fill_color(hex(fill_col))
            .fill();
    }
    rrect(p, (cx, cy), w, h, r)
        .stroke_color(hex(0x16120c))
        .line_width(stroke)
        .stroke()
}

/// Rich ("2×") tile indicator badge: emerald/jade medallion with "2×".
pub fn rich_badge(p: Painter, (x, y): (f32, f32), r: f32, line: f32) -> Painter {
    let p = circle(p, (x, y + r * 0.08), r * 1.04)
        .fill_color(hexa(0x042f2e, 0.32))
        .fill();
    let p = circle(p, (x, y), r)
        .fill_style(vgrad(y - r, y + r, 0x34d399, 0x0d7a56))
        .fill()
        .stroke_color(hex(0x064e3b))
        .line_width(line)
        .stroke();
    let p = circle(p, (x, y), r * 0.84)
        .stroke_color(hexa(0xd1fae5, 0.45))
        .line_width((line * 0.65).max(0.8))
        .stroke();
    text_at(p, "2×", (x, y + r * 0.04), r * 1.08, 0xf4fffb, 900, 1.0)
}

/// What a tray button shows.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Glyph {
    Road,
    Building(BuildingKind),
    Unit(UnitKind),
    TileBuilding(TileBuildingKind),
    Spell(Spell),
    Spellbook,
    Trade,
    Hold,
    Chest,
    Shrine,
}

/// `glyph` drawn to fit a `w` × `h` box at the origin, in `color`.
pub fn glyph(p: Painter, glyph: Glyph, color: u32, w: f32, h: f32) -> Painter {
    let c = (w / 2.0, h / 2.0);
    match glyph {
        Glyph::Road => road(p, (w * 0.18, h * 0.75), (w * 0.82, h * 0.25), color, h * 0.26),
        Glyph::Building(kind) => {
            let u = h / if kind == BuildingKind::City { 6.2 } else { 4.6 };
            let y = if kind == BuildingKind::City { h * 0.6 } else { h * 0.52 };
            building(p, (c.0, y), kind, color, u, 1.2)
        }
        Glyph::Unit(kind) => unit_piece(p, (c.0, h * 0.52), kind, color, h * 0.34, 1.2),
        Glyph::TileBuilding(kind) => tile_building(p, (c.0, h * 0.56), kind, color, true, h * 0.28, 1.1),
        Glyph::Spell(spell) => spell_emblem(p, spell, c, h * 0.44, 1.2),
        Glyph::Spellbook => spellbook(p, w, h),
        Glyph::Chest => chest(p, (c.0, h * 0.55), h * 0.4, 1.2),
        Glyph::Shrine => shrine(p, (c.0, h * 0.58), h * 0.27, palette::GOLD, 1.2),
        Glyph::Trade => {
            let arrow = |p: Painter, y: f32, dir: f32, color: u32| {
                let (x0, x1) = if dir > 0.0 { (w * 0.2, w * 0.8) } else { (w * 0.8, w * 0.2) };
                let p = p
                    .stroke_color(hex(color))
                    .line_width(h * 0.13)
                    .begin_path()
                    .move_to(x0, y)
                    .line_to(x1 - dir * h * 0.12, y)
                    .stroke();
                poly(p, &[(x1, y), (x1 - dir * h * 0.25, y - h * 0.17), (x1 - dir * h * 0.25, y + h * 0.17)])
                    .fill_color(hex(color))
                    .fill()
            };
            let p = arrow(p, h * 0.33, 1.0, 0x2f6db5);
            arrow(p, h * 0.68, -1.0, palette::GO)
        }
        Glyph::Hold => {
            let r = h * 0.4;
            let bar_x = r * 0.34;
            let bar_y = r * 0.44;
            let p = circle(p, c, r)
                .fill_color(hexa(color, 0.14))
                .fill()
                .stroke_color(hex(color))
                .line_width((h * 0.08).max(1.4))
                .stroke();
            p.stroke_color(hex(color))
                .line_width((h * 0.12).max(2.0))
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
