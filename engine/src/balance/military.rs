//! Military, unit stats, recruitment, and combat parameters (Lane 3A owned).

use crate::{balance::res, types::Resources};

/// Villager tokens every player starts with (legacy; removed in Phase 3A).
pub const STARTING_VILLAGERS: u32 = 1;
/// Buying a villager token into hand (legacy; removed in Phase 3A).
pub const VILLAGER_CARD_COST: Resources = res(0, 0, 3, 0);

// Converting a villager standing on one of your tile buildings (legacy; removed in Phase 3A).
pub const KNIGHT_CONVERT_COST: Resources = res(0, 0, 2, 2);
pub const MAGE_CONVERT_COST: Resources = res(0, 0, 2, 2);
pub const RAM_CONVERT_COST: Resources = res(3, 0, 0, 2);

// Unit stats: hit points, action points per turn, and attack damage.
pub const VILLAGER_HP: u32 = 1;
pub const VILLAGER_AP: u32 = 1;
pub const KNIGHT_HP: u32 = 3;
pub const KNIGHT_AP: u32 = 1;
pub const KNIGHT_UNIT_DAMAGE: u32 = 2;
pub const KNIGHT_BUILDING_DAMAGE: u32 = 1;
pub const MAGE_HP: u32 = 2;
pub const MAGE_AP: u32 = 2;
pub const RAM_HP: u32 = 4;
pub const RAM_AP: u32 = 1;
pub const RAM_BUILDING_DAMAGE: u32 = 2;
/// Resources stolen when a battering ram raids a player's last settlement (legacy; removed in Phase 3A).
pub const RAM_RAID_STEAL: u32 = 2;
pub const WOLF_HP: u32 = 1;
pub const WOLF_AP: u32 = 2;
pub const WOLF_UNIT_DAMAGE: u32 = 1;
pub const GIANT_HP: u32 = 5;
pub const GIANT_AP: u32 = 1;
pub const GIANT_DAMAGE: u32 = 2;

/// Damage a defense tower deals to each adjacent enemy unit and bandit at the start of its owner's turn.
pub const TOWER_DAMAGE: u32 = 1;
/// HP restored when a villager repairs an adjacent friendly building, road or tile building.
pub const REPAIR_AMOUNT: u32 = 1;
/// Full rounds a knight's blockade holds after it starts packing up.
pub const BLOCKADE_LIFT_ROUNDS: u32 = 2;
