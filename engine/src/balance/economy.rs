//! Economy balance parameters (Lane 2A owned; Mana upkeep wired for Phase 3).

use crate::{
    balance::{mana, res, res_mana},
    game::{TileBuildingKind, UnitKind},
    types::Resources,
};

pub const STARTING_RESOURCES: Resources = res(2, 2, 2, 1);
/// Number of Villagers each player begins the match with when setup completes (1 per starting Town).
pub const STARTING_VILLAGERS: usize = 1;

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

/// Fraction of non-structure open tiles converted to 0-resource Plains (`25%`).
pub const PLAINS_TILE_PCT: u32 = 25;
/// Minimum productive (non-plains) tiles preserved on any island (protects ExtraSmall maps).
pub const MIN_PRODUCTIVE_TILES: usize = 8;

/// Per-resource storage capacity for tradeable resources (`Wood`, `Stone`, `Food`, `Iron`):
/// `min(BASE + towns * TOWN + castles * CASTLE, MAX)`.
pub const BASE_STORAGE_CAPACITY: u32 = 8;
pub const TOWN_STORAGE_CAPACITY: u32 = 2;
pub const CASTLE_STORAGE_CAPACITY: u32 = 3;
pub const MAX_STORAGE_CAPACITY: u32 = 18;

/// Winter-only per-turn Human settlement upkeep (0 in Spring, Summer, and Autumn).
pub const WINTER_TOWN_UPKEEP: Resources = res(0, 0, 1, 0);
pub const WINTER_CASTLE_UPKEEP: Resources = res(1, 0, 1, 0);
/// Summer-only per-turn Undead settlement shade upkeep (0 in Spring, Autumn, and Winter).
pub const SUMMER_BARROW_UPKEEP: Resources = res(0, 1, 0, 0);
pub const SUMMER_BONEKEEP_UPKEEP: Resources = res(0, 1, 0, 1);
/// Consecutive unfunded Winter turns before a cold Town/Castle loses HP (clamped to min 1 HP).
pub const SETTLEMENT_WINTER_UNFUNDED_GRACE_TURNS: u32 = 1;
/// HP decay applied per turn to a cold Town/Castle past the grace turn (never destroys below 1 HP).
pub const SETTLEMENT_WINTER_DECAY_DAMAGE: u32 = 1;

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
/// Damage applied per turn to an unfunded summoned Risen Crewman / Wraith (Mana deficit).
pub const UNDEAD_LIGHT_SUMMON_COLLAPSE_DAMAGE: u32 = 1;
/// Damage applied per turn to an unfunded summoned Sea-Colossus (Mana deficit).
pub const SEA_COLOSSUS_MANA_COLLAPSE_DAMAGE: u32 = 2;

/// Damage applied per turn to an Unbound Undead minion outside Necromancer tether.
pub const UNBOUND_DECAY_DAMAGE: u32 = 1;
/// HP regenerated at turn start by Undead minions on friendly Drowned Ground (outside Summer).
pub const DROWNED_GROUND_HEAL: u32 = 1;
/// HP regenerated at turn start by a Necromancer standing on or adjacent to an active friendly Rune-Vault.
pub const RUNE_VAULT_NECRO_HEAL: u32 = 1;
/// Per-turn upkeep for each living Necromancer (covers its auto-spawned skeletal horde).
pub const NECROMANCER_UPKEEP: Resources = res_mana(0, 0, 0, 1, 1);

/// Undead Tollhouse Tide-Offering conversion: spend `TIDE_OFFERING_FOOD_COST` Food
/// once per turn to gain `TIDE_OFFERING_MANA_GAIN` Mana.
pub const TIDE_OFFERING_FOOD_COST: u32 = 3;
pub const TIDE_OFFERING_MANA_GAIN: u32 = 1;

/// Recurring per-turn upkeep for a unit (spell summons cost Mana; Necromancers cost Iron + Mana;
/// spawner-backed & Necromancer-raised units have 0 individual upkeep).
pub const fn unit_upkeep(kind: UnitKind) -> Resources {
    match kind {
        UnitKind::Villager
        | UnitKind::Scout
        | UnitKind::Knight
        | UnitKind::Archer
        | UnitKind::Mage
        | UnitKind::BatteringRam
        | UnitKind::Thrall
        | UnitKind::LanternShade
        | UnitKind::Skeleton
        | UnitKind::BoneCatapult => Resources::ZERO,
        UnitKind::Necromancer => NECROMANCER_UPKEEP,
        UnitKind::Wolf | UnitKind::RisenCrewman | UnitKind::Wraith => mana(1),
        UnitKind::Giant | UnitKind::SeaColossus => mana(2),
    }
}

/// Recurring per-turn upkeep for a special tile building (covers the units it spawns and maintains).
pub const fn tile_building_upkeep(kind: TileBuildingKind) -> Resources {
    match kind {
        // Human
        TileBuildingKind::Market => Resources::ZERO,
        TileBuildingKind::Armory => res(0, 0, 2, 2),
        TileBuildingKind::ArcheryRange => res(2, 0, 2, 0),
        TileBuildingKind::Arcanum => res(0, 0, 2, 0),
        TileBuildingKind::Siegeworks => res(3, 0, 0, 1),
        // Undead (Salt-Bound) — 0 Food upkeep; Necromancers carry their own Iron + Mana upkeep.
        TileBuildingKind::Tollhouse => Resources::ZERO,
        TileBuildingKind::RuneVault => res(0, 1, 0, 0),
        TileBuildingKind::SaltCrypt => res(0, 1, 0, 1),
        TileBuildingKind::WreckYard => res(2, 0, 0, 2),
    }
}
