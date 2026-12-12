//! Every balancing constant of the game, organized by subsystem and re-exported flat.

pub mod commerce;
pub mod economy;
pub mod exploration;
pub mod magic;
pub mod military;
pub mod seasons;
pub mod territory;

pub use commerce::*;
pub use economy::*;
pub use exploration::*;
pub use magic::*;
pub use military::*;
pub use seasons::*;
pub use territory::*;

use serde::{Deserialize, Serialize};

use crate::{
    rng::Rng,
    types::{Resource, Resources},
};

/// The victory points a match may be played to, chosen in the lobby.
pub const VICTORY_POINT_GOALS: [u32; 7] = [5, 10, 15, 20, 30, 40, 50];
pub const DEFAULT_VICTORY_POINTS: u32 = 20;
/// Victory points of a town.
pub const TOWN_POINTS: u32 = 1;
/// Victory points of a city (castle).
pub const CITY_POINTS: u32 = 2;

pub const MIN_PLAYERS: usize = 2;
pub const MAX_PLAYERS: usize = 4;

/// The island a match is played on, chosen in the lobby. Saved before the
/// sizes were renamed, "small", "medium" and "large" meant 19, 37 and 61
/// tiles: they still read as those.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MapSize {
    /// The classic 19 tiles.
    #[serde(rename = "xs", alias = "small")]
    ExtraSmall,
    /// 37 tiles.
    #[serde(rename = "s", alias = "medium")]
    Small,
    /// 61 tiles.
    #[default]
    #[serde(rename = "m", alias = "large")]
    Medium,
    /// 91 tiles.
    #[serde(rename = "l")]
    Large,
    /// 127 tiles.
    #[serde(rename = "xl")]
    ExtraLarge,
}

impl MapSize {
    pub const ALL: [MapSize; 5] =
        [MapSize::ExtraSmall, MapSize::Small, MapSize::Medium, MapSize::Large, MapSize::ExtraLarge];

    /// Rings of tiles around the centre tile.
    pub const fn radius(self) -> i32 {
        match self {
            MapSize::ExtraSmall => 2,
            MapSize::Small => 3,
            MapSize::Medium => 4,
            MapSize::Large => 5,
            MapSize::ExtraLarge => 6,
        }
    }

    pub const fn tiles(self) -> usize {
        let r = self.radius() as usize;
        3 * r * r + 3 * r + 1
    }

    pub const fn label(self) -> &'static str {
        match self {
            MapSize::ExtraSmall => "Extra small",
            MapSize::Small => "Small",
            MapSize::Medium => "Medium",
            MapSize::Large => "Large",
            MapSize::ExtraLarge => "Extra large",
        }
    }

    /// For a row of choices too narrow for [`MapSize::label`].
    pub const fn short_label(self) -> &'static str {
        match self {
            MapSize::ExtraSmall => "XS",
            MapSize::Small => "S",
            MapSize::Medium => "M",
            MapSize::Large => "L",
            MapSize::ExtraLarge => "XL",
        }
    }

    /// The islands that suit a match of `players`: random settings draw
    /// from these.
    pub const fn for_players(players: usize) -> &'static [MapSize] {
        match players {
            0..=2 => &[MapSize::ExtraSmall, MapSize::Small],
            3 => &[MapSize::Small, MapSize::Medium],
            _ => &[MapSize::Medium, MapSize::Large, MapSize::ExtraLarge],
        }
    }

    /// The goals that suit the island, about one victory point for every
    /// two to four tiles: random settings draw from these.
    pub const fn fitting_goals(self) -> &'static [u32] {
        match self {
            MapSize::ExtraSmall => &[10],
            MapSize::Small => &[10, 15],
            MapSize::Medium => &[15, 20],
            MapSize::Large => &[20, 30],
            MapSize::ExtraLarge => &[30, 40],
        }
    }
}

