//! The Tiny Swords storybook-medieval palette: vibrant turquoise seas, lush
//! sunlit terrain, warm parchment UI, chunky ink outlines, and bold faction
//! colours.

use kings_cove_engine::{Game, PlayerColor, PlayerId, Resource, Season};
use kings_cove_protocol::MatchView;
use nsh_core::prelude::*;

pub const TABLE: u32 = 0x2f8fa4;
pub const INK: u32 = 0x1d2230;
pub const PAPER: u32 = 0xfaf0d7;
pub const PAPER_DIM: u32 = 0xe9d8b4;
pub const WOOD: u32 = 0x9b6434;
pub const WOOD_DARK: u32 = 0x5c371b;
pub const MUTED: u32 = 0x6c5a44;
pub const GOLD: u32 = 0xf7c23e;
pub const DANGER: u32 = 0xd93e3e;
pub const GO: u32 = 0x3ca850;
pub const REPAIR: u32 = 0x28a496;
pub const RECRUIT: u32 = 0x2f82e6;
pub const SPELL: u32 = 0xb84dff;
pub const MANA: u32 = 0x368ce8;
pub const WARM: u32 = 0xc45a1a;

/// Vibrant Tiny Swords faction hues: Crimson Red, Royal Blue, Ivory-Cream, Amethyst Purple.
pub const PLAYERS: [u32; 4] = [0xd94343, 0x2d7de0, 0xf7f1e1, 0x934ed8];

pub fn hex(c: u32) -> Rgba {
    rgb(c)
}

/// `c` at `alpha` (0..1).
pub fn hexa(c: u32, alpha: f32) -> Rgba {
    rgba((c << 8) | (alpha.clamp(0.0, 1.0) * 255.0).round() as u32)
}

pub const fn player_color(c: PlayerColor) -> u32 {
    PLAYERS[c.index()]
}

pub fn player(p: PlayerId) -> u32 {
    PLAYERS[p.index() % PLAYERS.len()]
}

pub fn player_in(g: &Game, p: PlayerId) -> u32 {
    player_color(g.color_of(p))
}

pub fn seat_in(mv: &MatchView, p: PlayerId) -> u32 {
    if let Some(g) = mv.game.as_ref() {
        return player_in(g, p);
    }
    mv.colors.get(p.index()).copied().map(player_color).unwrap_or_else(|| player(p))
}

pub fn resource(r: Resource) -> u32 {
    match r {
        Resource::Wood => 0x4ca644,
        Resource::Stone => 0x8e99a4,
        Resource::Food => 0xebb93c,
        Resource::Iron => 0xb56942,
        Resource::Mana => MANA,
    }
}

