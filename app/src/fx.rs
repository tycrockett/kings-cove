//! The celebration layer over everything: the ribbon that announces a turn,
//! item reveals, mana bursts, bank coins, and confetti. Draws in screen points
//! and never takes a touch.

use std::f32::consts::{PI, TAU};

use kings_cove_engine::{ItemKind, Resource, Resources, Spell, UnitKind, balance};
use nsh_core::prelude::*;

use crate::{
    art::{self, ease_in, ease_in_out, ease_out, ease_out_back, hash01, lerp, phase, text_at},
    nudge::Anchor,
    palette::{self, hex, hexa},
    rules, sprites,
    state::{AppState, DockSide},
};

#[derive(Clone, Debug, PartialEq)]
pub enum FxKind {
    /// A ribbon sweeping across the screen: whose turn it is.
    Banner { title: String, subtitle: String, color: u32, mine: bool },
    /// Confetti bursting from the middle of the screen.
    Confetti,
    /// Large animated item graphic centered in the map viewport when a unit
    /// picks up an item.
    ItemReveal {
        kind: ItemKind,
        gained: Resources,
        scroll: Option<Spell>,
        count: u32,
        player_name: String,
        player_color: u32,
        mine: bool,
    },
    /// Large mana drop filling up in the center of the map, then flying into
    /// the HUD Spells chip icon.
    ManaRefill { amount: u32 },
    /// Snappy golden coin & resource glint popping over the Trade button on a bank trade.
    BankCoin { resource: Resource },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fx {
    pub start: f64,
    pub dur: f64,
    pub kind: FxKind,
}

impl Fx {
    pub fn end(&self) -> f64 {
        self.start + self.dur
    }
}

pub const BANNER_MS: f64 = 1850.0;
/// A turn of your own is announced a little longer so the scroll reads comfortably.
pub const MY_BANNER_MS: f64 = 2300.0;
pub const CONFETTI_MS: f64 = 3200.0;
/// Large centered reveal of a collected item.
pub const ITEM_REVEAL_MS: f64 = 1150.0;
/// Shorter reveal for Mana Crystal when it chains directly into `ManaRefill`.
pub const ITEM_REVEAL_SHORT_MS: f64 = 800.0;
/// Large mana drop filling up then flying into the HUD Spells chip.
pub const MANA_REFILL_MS: f64 = 1100.0;
/// When the flying mana drop arrives at the HUD Spells chip.
pub const MANA_LANDED_MS: f64 = 1000.0;
/// Snappy bank trade coin glint.
pub const BANK_COIN_MS: f64 = 560.0;

/// Screen geometry for screen-wide FX overlays.
#[derive(Copy, Clone, Debug, Default)]
pub struct FxLayout {
    pub size: (f32, f32),
    pub top: f32,
    pub hud_top: f32,
    pub left_inset: f32,
    pub right_inset: f32,
    pub bottom_inset: f32,
    pub spells_pos: Option<(f32, f32)>,
    pub trade_pos: Option<(f32, f32)>,
}

impl FxLayout {
    /// Center of the visible map area (between top HUD and dock).
    fn map_center(&self) -> (f32, f32) {
        let (w, h) = self.size;
        let top = self.hud_top.max(self.top);
        let cx = self.left_inset + (w - self.left_inset - self.right_inset).max(80.0) * 0.5;
        let cy = top + (h - top - self.bottom_inset).max(120.0) * 0.48;
        (cx, cy)
    }
}

pub fn draw(list: &[Fx], now: f64, layout: FxLayout) -> Painter {
    let mut p = Painter::new();
    for fx in list.iter().filter(|f| now >= f.start && now < f.end()) {
        let ms = (now - fx.start) as f32;
        p = match &fx.kind {
            FxKind::Banner { title, subtitle, color, mine } => {
                banner(p, ms, fx.dur as f32, layout.size, title, subtitle, *color, *mine)
            }
            FxKind::Confetti => confetti(p, ms, (layout.size.0 / 2.0, layout.size.1 * 0.4), 110, 7),
            FxKind::ItemReveal { kind, gained, scroll, count, player_name, player_color, mine } => {
                item_reveal(p, ms, fx.dur as f32, layout, *kind, gained, *scroll, *count, player_name, *player_color, *mine)
            }
            FxKind::ManaRefill { amount } => mana_refill(p, ms, fx.dur as f32, layout, *amount),
            FxKind::BankCoin { resource } => bank_coin(p, ms, fx.dur as f32, layout, *resource),
        };
    }
    p
}

#[allow(clippy::too_many_arguments)]
fn banner(
    mut p: Painter,
    ms: f32,
    dur: f32,
    (w, h): (f32, f32),
    title: &str,
    subtitle: &str,
    color: u32,
    mine: bool,
) -> Painter {
    let enter = ease_out_back(phase(ms, 0.0, 560.0));
    let leave = ease_in(phase(ms, dur - 520.0, dur));
    let shown = phase(ms, 0.0, 240.0) * (1.0 - phase(ms, dur - 340.0, dur));
    let x = (enter - 1.0) * w + leave * w;
    let cy = h * 0.42;
    let bh = if mine { 128.0 } else { 100.0 };
    let bw = (w * 0.68).clamp(240.0, 480.0);

    p = p.fill_color(hexa(0x000000, 0.34 * shown)).fill_rect(0.0, 0.0, w, h);
    if mine {
        // Sun rays turning behind the ribbon.
        p = p.save().translate(w / 2.0, cy).rotate(ms / 1000.0 * 0.45).global_alpha(shown);
        let reach = w.max(h);
        for i in 0..16 {
            let a = i as f32 * TAU / 16.0;
            p = art::poly(
                p,
                &[
                    (0.0, 0.0),
                    (reach * (a - 0.08).cos(), reach * (a - 0.08).sin()),
                    (reach * (a + 0.08).cos(), reach * (a + 0.08).sin()),
                ],
            )
            .fill_color(hexa(palette::GOLD, 0.22))
            .fill();
        }
        p = p.restore().global_alpha(1.0);
    }

    p = p.save().translate(x, 0.0);
    p = art::shadow(p, 0.40, 6.0, 4.0);
    p = art::ribbon_banner(p, (w / 2.0, cy), bw, bh, color, 3.0);
    p = art::no_shadow(p);
    if mine {
        // Crackling Tiny Swords flames flanking both sides of the banner.
        let fire_frame = (ms / 72.0).floor() as u32;
        p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (w / 2.0 - bw * 0.44, cy + 16.0), 74.0, fire_frame);
        p = sprites::draw_grounded_frame(p, sprites::FX_FIRE1, (w / 2.0 + bw * 0.44, cy + 16.0), 74.0, fire_frame + 3);
    }
    let ink = palette::ink_on(color);
    let pop = ease_out_back(phase(ms, 180.0, 640.0)).max(0.01);
    p = p.save().translate(w / 2.0, cy - bh * 0.06).scale(pop, pop);
    if ink == 0xffffff {
        p = art::shadow(p, 0.50, 6.0, 2.0);
    }
    p = text_at(p, title, (0.0, -14.0), if mine { 40.0 } else { 32.0 }, ink, 900, 1.0);
    p = text_at(p, subtitle, (0.0, bh * 0.24), 15.0, ink, 700, 1.0);
    p = p.restore().restore();
    if mine { confetti(p, ms - 320.0, (w / 2.0, cy), 40, 3) } else { p }
}

