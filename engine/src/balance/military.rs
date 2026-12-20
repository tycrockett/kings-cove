//! Military, unit stats, auto-spawning, veterancy, and combat parameters.

use crate::{
    contracts::CombatTargetClass,
    game::{BuildingKind, TileBuildingKind, UnitKind},
    types::Faction,
};

// Local per-building auto-spawn unit capacities.
pub const TOWN_VILLAGER_CAPACITY: u32 = 1;
pub const CASTLE_VILLAGER_CAPACITY: u32 = 1;
pub const ARMORY_KNIGHT_CAPACITY: u32 = 2;
pub const ARCHERY_RANGE_ARCHER_CAPACITY: u32 = 2;
pub const ARCANUM_MAGE_CAPACITY: u32 = 2;
pub const SIEGEWORKS_RAM_CAPACITY: u32 = 2;
pub const RUNE_VAULT_NECROMANCER_CAPACITY: u32 = 2;
pub const SALT_CRYPT_BONE_SLINGER_CAPACITY: u32 = 2;
pub const WRECK_YARD_CATAPULT_CAPACITY: u32 = 2;

/// Local Villager/Thrall capacity for a corner building (`0` for Outpost/Cairn).
pub const fn settlement_recruit_capacity(kind: BuildingKind) -> u32 {
    match kind {
        BuildingKind::Outpost => 0,
        BuildingKind::Town => TOWN_VILLAGER_CAPACITY,
        BuildingKind::City => CASTLE_VILLAGER_CAPACITY,
    }
}

/// Local unit capacity for a special tile building (`0` for non-spawning buildings).
pub const fn tile_building_recruit_capacity(kind: TileBuildingKind) -> u32 {
    match kind {
        TileBuildingKind::Armory => ARMORY_KNIGHT_CAPACITY,
        TileBuildingKind::ArcheryRange => ARCHERY_RANGE_ARCHER_CAPACITY,
        TileBuildingKind::Arcanum => ARCANUM_MAGE_CAPACITY,
        TileBuildingKind::Siegeworks => SIEGEWORKS_RAM_CAPACITY,
        TileBuildingKind::RuneVault => RUNE_VAULT_NECROMANCER_CAPACITY,
        TileBuildingKind::SaltCrypt => SALT_CRYPT_BONE_SLINGER_CAPACITY,
        TileBuildingKind::WreckYard => WRECK_YARD_CATAPULT_CAPACITY,
        TileBuildingKind::Market | TileBuildingKind::Tollhouse => 0,
    }
}

// Maximum number of friendly units allowed to stand on or pass through the same tile.
pub const MAX_UNITS_PER_TILE: usize = 3;
/// Undead (Salt-Bound) swarm stacking limit per tile (`1` Necromancer + up to `6` Skeletons).
pub const UNDEAD_MAX_UNITS_PER_TILE: usize = 7;

/// Per-tile stacking limit for `faction` (`3` for Human, `7` for Undead).
pub const fn max_units_per_tile(faction: Faction) -> usize {
    match faction {
        Faction::Human => MAX_UNITS_PER_TILE,
        Faction::Undead => UNDEAD_MAX_UNITS_PER_TILE,
    }
}