/// A darker shade for glyphs and edges.
pub fn shade(c: u32, f: f32) -> u32 {
    let ch = |s: u32| (((c >> s) & 0xff) as f32 * f).clamp(0.0, 255.0) as u32;
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// `c` mixed toward white by `f` (0..1).
pub fn lighten(c: u32, f: f32) -> u32 {
    let ch = |s: u32| {
        let v = ((c >> s) & 0xff) as f32;
        (v + (255.0 - v) * f).clamp(0.0, 255.0) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Linear RGB interpolation between `a` and `b` by `t` (`0.0..=1.0`).
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let ca = ((a >> s) & 0xff) as f32;
        let cb = ((b >> s) & 0xff) as f32;
        (ca + (cb - ca) * t).clamp(0.0, 255.0).round() as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Text that reads on a fill of `c`.
pub fn ink_on(c: u32) -> u32 {
    let luma = 0.299 * ((c >> 16) & 0xff) as f32 + 0.587 * ((c >> 8) & 0xff) as f32 + 0.114 * (c & 0xff) as f32;
    if luma > 170.0 { INK } else { 0xffffff }
}

/// Accent colour used for season indicators, badges, and transition banners.
pub const fn season_accent(season: Season) -> u32 {
    match season {
        Season::Spring => 0x44ad4f,
        Season::Summer => 0xe6a11e,
        Season::Autumn => 0xd45b24,
        Season::Winter => 0x4387b8,
    }
}

/// Complete interpolatable visual palette for rendering the island in any season
/// or smoothly mid-transition between two seasons without sacrificing readability.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SeasonTheme {
    pub sea_near: u32,
    pub sea_mid: u32,
    pub sea_far: u32,
    pub shallows: u32,
    pub sand: u32,
    pub seam: u32,
    pub clearing: u32,
    pub wood: u32,
    pub stone: u32,
    pub food: u32,
    pub iron: u32,
    pub flowers: f32,
    pub warm_glow: f32,
    pub dense_foliage: f32,
    pub autumn_leaves: f32,
    pub harvested: f32,
    pub snow: f32,
}

impl SeasonTheme {
    pub const fn for_season(season: Season) -> Self {
        match season {
            Season::Spring => SeasonTheme {
                sea_near: 0x48b5c2,
                sea_mid: 0x3191a6,
                sea_far: 0x1d5f75,
                shallows: 0xd2fbf6,
                sand: 0xf4dc9c,
                seam: 0xb97c4a,
                clearing: 0x89d058,
                wood: 0x56b048,
                stone: 0x95a49c,
                food: 0xbdd64e,
                iron: 0xc2744a,
                flowers: 1.0,
                warm_glow: 0.0,
                dense_foliage: 0.3,
                autumn_leaves: 0.0,
                harvested: 0.0,
                snow: 0.0,
            },
            Season::Summer => SeasonTheme {
                sea_near: 0x42b8c7,
                sea_mid: 0x2b92a8,
                sea_far: 0x185d75,
                shallows: 0xdcfdf8,
                sand: 0xf8e096,
                seam: 0xc28149,
                clearing: 0x82ca4f,
                wood: 0x459e40,
                stone: 0xa6a89b,
                food: 0xedc444,
                iron: 0xc97344,
                flowers: 0.0,
                warm_glow: 1.0,
                dense_foliage: 1.0,
                autumn_leaves: 0.0,
                harvested: 0.0,
                snow: 0.0,
            },
            Season::Autumn => SeasonTheme {
                sea_near: 0x3f93a8,
                sea_mid: 0x297187,
                sea_far: 0x18495c,
                shallows: 0xb8e2e4,
                sand: 0xe6c88a,
                seam: 0xa1693e,
                clearing: 0xc2b068,
                wood: 0x808e44,
                stone: 0x989690,
                food: 0xde9f42,
                iron: 0xb5623d,
                flowers: 0.0,
                warm_glow: 0.2,
                dense_foliage: 0.0,
                autumn_leaves: 1.0,
                harvested: 1.0,
                snow: 0.0,
            },
            Season::Winter => SeasonTheme {
                sea_near: 0x5292ab,
                sea_mid: 0x336d87,
                sea_far: 0x1b4359,
                shallows: 0xddf4fa,
                sand: 0xe0ebf0,
                seam: 0x95adb9,
                clearing: 0xe6f1f7,
                // Preserves distinct undertones per resource so tiles stay readable under snow:
                // Wood = frosted pine-teal, Stone = icy slate, Food = snowy pale straw, Iron = frosted russet.
                wood: 0x8eb8a8,
                stone: 0xbccad4,
                food: 0xe6e5cf,
                iron: 0xc19f91,
                flowers: 0.0,
                warm_glow: 0.0,
                dense_foliage: 0.0,
                autumn_leaves: 0.0,
                harvested: 0.0,
                snow: 1.0,
            },
        }
    }

    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let lf = |x: f32, y: f32| x + (y - x) * t;
        SeasonTheme {
            sea_near: mix(a.sea_near, b.sea_near, t),
            sea_mid: mix(a.sea_mid, b.sea_mid, t),
            sea_far: mix(a.sea_far, b.sea_far, t),
            shallows: mix(a.shallows, b.shallows, t),
            sand: mix(a.sand, b.sand, t),
            seam: mix(a.seam, b.seam, t),
            clearing: mix(a.clearing, b.clearing, t),
            wood: mix(a.wood, b.wood, t),
            stone: mix(a.stone, b.stone, t),
            food: mix(a.food, b.food, t),
            iron: mix(a.iron, b.iron, t),
            flowers: lf(a.flowers, b.flowers),
            warm_glow: lf(a.warm_glow, b.warm_glow),
            dense_foliage: lf(a.dense_foliage, b.dense_foliage),
            autumn_leaves: lf(a.autumn_leaves, b.autumn_leaves),
            harvested: lf(a.harvested, b.harvested),
            snow: lf(a.snow, b.snow),
        }
    }

    pub const fn tile_color(&self, r: Resource) -> u32 {
        match r {
            Resource::Wood => self.wood,
            Resource::Stone => self.stone,
            Resource::Food => self.food,
            Resource::Iron => self.iron,
            Resource::Mana => MANA,
        }
    }
}