/// `count` paper pieces thrown up from `origin` and falling, `ms` in.
fn confetti(mut p: Painter, ms: f32, origin: (f32, f32), count: u32, seed: u32) -> Painter {
    if ms <= 0.0 {
        return p;
    }
    let colors = [palette::GOLD, 0xd94343, 0x2d7de0, 0x934ed8, 0xfffaf0, 0x3ca850];
    let t = ms / 1000.0;
    let alpha = 1.0 - phase(ms, 1500.0, 2600.0);
    if alpha <= 0.0 {
        return p;
    }
    for i in 0..count {
        let k = seed * 1000 + i;
        let a = -PI / 2.0 + (hash01(k) - 0.5) * PI * 1.5;
        let speed = 380.0 + hash01(k + 300) * 700.0;
        // Air slows the throw; gravity takes over.
        let drag = (1.0 - (-2.2 * t).exp()) / 2.2;
        let x = origin.0 + a.cos() * speed * drag;
        let y = origin.1 + a.sin() * speed * drag + 520.0 * t * t;
        let spin = t * (5.0 + hash01(k + 600) * 9.0);
        let color = colors[(hash01(k + 900) * colors.len() as f32) as usize % colors.len()];
        let flutter = (spin * 1.7).cos().abs().max(0.15);
        p = p
            .save()
            .translate(x, y)
            .rotate(spin)
            .scale(1.0, flutter)
            .fill_color(hexa(color, alpha))
            .fill_rect(-5.0, -3.0, 10.0, 6.0)
            .restore();
    }
    p
}