// Necromancer mobile auto-spawning, Pied Piper herding, and feral Skeleton constants.
pub const NECROMANCER_RETINUE_BASE: u32 = 6;
pub const NECROMANCER_RETINUE_WINTER_BONUS: u32 = 0;
/// Skeletons raised automatically onto a funded Necromancer's tile at end of turn (`1/turn` up to `6`).
pub const NECROMANCER_AUTO_SPAWN_COUNT: u32 = 1;
/// Hex radius around a friendly Necromancer within which solo Skeletons are auto-pulled onto its tile at end of turn.
pub const NECROMANCER_PULL_RADIUS: u32 = 1;
/// Hex radius around a friendly Necromancer within which Fallen Bones automatically rise at end of turn.
pub const NECROMANCER_BONE_RAISE_RADIUS: u32 = 1;
/// Percentage chance (`35%`) that an uncontrolled solo (feral) Skeleton wanders 1 random tile at end of turn.
pub const FERAL_WANDER_CHANCE_PCT: u64 = 35;
/// Percentage chance (`50%`) that an uncontrolled solo (feral) Skeleton bites a random adjacent enemy or own building.
pub const FERAL_BITE_CHANCE_PCT: u64 = 50;
pub const BONE_PILE_DURATION: u32 = 2;
/// Rounds a tile remains Diseased if Fallen Bones go uncleared past `BONE_PILE_DURATION`.
pub const DISEASED_TILE_DURATION: u32 = 2;
/// HP lost at turn start by living (Human) units standing on a Diseased tile (Undead are immune).
pub const DISEASED_TILE_DAMAGE: u32 = 1;

/// Retinue slot cost of a Necromancer-carried minion (`1` for Skeleton).
pub const fn necro_retinue_weight(kind: UnitKind) -> u32 {
    match kind {
        UnitKind::Skeleton => 1,
        _ => 0,
    }
}

// Unit base stats: hit points, movement points per turn, and attack range.
// Every unit also receives 1 separate Action per turn (Attack, Cast Spell, Repair, or Blockade).
pub const VILLAGER_HP: u32 = 2;
pub const VILLAGER_AP: u32 = 3;
pub const SCOUT_HP: u32 = 2;
pub const SCOUT_AP: u32 = 4;
pub const KNIGHT_HP: u32 = 5;
pub const KNIGHT_AP: u32 = 2;
pub const ARCHER_HP: u32 = 2;
pub const ARCHER_AP: u32 = 3;
pub const ARCHER_ATTACK_RANGE: u32 = 2;
pub const MAGE_HP: u32 = 2;
pub const MAGE_AP: u32 = 2;
pub const RAM_HP: u32 = 7;
pub const RAM_AP: u32 = 1;
pub const WOLF_HP: u32 = 1;
pub const WOLF_AP: u32 = 3;
pub const GIANT_HP: u32 = 6;
pub const GIANT_AP: u32 = 1;

// Undead (Salt-Bound) unit base stats.
pub const THRALL_HP: u32 = 2;
pub const THRALL_AP: u32 = 3;
pub const LANTERN_SHADE_HP: u32 = 2;
pub const LANTERN_SHADE_AP: u32 = 4;
pub const SKELETON_HP: u32 = 1;
pub const SKELETON_AP: u32 = 0;
pub const NECROMANCER_HP: u32 = 3;
pub const NECROMANCER_AP: u32 = 2;
pub const BONE_SLINGER_HP: u32 = 2;
pub const BONE_SLINGER_AP: u32 = 2;
pub const BONE_SLINGER_ATTACK_RANGE: u32 = 2;
pub const BONE_CATAPULT_HP: u32 = 5;
pub const BONE_CATAPULT_AP: u32 = 1;
pub const BONE_CATAPULT_ATTACK_RANGE: u32 = 2;
pub const RISEN_CREWMAN_HP: u32 = 2;
pub const RISEN_CREWMAN_AP: u32 = 2;
pub const SEA_COLOSSUS_HP: u32 = 7;
pub const SEA_COLOSSUS_AP: u32 = 2;

// Per-unit veterancy thresholds (cumulative XP earned by that individual unit).
pub const UNIT_LV2_XP: u32 = 2;
pub const UNIT_LV3_XP: u32 = 5;

// XP awarded to an individual combat unit / mage.
pub const XP_KILL_CIVILIAN: u32 = 0;
pub const XP_KILL_LIGHT: u32 = 1;
pub const XP_KILL_HEAVY: u32 = 2;
pub const XP_DESTROY_ROAD: u32 = 1;
pub const XP_DESTROY_BUILDING: u32 = 2;
pub const XP_MAGE_SPELL: u32 = 1;

