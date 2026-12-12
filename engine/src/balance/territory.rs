//! Territory, road, settlement, and special building costs/HP (Lane 2B owned).

use crate::{balance::res, types::Resources};

// Hit points of buildings, roads and tile buildings.
pub const ROAD_HP: u32 = 2;
pub const OUTPOST_HP: u32 = 3;
pub const TOWN_HP: u32 = 3;
pub const CITY_HP: u32 = 4;
pub const TILE_BUILDING_HP: u32 = 3;

pub const ROAD_COST: Resources = res(2, 1, 0, 0);
/// Every new corner building starts as an outpost.
pub const OUTPOST_COST: Resources = res(2, 2, 1, 0);
/// Outpost → town.
pub const TOWN_UPGRADE_COST: Resources = res(0, 2, 2, 2);
/// Town → castle.
pub const CITY_UPGRADE_COST: Resources = res(0, 4, 3, 3);

// Special tile buildings.
pub const TOWER_COST: Resources = res(3, 3, 0, 0);
pub const ARMORY_COST: Resources = res(2, 3, 0, 2);
pub const ARCANUM_COST: Resources = res(2, 2, 1, 2);
pub const SIEGEWORKS_COST: Resources = res(4, 2, 0, 2);