/// Large centered reveal of a found item over the map screen.
#[allow(clippy::too_many_arguments)]
fn item_reveal(
    mut p: Painter,
    ms: f32,
    dur: f32,
    layout: FxLayout,
    kind: ItemKind,
    gained: &Resources,
    scroll: Option<Spell>,
    _count: u32,
    player_name: &str,
    player_color: u32,
    mine: bool,
) -> Painter {
    let (w, h) = layout.size;
    let (cx, cy) = layout.map_center();
    let enter = phase(ms, 0.0, 240.0);
    let exit = phase(ms, dur - 280.0, dur);
    let shown = enter * (1.0 - exit);
    if shown <= 0.005 {
        return p;
    }
    let pop = ease_out_back(phase(ms, 0.0, 360.0)).max(0.05);
    let shrink = 1.0 - 0.16 * ease_in(exit);
    let is_trap = kind == ItemKind::Trap;
    // Shake slightly on Trap snap.
    let shake_x = if is_trap {
        let s = phase(ms, 220.0, 580.0);
        (s * TAU * 4.5).sin() * (1.0 - s) * 14.0
    } else {
        0.0
    };
    let (accent, ray_col) = match kind {
        ItemKind::IronOre => (0x93a8bd, 0xd8e5f2),
        ItemKind::Supplies => {
            let r = Resource::ALL.into_iter().find(|&r| gained.get(r) > 0).unwrap_or(Resource::Wood);
            (palette::resource(r), palette::lighten(palette::resource(r), 0.45))
        }
        ItemKind::ManaCrystal => (0x3c89e8, 0x8fd8ff),
        ItemKind::Scroll => {
            let (_, deep, glow) = art::spell_colors(scroll.unwrap_or(Spell::Bounty));
            (deep, glow)
        }
        ItemKind::Recruit => (player_color, palette::GOLD),
        ItemKind::Trap => (palette::DANGER, 0xff766b),
        ItemKind::Hoard => (palette::GOLD, 0xffd966),
    };

    // Subtle dark scrim so the centerpiece pops cleanly over the map.
    p = p.fill_color(hexa(if is_trap { 0x1a0605 } else { 0x091318 }, 0.34 * shown)).fill_rect(0.0, 0.0, w, h);

    let icon_y = cy - 16.0;
    // Rotating light rays behind the centerpiece.
    p = p
        .save()
        .translate(cx + shake_x, icon_y)
        .rotate(ms / 1000.0 * if is_trap { -0.45 } else { 0.55 })
        .global_alpha(shown);
    let ray_r = 128.0 * pop * shrink;
    let rays = if is_trap { 10 } else { 12 };
    for i in 0..rays {
        let a = i as f32 * TAU / rays as f32;
        let half = if is_trap { 0.09 } else { 0.11 };
        p = art::poly(
            p,
            &[(0.0, 0.0), (ray_r * (a - half).cos(), ray_r * (a - half).sin()), (ray_r * (a + half).cos(), ray_r * (a + half).sin())],
        )
        .fill_color(hexa(ray_col, if is_trap { 0.28 } else { 0.24 }))
        .fill();
    }
    p = p.restore();

    // Expanding aura ring & Tiny Swords particle burst behind the item medallion.
    let ring_k = ease_out(phase(ms, 0.0, 620.0));
    p = art::circle(p, (cx + shake_x, icon_y), 58.0 + 76.0 * ring_k)
        .stroke_color(hexa(ray_col, 0.8 * (1.0 - ring_k) * shown))
        .line_width(4.0)
        .stroke();
    let fx_k = phase(ms, 80.0, 820.0);
    if fx_k > 0.0 && fx_k < 1.0 {
        let fx_sp = match kind {
            ItemKind::Trap => sprites::FX_BOOM2,
            ItemKind::ManaCrystal | ItemKind::Scroll => sprites::FX_ARCANE,
            _ => sprites::FX_HEAL,
        };
        p = sprites::draw_centered_progress(p, fx_sp, (cx + shake_x, icon_y), 210.0, fx_k);
    }

    p = p.save().global_alpha(shown).translate(cx + shake_x, icon_y).scale(pop * shrink, pop * shrink);
    // Tiny Swords bold-outlined medallion plate so art reads crisply on any tile background.
    p = art::shadow(p, 0.45, 20.0, 6.0);
    p = art::circle(p, (0.0, 0.0), 66.0)
        .fill_style(art::vgrad(-66.0, 66.0, palette::lighten(accent, 0.35), palette::shade(accent, 0.65)))
        .fill();
    p = art::no_shadow(p);
    p = art::circle(p, (0.0, 0.0), 66.0).stroke_color(hex(palette::INK)).line_width(4.0).stroke();
    p = art::circle(p, (0.0, 0.0), 60.0).stroke_color(hex(palette::GOLD)).line_width(2.5).stroke();

    let bob = (ms / 1000.0 * 4.5).sin() * 3.0;
    match kind {
        ItemKind::IronOre => {
            let gleam = phase(ms, 280.0, 1150.0);
            p = art::iron_ore(p, (0.0, 4.0 + bob * 0.5), 46.0, gleam, 2.2);
            let badge_pop = ease_out_back(phase(ms, 240.0, 560.0)).max(0.01);
            p = p.save().translate(44.0, -38.0).scale(badge_pop, badge_pop);
            p = art::resource_icon(p, Resource::Iron, (0.0, 0.0), 34.0, 1.5);
            p = p.restore();
        }
        ItemKind::Supplies => {
            let res = Resource::ALL.into_iter().find(|&r| gained.get(r) > 0).unwrap_or(Resource::Wood);
            p = art::supplies_crate(p, (0.0, 16.0), 38.0, 2.2);
            let rise = ease_out_back(phase(ms, 180.0, 580.0)).max(0.01);
            p = p.save().translate(0.0, 6.0 - 34.0 * rise + bob * 0.6).scale(rise, rise);
            p = art::shadow(p, 0.4, 10.0, 3.0);
            p = art::resource_icon(p, res, (0.0, 0.0), 46.0, 2.0);
            p = art::no_shadow(p).restore();
        }
        ItemKind::ManaCrystal => {
            let pulse = 1.0 + 0.07 * (ms / 1000.0 * 7.0).sin();
            p = p.save().translate(0.0, bob * 0.7).scale(pulse, pulse);
            p = art::mana_crystal(p, (0.0, 0.0), 48.0, 2.2);
            p = p.restore();
        }
        ItemKind::Scroll => {
            let open = ease_out(phase(ms, 140.0, 580.0));
            p = art::scroll_art(p, (0.0, bob * 0.5), 46.0, scroll, open, 2.0);
        }
        ItemKind::Recruit => {
            let rise = ease_out_back(phase(ms, 120.0, 480.0)).max(0.01);
            p = p.save().translate(0.0, 12.0 * (1.0 - rise) + bob * 0.6).scale(rise, rise);
            p = art::unit_piece(p, (0.0, 2.0), UnitKind::Scout, player_color, 44.0, 2.6);
            p = p.restore();
        }
        ItemKind::Trap => {
            let snap = ease_in(phase(ms, 140.0, 310.0));
            p = art::bear_trap(p, (0.0, 2.0), 46.0, snap, 2.2);
            let flash = phase(ms, 260.0, 330.0) * (1.0 - phase(ms, 330.0, 580.0));
            if flash > 0.02 {
                p = art::circle(p, (0.0, 0.0), 62.0).fill_color(hexa(0xffffff, 0.55 * flash)).fill();
            }
        }
        ItemKind::Hoard => {
            p = art::chest(p, (0.0, 16.0), 34.0, 2.2);
            let fan = ease_out_back(phase(ms, 200.0, 620.0)).max(0.01);
            for (i, r) in Resource::TRADEABLE.into_iter().enumerate() {
                let ang = -PI * 0.82 + i as f32 * (PI * 0.64 / 3.0);
                let dist = 54.0 * fan;
                let rx = ang.cos() * dist;
                let ry = ang.sin() * dist + 4.0 + bob * 0.5;
                p = p.save().translate(rx, ry).scale(fan, fan);
                p = art::shadow(p, 0.35, 8.0, 2.0);
                p = art::resource_icon(p, r, (0.0, 0.0), 30.0, 1.6);
                p = art::no_shadow(p).restore();
            }
        }
    }

    // Orbiting sparkles around the medallion.
    let sparks = if is_trap { 6 } else { 8 };
    for i in 0..sparks {
        let ang = i as f32 * TAU / sparks as f32 + ms / 1000.0 * 1.4;
        let sr = 76.0 + (ms / 180.0 + i as f32).sin() * 6.0;
        let sp = (sr * ang.cos(), sr * ang.sin());
        let sz = 6.0 + 4.0 * ((ms / 140.0 + i as f32 * 1.7).sin() * 0.5 + 0.5);
        p = art::sparkle(p, sp, sz).fill_color(hexa(if i % 2 == 0 { 0xffffff } else { ray_col }, 0.92)).fill();
    }
    p = p.restore();

    // Title pill & clear subtitle beneath the centerpiece.
    let title = format!("{}!", rules::item_title(kind));
    let detail = match kind {
        ItemKind::IronOre | ItemKind::Supplies | ItemKind::Hoard => format!("+{gained}"),
        ItemKind::ManaCrystal => format!("+{} Mana!", balance::MANA_CRYSTAL_FIND),
        ItemKind::Scroll => format!("Free {} spell!", scroll.map_or("spell", rules::spell_title)),
        ItemKind::Recruit => {
            if gained.is_empty() {
                "+1 Scout joined!".to_owned()
            } else {
                format!("+{gained} (no free tile)")
            }
        }
        ItemKind::Trap => format!("-{} HP!", balance::TRAP_DAMAGE),
    };
    let subtitle = if mine { detail } else { format!("{player_name} · {detail}") };
    let text_pop = ease_out_back(phase(ms, 100.0, 420.0)).max(0.01);
    p = p.save().global_alpha(shown).translate(cx + shake_x, icon_y + 92.0).scale(text_pop, text_pop);
    let pill_w = (title.chars().count() as f32 * 15.0 + 44.0).max(176.0);
    p = art::shadow(p, 0.45, 12.0, 4.0);
    p = art::ribbon_banner(p, (0.0, 0.0), pill_w, 40.0, accent, 2.5);
    p = art::no_shadow(p);
    p = text_at(p, &title, (0.0, 1.0), 22.0, palette::ink_on(accent), 900, 1.0);
    p = p.restore();

    p = p.save().global_alpha(shown);
    p = art::shadow(p, 0.75, 6.0, 2.0);
    p = text_at(p, &subtitle, (cx + shake_x, icon_y + 130.0), 16.5, 0xffffff, 800, 1.0);
    p = art::no_shadow(p).restore().global_alpha(1.0);
    p
}