// Flat HP restored to a Human killer on a killing blow (or to a Battering Ram on destroying a structure).
pub const KILL_HEAL_CIVILIAN: u32 = 0;
pub const KILL_HEAL_LIGHT: u32 = 2;
pub const KILL_HEAL_HEAVY: u32 = 3;
pub const RAM_RAZE_LIGHT_HEAL: u32 = 2;
pub const RAM_RAZE_SETTLEMENT_HEAL: u32 = 3;

// Mana harvested by an Undead killer via Soul Toll (replaces Kill-Healing): +1 Mana on any kill.
pub const SOUL_TOLL_CIVILIAN: u32 = 1;
pub const SOUL_TOLL_LIGHT: u32 = 1;
pub const SOUL_TOLL_HEAVY: u32 = 1;
pub const SOUL_TOLL_LIGHT_STRUCT: u32 = 1;
pub const SOUL_TOLL_SETTLEMENT: u32 = 1;

/// Flat HP healed when a Human killer kills an enemy unit of `victim` kind.
pub const fn kill_heal_amount(victim: UnitKind) -> u32 {
    match victim {
        UnitKind::Villager
        | UnitKind::Scout
        | UnitKind::Wolf
        | UnitKind::Thrall
        | UnitKind::LanternShade
        | UnitKind::RisenCrewman => KILL_HEAL_CIVILIAN,
        UnitKind::Archer | UnitKind::Skeleton | UnitKind::BoneSlinger => KILL_HEAL_LIGHT,
        UnitKind::Knight
        | UnitKind::Mage
        | UnitKind::BatteringRam
        | UnitKind::Giant
        | UnitKind::Necromancer
        | UnitKind::BoneCatapult
        | UnitKind::SeaColossus => KILL_HEAL_HEAVY,
    }
}

/// Mana gained by an Undead killer via Soul Toll when killing an enemy unit of `victim` kind.
pub const fn soul_toll_amount(victim: UnitKind) -> u32 {
    match victim {
        UnitKind::Villager
        | UnitKind::Scout
        | UnitKind::Wolf
        | UnitKind::Thrall
        | UnitKind::LanternShade
        | UnitKind::RisenCrewman => SOUL_TOLL_CIVILIAN,
        UnitKind::Archer | UnitKind::Skeleton | UnitKind::BoneSlinger => SOUL_TOLL_LIGHT,
        UnitKind::Knight
        | UnitKind::Mage
        | UnitKind::BatteringRam
        | UnitKind::Giant
        | UnitKind::Necromancer
        | UnitKind::BoneCatapult
        | UnitKind::SeaColossus => SOUL_TOLL_HEAVY,
    }
}

/// Flat HP healed when a Human kills a bandit.
pub const fn robber_kill_heal_amount() -> u32 {
    KILL_HEAL_LIGHT
}

/// Mana gained by an Undead killer via Soul Toll when killing a bandit.
pub const fn robber_soul_toll_amount() -> u32 {
    SOUL_TOLL_LIGHT
}

/// Flat HP healed when a Battering Ram destroys a structure of `class`.
pub const fn ram_structure_heal_amount(class: CombatTargetClass) -> u32 {
    match class {
        CombatTargetClass::Settlement => RAM_RAZE_SETTLEMENT_HEAL,
        CombatTargetClass::LightStructure => RAM_RAZE_LIGHT_HEAL,
        CombatTargetClass::UnitOrRobber => 0,
    }
}

/// Mana gained by an Undead killer when destroying a structure of `class`.
pub const fn structure_soul_toll_amount(class: CombatTargetClass) -> u32 {
    match class {
        CombatTargetClass::Settlement => SOUL_TOLL_SETTLEMENT,
        CombatTargetClass::LightStructure => SOUL_TOLL_LIGHT_STRUCT,
        CombatTargetClass::UnitOrRobber => 0,
    }
}

