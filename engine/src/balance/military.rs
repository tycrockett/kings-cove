//! Military, unit stats, recruitment, and combat parameters (Lane 3A owned).

use crate::{
    balance::{res, res_mana},
    contracts::CombatTargetClass,
    game::{BuildingKind, TileBuildingKind, UnitKind},
    types::Resources,
};

// Direct recruitment costs (GAME_DESIGN.md §10.2).
pub const VILLAGER_RECRUIT_COST: Resources = res(0, 0, 4, 0);
pub const KNIGHT_RECRUIT_COST: Resources = res(0, 0, 4, 3);
pub const ARCHER_RECRUIT_COST: Resources = res(3, 0, 3, 0);
pub const MAGE_RECRUIT_COST: Resources = res_mana(0, 0, 4, 3, 2);
pub const RAM_RECRUIT_COST: Resources = res(5, 0, 0, 3);

// Local per-building unit recruitment capacities (centralized & configurable, GAME_DESIGN.md §5.1 / §10.3).
pub const TOWN_VILLAGER_CAPACITY: u32 = 2;
pub const CASTLE_VILLAGER_CAPACITY: u32 = 4;
pub const ARMORY_KNIGHT_CAPACITY: u32 = 3;
pub const ARCHERY_RANGE_ARCHER_CAPACITY: u32 = 3;
pub const ARCANUM_MAGE_CAPACITY: u32 = 2;
pub const SIEGEWORKS_RAM_CAPACITY: u32 = 2;

/// Local Villager recruitment capacity for a corner building (`0` for Outpost).
pub const fn settlement_recruit_capacity(kind: BuildingKind) -> u32 {
    match kind {
        BuildingKind::Outpost => 0,
        BuildingKind::Town => TOWN_VILLAGER_CAPACITY,
        BuildingKind::City => CASTLE_VILLAGER_CAPACITY,
    }
}

/// Local unit recruitment capacity for a special tile building (`0` for non-recruiting buildings).
pub const fn tile_building_recruit_capacity(kind: TileBuildingKind) -> u32 {
    match kind {
        TileBuildingKind::Armory => ARMORY_KNIGHT_CAPACITY,
        TileBuildingKind::ArcheryRange => ARCHERY_RANGE_ARCHER_CAPACITY,
        TileBuildingKind::Arcanum => ARCANUM_MAGE_CAPACITY,
        TileBuildingKind::Siegeworks => SIEGEWORKS_RAM_CAPACITY,
        TileBuildingKind::Market | TileBuildingKind::Tower => 0,
    }
}

/// Recruitment cost for directly recruited units (`None` for summoned creatures).
pub const fn unit_recruit_cost(kind: UnitKind) -> Option<Resources> {
    match kind {
        UnitKind::Villager => Some(VILLAGER_RECRUIT_COST),
        UnitKind::Knight => Some(KNIGHT_RECRUIT_COST),
        UnitKind::Archer => Some(ARCHER_RECRUIT_COST),
        UnitKind::Mage => Some(MAGE_RECRUIT_COST),
        UnitKind::BatteringRam => Some(RAM_RECRUIT_COST),
        UnitKind::Wolf | UnitKind::Giant => None,
    }
}

// Maximum number of friendly units allowed to stand on or pass through the same tile.
pub const MAX_UNITS_PER_TILE: usize = 3;

// Unit stats: hit points, action points per turn, and attack range (GAME_DESIGN.md §10.2).
pub const VILLAGER_HP: u32 = 2;
pub const VILLAGER_AP: u32 = 2;
pub const KNIGHT_HP: u32 = 4;
pub const KNIGHT_AP: u32 = 3;
pub const ARCHER_HP: u32 = 2;
pub const ARCHER_AP: u32 = KNIGHT_AP;
pub const ARCHER_ATTACK_RANGE: u32 = 2;
pub const MAGE_HP: u32 = 2;
pub const MAGE_AP: u32 = 3;
pub const RAM_HP: u32 = 5;
pub const RAM_AP: u32 = 2;
pub const WOLF_HP: u32 = 1;
pub const WOLF_AP: u32 = 4;
pub const GIANT_HP: u32 = 6;
pub const GIANT_AP: u32 = 2;

/// Centralized deterministic combat effectiveness matrix (GAME_DESIGN.md §5.2).
pub const fn combat_damage(attacker: UnitKind, target: CombatTargetClass) -> u32 {
    match (attacker, target) {
        (UnitKind::Villager, _) => 0,
        (UnitKind::Mage, _) => 0,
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
    }
}

/// Final Stand defensive fortification bonuses on a player's last corner building.
pub const FINAL_SETTLEMENT_BONUS_HP: u32 = 2;
pub const FINAL_SETTLEMENT_DAMAGE_REDUCTION: u32 = 1;

/// Combat damage penalty applied to non-zero attacks while Iron upkeep is unpaid.
pub const DEGRADED_DAMAGE_PENALTY: u32 = 1;
/// Minimum effective damage dealt by any non-zero attack after penalties or reductions.
pub const MIN_EFFECTIVE_DAMAGE: u32 = 1;

/// Effective raw attack damage for `attacker` against `target`, accounting for
/// Iron upkeep degradation (`-1`, minimum `1` when base damage is non-zero).
pub const fn effective_attack_damage(attacker: UnitKind, target: CombatTargetClass, degraded: bool) -> u32 {
    let base = combat_damage(attacker, target);
    if base == 0 {
        0
    } else if degraded {
        let reduced = base.saturating_sub(DEGRADED_DAMAGE_PENALTY);
        if reduced < MIN_EFFECTIVE_DAMAGE { MIN_EFFECTIVE_DAMAGE } else { reduced }
    } else {
        base
    }
}

/// Applies Final Stand incoming damage reduction (`-1`, clamped to minimum `1`
/// when `raw_damage > 0`). Returns `(effective_damage, reduction_applied)`.
pub const fn apply_final_stand_reduction(raw_damage: u32) -> (u32, u32) {
    if raw_damage == 0 {
        (0, 0)
    } else {
        let reduced = raw_damage.saturating_sub(FINAL_SETTLEMENT_DAMAGE_REDUCTION);
        let effective = if reduced < MIN_EFFECTIVE_DAMAGE { MIN_EFFECTIVE_DAMAGE } else { reduced };
        (effective, raw_damage - effective)
    }
}

/// Damage an active defense tower deals to each adjacent enemy unit and bandit at turn start.
pub const TOWER_DAMAGE: u32 = 1;
/// HP restored when a villager spends their turn repairing an adjacent friendly structure.
pub const REPAIR_AMOUNT: u32 = 1;
/// Full rounds a knight's blockade holds after it starts packing up.
pub const BLOCKADE_LIFT_ROUNDS: u32 = 2;
