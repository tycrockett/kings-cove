//! Magic, Mana, XP, and spell parameters (Lane 3B owned).

use crate::game::Spell;

// Per-mage cumulative XP thresholds (synchronized with unit veterancy).
pub const MAGE_LV2_XP: u32 = crate::balance::UNIT_LV2_XP;
pub const MAGE_LV3_XP: u32 = crate::balance::UNIT_LV3_XP;

/// Flat passive Mana generated at the start of each turn (up to `mana_capacity`).
pub const BASE_MANA_INCOME: u32 = 1;
/// Additional Mana generated per turn by each active Arcanum (up to `mana_capacity`).
pub const ARCANUM_MANA_INCOME: u32 = 1;
/// Additional Mana generated per turn by each active Undead Rune-Vault (up to `mana_capacity`).
pub const RUNE_VAULT_MANA_INCOME: u32 = 2;
/// Base Mana capacity every player starts with.
pub const BASE_MANA_CAPACITY: u32 = 3;
/// Additional Mana capacity granted per owned Human Castle.
pub const CASTLE_MANA_CAPACITY: u32 = 3;
/// Additional Mana capacity granted per owned Undead Bonekeep.
pub const BONEKEEP_MANA_CAPACITY: u32 = 4;
/// Mana granted immediately when finding a Mana Crystal exploration item (may exceed capacity).
pub const MANA_CRYSTAL_FIND: u32 = 3;

/// Centralized mana expenditure for every Global and Mage/Necromancer spell.
pub const fn spell_mana_cost(spell: Spell) -> u32 {
    match spell {
        // Human Global
        Spell::Windfall => 5,
        Spell::Luck => 3,
        Spell::Lure => 2,
        // Undead Global
        Spell::TideReap => 5,
        Spell::SeaMist => 3,
        Spell::PressGang => 3,
        // Human Mage
        Spell::Frost => 2,
        Spell::HexWard => 2,
        Spell::Bounty => 3,
        Spell::Mend => 2,
        Spell::Ward => 4,
        Spell::Bolt => 2,
        Spell::Shatter => 4,
        Spell::SummonWolf => 2,
        Spell::SummonGiant => 5,
        // Undead Necromancer
        Spell::GraveHex => 2,
        Spell::RaiseDead => 2,
        Spell::RaiseSeaColossus => 5,
        Spell::Siphon => 2,
        Spell::RuinTide => 4,
        Spell::KnitBone => 2,
        Spell::FogShroud => 4,
    }
}

/// Harvest multiplier applied by the Global `Luck` / `SeaMist` spell on the targeted tile.
pub const LUCK_MULTIPLIER: u32 = 2;
/// Maximum number of highest-yielding tiles harvested by a single `Windfall` / `TideReap` cast.
pub const WINDFALL_MAX_TILES: usize = 6;
/// Food harvested per bonus +1 Mana during Undead `TideReap`.
pub const TIDE_REAP_FOOD_PER_MANA: u32 = 2;
/// Rounds a frost or sea-mist curse enchantment blocks a tile.
pub const FROST_ROUNDS: u32 = 2;
/// Damage dealt to non-ally living units starting their turn on a `SeaMist` cursed tile.
pub const MIRE_CURSE_DAMAGE: u32 = 1;
/// Rounds a bounty enchantment doubles a tile's yield.
pub const BOUNTY_ROUNDS: u32 = 2;
/// Rounds a ward / fog-shroud holds: the one it is cast in and the next.
pub const WARD_ROUNDS: u32 = 2;
/// Damage a ward / fog-shroud deals to enemy units and bandits caught in or entering it.
pub const WARD_DAMAGE: u32 = 2;
/// HP restored by a mage's Mend spell.
pub const MEND_HEAL: u32 = 2;
/// HP restored to each allied unit in a tile stack by a Necromancer's Knit Bone spell.
pub const KNIT_BONE_STACK_HEAL: u32 = 1;
/// HP restored to a friendly structure by a Necromancer's Knit Bone spell.
pub const KNIT_BONE_STRUCT_HEAL: u32 = 2;
/// Damage dealt by a mage's Bolt spell.
pub const BOLT_DAMAGE: u32 = 2;
/// Damage dealt by a mage's Shatter spell.
pub const SHATTER_DAMAGE: u32 = 3;
/// Damage dealt by a Necromancer's Siphon spell.
pub const SIPHON_DAMAGE: u32 = 2;
/// Bonus Mana refunded when Siphon kills its target (on top of Soul Toll).
pub const SIPHON_KILL_MANA: u32 = 1;
/// Damage dealt by Ruin-Tide to every enemy unit on the targeted tile.
pub const RUIN_TIDE_UNIT_DAMAGE: u32 = 2;
/// Number of Skeletons raised directly onto the Necromancer's tile by `Raise Dead`.
pub const RAISE_DEAD_COUNT: u32 = 2;
/// Damage dealt by Ruin-Tide to a targeted enemy structure.
pub const RUIN_TIDE_STRUCT_DAMAGE: u32 = 3;