/// XP awarded to an individual veteran-capable unit for killing `victim`.
pub const fn kill_xp(victim: UnitKind) -> u32 {
    match victim {
        UnitKind::Villager
        | UnitKind::Scout
        | UnitKind::Wolf
        | UnitKind::Thrall
        | UnitKind::LanternShade
        | UnitKind::RisenCrewman => XP_KILL_CIVILIAN,
        UnitKind::Archer | UnitKind::Skeleton | UnitKind::BoneSlinger => XP_KILL_LIGHT,
        UnitKind::Knight
        | UnitKind::Mage
        | UnitKind::BatteringRam
        | UnitKind::Giant
        | UnitKind::Necromancer
        | UnitKind::BoneCatapult
        | UnitKind::SeaColossus => XP_KILL_HEAVY,
    }
}

/// Centralized deterministic base combat effectiveness matrix.
pub const fn combat_damage(attacker: UnitKind, target: CombatTargetClass) -> u32 {
    match (attacker, target) {
        (UnitKind::Villager | UnitKind::Scout | UnitKind::Mage | UnitKind::Thrall | UnitKind::LanternShade | UnitKind::Necromancer, _) => 0,
        // Human
        (UnitKind::Knight, CombatTargetClass::UnitOrRobber) => 2,
        (UnitKind::Knight, CombatTargetClass::LightStructure) => 2,
        (UnitKind::Knight, CombatTargetClass::Settlement) => 1,
        (UnitKind::Archer, CombatTargetClass::UnitOrRobber) => 2,
        (UnitKind::Archer, CombatTargetClass::LightStructure) => 1,
        (UnitKind::Archer, CombatTargetClass::Settlement) => 1,
        (UnitKind::BatteringRam, CombatTargetClass::UnitOrRobber) => 1,
        (UnitKind::BatteringRam, CombatTargetClass::LightStructure) => 3,
        (UnitKind::BatteringRam, CombatTargetClass::Settlement) => 3,
        (UnitKind::Wolf, CombatTargetClass::UnitOrRobber) => 1,
        (UnitKind::Wolf, CombatTargetClass::LightStructure) => 1,
        (UnitKind::Wolf, CombatTargetClass::Settlement) => 0,
        (UnitKind::Giant, CombatTargetClass::UnitOrRobber) => 2,
        (UnitKind::Giant, CombatTargetClass::LightStructure) => 3,
        (UnitKind::Giant, CombatTargetClass::Settlement) => 2,
        // Undead (Salt-Bound) — Skeletons are 1 HP / 1 dmg herded horde; Bone Slingers are range-2 fire support.
        (UnitKind::Skeleton, CombatTargetClass::UnitOrRobber) => 1,
        (UnitKind::Skeleton, CombatTargetClass::LightStructure) => 1,
        (UnitKind::Skeleton, CombatTargetClass::Settlement) => 1,
        (UnitKind::BoneSlinger, CombatTargetClass::UnitOrRobber) => 2,
        (UnitKind::BoneSlinger, CombatTargetClass::LightStructure) => 1,
        (UnitKind::BoneSlinger, CombatTargetClass::Settlement) => 1,
        (UnitKind::BoneCatapult, CombatTargetClass::UnitOrRobber) => 1,
        (UnitKind::BoneCatapult, CombatTargetClass::LightStructure) => 3,
        (UnitKind::BoneCatapult, CombatTargetClass::Settlement) => 3,
        (UnitKind::RisenCrewman, CombatTargetClass::UnitOrRobber) => 1,
        (UnitKind::RisenCrewman, CombatTargetClass::LightStructure) => 1,
        (UnitKind::RisenCrewman, CombatTargetClass::Settlement) => 0,
        (UnitKind::SeaColossus, CombatTargetClass::UnitOrRobber) => 3,
        (UnitKind::SeaColossus, CombatTargetClass::LightStructure) => 3,
        (UnitKind::SeaColossus, CombatTargetClass::Settlement) => 2,
    }
}

