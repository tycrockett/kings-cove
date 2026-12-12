//! Economy balance parameters (Lane 2A owned).

use crate::{
    balance::res,
    game::{TileBuildingKind, UnitKind},
    types::Resources,
};

pub const STARTING_RESOURCES: Resources = res(1, 1, 1, 1);

/// How many rich (double-yield) tiles appear per 19 non-barren tiles; rich
/// tiles never sit side by side.
pub const RICH_TILES_PER_19: usize = 3;
/// Harvest multiplier of a rich tile.
pub const RICH_TILE_MULTIPLIER: u32 = 2;

/// Base resources a building collects per adjacent productive tile.
pub const OUTPOST_YIELD: u32 = 1;
pub const TOWN_YIELD: u32 = 1;
pub const CITY_YIELD: u32 = 2;

/// Legacy flat ring payout (removed by Lane 2A when replaced by RING_PRODUCTION_BONUS).
pub const RING_INCOME: u32 = 1;
/// Production bonus added per adjacent harvesting settlement on a ringed tile.
pub const RING_PRODUCTION_BONUS: u32 = 1;
/// Harvest multiplier of a Bounty enchantment.
pub const BOUNTY_MULTIPLIER: u32 = 2;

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
        UnitKind::Knight => res(0, 0, 1, 1),
        UnitKind::Mage => res(0, 0, 1, 0),
        UnitKind::BatteringRam => res(1, 0, 0, 1),
        UnitKind::Wolf => Resources::ZERO,  // Mana upkeep wired in Phase 3B
        UnitKind::Giant => Resources::ZERO, // Mana upkeep wired in Phase 3B
    }
}

/// Recurring per-turn upkeep for a special tile building.
pub const fn tile_building_upkeep(kind: TileBuildingKind) -> Resources {
    match kind {
        TileBuildingKind::Tower => res(0, 1, 0, 0),
        TileBuildingKind::Armory => res(0, 0, 0, 1),
        TileBuildingKind::Arcanum => Resources::ZERO, // Mana upkeep wired in Phase 3B
        TileBuildingKind::Siegeworks => res(1, 0, 0, 0),
    }
}
