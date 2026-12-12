//! Economy balance parameters (Lane 2A owned; Mana upkeep wired for Phase 3).

use crate::{
    balance::{mana, res},
    game::{TileBuildingKind, UnitKind},
    types::Resources,
};

pub const STARTING_RESOURCES: Resources = res(2, 2, 2, 1);

/// How many rich (double-yield) tiles appear per 19 non-barren tiles; rich
/// tiles never sit side by side.
pub const RICH_TILES_PER_19: usize = 3;
/// Harvest multiplier of a rich tile (applies to Towns and Castles).
pub const RICH_TILE_MULTIPLIER: u32 = 2;

/// Base resources a building collects per adjacent productive tile.
pub const OUTPOST_YIELD: u32 = 1;
pub const TOWN_YIELD: u32 = 2;
pub const CITY_YIELD: u32 = 3;

/// Production bonus added per adjacent harvesting settlement on a ringed tile.
pub const RING_PRODUCTION_BONUS: u32 = 2;
/// Harvest multiplier of a Bounty enchantment.
pub const BOUNTY_MULTIPLIER: u32 = 2;

/// Consecutive unfunded turns before an inactive special building starts decaying.
pub const BUILDING_UNFUNDED_GRACE_TURNS: u32 = 2;
/// HP damage applied per turn to a special building once unfunded past the grace period.
pub const BUILDING_DECAY_DAMAGE: u32 = 1;

/// Damage applied per turn to an unfunded starving unit (Food deficit).
pub const STARVATION_DAMAGE: u32 = 1;
/// Damage applied per turn to an unfunded siege unit (Wood deficit).
pub const DISREPAIR_DAMAGE: u32 = 1;
/// Damage applied per turn to an unfunded summoned Wolf (Mana deficit).
pub const WOLF_MANA_COLLAPSE_DAMAGE: u32 = 1;
/// Damage applied per turn to an unfunded summoned Giant (Mana deficit).
pub const GIANT_MANA_COLLAPSE_DAMAGE: u32 = 2;

/// Recurring per-turn upkeep for a unit.
pub const fn unit_upkeep(kind: UnitKind) -> Resources {
    match kind {
        UnitKind::Villager => res(0, 0, 1, 0),
        UnitKind::Knight => res(0, 0, 2, 2),
        UnitKind::Mage => res(0, 0, 3, 0),
        UnitKind::BatteringRam => res(3, 0, 0, 1),
        UnitKind::Wolf => mana(1),
        UnitKind::Giant => mana(2),
    }
}

/// Recurring per-turn upkeep for a special tile building.
pub const fn tile_building_upkeep(kind: TileBuildingKind) -> Resources {
    match kind {
        TileBuildingKind::Market => res(1, 0, 1, 0),
        TileBuildingKind::Tower => res(1, 2, 0, 0),
        TileBuildingKind::Armory => res(0, 1, 1, 1),
        TileBuildingKind::Arcanum => res(0, 1, 2, 0),
        TileBuildingKind::Siegeworks => res(2, 1, 0, 1),
    }
}
