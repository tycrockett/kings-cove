//! The tabletop look: muted terrain, distinct player colours.

use kings_cove_engine::{Game, PlayerId, Resource, Season, Team};
use kings_cove_protocol::MatchView;
use nsh_core::prelude::*;

pub const TABLE: u32 = 0x31505c;
pub const INK: u32 = 0x1f2328;
pub const PAPER: u32 = 0xf6f1e4;
pub const PAPER_DIM: u32 = 0xe7dfcb;
pub const MUTED: u32 = 0x6b6658;
pub const GOLD: u32 = 0xf2c14e;
pub const DANGER: u32 = 0xd8453b;
pub const GO: u32 = 0x3f8f5a;
pub const REPAIR: u32 = 0x2a9d8f;
pub const RECRUIT: u32 = 0x3b82f6;
pub const MANA: u32 = 0x3c7fd6;
pub const WARM: u32 = 0xa85214;

pub const PLAYERS: [u32; 4] = [0xc8423a, 0x2f6db5, 0xf2eee3, 0x8a4fb0];

pub fn hex(c: u32) -> Rgba {
    rgb(c)
}

/// `c` at `alpha` (0..1).
pub fn hexa(c: u32, alpha: f32) -> Rgba {
    rgba((c << 8) | (alpha.clamp(0.0, 1.0) * 255.0).round() as u32)
}

pub const fn team(t: Team) -> u32 {
    PLAYERS[t.index()]
}

pub fn player(p: PlayerId) -> u32 {
    PLAYERS[p.index() % PLAYERS.len()]
}

pub fn player_in(g: &Game, p: PlayerId) -> u32 {
    team(g.team_of(p))
}

pub fn seat_in(mv: &MatchView, p: PlayerId) -> u32 {
    if let Some(g) = mv.game.as_ref() {
        return player_in(g, p);
    }
    mv.teams.get(p.index()).copied().map(team).unwrap_or_else(|| player(p))
}

pub fn resource(r: Resource) -> u32 {
    match r {
        Resource::Wood => 0x5f8a4a,
        Resource::Stone => 0x9b978c,
        Resource::Food => 0xd9b75a,
        Resource::Iron => 0xa5674b,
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
        Season::Spring => 0x3b9652,
        Season::Summer => 0xd49622,
        Season::Autumn => 0xc45824,
        Season::Winter => 0x457ea6,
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
                sea_near: 0x3e8c9e,
                sea_mid: 0x2b697a,
                sea_far: 0x163a48,
                shallows: 0x92dad6,
                sand: 0xe6d4a0,
                seam: 0xcab682,
                clearing: 0xbfc48d,
                wood: 0x529b46,
                stone: 0x929b8e,
                food: 0xb6c758,
                iron: 0xa66a4a,
                flowers: 1.0,
                warm_glow: 0.0,
                dense_foliage: 0.25,
                autumn_leaves: 0.0,
                harvested: 0.0,
                snow: 0.0,
            },
            Season::Summer => SeasonTheme {
                sea_near: 0x3895a8,
                sea_mid: 0x256f82,
                sea_far: 0x154050,
                shallows: 0x96e0d8,
                sand: 0xebd394,
                seam: 0xd0b87c,
                clearing: 0xd4c28e,
                wood: 0x45803c,
                stone: 0xa29c8b,
                food: 0xe2bc4d,
                iron: 0xb06c45,
                flowers: 0.0,
                warm_glow: 1.0,
                dense_foliage: 1.0,
                autumn_leaves: 0.0,
                harvested: 0.0,
                snow: 0.0,
            },
            Season::Autumn => SeasonTheme {
                sea_near: 0x397385,
                sea_mid: 0x275464,
                sea_far: 0x16313e,
                shallows: 0x87b8b8,
                sand: 0xd6bc86,
                seam: 0xba9f6c,
                clearing: 0xc2a978,
                wood: 0x7b7840,
                stone: 0x948d83,
                food: 0xc99348,
                iron: 0x9d5c3d,
                flowers: 0.0,
                warm_glow: 0.2,
                dense_foliage: 0.0,
                autumn_leaves: 1.0,
                harvested: 1.0,
                snow: 0.0,
            },
            Season::Winter => SeasonTheme {
                sea_near: 0x4d768c,
                sea_mid: 0x305268,
                sea_far: 0x172b3b,
                shallows: 0xb5d6e0,
                sand: 0xd0dce2,
                seam: 0xb4c6cf,
                clearing: 0xd9e4eb,
                // Preserves distinct undertones per resource so tiles stay readable under snow:
                // Wood = frosted pine-teal, Stone = icy grey, Food = snowy pale straw, Iron = frosted russet.
                wood: 0x8fb0a5,
                stone: 0xb7c4cc,
                food: 0xdcdcc9,
                iron: 0xb5978b,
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
