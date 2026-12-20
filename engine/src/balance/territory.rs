//! Territory, road, settlement, and special building costs/HP (Lane 2B owned).

use crate::{balance::res, types::Resources};

// Hit points of buildings, roads and tile buildings (GAME_DESIGN.md §10.3).
pub const ROAD_HP: u32 = 2;
pub const OUTPOST_HP: u32 = 3;
pub const TOWN_HP: u32 = 5;
pub const CITY_HP: u32 = 7;
pub const TILE_BUILDING_HP: u32 = 4;

// Corner settlement and road costs (GAME_DESIGN.md §10.1).
pub const ROAD_COST: Resources = res(2, 2, 0, 0);
/// Every new corner building starts as an outpost.
pub const OUTPOST_COST: Resources = res(3, 2, 2, 0);
/// Outpost → town.
pub const TOWN_UPGRADE_COST: Resources = res(2, 3, 3, 2);
/// Town → castle.
pub const CITY_UPGRADE_COST: Resources = res(3, 5, 5, 4);
/// Alias for [`CITY_UPGRADE_COST`].
pub const CASTLE_UPGRADE_COST: Resources = CITY_UPGRADE_COST;

// Special tile buildings (GAME_DESIGN.md §10.1).
pub const MARKET_COST: Resources = res(3, 3, 2, 0);
pub const ARMORY_COST: Resources = res(2, 3, 0, 2);
pub const ARCHERY_RANGE_COST: Resources = res(3, 3, 0, 1);
pub const ARCANUM_COST: Resources = res(3, 3, 2, 2);
pub const SIEGEWORKS_COST: Resources = res(4, 3, 0, 2);

// Undead (Salt-Bound) special tile buildings.
pub const TOLLHOUSE_COST: Resources = res(3, 3, 2, 0);
pub const RUNE_VAULT_COST: Resources = res(3, 3, 0, 2);
pub const SALT_CRYPT_COST: Resources = res(2, 3, 0, 2);
pub const WRECK_YARD_COST: Resources = res(4, 3, 0, 2);
