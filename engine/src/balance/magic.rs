//! Magic, Mana, XP, and spell parameters (Lane 3B owned).

use crate::game::Spell;

// Per-mage cumulative XP thresholds (synchronized with unit veterancy).
pub const MAGE_LV2_XP: u32 = crate::balance::UNIT_LV2_XP;
pub const MAGE_LV3_XP: u32 = crate::balance::UNIT_LV3_XP;

/// Flat passive Mana generated at the start of each turn (up to `mana_capacity`).
pub const BASE_MANA_INCOME: u32 = 1;
/// Additional Mana generated per turn by each active Arcanum (up to `mana_capacity`).
pub const ARCANUM_MANA_INCOME: u32 = 1;
/// Base Mana capacity every player starts with.
pub const BASE_MANA_CAPACITY: u32 = 3;
/// Additional Mana capacity granted per owned Castle.
pub const CASTLE_MANA_CAPACITY: u32 = 3;
/// Mana granted immediately when finding a Mana Crystal exploration item (may exceed capacity).
pub const MANA_CRYSTAL_FIND: u32 = 3;

/// Centralized mana expenditure for every Global and Mage spell (GAME_DESIGN.md §6.2, tuned in Phase 5).
pub const fn spell_mana_cost(spell: Spell) -> u32 {
    match spell {
        Spell::Windfall => 5,
        Spell::Luck => 3,
        Spell::Lure => 2,
        Spell::Frost => 2,
        Spell::Bounty => 3,
        Spell::Mend => 2,
        Spell::Ward => 4,
        Spell::Bolt => 2,
        Spell::Shatter => 4,
        Spell::SummonWolf => 2,
        Spell::SummonGiant => 5,
    }
}

/// Harvest multiplier applied by the Global `Luck` spell on the targeted tile.
pub const LUCK_MULTIPLIER: u32 = 2;
/// Maximum number of highest-yielding tiles harvested by a single `Windfall` cast.
pub const WINDFALL_MAX_TILES: usize = 6;
/// Rounds a frost enchantment freezes a tile.
pub const FROST_ROUNDS: u32 = 2;
/// Rounds a bounty enchantment doubles a tile's yield.
pub const BOUNTY_ROUNDS: u32 = 2;
/// Rounds a ward holds: the one it is cast in and the next.
pub const WARD_ROUNDS: u32 = 2;
/// Damage a ward deals to enemy units and bandits caught in or entering it.
pub const WARD_DAMAGE: u32 = 2;
/// HP restored by a mage's Mend spell.
pub const MEND_HEAL: u32 = 2;
/// Damage dealt by a mage's Bolt spell.
pub const BOLT_DAMAGE: u32 = 2;
/// Damage dealt by a mage's Shatter spell.
pub const SHATTER_DAMAGE: u32 = 3;