/// Large mana drop filling up in the center of the map screen, then flying
/// into the HUD Spells chip icon.
fn mana_refill(mut p: Painter, ms: f32, dur: f32, layout: FxLayout, amount: u32) -> Painter {
    let (w, h) = layout.size;
    let (cx, cy) = layout.map_center();
    let target = layout.spells_pos.unwrap_or((w - layout.right_inset - 34.0, h - 56.0));
    let enter = phase(ms, 0.0, 220.0);
    let fill_k = ease_in_out(phase(ms, 200.0, 980.0));
    let fly_start = 1040.0;
    let fly_end = (dur - 130.0).max(fly_start + 300.0);
    let fly_k = ease_in_out(phase(ms, fly_start, fly_end));
    let scrim_alpha = enter * (1.0 - phase(ms, fly_start - 100.0, fly_start + 220.0));

    // Soft scrim & arcane rays while the drop fills in center screen.
    if scrim_alpha > 0.005 {
        p = p.fill_color(hexa(0x071529, 0.30 * scrim_alpha)).fill_rect(0.0, 0.0, w, h);
        p = p.save().translate(cx, cy - 8.0).rotate(ms / 1000.0 * 0.6).global_alpha(scrim_alpha * (0.35 + 0.65 * fill_k));
        let reach = 122.0;
        for i in 0..12 {
            let a = i as f32 * TAU / 12.0;
            p = art::poly(
                p,
                &[
                    (0.0, 0.0),
                    (reach * (a - 0.1).cos(), reach * (a - 0.1).sin()),
                    (reach * (a + 0.1).cos(), reach * (a + 0.1).sin()),
                ],
            )
            .fill_color(hexa(0x76c4ff, 0.24))
            .fill();
        }
        p = p.restore();
    }

    // Converging arcane sparks drawn into the filling drop.
    if fill_k > 0.02 && fill_k < 0.98 {
        for i in 0..10u32 {
            let prog = ((ms / 520.0 + hash01(i * 29 + 5)) % 1.0 + 1.0) % 1.0;
            let ang = i as f32 * TAU / 10.0 + ms / 900.0;
            let dist = lerp((115.0, 0.0), (14.0, 0.0), ease_in(prog)).0;
            let sp = (cx + dist * ang.cos(), (cy - 8.0) + dist * ang.sin());
            let a = phase(prog, 0.0, 0.2) * (1.0 - phase(prog, 0.8, 1.0)) * scrim_alpha;
            p = art::sparkle(p, sp, 7.5 * (1.0 - prog * 0.4)).fill_color(hexa(0x9fe0ff, a)).fill();
        }
    }

    // Full-charge burst right when the drop reaches 100%.
    let full_burst = phase(ms, 920.0, 1340.0);
    if full_burst > 0.0 && full_burst < 1.0 {
        let e = ease_out(full_burst);
        let a = 1.0 - full_burst;
        p = sprites::draw_centered_progress(p, sprites::FX_ARCANE, (cx, cy - 8.0), 190.0, full_burst);
        p = art::circle(p, (cx, cy - 8.0), 48.0 + 78.0 * e)
            .stroke_color(hexa(0x9fe0ff, 0.9 * a))
            .line_width(5.0 * a + 1.0)
            .stroke();
    }

    // The mana drop itself: pops in big, fills with liquid blue, then arcs to the HUD icon.
    let start_pos = (cx, cy - 8.0);
    let mid = lerp(start_pos, target, 0.5);
    let ctrl = (mid.0, mid.1.min(start_pos.1) - 85.0);
    let inv = 1.0 - fly_k;
    let pos = (
        inv * inv * start_pos.0 + 2.0 * inv * fly_k * ctrl.0 + fly_k * fly_k * target.0,
        inv * inv * start_pos.1 + 2.0 * inv * fly_k * ctrl.1 + fly_k * fly_k * target.1,
    );
    let pop = ease_out_back(phase(ms, 0.0, 280.0)).max(0.05);
    let pulse = 1.0 + 0.14 * (PI * phase(ms, 920.0, 1140.0)).sin();
    let drop_s = (108.0 * pop * pulse) * (1.0 - fly_k) + 18.0 * fly_k;
    let drop_alpha = 1.0 - phase(ms, fly_end - 30.0, fly_end + 40.0);

    // Glowing trail behind the flying drop.
    if fly_k > 0.02 && fly_k < 0.98 {
        for i in 1..=6 {
            let u = (fly_k - i as f32 * 0.055).max(0.0);
            let iv = 1.0 - u;
            let tp = (
                iv * iv * start_pos.0 + 2.0 * iv * u * ctrl.0 + u * u * target.0,
                iv * iv * start_pos.1 + 2.0 * iv * u * ctrl.1 + u * u * target.1,
            );
            let frac = 1.0 - i as f32 / 7.0;
            p = art::circle(p, tp, 12.0 * frac).fill_color(hexa(0x76c4ff, 0.45 * frac)).fill();
        }
    }

    if drop_alpha > 0.01 {
        p = p.save().global_alpha(drop_alpha);
        p = art::shadow(p, 0.48 * (1.0 - fly_k * 0.6), 16.0 * (1.0 - fly_k * 0.5), 5.0 * (1.0 - fly_k * 0.5));
        p = art::mana_drop(p, pos, drop_s, fill_k, ms / 130.0, 2.4 - 1.2 * fly_k);
        p = art::no_shadow(p).restore();
    }

    // Caption ribbon while filling in center screen.
    if scrim_alpha > 0.01 {
        let cap_pop = ease_out_back(phase(ms, 120.0, 420.0)).max(0.01);
        let label = format!("+{amount} Mana!");
        p = p.save().global_alpha(scrim_alpha).translate(cx, cy + 72.0).scale(cap_pop, cap_pop);
        p = art::shadow(p, 0.55, 8.0, 2.0);
        p = art::ribbon_banner(p, (0.0, 0.0), 192.0, 36.0, 0x2e7de0, 2.2);
        p = art::no_shadow(p);
        p = text_at(p, &label, (0.0, 1.0), 17.5, 0xffffff, 800, 1.0);
        p = p.restore().global_alpha(1.0);
    }

    // Tiny Swords water splash & ring right on the HUD Spells icon when the liquid mana drop lands!
    let land = phase(ms, fly_end - 40.0, dur);
    if land > 0.0 {
        let e = ease_out(land);
        let a = 1.0 - land;
        p = sprites::draw_centered_progress(p, sprites::FX_SPLASH, target, 76.0, land);
        p = art::circle(p, target, 10.0 + 34.0 * e)
            .stroke_color(hexa(0x8fd8ff, 0.95 * a))
            .line_width(3.5 * a + 1.0)
            .stroke();
        for k in 0..6u32 {
            let ang = k as f32 * TAU / 6.0 + 0.4;
            let r = 10.0 + 26.0 * e;
            p = art::sparkle(p, (target.0 + r * ang.cos(), target.1 + r * ang.sin()), 6.5 * a)
                .fill_color(hexa(0xffffff, a))
                .fill();
        }
    }
    p
}