/// The island's outline, chosen in the lobby. Either way it has the
/// size's number of tiles.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapShape {
    /// Rings of tiles around a centre tile: a hexagon.
    #[default]
    Classic,
    /// A free-form island in one piece, with capes and bays but no lakes.
    Wild,
}

impl MapShape {
    pub const ALL: [MapShape; 2] = [MapShape::Classic, MapShape::Wild];

    pub const fn label(self) -> &'static str {
        match self {
            MapShape::Classic => "Classic",
            MapShape::Wild => "Wild",
        }
    }
}

/// How many of one kind of structure (shrines, mines, lumber mills) stand
/// on the island, chosen in the lobby for each kind.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Amount {
    #[default]
    Off,
    /// One per [`TILES_PER_STRUCTURE_FEW`] tiles, at least one.
    Few,
    /// One per [`TILES_PER_STRUCTURE_MANY`] tiles, at least two.
    Many,
}

impl Amount {
    pub const ALL: [Amount; 3] = [Amount::Off, Amount::Few, Amount::Many];

    pub const fn label(self) -> &'static str {
        match self {
            Amount::Off => "Off",
            Amount::Few => "Few",
            Amount::Many => "Many",
        }
    }

    /// How many on an island of `tiles` (1, 1, 2, 3, 4 at Few and 2, 2, 4,
    /// 6, 8 at Many on the five sizes).
    pub const fn count(self, tiles: usize) -> usize {
        match self {
            Amount::Off => 0,
            Amount::Few => max(1, tiles / TILES_PER_STRUCTURE_FEW),
            Amount::Many => max(2, tiles / TILES_PER_STRUCTURE_MANY),
        }
    }
}

const fn max(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

/// The goal of games saved before goals could be chosen.
pub const fn classic_goal() -> u32 {
    10
}

/// What a match is played with: its goal, its island and the structures
/// on it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// One of [`VICTORY_POINT_GOALS`].
    #[serde(default = "classic_goal")]
    pub victory_points: u32,
    #[serde(default)]
    pub map_size: MapSize,
    #[serde(default)]
    pub map_shape: MapShape,
    #[serde(default)]
    pub shrines: Amount,
    #[serde(default)]
    pub mines: Amount,
    #[serde(default)]
    pub mills: Amount,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            victory_points: DEFAULT_VICTORY_POINTS,
            map_size: MapSize::default(),
            map_shape: MapShape::default(),
            shrines: Amount::Off,
            mines: Amount::Off,
            mills: Amount::Off,
        }
    }
}

impl Settings {
    /// Settings drawn for a match of `players`: an island that suits them,
    /// a goal that suits the island, any shape and any number of each
    /// structure.
    pub fn random(players: usize, rng: &mut Rng) -> Settings {
        let map_size = rng.pick(MapSize::for_players(players)).expect("sizes");
        Settings {
            victory_points: rng.pick(map_size.fitting_goals()).expect("goals"),
            map_size,
            map_shape: rng.pick(&MapShape::ALL).expect("shapes"),
            shrines: rng.pick(&Amount::ALL).expect("amounts"),
            mines: rng.pick(&Amount::ALL).expect("amounts"),
            mills: rng.pick(&Amount::ALL).expect("amounts"),
        }
    }
}

/// The resources of every 19 tiles (a bigger board repeats them).
pub const TILE_RESOURCES: [(Resource, usize); 4] =
    [(Resource::Wood, 5), (Resource::Stone, 5), (Resource::Food, 5), (Resource::Iron, 4)];

/// How many events the game keeps for the history and animations.
pub const EVENT_HISTORY: usize = 80;

pub const fn res(wood: u32, stone: u32, food: u32, iron: u32) -> Resources {
    Resources { wood, stone, food, iron, mana: 0 }
}

pub const fn res_mana(wood: u32, stone: u32, food: u32, iron: u32, mana: u32) -> Resources {
    Resources { wood, stone, food, iron, mana }
}

pub const fn mana(amount: u32) -> Resources {
    Resources { wood: 0, stone: 0, food: 0, iron: 0, mana: amount }
}
