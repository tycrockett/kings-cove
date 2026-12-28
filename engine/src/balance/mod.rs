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
}

/// The island's outline, chosen in the lobby. Wild and Hex have the size's
/// exact tile count; Isles scales with player count and size.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapShape {
    /// A free-form island in one piece, with capes and bays but no lakes.
    #[default]
    Wild,
    /// Rings of tiles around a centre tile: a hexagon.
    #[serde(alias = "classic")]
    Hex,
    /// One compact private home island per player, each linked to a larger
    /// central hub by a 2-wide, 2-hex-long causeway.
    Isles,
}

impl MapShape {
    pub const ALL: [MapShape; 3] = [MapShape::Wild, MapShape::Hex, MapShape::Isles];

    pub const fn label(self) -> &'static str {
        match self {
            MapShape::Wild => "Wild",
            MapShape::Hex => "Hex",
            MapShape::Isles => "Isles",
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

/// Default weighted settlement point lead required to win under [`WinCondition::Dominion`].
pub const DEFAULT_DOMINION_LEAD: u32 = 10;
/// Minimum configurable settlement point lead for [`WinCondition::Dominion`].
pub const MIN_DOMINION_LEAD: u32 = 2;
/// Maximum configurable settlement point lead for [`WinCondition::Dominion`].
pub const MAX_DOMINION_LEAD: u32 = 30;
/// Standard lobby presets for [`WinCondition::Dominion`].
pub const DOMINION_LEAD_PRESETS: [u32; 5] = [10, 15, 20, 25, 30];

/// Victory condition for a match (Conquest / Last Survivor always remains active as a fallback).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WinCondition {
    /// Eliminate all opposing teams (default).
    #[default]
    Conquest,
    /// Exceed every rival team by at least `lead` weighted settlement points
    /// (Outpost/Cairn = 1, Town/Barrow = 2, Castle/Bonekeep = 3).
    Dominion { lead: u32 },
    /// Hold uncontested control of every Shrine on the island until the start of your next turn.
    KingOfTheHill,
}

impl WinCondition {
    pub const fn label(self) -> &'static str {
        match self {
            WinCondition::Conquest => "Conquest",
            WinCondition::Dominion { .. } => "Dominion",
            WinCondition::KingOfTheHill => "King of the Hill",
        }
    }

    pub fn summary(self) -> String {
        match self {
            WinCondition::Conquest => "Conquest".to_owned(),
            WinCondition::Dominion { lead } => format!("Dominion (+{lead})"),
            WinCondition::KingOfTheHill => "King of the Hill".to_owned(),
        }
    }

    pub const fn sanitized(self) -> Self {
        match self {
            WinCondition::Dominion { lead } => {
                let clamped = if lead < MIN_DOMINION_LEAD {
                    MIN_DOMINION_LEAD
                } else if lead > MAX_DOMINION_LEAD {
                    MAX_DOMINION_LEAD
                } else {
                    lead
                };
                WinCondition::Dominion { lead: clamped }
            }
            other => other,
        }
    }

    pub const fn dominion_lead(self) -> Option<u32> {
        match self {
            WinCondition::Dominion { lead } => Some(lead),
            _ => None,
        }
    }
}

/// What a match is played with: its island, structures, and victory condition.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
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
    #[serde(default)]
    pub win_condition: WinCondition,
}

impl Settings {
    /// Normalizes settings so invariants hold (clamping Dominion lead and ensuring
    /// King of the Hill always spawns at least `Amount::Few` shrines).
    pub const fn sanitized(mut self) -> Self {
        self.win_condition = self.win_condition.sanitized();
        if matches!(self.win_condition, WinCondition::KingOfTheHill) && matches!(self.shrines, Amount::Off) {
            self.shrines = Amount::Few;
        }
        self
    }

    /// Settings drawn for a match of `players`: an island that suits them,
    /// any shape and any number of each structure.
    pub fn random(players: usize, rng: &mut Rng) -> Settings {
        let map_size = rng.pick(MapSize::for_players(players)).expect("sizes");
        Settings {
            map_size,
            map_shape: rng.pick(&MapShape::ALL).expect("shapes"),
            shrines: rng.pick(&Amount::ALL).expect("amounts"),
            mines: rng.pick(&Amount::ALL).expect("amounts"),
            mills: rng.pick(&Amount::ALL).expect("amounts"),
            win_condition: WinCondition::Conquest,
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