/// Snappy golden coin & bought resource glint arcing briefly above the Trade button.
fn bank_coin(mut p: Painter, ms: f32, dur: f32, layout: FxLayout, resource: Resource) -> Painter {
    let t = (ms / dur).clamp(0.0, 1.0);
    let (w, h) = layout.size;
    let origin = layout.trade_pos.unwrap_or((w * 0.5, h - 90.0));
    let arc_y = origin.1 - ease_out(t) * 44.0 - (PI * t).sin() * 14.0;
    let arc_x = origin.0 - ease_in_out(t) * 34.0;
    let alpha = phase(t, 0.0, 0.16) * (1.0 - phase(t, 0.68, 1.0));
    let pop = ease_out_back(phase(t, 0.0, 0.28)).max(0.1);
    if alpha <= 0.01 {
        return p;
    }
    p = p.save().global_alpha(alpha);
    // Tiny Swords sparkle burst popping at the trade button.
    p = sprites::draw_centered_progress(p, sprites::FX_HEAL, (origin.0, origin.1 - 18.0), 68.0, t);
    // Spinning gold coin glint right at the trade button.
    let coin_w = (1.0 - (t * TAU * 2.0).cos().abs() * 0.65).max(0.25);
    p = p.save().translate(origin.0, origin.1 - ease_out(t) * 28.0).scale(coin_w, 1.0);
    p = art::circle(p, (0.0, 0.0), 11.0)
        .fill_style(art::vgrad(-11.0, 11.0, 0xfff0a0, 0xd4961a))
        .fill()
        .stroke_color(hex(0x8a5a10))
        .line_width(1.5)
        .stroke();
    p = p.restore();
    // Bought resource badge zipping toward the resource chips with a sparkle.
    p = p.save().translate(arc_x, arc_y).scale(pop, pop);
    p = art::shadow(p, 0.35, 6.0, 2.0);
    p = art::resource_icon(p, resource, (0.0, 0.0), 24.0, 1.5);
    p = art::no_shadow(p).restore();
    for k in 0..4u32 {
        let ang = k as f32 * TAU / 4.0 + t * 5.0;
        let r = 14.0 + 16.0 * ease_out(t);
        p = art::sparkle(p, (arc_x + r * ang.cos(), arc_y + r * ang.sin()), 5.5 * (1.0 - t))
            .fill_color(hexa(if k % 2 == 0 { palette::GOLD } else { 0xffffff }, alpha))
            .fill();
    }
    p.restore()
}