/// Bonus attack damage granted by a unit's veterancy level (`1..=3`).
pub const fn unit_level_damage_bonus(kind: UnitKind, level: u8, target: CombatTargetClass) -> u32 {
    match (kind, level, target) {
        (UnitKind::Knight | UnitKind::Skeleton, 2..=u8::MAX, _) => 1,
        (UnitKind::Archer | UnitKind::BoneSlinger, 2, _) => 1,
        (UnitKind::Archer | UnitKind::BoneSlinger, 3..=u8::MAX, _) => 2,
        (
            UnitKind::BatteringRam | UnitKind::BoneCatapult,
            2..=u8::MAX,
            CombatTargetClass::LightStructure | CombatTargetClass::Settlement,
        ) => 1,
        _ => 0,
    }
}

/// Bonus max HP granted by a unit's veterancy level (`1..=3`).
pub const fn unit_level_hp_bonus(kind: UnitKind, level: u8) -> u32 {
    match (kind, level) {
        (
            UnitKind::Knight
            | UnitKind::Archer
            | UnitKind::BatteringRam
            | UnitKind::Skeleton
            | UnitKind::BoneSlinger
            | UnitKind::BoneCatapult,
            3..=u8::MAX,
        ) => 1,
        _ => 0,
    }
}

/// Bonus base movement AP granted by a unit's veterancy level (`1..=3`).
pub const fn unit_level_ap_bonus(kind: UnitKind, level: u8) -> u32 {
    match (kind, level) {
        (UnitKind::Knight | UnitKind::BatteringRam | UnitKind::Skeleton | UnitKind::BoneCatapult, 3..=u8::MAX) => 1,
        _ => 0,
    }
}

/// Final Stand defensive fortification bonuses on a player's last corner building.
pub const FINAL_SETTLEMENT_BONUS_HP: u32 = 2;
pub const FINAL_SETTLEMENT_DAMAGE_REDUCTION: u32 = 0;

/// Combat damage penalty applied to non-zero attacks while the unit's spawner is unsupplied.
pub const UNSUPPLIED_DAMAGE_PENALTY: u32 = 1;
/// Minimum effective damage dealt by any non-zero attack after penalties or reductions.
pub const MIN_EFFECTIVE_DAMAGE: u32 = 1;

/// Effective raw attack damage for `attacker` at `level` against `target`,
/// accounting for veterancy bonus and unsupplied penalty (`-1`, minimum `1`
/// when base damage is non-zero).
pub const fn effective_attack_damage(
    attacker: UnitKind,
    level: u8,
    target: CombatTargetClass,
    unsupplied: bool,
) -> u32 {
    let base = combat_damage(attacker, target);
    if base == 0 {
        return 0;
    }
    let total = base + unit_level_damage_bonus(attacker, level, target);
    if unsupplied {
        let reduced = total.saturating_sub(UNSUPPLIED_DAMAGE_PENALTY);
        if reduced < MIN_EFFECTIVE_DAMAGE { MIN_EFFECTIVE_DAMAGE } else { reduced }
    } else {
        total
    }
}

/// Applies Final Stand incoming damage reduction (currently `0`, clamped to minimum `1`
/// when `raw_damage > 0`). Returns `(effective_damage, reduction_applied)`.
pub const fn apply_final_stand_reduction(raw_damage: u32) -> (u32, u32) {
    if raw_damage == 0 || FINAL_SETTLEMENT_DAMAGE_REDUCTION == 0 {
        (raw_damage, 0)
    } else {
        let reduced = raw_damage.saturating_sub(FINAL_SETTLEMENT_DAMAGE_REDUCTION);
        let effective = if reduced < MIN_EFFECTIVE_DAMAGE { MIN_EFFECTIVE_DAMAGE } else { reduced };
        (effective, raw_damage - effective)
    }
}

/// HP restored when a villager spends their turn repairing an adjacent friendly structure.
pub const REPAIR_AMOUNT: u32 = 1;
/// Full rounds a knight's blockade holds after it starts packing up.
pub const BLOCKADE_LIFT_ROUNDS: u32 = 2;
