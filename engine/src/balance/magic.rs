//! Magic, XP, and spell parameters (Lane 3B owned).

use crate::{balance::res, types::Resources};

// Experience points and mage upgrades.
pub const XP_PER_ACTION: u32 = 1;
pub const MAGE_LV2_XP: u32 = 2;
pub const MAGE_LV3_XP: u32 = 3;
/// Personal rounds a mage waits after casting before casting again (legacy; removed in Phase 3B).
pub const MAGE_SPELL_COOLDOWN: u32 = 3;

/// Global spell costs (legacy; replaced by Mana in Phase 3B).
pub const WINDFALL_COST: Resources = res(1, 0, 1, 1);
pub const LUCK_COST: Resources = res(1, 0, 0, 2);
pub const LURE_COST: Resources = res(0, 0, 1, 2);

/// Rounds a frost enchantment freezes a tile.
pub const FROST_ROUNDS: u32 = 2;
/// Rounds a bounty enchantment doubles a tile's yield.
pub const BOUNTY_ROUNDS: u32 = 2;
/// Rounds a ward holds: the one it is cast in and the next.
pub const WARD_ROUNDS: u32 = 2;
/// Damage a ward deals to enemy units and bandits caught in or entering it.
pub const WARD_DAMAGE: u32 = 2;
/// HP restored by a mage's Mend spell.
pub const MEND_HEAL: u32 = 1;
/// Damage dealt by a mage's Bolt spell.
pub const BOLT_DAMAGE: u32 = 1;
/// Damage dealt by a mage's Shatter spell.
pub const SHATTER_DAMAGE: u32 = 2;
/// Rounds the caster's global mana takes to refill after a global spell (legacy; removed in Phase 3B).
pub const MANA_RECHARGE_ROUNDS: u32 = 4;