/// The layer itself: mounted only while an effect is actually visible on screen
/// (freeing its full-screen canvas backing store on mobile/iPad GPUs between
/// effects and while idle), redrawing while the clock ticks.
pub fn fx_layer(app: AppState) -> impl IntoElement {
    let size = signal((0.0_f32, 0.0_f32));
    let has_fx = computed(move || {
        app.fx.with(|list| {
            if list.is_empty() {
                return false;
            }
            let now = app.clock.get();
            list.iter().any(|f| now >= f.start && now < f.end())
        })
    });
    when(has_fx, move || {
        canvas(move || {
            let list = app.fx.get();
            if list.is_empty() {
                return Painter::new();
            }
            let sz = size.get();
            let side = app.dock_side.get();
            let hud = app.hud.get();
            let left_inset = if side == DockSide::Left { hud.side_w } else { 0.0 };
            let right_inset = if side == DockSide::Right { hud.side_w } else { 0.0 };
            let bottom_inset = if side == DockSide::Bottom { hud.dock + hud.strip } else { hud.strip };
            let spells_pos = app.spots.with(|s| s.screen_center(Anchor::Spells));
            let trade_pos = app.spots.with(|s| s.screen_center(Anchor::Trade));
            let layout = FxLayout {
                size: sz,
                top: safe_area().top.0,
                hud_top: hud.top,
                left_inset,
                right_inset,
                bottom_inset,
                spells_pos,
                trade_pos,
            };
            draw(&list, app.clock.get(), layout)
        })
        .absolute()
        .inset_0()
        .pointer_events(PointerEvents::None)
        .on_layout(move |frame: &Bounds<Points>| {
            let next = (frame.size.width.0, frame.size.height.0);
            if size.try_get() != Some(next) {
                size.try_set(next);
            }
        })
    })
}
