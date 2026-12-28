//! The game as a deterministic state machine: [`Game::apply`] validates an
//! [`Action`] from a player and executes it, drawing any randomness from the
//! [`Rng`] its caller (the server) owns.

mod commerce;
mod economy;
mod exploration;
mod magic;
mod military;
mod seasons;
mod territory;

pub use commerce::suggest_offer;
pub use seasons::{ActiveSeasonalEvent, Season, SeasonState, SeasonalEvent, SeasonalModifiers, StarvationWarning};

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    balance::{self, Settings, WinCondition},
    board::Board,
    contracts::{
        CombatTargetClass, InactiveReason, RecruitOrigin, RecruitSource, RecurringSkipReason, UnitDeficit,
        VictoryReason,
    },
    rng::Rng,
    types::{
        EdgeId, Faction, PlayerColor, PlayerId, RecurringTradeId, Resource, Resources, RobberId, TeamId, TileId,
        UnitId, VertexId,
    },
};

/// Current serialization schema version for persisted matches.
pub const GAME_SCHEMA_VERSION: u32 = 3;

const fn default_schema_version() -> u32 {
    1
}

const fn classic_bank_rate() -> u32 {
    balance::BANK_TRADE_RATE
}

/// One corner building, upgraded in place: Outpost → Town → City (Castle).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildingKind {
    /// Produces 1 per adjacent tile, no special building influence.
    Outpost,
    /// Produces 2 per adjacent tile, 3-tile local influence, recruits Villagers.
    Town,
    /// Produces 3 per adjacent tile, 6-tile local influence, increases Mana capacity.
    City,
}

impl BuildingKind {
    pub fn yield_per_tile(self) -> u32 {
        match self {
            BuildingKind::Outpost => balance::OUTPOST_YIELD,
            BuildingKind::Town => balance::TOWN_YIELD,
            BuildingKind::City => balance::CITY_YIELD,
        }
    }

    pub fn max_hp(self) -> u32 {
        match self {
            BuildingKind::Outpost => balance::OUTPOST_HP,
            BuildingKind::Town => balance::TOWN_HP,
            BuildingKind::City => balance::CITY_HP,
        }
    }

    pub fn upgrade(self) -> Option<(BuildingKind, Resources)> {
        match self {
            BuildingKind::Outpost => Some((BuildingKind::Town, balance::TOWN_UPGRADE_COST)),
            BuildingKind::Town => Some((BuildingKind::City, balance::CITY_UPGRADE_COST)),
            BuildingKind::City => None,
        }
    }

    pub fn is_settlement(self) -> bool {
        matches!(self, BuildingKind::Town | BuildingKind::City)
    }

    pub fn name(self) -> &'static str {
        self.name_for(Faction::Human)
    }

    pub const fn name_for(self, faction: Faction) -> &'static str {
        match (faction, self) {
            (Faction::Human, BuildingKind::Outpost) => "outpost",
            (Faction::Human, BuildingKind::Town) => "town",
            (Faction::Human, BuildingKind::City) => "castle",
            (Faction::Undead, BuildingKind::Outpost) => "cairn",
            (Faction::Undead, BuildingKind::Town) => "barrow",
            (Faction::Undead, BuildingKind::City) => "bonekeep",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    pub owner: PlayerId,
    pub kind: BuildingKind,
    pub hp: u32,
    /// End-of-turn spawn recovery ticks remaining before this settlement can spawn a Villager.
    #[serde(default)]
    pub spawn_cooldown: u8,
    /// True once this building has received its one-time Final Stand HP fortification.
    #[serde(default)]
    pub final_stand_granted: bool,
    /// True during Winter when this Town/Castle failed to pay its Winter upkeep (pauses Villager spawning).
    #[serde(default)]
    pub cold: bool,
    /// Consecutive Winter turns this Town/Castle has been unfunded (resets to `0` when funded or when Winter ends).
    #[serde(default)]
    pub winter_unfunded_turns: u32,
}

impl Building {
    pub fn new(owner: PlayerId, kind: BuildingKind) -> Building {
        Building {
            owner,
            kind,
            hp: kind.max_hp(),
            spawn_cooldown: 0,
            final_stand_granted: false,
            cold: false,
            winter_unfunded_turns: 0,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Road {
    pub owner: PlayerId,
    pub hp: u32,
}

/// A special building constructed on a locally influenced productive tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileBuildingKind {
    // Human (Free Coves)
    /// Town-tier: grants 2:1 bank exchange for underlying tile resource & unlocks recurring trades.
    Market,
    /// Town-tier: auto-spawns Knights.
    Armory,
    /// Town-tier: auto-spawns Archers.
    ArcheryRange,
    /// Castle-tier: generates +1 Mana/turn while active and auto-spawns Mages.
    Arcanum,
    /// Castle-tier: auto-spawns Battering Rams.
    Siegeworks,
    // Undead (The Salt-Bound)
    /// Barrow-tier: grants 2:1 bank exchange, recurring trades, and once-per-turn Tide-Offering (3 Food -> 1 Mana).
    Tollhouse,
    /// Barrow-tier: generates +2 Mana/turn while active and auto-spawns Necromancers (cap 2).
    RuneVault,
    /// Barrow-tier: auto-spawns Bone Slingers (range-2 undead ranged support).
    SaltCrypt,
    /// Bonekeep-tier: auto-spawns Bone Catapults (range-2 siege).
    WreckYard,
}

impl TileBuildingKind {
    pub const HUMAN: [TileBuildingKind; 5] = [
        TileBuildingKind::Market,
        TileBuildingKind::Armory,
        TileBuildingKind::ArcheryRange,
        TileBuildingKind::Arcanum,
        TileBuildingKind::Siegeworks,
    ];

    pub const UNDEAD: [TileBuildingKind; 4] = [
        TileBuildingKind::Tollhouse,
        TileBuildingKind::RuneVault,
        TileBuildingKind::SaltCrypt,
        TileBuildingKind::WreckYard,
    ];

    pub const ALL: [TileBuildingKind; 9] = [
        TileBuildingKind::Market,
        TileBuildingKind::Armory,
        TileBuildingKind::ArcheryRange,
        TileBuildingKind::Arcanum,
        TileBuildingKind::Siegeworks,
        TileBuildingKind::Tollhouse,
        TileBuildingKind::RuneVault,
        TileBuildingKind::SaltCrypt,
        TileBuildingKind::WreckYard,
    ];

    pub const fn for_faction(faction: Faction) -> &'static [TileBuildingKind] {
        match faction {
            Faction::Human => &Self::HUMAN,
            Faction::Undead => &Self::UNDEAD,
        }
    }

    pub const fn faction(self) -> Faction {
        match self {
            TileBuildingKind::Market
            | TileBuildingKind::Armory
            | TileBuildingKind::ArcheryRange
            | TileBuildingKind::Arcanum
            | TileBuildingKind::Siegeworks => Faction::Human,
            TileBuildingKind::Tollhouse
            | TileBuildingKind::RuneVault
            | TileBuildingKind::SaltCrypt
            | TileBuildingKind::WreckYard => Faction::Undead,
        }
    }

    pub const fn is_market_like(self) -> bool {
        matches!(self, TileBuildingKind::Market | TileBuildingKind::Tollhouse)
    }

    pub const fn is_arcanum_like(self) -> bool {
        matches!(self, TileBuildingKind::Arcanum | TileBuildingKind::RuneVault)
    }

    pub fn cost(self) -> Resources {
        match self {
            TileBuildingKind::Market => balance::MARKET_COST,
            TileBuildingKind::Armory => balance::ARMORY_COST,
            TileBuildingKind::ArcheryRange => balance::ARCHERY_RANGE_COST,
            TileBuildingKind::Arcanum => balance::ARCANUM_COST,
            TileBuildingKind::Siegeworks => balance::SIEGEWORKS_COST,
            TileBuildingKind::Tollhouse => balance::TOLLHOUSE_COST,
            TileBuildingKind::RuneVault => balance::RUNE_VAULT_COST,
            TileBuildingKind::SaltCrypt => balance::SALT_CRYPT_COST,
            TileBuildingKind::WreckYard => balance::WRECK_YARD_COST,
        }
    }

    pub fn max_hp(self) -> u32 {
        balance::TILE_BUILDING_HP
    }

    pub fn required_tier(self) -> BuildingKind {
        match self {
            TileBuildingKind::Market
            | TileBuildingKind::Armory
            | TileBuildingKind::ArcheryRange
            | TileBuildingKind::Tollhouse
            | TileBuildingKind::RuneVault
            | TileBuildingKind::SaltCrypt => BuildingKind::Town,
            TileBuildingKind::Arcanum | TileBuildingKind::Siegeworks | TileBuildingKind::WreckYard => {
                BuildingKind::City
            }
        }
    }

    /// Unit directly recruited by this special building, if any.
    pub fn recruits(self) -> Option<UnitKind> {
        match self {
            TileBuildingKind::Armory => Some(UnitKind::Knight),
            TileBuildingKind::ArcheryRange => Some(UnitKind::Archer),
            TileBuildingKind::Arcanum => Some(UnitKind::Mage),
            TileBuildingKind::Siegeworks => Some(UnitKind::BatteringRam),
            TileBuildingKind::RuneVault => Some(UnitKind::Necromancer),
            TileBuildingKind::SaltCrypt => Some(UnitKind::BoneSlinger),
            TileBuildingKind::WreckYard => Some(UnitKind::BoneCatapult),
            TileBuildingKind::Market | TileBuildingKind::Tollhouse => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TileBuildingKind::Market => "market",
            TileBuildingKind::Armory => "armory",
            TileBuildingKind::ArcheryRange => "archery range",
            TileBuildingKind::Arcanum => "arcanum",
            TileBuildingKind::Siegeworks => "siegeworks",
            TileBuildingKind::Tollhouse => "tollhouse",
            TileBuildingKind::RuneVault => "rune-vault",
            TileBuildingKind::SaltCrypt => "salt-crypt",
            TileBuildingKind::WreckYard => "wreck-yard",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileBuilding {
    pub owner: PlayerId,
    pub kind: TileBuildingKind,
    pub hp: u32,
    /// `None` when active; `Some(reason)` when temporarily inactive.
    #[serde(default)]
    pub inactive: Option<InactiveReason>,
    /// End-of-turn spawn recovery ticks remaining before this spawner can produce a unit.
    #[serde(default)]
    pub spawn_cooldown: u8,
    /// True when the owner queued this paused spawner to resume on their next turn-start upkeep.
    #[serde(default)]
    pub resume_pending: bool,
    /// Consecutive turns this building has been unfunded (reset to `0` when funded).
    #[serde(default)]
    pub unfunded_turns: u32,
}

impl TileBuilding {
    pub fn new(owner: PlayerId, kind: TileBuildingKind) -> TileBuilding {
        TileBuilding {
            owner,
            kind,
            hp: kind.max_hp(),
            inactive: None,
            spawn_cooldown: 0,
            resume_pending: false,
            unfunded_turns: 0,
        }
    }
}

/// Every kind of unit that can stand on a hex tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    // Human (Free Coves)
    /// Independent civilian unit: explores, holds structures, repairs.
    Villager,
    /// Fast exploration unit found via items: 0 upkeep, 4 AP, cannot attack.
    Scout,
    /// Frontline combatant and tile blockader (auto-spawned from Armory).
    Knight,
    /// Fast ranged skirmisher able to attack up to 2 tiles away (auto-spawned from Archery Range).
    Archer,
    /// Mobile arcane specialist with XP branches (auto-spawned from Arcanum).
    Mage,
    /// Heavy siege engine (auto-spawned from Siegeworks).
    BatteringRam,
    /// Fast summoned flanker (Summoner Lv 2).
    Wolf,
    /// Heavy summoned bruiser/siege creature (Summoner Lv 3).
    Giant,
    // Undead (The Salt-Bound)
    /// Undead civilian laborer: explores, holds structures, repairs.
    Thrall,
    /// Fast ethereal exploration light found via items: 0 upkeep, 4 AP, cannot attack.
    LanternShade,
    /// Herded undead swarm warrior raised by Necromancers (1 HP, 0 MP, 1 dmg; rides with Necromancers, wanders & bites when solo).
    Skeleton,
    /// Mobile horde commander & dark caster with XP spell branches (carries up to 6 Skeletons; auto-spawns 1/turn; Iron + Mana upkeep).
    Necromancer,
    /// Ranged siege engine able to bombard structures from 2 tiles away (auto-spawned from Wreck-Yard).
    BoneCatapult,
    /// Reanimated crewman summoned by Press-Gang.
    RisenCrewman,
    /// Range-2 undead bone-hurler auto-spawned from Salt-Crypts (2 HP, 2 AP, 2 unit / 1 struct dmg).
    #[serde(alias = "Wraith")]
    BoneSlinger,
    /// Towering bone sea-leviathan summoned by a Bone-Caller Lv 3 Necromancer.
    SeaColossus,
}

impl UnitKind {
    pub const fn faction(self) -> Faction {
        match self {
            UnitKind::Villager
            | UnitKind::Scout
            | UnitKind::Knight
            | UnitKind::Archer
            | UnitKind::Mage
            | UnitKind::BatteringRam
            | UnitKind::Wolf
            | UnitKind::Giant => Faction::Human,
            UnitKind::Thrall
            | UnitKind::LanternShade
            | UnitKind::Skeleton
            | UnitKind::Necromancer
            | UnitKind::BoneCatapult
            | UnitKind::RisenCrewman
            | UnitKind::BoneSlinger
            | UnitKind::SeaColossus => Faction::Undead,
        }
    }

    pub const fn is_undead(self) -> bool {
        matches!(self.faction(), Faction::Undead)
    }

    pub const fn civilian_for(faction: Faction) -> UnitKind {
        match faction {
            Faction::Human => UnitKind::Villager,
            Faction::Undead => UnitKind::Thrall,
        }
    }

    pub const fn scout_for(faction: Faction) -> UnitKind {
        match faction {
            Faction::Human => UnitKind::Scout,
            Faction::Undead => UnitKind::LanternShade,
        }
    }

    pub fn max_hp(self) -> u32 {
        match self {
            UnitKind::Villager => balance::VILLAGER_HP,
            UnitKind::Scout => balance::SCOUT_HP,
            UnitKind::Knight => balance::KNIGHT_HP,
            UnitKind::Archer => balance::ARCHER_HP,
            UnitKind::Mage => balance::MAGE_HP,
            UnitKind::BatteringRam => balance::RAM_HP,
            UnitKind::Wolf => balance::WOLF_HP,
            UnitKind::Giant => balance::GIANT_HP,
            UnitKind::Thrall => balance::THRALL_HP,
            UnitKind::LanternShade => balance::LANTERN_SHADE_HP,
            UnitKind::Skeleton => balance::SKELETON_HP,
            UnitKind::Necromancer => balance::NECROMANCER_HP,
            UnitKind::BoneCatapult => balance::BONE_CATAPULT_HP,
            UnitKind::RisenCrewman => balance::RISEN_CREWMAN_HP,
            UnitKind::BoneSlinger => balance::BONE_SLINGER_HP,
            UnitKind::SeaColossus => balance::SEA_COLOSSUS_HP,
        }
    }

    pub fn max_ap(self) -> u32 {
        match self {
            UnitKind::Villager => balance::VILLAGER_AP,
            UnitKind::Scout => balance::SCOUT_AP,
            UnitKind::Knight => balance::KNIGHT_AP,
            UnitKind::Archer => balance::ARCHER_AP,
            UnitKind::Mage => balance::MAGE_AP,
            UnitKind::BatteringRam => balance::RAM_AP,
            UnitKind::Wolf => balance::WOLF_AP,
            UnitKind::Giant => balance::GIANT_AP,
            UnitKind::Thrall => balance::THRALL_AP,
            UnitKind::LanternShade => balance::LANTERN_SHADE_AP,
            UnitKind::Skeleton => balance::SKELETON_AP,
            UnitKind::Necromancer => balance::NECROMANCER_AP,
            UnitKind::BoneCatapult => balance::BONE_CATAPULT_AP,
            UnitKind::RisenCrewman => balance::RISEN_CREWMAN_AP,
            UnitKind::BoneSlinger => balance::BONE_SLINGER_AP,
            UnitKind::SeaColossus => balance::SEA_COLOSSUS_AP,
        }
    }

    /// Maximum attack range in hex tiles (`0` for non-attacking units, `1` for melee, `2` for ranged).
    pub fn attack_range(self) -> u32 {
        match self {
            UnitKind::Villager
            | UnitKind::Scout
            | UnitKind::Mage
            | UnitKind::Thrall
            | UnitKind::LanternShade
            | UnitKind::Necromancer => 0,
            UnitKind::Archer => balance::ARCHER_ATTACK_RANGE,
            UnitKind::BoneSlinger => balance::BONE_SLINGER_ATTACK_RANGE,
            UnitKind::BoneCatapult => balance::BONE_CATAPULT_ATTACK_RANGE,
            UnitKind::Knight
            | UnitKind::BatteringRam
            | UnitKind::Wolf
            | UnitKind::Giant
            | UnitKind::Skeleton
            | UnitKind::RisenCrewman
            | UnitKind::SeaColossus => 1,
        }
    }

    /// True for Skeletons carried by a Necromancer (wandering feral when solo).
    pub const fn is_tethered_minion(self) -> bool {
        matches!(self, UnitKind::Skeleton)
    }

    pub fn is_summon(self) -> bool {
        matches!(self, UnitKind::Wolf | UnitKind::Giant | UnitKind::RisenCrewman | UnitKind::SeaColossus)
    }

    /// True for arcane casters with branch specializations (`Mage`, `Necromancer`).
    pub fn is_caster(self) -> bool {
        matches!(self, UnitKind::Mage | UnitKind::Necromancer)
    }

    /// True for combat and arcane military units (distinct from civilians and scouts).
    pub fn is_military(self) -> bool {
        !matches!(self, UnitKind::Villager | UnitKind::Scout | UnitKind::Thrall | UnitKind::LanternShade)
    }

    /// True for unit types that accrue per-unit veterancy XP and levels (`Lv 1..=3`).
    pub fn can_level_up(self) -> bool {
        matches!(
            self,
            UnitKind::Knight
                | UnitKind::Archer
                | UnitKind::BatteringRam
                | UnitKind::Mage
                | UnitKind::Skeleton
                | UnitKind::BoneSlinger
                | UnitKind::BoneCatapult
                | UnitKind::Necromancer
        )
    }

    pub fn can_collect_items(self) -> bool {
        !self.is_summon()
    }

    pub fn can_blockade(self) -> bool {
        matches!(self, UnitKind::Knight)
    }

    pub fn can_repair(self) -> bool {
        matches!(self, UnitKind::Villager | UnitKind::Thrall)
    }

    pub fn base_damage(self, target: CombatTargetClass) -> u32 {
        balance::combat_damage(self, target)
    }

    pub fn unit_damage(self) -> u32 {
        self.base_damage(CombatTargetClass::UnitOrRobber)
    }

    pub fn building_damage(self, kind: BuildingKind) -> u32 {
        let class = if kind.is_settlement() { CombatTargetClass::Settlement } else { CombatTargetClass::LightStructure };
        self.base_damage(class)
    }

    pub fn road_damage(self) -> u32 {
        self.base_damage(CombatTargetClass::LightStructure)
    }

    pub fn tile_building_damage(self) -> u32 {
        self.base_damage(CombatTargetClass::LightStructure)
    }

    pub fn name(self) -> &'static str {
        match self {
            UnitKind::Villager => "villager",
            UnitKind::Scout => "scout",
            UnitKind::Knight => "knight",
            UnitKind::Archer => "archer",
            UnitKind::Mage => "mage",
            UnitKind::BatteringRam => "battering ram",
            UnitKind::Wolf => "wolf",
            UnitKind::Giant => "giant",
            UnitKind::Thrall => "thrall",
            UnitKind::LanternShade => "lantern-shade",
            UnitKind::Skeleton => "skeleton",
            UnitKind::Necromancer => "necromancer",
            UnitKind::BoneCatapult => "bone catapult",
            UnitKind::RisenCrewman => "risen crewman",
            UnitKind::BoneSlinger => "bone slinger",
            UnitKind::SeaColossus => "sea-colossus",
        }
    }
}

/// Specialization chosen when a Mage or Necromancer upgrades from Lv 1 to Lv 2.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MageBranch {
    // Human Mage branches
    Warden,
    Battlemage,
    Summoner,
    // Undead Necromancer branches
    GraveKeeper,
    HexWeaver,
    BoneCaller,
}

impl MageBranch {
    pub const HUMAN: [MageBranch; 3] = [MageBranch::Warden, MageBranch::Battlemage, MageBranch::Summoner];
    pub const UNDEAD: [MageBranch; 3] = [MageBranch::GraveKeeper, MageBranch::HexWeaver, MageBranch::BoneCaller];
    pub const ALL: [MageBranch; 6] = [
        MageBranch::Warden,
        MageBranch::Battlemage,
        MageBranch::Summoner,
        MageBranch::GraveKeeper,
        MageBranch::HexWeaver,
        MageBranch::BoneCaller,
    ];

    pub const fn for_faction(faction: Faction) -> &'static [MageBranch] {
        match faction {
            Faction::Human => &Self::HUMAN,
            Faction::Undead => &Self::UNDEAD,
        }
    }

    pub const fn faction(self) -> Faction {
        match self {
            MageBranch::Warden | MageBranch::Battlemage | MageBranch::Summoner => Faction::Human,
            MageBranch::GraveKeeper | MageBranch::HexWeaver | MageBranch::BoneCaller => Faction::Undead,
        }
    }

    pub fn lv2_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Mend,
            MageBranch::Battlemage => Spell::Bolt,
            MageBranch::Summoner => Spell::SummonWolf,
            MageBranch::GraveKeeper => Spell::KnitBone,
            MageBranch::HexWeaver => Spell::Siphon,
            MageBranch::BoneCaller => Spell::RaiseDead,
        }
    }

    pub fn lv3_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Ward,
            MageBranch::Battlemage => Spell::Shatter,
            MageBranch::Summoner => Spell::SummonGiant,
            MageBranch::GraveKeeper => Spell::FogShroud,
            MageBranch::HexWeaver => Spell::RuinTide,
            MageBranch::BoneCaller => Spell::RaiseSeaColossus,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MageBranch::Warden => "Warden",
            MageBranch::Battlemage => "Battlemage",
            MageBranch::Summoner => "Summoner",
            MageBranch::GraveKeeper => "Grave-Keeper",
            MageBranch::HexWeaver => "Hex-Weaver",
            MageBranch::BoneCaller => "Bone-Caller",
        }
    }
}

/// Spells: Global spells and Mage/Necromancer spells all draw from the player's shared Mana pool.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Spell {
    // Human Global spells
    Windfall,
    Luck,
    Lure,
    // Undead Global spells
    TideReap,
    SeaMist,
    PressGang,
    // Human Mage base spells (Lv 1)
    Frost,
    /// Single-tile protective ward (Lv 1 Human Mage): deals `WARD_DAMAGE` to enemy units & bandits on that tile.
    HexWard,
    Bounty,
    // Human Warden branch (Lv 2 / Lv 3)
    Mend,
    Ward,
    // Human Battlemage branch (Lv 2 / Lv 3)
    Bolt,
    Shatter,
    // Human Summoner branch (Lv 2 / Lv 3)
    SummonWolf,
    SummonGiant,
    // Undead Necromancer base spells (Lv 1)
    /// Single-tile necrotic hex ward (Lv 1 Undead Necromancer): deals `WARD_DAMAGE` to enemy units & bandits on or entering that tile.
    #[serde(alias = "mire_curse")]
    GraveHex,
    // Undead Grave-Keeper branch (Lv 2 / Lv 3)
    KnitBone,
    FogShroud,
    // Undead Hex-Weaver branch (Lv 2 / Lv 3)
    Siphon,
    RuinTide,
    // Undead Bone-Caller branch (Lv 2 / Lv 3)
    #[serde(alias = "CallWraith")]
    RaiseDead,
    RaiseSeaColossus,
}

impl Spell {
    pub const GLOBAL: [Spell; 3] = [Spell::Windfall, Spell::Luck, Spell::Lure];
    pub const GLOBAL_UNDEAD: [Spell; 3] = [Spell::TideReap, Spell::SeaMist, Spell::PressGang];

    pub const fn global_for(faction: Faction) -> &'static [Spell] {
        match faction {
            Faction::Human => &Self::GLOBAL,
            Faction::Undead => &Self::GLOBAL_UNDEAD,
        }
    }

    pub const MAGE: [Spell; 16] = [
        Spell::Frost,
        Spell::HexWard,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
        Spell::GraveHex,
        Spell::KnitBone,
        Spell::FogShroud,
        Spell::Siphon,
        Spell::RuinTide,
        Spell::RaiseDead,
        Spell::RaiseSeaColossus,
    ];

    pub const ALL: [Spell; 22] = [
        Spell::Windfall,
        Spell::Luck,
        Spell::Lure,
        Spell::TideReap,
        Spell::SeaMist,
        Spell::PressGang,
        Spell::Frost,
        Spell::HexWard,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
        Spell::GraveHex,
        Spell::KnitBone,
        Spell::FogShroud,
        Spell::Siphon,
        Spell::RuinTide,
        Spell::RaiseDead,
        Spell::RaiseSeaColossus,
    ];

    pub const fn faction(self) -> Faction {
        match self {
            Spell::Windfall
            | Spell::Luck
            | Spell::Lure
            | Spell::Frost
            | Spell::HexWard
            | Spell::Bounty
            | Spell::Mend
            | Spell::Ward
            | Spell::Bolt
            | Spell::Shatter
            | Spell::SummonWolf
            | Spell::SummonGiant => Faction::Human,
            Spell::TideReap
            | Spell::SeaMist
            | Spell::PressGang
            | Spell::GraveHex
            | Spell::KnitBone
            | Spell::FogShroud
            | Spell::Siphon
            | Spell::RuinTide
            | Spell::RaiseDead
            | Spell::RaiseSeaColossus => Faction::Undead,
        }
    }

    pub fn is_global(self) -> bool {
        matches!(
            self,
            Spell::Windfall | Spell::Luck | Spell::Lure | Spell::TideReap | Spell::SeaMist | Spell::PressGang
        )
    }

    pub fn is_mage(self) -> bool {
        !self.is_global()
    }

    pub fn is_ward(self) -> bool {
        matches!(self, Spell::HexWard | Spell::GraveHex | Spell::Ward | Spell::FogShroud)
    }

    /// True for area-of-effect 7-tile wards (`Ward`, `FogShroud`); false for single-tile wards (`HexWard`, `GraveHex`).
    pub fn is_area_ward(self) -> bool {
        matches!(self, Spell::Ward | Spell::FogShroud)
    }

    pub fn mana_cost(self) -> u32 {
        balance::spell_mana_cost(self)
    }

    pub fn cost(self) -> Resources {
        balance::mana(self.mana_cost())
    }

    /// Tiles a Global spell targets.
    pub fn targets(self) -> usize {
        match self {
            Spell::Windfall | Spell::TideReap => 0,
            Spell::Luck | Spell::SeaMist | Spell::PressGang => 1,
            Spell::Lure => 2,
            _ => 1,
        }
    }

    pub fn stops(self) -> bool {
        matches!(self, Spell::Frost | Spell::SeaMist)
    }

    pub fn doubles(self) -> bool {
        self == Spell::Bounty
    }

    pub fn duration_rounds(self) -> Option<u32> {
        match self {
            Spell::Frost | Spell::SeaMist => Some(balance::FROST_ROUNDS),
            Spell::Bounty => Some(balance::BOUNTY_ROUNDS),
            Spell::Ward | Spell::HexWard | Spell::GraveHex | Spell::FogShroud => Some(balance::WARD_ROUNDS),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Spell::Windfall => "Windfall",
            Spell::Luck => "Luck",
            Spell::Lure => "Lure",
            Spell::TideReap => "Tide-Reap",
            Spell::SeaMist => "Sea-Mist",
            Spell::PressGang => "Press-Gang",
            Spell::Frost => "Frost",
            Spell::HexWard => "Hex Ward",
            Spell::Bounty => "Bounty",
            Spell::Mend => "Mend",
            Spell::Ward => "Ward",
            Spell::Bolt => "Bolt",
            Spell::Shatter => "Shatter",
            Spell::SummonWolf => "Summon Wolf",
            Spell::SummonGiant => "Summon Giant",
            Spell::GraveHex => "Grave Hex",
            Spell::KnitBone => "Knit Bone",
            Spell::FogShroud => "Fog-Shroud",
            Spell::Siphon => "Siphon",
            Spell::RuinTide => "Ruin-Tide",
            Spell::RaiseDead => "Raise Dead",
            Spell::RaiseSeaColossus => "Sea-Colossus",
        }
    }
}

/// A lasting enchantment on a tile (Frost, Bounty, or Ward).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enchantment {
    pub tile: TileId,
    pub spell: Spell,
    pub caster: PlayerId,
    pub last_round: u32,
}

impl Enchantment {
    pub fn touches(&self, tile: TileId) -> bool {
        self.tile == tile
    }
}

/// Capturable neutral structures on barren tiles.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    Shrine,
    Mine,
    LumberMill,
}

impl StructureKind {
    pub const ALL: [StructureKind; 3] = [StructureKind::Shrine, StructureKind::Mine, StructureKind::LumberMill];

    pub fn name(self) -> &'static str {
        match self {
            StructureKind::Shrine => "shrine",
            StructureKind::Mine => "mine",
            StructureKind::LumberMill => "lumber mill",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    pub kind: StructureKind,
    pub tile: TileId,
    /// Player who captured and owns this structure (keeps producing after units leave
    /// until another player captures it, a bandit seizes it, or the owner is eliminated).
    #[serde(default)]
    pub owner: Option<PlayerId>,
    /// Player whose unit ended their turn here to complete a 1-turn capture at their next turn start.
    #[serde(default)]
    pub capturing: Option<PlayerId>,
}

impl Structure {
    pub const fn new(kind: StructureKind, tile: TileId) -> Structure {
        Structure { kind, tile, owner: None, capturing: None }
    }
}

/// Exploration items appearing on the island.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ItemKind {
    IronOre,
    Supplies,
    ManaCrystal,
    Scroll,
    Recruit,
    Trap,
    Hoard,
}

impl ItemKind {
    pub const ALL: [ItemKind; 7] = [
        ItemKind::IronOre,
        ItemKind::Supplies,
        ItemKind::ManaCrystal,
        ItemKind::Scroll,
        ItemKind::Recruit,
        ItemKind::Trap,
        ItemKind::Hoard,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ItemKind::IronOre => "iron ore",
            ItemKind::Supplies => "supplies",
            ItemKind::ManaCrystal => "mana crystal",
            ItemKind::Scroll => "spell scroll",
            ItemKind::Recruit => "recruit",
            ItemKind::Trap => "trap",
            ItemKind::Hoard => "bandit's hoard",
        }
    }
}

/// A pile of battlefield remains dropped where a combat unit died.
/// Nearby Undead Necromancers consume it at end of turn to raise a bonus Skeleton;
/// living units stepping onto the tile clear it. If left uncleared past `last_round`,
/// it rots into a temporary [`DiseasedTile`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonePile {
    pub tile: TileId,
    pub last_round: u32,
}

/// A tile temporarily diseased by unburied Fallen Bones: living (Human) units starting
/// their turn on this tile lose [`balance::DISEASED_TILE_DAMAGE`] HP; Undead are immune.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiseasedTile {
    pub tile: TileId,
    pub last_round: u32,
}

/// A sticky spider web spun onto a tile by a Giant Spider.
/// Empty webs last until `last_round` (3 rounds) unless destroyed (`SPIDER_WEB_HP = 10`)
/// or triggered by a unit stepping onto the tile (cocooning the unit for 2 turns).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiderWeb {
    pub tile: TileId,
    pub hp: u32,
    pub last_round: u32,
}

/// A seismic fissure split along a contiguous chain of 2–3 interior hex edges by a Stone Giant.
/// Blocks movement and melee attacks across each cracked edge and prevents road construction
/// until it gradually seals back up over `total_rounds` rounds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarthCrack {
    pub id: u32,
    pub edges: Vec<EdgeId>,
    pub created_round: u32,
    pub total_rounds: u32,
    pub rounds_remaining: u32,
}

/// Neutral roaming creature species.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RobberKind {
    /// Classic raider: blocks tile production, steals items, seizes structures; peaks in Winter.
    #[default]
    Bandit,
    /// Autumn weaver: roams midfield and spins sticky 10-HP webs on tiles between players.
    Spider,
    /// Summer earthshaker: roams midfield and stomps to split 2–3 tile edges into impassable cracks.
    StoneGiant,
}

impl RobberKind {
    pub const fn max_hp(self) -> u32 {
        match self {
            RobberKind::Bandit => balance::ROBBER_HP,
            RobberKind::Spider => balance::SPIDER_HP,
            RobberKind::StoneGiant => balance::STONE_GIANT_HP,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            RobberKind::Bandit => "bandit",
            RobberKind::Spider => "spider",
            RobberKind::StoneGiant => "stone giant",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            RobberKind::Bandit => "Bandit",
            RobberKind::Spider => "Giant Spider",
            RobberKind::StoneGiant => "Stone Giant",
        }
    }

    /// Only Bandits halt tile harvest production.
    pub const fn blocks_production(self) -> bool {
        matches!(self, RobberKind::Bandit)
    }

    /// Only Bandits steal items and seize neutral structures.
    pub const fn raids_tiles(self) -> bool {
        matches!(self, RobberKind::Bandit)
    }

    /// Lure and Press-Gang work on Bandits and Spiders, but NOT Stone Giants.
    pub const fn affected_by_lure_and_press_gang(self) -> bool {
        matches!(self, RobberKind::Bandit | RobberKind::Spider)
    }

    pub const fn kill_xp(self) -> u32 {
        match self {
            RobberKind::Bandit | RobberKind::Spider => balance::XP_KILL_LIGHT,
            RobberKind::StoneGiant => balance::XP_KILL_HEAVY,
        }
    }

    pub const fn kill_heal(self) -> u32 {
        match self {
            RobberKind::Bandit | RobberKind::Spider => balance::KILL_HEAL_LIGHT,
            RobberKind::StoneGiant => balance::KILL_HEAL_HEAVY,
        }
    }

    pub const fn soul_toll(self) -> u32 {
        match self {
            RobberKind::Bandit | RobberKind::Spider => balance::SOUL_TOLL_LIGHT,
            RobberKind::StoneGiant => balance::SOUL_TOLL_HEAVY,
        }
    }
}

/// An exploration item lying on a tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub tile: TileId,
    /// `None` in redacted client views when `!revealed`.
    pub kind: Option<ItemKind>,
    pub revealed: bool,
    pub count: u32,
    pub last_round: u32,
}

/// A knight's blockade state on its tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blockade {
    Holding,
    Lifting { free_after: u32 },
}

/// Anchors a unit's uncommitted movement range for the current turn so it can
/// freely reposition within its original reach and refund movement AP until
/// locked in by a non-move action, item pickup, or enemy ward.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveAnchor {
    pub origin: TileId,
    pub ap_at_origin: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub tile: TileId,
    pub hp: u32,
    /// Movement points remaining this turn.
    pub ap: u32,
    /// Whether the unit still has its 1 per-turn Action (Attack, Cast Spell, Repair, or Blockade).
    #[serde(default)]
    pub action_ready: bool,
    #[serde(default)]
    pub blockade: Option<Blockade>,
    #[serde(default)]
    pub mage_branch: Option<MageBranch>,
    /// Per-unit veterancy level (`1..=3` for Knights, Archers, Rams, and Mages; `0` for Villagers, Scouts, and Summons).
    #[serde(default, alias = "mage_level")]
    pub level: u8,
    /// Cumulative per-unit XP earned by this unit.
    #[serde(default)]
    pub xp: u32,
    #[serde(default)]
    pub attacked_this_turn: bool,
    #[serde(default)]
    pub cast_this_turn: bool,
    #[serde(default)]
    pub summoner: Option<UnitId>,
    #[serde(default)]
    pub recruit_origin: Option<RecruitOrigin>,
    /// True when a `UnitKind::Necromancer` could not pay its Iron + Mana upkeep this turn (auto-spawning halted).
    #[serde(default)]
    pub necro_unfunded: bool,
    #[serde(default)]
    pub move_anchor: Option<MoveAnchor>,
    /// Remaining turns trapped in spider silk stasis (cannot move, attack/cast, or be attacked).
    #[serde(default)]
    pub webbed_turns: u8,
}

impl Unit {
    /// True while this unit is trapped in a spider web cocoon (stasis).
    pub const fn is_webbed(&self) -> bool {
        self.webbed_turns > 0
    }

    /// True when this unit was conjured by a caster spell (carries spell summon Mana upkeep & dismisses if caster falls).
    pub fn is_spell_summon(&self) -> bool {
        self.kind.is_summon() || self.summoner.is_some()
    }

    pub fn ready(&self) -> bool {
        self.ap > 0 || self.action_ready
    }

    pub fn max_hp(&self) -> u32 {
        self.kind.max_hp() + balance::unit_level_hp_bonus(self.kind, self.level)
    }

    pub fn base_max_ap(&self) -> u32 {
        self.kind.max_ap() + balance::unit_level_ap_bonus(self.kind, self.level)
    }

    pub fn new(id: UnitId, owner: PlayerId, kind: UnitKind, tile: TileId) -> Unit {
        Unit {
            id,
            owner,
            kind,
            tile,
            hp: kind.max_hp(),
            ap: 0,
            action_ready: false,
            blockade: None,
            mage_branch: None,
            level: if kind.can_level_up() { 1 } else { 0 },
            xp: 0,
            attacked_this_turn: false,
            cast_this_turn: false,
            summoner: None,
            recruit_origin: None,
            necro_unfunded: false,
            move_anchor: None,
            webbed_turns: 0,
        }
    }

    pub fn known_spells(&self) -> Vec<Spell> {
        let mut spells = match self.kind {
            UnitKind::Mage => vec![Spell::HexWard, Spell::Bounty],
            UnitKind::Necromancer => vec![Spell::GraveHex],
            _ => return Vec::new(),
        };
        if let Some(branch) = self.mage_branch {
            if self.level >= 2 {
                spells.push(branch.lv2_spell());
            }
            if self.level >= 3 {
                spells.push(branch.lv3_spell());
            }
        }
        spells
    }

    pub fn knows_spell(&self, spell: Spell) -> bool {
        self.known_spells().contains(&spell)
    }

    pub fn next_level_xp(&self) -> Option<u32> {
        if !self.kind.can_level_up() {
            return None;
        }
        match self.level {
            1 => Some(balance::UNIT_LV2_XP),
            2 => Some(balance::UNIT_LV3_XP),
            _ => None,
        }
    }

    pub fn next_upgrade_xp(&self) -> Option<u32> {
        if !self.kind.is_caster() {
            return None;
        }
        match self.level {
            1 => Some(balance::MAGE_LV2_XP),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Robber {
    pub id: RobberId,
    #[serde(default)]
    pub kind: RobberKind,
    pub tile: TileId,
    pub hp: u32,
    pub frozen_through_round: u32,
    /// Round at or after which a Spider or Stone Giant may next use its signature ability.
    #[serde(default)]
    pub ability_ready_round: u32,
}

impl Robber {
    pub fn bandit(id: RobberId, tile: TileId) -> Robber {
        Robber {
            id,
            kind: RobberKind::Bandit,
            tile,
            hp: balance::ROBBER_HP,
            frozen_through_round: 0,
            ability_ready_round: 0,
        }
    }

    pub fn new(id: RobberId, kind: RobberKind, tile: TileId, ability_ready_round: u32) -> Robber {
        Robber {
            id,
            kind,
            tile,
            hp: kind.max_hp(),
            frozen_through_round: 0,
            ability_ready_round,
        }
    }

    pub const fn max_hp(&self) -> u32 {
        self.kind.max_hp()
    }
}

/// Cumulative per-player match statistics tracked throughout the game for
/// the post-game full-screen victory summary.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerStats {
    #[serde(default)]
    pub resources_gained: u32,
    #[serde(default)]
    pub damage_dealt: u32,
    #[serde(default)]
    pub units_killed: u32,
    #[serde(default)]
    pub units_lost: u32,
    #[serde(default)]
    pub bandits_killed: u32,
    #[serde(default)]
    pub buildings_built: u32,
    #[serde(default)]
    pub roads_built: u32,
    #[serde(default)]
    pub buildings_razed: u32,
    #[serde(default)]
    pub units_recruited: u32,
    #[serde(default)]
    pub spells_cast: u32,
    #[serde(default)]
    pub structures_captured: u32,
    #[serde(default)]
    pub trades_completed: u32,
    #[serde(default)]
    pub eliminated_round: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    #[serde(default, alias = "team")]
    pub team_id: TeamId,
    #[serde(default)]
    pub color: PlayerColor,
    #[serde(default)]
    pub faction: Faction,
    pub resources: Resources,
    #[serde(default)]
    pub scrolls: Vec<Spell>,
    #[serde(default)]
    pub forfeited: bool,
    #[serde(default)]
    pub eliminated: bool,
    #[serde(default)]
    pub stats: PlayerStats,
}

/// Deserializes `Game::players` while safely migrating legacy saves that stored
/// color-based `team` strings without an independent `color` field, and guarantees
/// every player receives a unique [`PlayerColor`] and valid [`TeamId`].
fn deserialize_players<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Player>, D::Error> {
    #[derive(Deserialize)]
    struct RawPlayer {
        id: PlayerId,
        name: String,
        #[serde(default, alias = "team")]
        team_id: Option<TeamId>,
        #[serde(default)]
        color: Option<PlayerColor>,
        #[serde(default)]
        faction: Faction,
        resources: Resources,
        #[serde(default)]
        scrolls: Vec<Spell>,
        #[serde(default)]
        forfeited: bool,
        #[serde(default)]
        eliminated: bool,
        #[serde(default)]
        stats: PlayerStats,
    }

    let raw_players = Vec::<RawPlayer>::deserialize(deserializer)?;
    let mut used_colors = Vec::with_capacity(raw_players.len());
    let mut out = Vec::with_capacity(raw_players.len());
    for (i, raw) in raw_players.into_iter().enumerate() {
        let team_id = raw.team_id.filter(|t| t.is_valid()).unwrap_or_else(|| TeamId::from_index(i));
        let preferred = raw.color.unwrap_or_else(|| {
            if raw.team_id.is_some() {
                PlayerColor::from_index(team_id.index())
            } else {
                PlayerColor::from_index(i)
            }
        });
        let color = if !used_colors.contains(&preferred) {
            preferred
        } else if !used_colors.contains(&PlayerColor::from_index(i)) {
            PlayerColor::from_index(i)
        } else {
            PlayerColor::ALL
                .into_iter()
                .find(|c| !used_colors.contains(c))
                .unwrap_or_else(|| PlayerColor::from_index(i))
        };
        used_colors.push(color);
        out.push(Player {
            id: raw.id,
            name: raw.name,
            team_id,
            color,
            faction: raw.faction,
            resources: raw.resources,
            scrolls: raw.scrolls,
            forfeited: raw.forfeited,
            eliminated: raw.eliminated,
            stats: raw.stats,
        });
    }
    Ok(out)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Accept,
    Counter { give: Resources, want: Resources },
    Decline,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeOffer {
    pub from: PlayerId,
    pub to: Option<PlayerId>,
    pub give: Resources,
    pub want: Resources,
    #[serde(default)]
    pub answers: Vec<(PlayerId, Answer)>,
}

impl TradeOffer {
    pub fn answer(&self, player: PlayerId) -> Option<Answer> {
        self.answers.iter().find(|(p, _)| *p == player).map(|&(_, a)| a)
    }

    pub fn recipients(&self, players: usize) -> impl Iterator<Item = PlayerId> + '_ {
        (0..players as u8).map(PlayerId).filter(move |&p| p != self.from && self.to.is_none_or(|t| t == p))
    }

    pub fn single_recipient(&self, players: usize) -> bool {
        self.recipients(players).count() == 1
    }

    pub(super) fn set_answer(&mut self, player: PlayerId, answer: Answer) {
        if let Some((_, a)) = self.answers.iter_mut().find(|(p, _)| *p == player) {
            *a = answer;
        } else {
            self.answers.push((player, answer));
        }
    }
}

/// Active recurring player-to-player trade agreement settled automatically each round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringTrade {
    pub id: RecurringTradeId,
    pub party_a: PlayerId,
    pub party_b: PlayerId,
    pub a_gives: Resources,
    pub b_gives: Resources,
    pub created_round: u32,
}

/// Pending bilateral recurring trade proposal awaiting recipient's response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringTradeProposal {
    pub from: PlayerId,
    pub to: PlayerId,
    pub give: Resources,
    pub want: Resources,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetupPlacing {
    Building,
    Road { from: VertexId },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    Setup { step: usize, placing: SetupPlacing },
    Playing,
    Finished {
        winner: PlayerId,
        #[serde(default)]
        reason: VictoryReason,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    Unit(UnitId),
    Robber(RobberId),
    Building(VertexId),
    Road(EdgeId),
    TileBuilding(TileId),
    SpiderWeb(TileId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RepairTarget {
    Building(VertexId),
    Road(EdgeId),
    TileBuilding(TileId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MageSpellTarget {
    Tile(TileId),
    Building(VertexId),
    Road(EdgeId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    SetupBuilding(VertexId),
    SetupRoad(EdgeId),
    BuildRoad(EdgeId),
    BuildOutpost(VertexId),
    UpgradeTown(VertexId),
    UpgradeCity(VertexId),
    BuildTileBuilding { kind: TileBuildingKind, tile: TileId },
    /// Pause or queue-resume an owned spawner tile building (Armory, ArcheryRange, Arcanum, Siegeworks, RuneVault, SaltCrypt, WreckYard).
    SetTileBuildingPaused { tile: TileId, paused: bool },
    MoveUnit { unit: UnitId, to: TileId },
    MoveUnits { units: Vec<UnitId>, to: TileId },
    Attack { unit: UnitId, target: Target },
    Repair { unit: UnitId, target: RepairTarget },
    /// Necromancer spends its entire turn (no move, no spell/action, 0 Mana) to heal to full HP.
    NecromancerHeal { unit: UnitId },
    UpgradeMage { unit: UnitId, branch: Option<MageBranch> },
    LayBlockade { unit: UnitId },
    LiftBlockade { unit: UnitId },
    CastSpell { spell: Spell, tiles: Vec<TileId> },
    CastMageSpell { unit: UnitId, spell: Spell, target: MageSpellTarget },
    ProposeTrade { to: Option<PlayerId>, give: Resources, want: Resources },
    CancelTrade,
    AcceptTrade,
    DeclineTrade,
    CounterTrade { give: Resources, want: Resources },
    ConfirmTrade { with: PlayerId },
    TradeWithBank { give: Resource, get: Resource },
    TradeAtMarket { tile: TileId, get: Resource },
    /// Undead Tollhouse action: once per turn, transmute 3 Food into 1 Mana.
    TideOffering,
    ProposeRecurringTrade { to: PlayerId, give: Resources, want: Resources },
    AcceptRecurringTrade,
    DeclineRecurringTrade,
    CancelRecurringTrade { id: RecurringTradeId },
    EndTurn,
    Forfeit,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleError {
    GameOver,
    NotYourTurn,
    NotSetup,
    SetupInProgress,
    CannotAfford,
    InsufficientMana,
    VertexTaken,
    EdgeTaken,
    TileOccupied,
    NotConnected,
    NotUpgradable,
    NoSuchUnit,
    NotYourUnit,
    UnitExhausted,
    NotAdjacent,
    InvalidTarget,
    NoSuchRobber,
    NoTrade,
    TradeAlreadyOpen,
    InvalidTrade,
    NotTradeRecipient,
    TraderCannotPay,
    NotAnswered,
    NoSuchPlayer,
    SpellTarget,
    SettlementTooClose,
    Blockading,
    NotBlockading,
    AlreadyForfeited,
    PlayerEliminated,
    InvalidTileBuildingSpot,
    LocalUnlockRequired,
    BuildingInactive(InactiveReason),
    SettlementCold,
    WinterTradeLimitReached,
    BuildingCapacityFull,
    AlreadyRecruitedThisTurn,
    NotDamaged,
    NotEnoughXp,
    MageMaxLevel,
    SpellNotKnown,
    AlreadyAttackedThisTurn,
    AlreadyCastThisTurn,
    ClearUnitFirst,
    RequiresActiveMarket,
    RecurringTradeAlreadyPending,
    NoPendingRecurringTrade,
    NoSuchRecurringTrade,
    NonTradeableResource,
    WrongFaction,
    TideOfferingAlreadyUsed,
    UnitWebbed,
    EdgeCracked,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleError::GameOver => "The game is over",
            RuleError::NotYourTurn => "It is not your turn",
            RuleError::NotSetup => "Initial placement is over",
            RuleError::SetupInProgress => "Finish initial placement first",
            RuleError::CannotAfford => "Not enough resources",
            RuleError::InsufficientMana => "Not enough mana",
            RuleError::VertexTaken => "That spot already has a building",
            RuleError::EdgeTaken => "That edge already has a road",
            RuleError::TileOccupied => "That tile is occupied",
            RuleError::NotConnected => "Must connect to your road network",
            RuleError::NotUpgradable => "Only your own outposts and towns can be upgraded",
            RuleError::NoSuchUnit => "No such unit",
            RuleError::NotYourUnit => "That unit is not yours",
            RuleError::UnitExhausted => "That unit has no actions left this turn",
            RuleError::NotAdjacent => "That target is out of reach",
            RuleError::InvalidTarget => "That action cannot target that",
            RuleError::NoSuchRobber => "No such bandit",
            RuleError::NoTrade => "No open trade",
            RuleError::TradeAlreadyOpen => "A trade is already open",
            RuleError::InvalidTrade => "A trade must give and ask for something",
            RuleError::NotTradeRecipient => "That trade is not offered to you",
            RuleError::TraderCannotPay => "They no longer have those resources",
            RuleError::NotAnswered => "They haven't accepted or countered",
            RuleError::NoSuchPlayer => "No such player",
            RuleError::SpellTarget => "That spell cannot be cast there",
            RuleError::SettlementTooClose => "Towns and castles can't stand next to another town or castle",
            RuleError::Blockading => "That knight is holding a blockade",
            RuleError::NotBlockading => "That knight has no blockade to lift",
            RuleError::AlreadyForfeited => "You already forfeited this map",
            RuleError::PlayerEliminated => "That player has been eliminated",
            RuleError::InvalidTileBuildingSpot => "Build on a productive tile without a neutral structure",
            RuleError::LocalUnlockRequired => "This tile is not within range of a settlement that unlocks that building",
            RuleError::BuildingInactive(InactiveReason::NoInfluence) => {
                "That building is inactive because it lost supporting settlement influence"
            }
            RuleError::BuildingInactive(InactiveReason::Unfunded) => {
                "That building is inactive this turn due to unpaid upkeep"
            }
            RuleError::BuildingInactive(InactiveReason::Paused) => {
                "That building is paused by its owner"
            }
            RuleError::SettlementCold => {
                "That settlement is cold due to unpaid Winter upkeep and cannot recruit this turn"
            }
            RuleError::WinterTradeLimitReached => {
                "Winter trade limit reached (max 2 Bank/Market trades per turn during Winter)"
            }
            RuleError::BuildingCapacityFull => "That building is at unit capacity",
            RuleError::AlreadyRecruitedThisTurn => "That building already recruited a unit this turn",
            RuleError::NotDamaged => "That structure is already at full health",
            RuleError::NotEnoughXp => "Not enough experience points",
            RuleError::MageMaxLevel => "That mage is already at maximum level",
            RuleError::SpellNotKnown => "That mage has not learned that spell",
            RuleError::AlreadyAttackedThisTurn => "That unit already attacked this turn",
            RuleError::AlreadyCastThisTurn => "That mage already cast a spell this turn",
            RuleError::ClearUnitFirst => "Defeat the enemy unit standing on that building first",
            RuleError::RequiresActiveMarket => "Requires an active Market to propose recurring trade agreements",
            RuleError::RecurringTradeAlreadyPending => "A recurring trade proposal is already pending",
            RuleError::NoPendingRecurringTrade => "No pending recurring trade proposal for you",
            RuleError::NoSuchRecurringTrade => "No such recurring trade agreement",
            RuleError::NonTradeableResource => "Mana cannot be traded",
            RuleError::WrongFaction => "That belongs to another faction",
            RuleError::TideOfferingAlreadyUsed => "Tide-Offering has already been used this turn",
            RuleError::UnitWebbed => "That unit is trapped in a spider web",
            RuleError::EdgeCracked => "A seismic crack splits that edge",
        })
    }
}

impl std::error::Error for RuleError {}

/// Deterministic event log emitted by state transitions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    TurnStarted { player: PlayerId, round: u32 },
    Produced { player: PlayerId, tile: TileId, resource: Resource, amount: u32 },
    ManaGenerated { player: PlayerId, castles: u32, amount: u32 },
    UpkeepPaid { player: PlayerId, resources: Resources },
    SettlementWinterDeficit {
        vertex: VertexId,
        owner: PlayerId,
        kind: BuildingKind,
        damage: u32,
        hp_left: u32,
    },
    StorageClamped { player: PlayerId, lost: Resources },
    TileBuildingStatusChanged { tile: TileId, owner: PlayerId, kind: TileBuildingKind, inactive: Option<InactiveReason> },
    TileBuildingPauseChanged {
        tile: TileId,
        owner: PlayerId,
        kind: TileBuildingKind,
        paused: bool,
        resume_pending: bool,
    },
    TileBuildingDecayed { tile: TileId, owner: PlayerId, kind: TileBuildingKind, damage: u32, destroyed: bool },
    UnitUpkeepDeficit { unit: UnitId, owner: PlayerId, deficit: UnitDeficit, damage: u32 },
    ProductionBlocked { tile: TileId },
    SpellCast { player: PlayerId, spell: Spell, tiles: Vec<TileId> },
    MageSpellCast { player: PlayerId, unit: UnitId, spell: Spell, target: MageSpellTarget },
    ProductionStopped { tile: TileId, spell: Spell },
    SpellFaded { tile: TileId, spell: Spell },
    WindfallPaid { player: PlayerId, gained: Resources },
    ItemAppeared { tile: TileId },
    ItemFound { player: PlayerId, tile: TileId, kind: ItemKind, count: u32, gained: Resources, scroll: Option<Spell> },
    ItemVanished { tile: TileId },
    ItemStolen { tile: TileId },
    BlockadeLaid { player: PlayerId, unit: UnitId, tile: TileId },
    BlockadeLifting { player: PlayerId, unit: UnitId, tile: TileId, free_after: u32 },
    BlockadeEnded { player: PlayerId, unit: UnitId, tile: TileId },
    ProductionBlockaded { player: PlayerId, tile: TileId },
    BuiltRoad { player: PlayerId, edge: EdgeId },
    Built { player: PlayerId, vertex: VertexId, kind: BuildingKind },
    Upgraded { player: PlayerId, vertex: VertexId, to: BuildingKind },
    TileBuildingBuilt { player: PlayerId, tile: TileId, kind: TileBuildingKind },
    UnitSpawned { unit: UnitId, owner: PlayerId, kind: UnitKind, source: RecruitSource, tile: TileId },
    UnitPromoted { player: PlayerId, unit: UnitId, kind: UnitKind, level: u8 },
    MageUpgraded { player: PlayerId, unit: UnitId, branch: MageBranch, level: u8 },
    Summoned { player: PlayerId, mage: UnitId, unit: UnitId, kind: UnitKind, tile: TileId },
    SummonDismissed { player: PlayerId, unit: UnitId, tile: TileId },
    UnitMoved { player: PlayerId, unit: UnitId, from: TileId, to: TileId },
    UnitAttacked { attacker: PlayerId, unit: UnitId, from: TileId, to: TileId, damage: u32 },
    UnitDamaged { player: PlayerId, unit: UnitId, tile: TileId, damage: u32, hp_left: u32 },
    UnitDied { player: PlayerId, unit: UnitId, tile: TileId, kind: UnitKind },
    RobberDamaged { robber: RobberId, tile: TileId, damage: u32, hp_left: u32 },
    RobberKilled {
        by: PlayerId,
        robber: RobberId,
        tile: TileId,
        #[serde(default)]
        bounty: Resources,
    },
    BuildingDamaged { owner: PlayerId, vertex: VertexId, kind: BuildingKind, damage: u32, hp_left: u32 },
    BuildingDestroyed { attacker: PlayerId, owner: PlayerId, vertex: VertexId, kind: BuildingKind },
    FinalStandActivated { vertex: VertexId, owner: PlayerId, bonus_hp: u32 },
    RoadDamaged { owner: PlayerId, edge: EdgeId, damage: u32, hp_left: u32 },
    RoadDestroyed { attacker: PlayerId, owner: PlayerId, edge: EdgeId },
    TileBuildingDamaged { owner: PlayerId, tile: TileId, kind: TileBuildingKind, damage: u32, hp_left: u32 },
    TileBuildingDestroyed { attacker: PlayerId, owner: PlayerId, tile: TileId, kind: TileBuildingKind },
    Repaired { player: PlayerId, target: RepairTarget, hp: u32 },
    UnitHealed { player: PlayerId, unit: UnitId, tile: TileId, hp: u32 },
    SoulTollHarvested { player: PlayerId, unit: Option<UnitId>, tile: TileId, mana: u32 },
    TideOfferingPaid { player: PlayerId, food: u32, mana: u32 },
    MireCurseStruck { caster: PlayerId, tile: TileId, victim: PlayerId, damage: u32 },
    /// An uncontrolled solo (feral) Skeleton bit an adjacent enemy or own building at end of turn.
    FeralBite { player: PlayerId, unit: UnitId, from: TileId, to: TileId, friendly_fire: bool },
    BonePileDropped { tile: TileId },
    BonePileCleared { player: PlayerId, tile: TileId },
    BonePileRaised { player: PlayerId, necromancer: UnitId, unit: UnitId, tile: TileId },
    TileDiseased { tile: TileId, last_round: u32 },
    DiseaseStruck { player: PlayerId, unit: UnitId, tile: TileId, damage: u32, destroyed: bool },
    DiseaseCleared { tile: TileId },
    RobberRelocated { player: PlayerId, robber: RobberId, from: TileId, to: TileId },
    RobberWandered { robber: RobberId, from: TileId, to: TileId },
    RobberSpawned { robber: RobberId, tile: TileId },
    SpiderWebSpun { robber: RobberId, tile: TileId, last_round: u32 },
    SpiderWebDamaged { tile: TileId, damage: u32, hp_left: u32 },
    SpiderWebDestroyed { by: Option<PlayerId>, tile: TileId },
    SpiderWebFaded { tile: TileId },
    UnitWebbed { player: PlayerId, unit: UnitId, tile: TileId, turns: u8 },
    UnitFreedFromWeb { player: PlayerId, unit: UnitId, tile: TileId },
    StoneGiantStomped { robber: RobberId, tile: TileId, crack_id: u32, edges: Vec<EdgeId> },
    EarthCrackShrunk { crack_id: u32, edges: Vec<EdgeId>, rounds_remaining: u32, total_rounds: u32 },
    EarthCrackSealed { crack_id: u32, edges: Vec<EdgeId> },
    StructureTaken { player: PlayerId, unit: UnitId, tile: TileId, kind: StructureKind },
    StructureSeized { robber: RobberId, tile: TileId, kind: StructureKind },
    StructurePaid { player: PlayerId, tile: TileId, kind: StructureKind, resource: Resource, amount: u32 },
    WardStruck { caster: PlayerId, tile: TileId, victim: Option<PlayerId>, damage: u32 },
    TradeProposed { from: PlayerId, to: Option<PlayerId>, give: Resources, want: Resources },
    TradeCancelled { from: PlayerId },
    TradeDeclined { player: PlayerId },
    TradeAccepted { player: PlayerId },
    TradeCountered { player: PlayerId, give: Resources, want: Resources },
    Traded { from: PlayerId, to: PlayerId, give: Resources, want: Resources },
    BankTraded {
        player: PlayerId,
        give: Resource,
        get: Resource,
        #[serde(default = "classic_bank_rate")]
        rate: u32,
    },
    RecurringTradeProposed { from: PlayerId, to: PlayerId, give: Resources, want: Resources },
    RecurringTradeDeclined { from: PlayerId, to: PlayerId },
    RecurringTradeEstablished {
        id: RecurringTradeId,
        party_a: PlayerId,
        party_b: PlayerId,
        a_gives: Resources,
        b_gives: Resources,
    },
    RecurringTradeSettled {
        id: RecurringTradeId,
        party_a: PlayerId,
        party_b: PlayerId,
        a_gives: Resources,
        b_gives: Resources,
    },
    RecurringTradeSkipped { id: RecurringTradeId, reason: RecurringSkipReason },
    RecurringTradeCancelled { id: RecurringTradeId, by: Option<PlayerId> },
    RoundEnded { round: u32 },
    SeasonChanged { from: Season, to: Season, round: u32 },
    SeasonApproaching { current: Season, next: Season },
    SeasonalEventStarted { event: SeasonalEvent, season: Season, duration: u32 },
    SeasonalEventEnded { event: SeasonalEvent },
    PlayerForfeited { player: PlayerId },
    PlayerEliminated { player: PlayerId, by: Option<PlayerId> },
    Won {
        player: PlayerId,
        #[serde(default)]
        reason: VictoryReason,
    },
}

impl Action {
    pub fn is_undoable_kind(&self) -> bool {
        match self {
            Action::BuildRoad(_)
            | Action::BuildOutpost(_)
            | Action::UpgradeTown(_)
            | Action::UpgradeCity(_)
            | Action::BuildTileBuilding { .. }
            | Action::SetTileBuildingPaused { .. }
            | Action::UpgradeMage { .. }
            | Action::Repair { .. }
            | Action::NecromancerHeal { .. }
            | Action::TradeWithBank { .. }
            | Action::TradeAtMarket { .. }
            | Action::TideOffering
            | Action::LayBlockade { .. }
            | Action::LiftBlockade { .. }
            | Action::MoveUnit { .. }
            | Action::MoveUnits { .. } => true,
            Action::CastSpell { spell, .. } => !matches!(spell, Spell::Lure | Spell::PressGang),
            Action::CastMageSpell { spell, .. } => {
                matches!(
                    spell,
                    Spell::Frost
                        | Spell::HexWard
                        | Spell::GraveHex
                        | Spell::Bounty
                        | Spell::Mend
                        | Spell::KnitBone
                        | Spell::RaiseDead
                )
            }
            _ => false,
        }
    }

    pub fn undoable(&self, events: &[Event]) -> bool {
        self.is_undoable_kind()
            && events.iter().all(|e| {
                matches!(
                    e,
                    Event::SpellCast { .. }
                        | Event::MageSpellCast { .. }
                        | Event::SpellFaded { .. }
                        | Event::Produced { .. }
                        | Event::WindfallPaid { .. }
                        | Event::BuiltRoad { .. }
                        | Event::Built { .. }
                        | Event::Upgraded { .. }
                        | Event::TileBuildingBuilt { .. }
                        | Event::TileBuildingStatusChanged { .. }
                        | Event::TileBuildingPauseChanged { .. }
                        | Event::UnitSpawned { .. }
                        | Event::UnitPromoted { .. }
                        | Event::MageUpgraded { .. }
                        | Event::UnitMoved { .. }
                        | Event::Repaired { .. }
                        | Event::UnitHealed { .. }
                        | Event::StructureTaken { .. }
                        | Event::BlockadeLaid { .. }
                        | Event::BlockadeLifting { .. }
                        | Event::BankTraded { .. }
                        | Event::TideOfferingPaid { .. }
                )
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedEvent {
    pub seq: u64,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub board: Board,
    #[serde(deserialize_with = "deserialize_players")]
    pub players: Vec<Player>,
    pub buildings: Vec<Option<Building>>,
    pub roads: Vec<Option<Road>>,
    #[serde(default)]
    pub tile_buildings: Vec<Option<TileBuilding>>,
    pub units: Vec<Unit>,
    pub robbers: Vec<Robber>,
    pub phase: Phase,
    pub current: PlayerId,
    pub round: u32,
    #[serde(default)]
    pub season: SeasonState,
    #[serde(default)]
    pub robbers_quiet_until: u32,
    #[serde(default)]
    pub spiders_quiet_until: u32,
    #[serde(default)]
    pub stone_giants_quiet_until: u32,
    #[serde(default)]
    pub spider_webs: Vec<SpiderWeb>,
    #[serde(default)]
    pub earth_cracks: Vec<EarthCrack>,
    /// Per-player starting home island tiles on [`MapShape::Isles`] (indexed by `PlayerId::index()`).
    /// Empty on shapes without locked starting islands (`Wild`, `Hex`).
    #[serde(default)]
    pub home_islands: Vec<Vec<TileId>>,
    #[serde(default)]
    pub enchantments: Vec<Enchantment>,
    #[serde(default)]
    pub items: Vec<Item>,
    /// Battlefield remains dropped by fallen combat units (consumed by nearby Undead Necromancers
    /// or cleared by living units; otherwise rots into a [`DiseasedTile`]).
    #[serde(default)]
    pub bone_piles: Vec<BonePile>,
    /// Tiles temporarily diseased by uncleared Fallen Bones (`-1 HP/turn` to living units).
    #[serde(default)]
    pub diseased_tiles: Vec<DiseasedTile>,
    /// When `true` (used by hand-crafted scenarios/tutorials), disables random round-end item spawning.
    #[serde(default)]
    pub fixed_items: bool,
    /// Optional scripted tile waypoints consumed 1 step per round by the first
    /// robber during `advance_bandits` (used by hand-crafted tutorials to teach
    /// robber movement deterministically).
    #[serde(default)]
    pub scripted_robber_path: Vec<TileId>,
    #[serde(default)]
    pub structures: Vec<Structure>,
    /// Active match victory condition (`Conquest` by default; Conquest always stays active as fallback).
    #[serde(default)]
    pub win_condition: WinCondition,
    /// Under [`WinCondition::KingOfTheHill`], the player whose team established uncontested
    /// control of every Shrine on the island; wins if uncontested control holds until the
    /// start of this player's next turn.
    #[serde(default)]
    pub koth_holder: Option<PlayerId>,
    pub trade: Option<TradeOffer>,
    #[serde(default)]
    pub recurring_trades: Vec<RecurringTrade>,
    #[serde(default)]
    pub pending_recurring_trade: Option<RecurringTradeProposal>,
    #[serde(default)]
    pub next_recurring_trade_id: u32,
    pub next_piece_id: u32,
    #[serde(default)]
    pub bank_trades_this_turn: u32,
    #[serde(default)]
    pub tide_offering_used_this_turn: bool,
    pub events: Vec<LoggedEvent>,
    pub event_seq: u64,
}

impl Game {
    pub fn new(names: &[String], settings: &Settings, rng: &mut Rng) -> Game {
        let teams: Vec<TeamId> = (0..names.len()).map(TeamId::from_index).collect();
        let colors: Vec<PlayerColor> = (0..names.len()).map(PlayerColor::from_index).collect();
        Game::new_with_teams_and_colors(names, &teams, &colors, settings, rng)
    }

    pub fn new_with_teams(names: &[String], teams: &[TeamId], settings: &Settings, rng: &mut Rng) -> Game {
        let colors: Vec<PlayerColor> = (0..names.len()).map(PlayerColor::from_index).collect();
        Game::new_with_teams_and_colors(names, teams, &colors, settings, rng)
    }

    pub fn new_with_teams_and_colors(
        names: &[String],
        teams: &[TeamId],
        colors: &[PlayerColor],
        settings: &Settings,
        rng: &mut Rng,
    ) -> Game {
        let factions = vec![Faction::Human; names.len()];
        Game::new_with_teams_colors_and_factions(names, teams, colors, &factions, settings, rng)
    }

    pub fn new_with_teams_colors_and_factions(
        names: &[String],
        teams: &[TeamId],
        colors: &[PlayerColor],
        factions: &[Faction],
        settings: &Settings,
        rng: &mut Rng,
    ) -> Game {
        let settings = settings.sanitized();
        let (board, mut home_islands) =
            Board::layout_for_players(settings.map_size, settings.map_shape, names.len(), rng);
        if !home_islands.is_empty() {
            rng.shuffle(&mut home_islands);
        }
        let mut game = Game::with_board_teams_colors_and_factions(names, teams, colors, factions, board);
        game.home_islands = home_islands;
        game.win_condition = settings.win_condition;
        let tiles = game.board.tiles.len();
        let mut kinds = Vec::new();
        kinds.extend(std::iter::repeat_n(StructureKind::Shrine, settings.shrines.count(tiles)));
        kinds.extend(std::iter::repeat_n(StructureKind::Mine, settings.mines.count(tiles)));
        kinds.extend(std::iter::repeat_n(StructureKind::LumberMill, settings.mills.count(tiles)));
        game.raise_structures(kinds, rng);
        let barren: Vec<TileId> = game.structures.iter().map(|s| s.tile).collect();
        game.board.deal_out(&barren, rng);
        let free: Vec<TileId> = game.board.tile_ids().filter(|&t| game.structure_at(t).is_none()).collect();
        let central_free: Vec<TileId> = if game.home_islands.is_empty() {
            Vec::new()
        } else {
            free.iter()
                .copied()
                .filter(|t| !game.home_islands.iter().any(|isl| isl.contains(t)))
                .collect()
        };
        let bandit_pool = if central_free.is_empty() { &free } else { &central_free };
        if let Some(tile) = rng.pick(bandit_pool) {
            let id = RobberId(game.next_id());
            game.robbers.push(Robber::bandit(id, tile));
        }
        game.season = SeasonState::new(rng);
        game
    }

    pub fn with_board(names: &[String], board: Board) -> Game {
        let teams: Vec<TeamId> = (0..names.len()).map(TeamId::from_index).collect();
        let colors: Vec<PlayerColor> = (0..names.len()).map(PlayerColor::from_index).collect();
        Game::with_board_teams_and_colors(names, &teams, &colors, board)
    }

    pub fn with_board_and_teams(names: &[String], teams: &[TeamId], board: Board) -> Game {
        let colors: Vec<PlayerColor> = (0..names.len()).map(PlayerColor::from_index).collect();
        Game::with_board_teams_and_colors(names, teams, &colors, board)
    }

    pub fn with_board_teams_and_colors(
        names: &[String],
        teams: &[TeamId],
        colors: &[PlayerColor],
        board: Board,
    ) -> Game {
        let factions = vec![Faction::Human; names.len()];
        Game::with_board_teams_colors_and_factions(names, teams, colors, &factions, board)
    }

    pub fn with_board_teams_colors_and_factions(
        names: &[String],
        teams: &[TeamId],
        colors: &[PlayerColor],
        factions: &[Faction],
        board: Board,
    ) -> Game {
        assert!((balance::MIN_PLAYERS..=balance::MAX_PLAYERS).contains(&names.len()));
        assert_eq!(names.len(), teams.len());
        assert_eq!(names.len(), colors.len());
        assert_eq!(names.len(), factions.len());
        let mut used_colors = Vec::with_capacity(colors.len());
        let players = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let color = if !used_colors.contains(&colors[i]) {
                    colors[i]
                } else {
                    PlayerColor::ALL
                        .into_iter()
                        .find(|c| !used_colors.contains(c))
                        .unwrap_or_else(|| PlayerColor::from_index(i))
                };
                used_colors.push(color);
                let team_id = if teams[i].is_valid() { teams[i] } else { TeamId::from_index(i) };
                Player {
                    id: PlayerId(i as u8),
                    name: name.clone(),
                    team_id,
                    color,
                    faction: factions[i],
                    resources: balance::STARTING_RESOURCES,
                    scrolls: Vec::new(),
                    forfeited: false,
                    eliminated: false,
                    stats: PlayerStats::default(),
                }
            })
            .collect();
        let vertices = board.vertices.len();
        let edges = board.edges.len();
        let tiles = board.tiles.len();
        Game {
            schema_version: GAME_SCHEMA_VERSION,
            board,
            players,
            buildings: vec![None; vertices],
            roads: vec![None; edges],
            tile_buildings: vec![None; tiles],
            units: Vec::new(),
            robbers: Vec::new(),
            phase: Phase::Setup { step: 0, placing: SetupPlacing::Building },
            current: PlayerId(0),
            round: 0,
            season: SeasonState::default(),
            robbers_quiet_until: 0,
            spiders_quiet_until: 0,
            stone_giants_quiet_until: 0,
            spider_webs: Vec::new(),
            earth_cracks: Vec::new(),
            home_islands: Vec::new(),
            enchantments: Vec::new(),
            items: Vec::new(),
            bone_piles: Vec::new(),
            diseased_tiles: Vec::new(),
            fixed_items: false,
            scripted_robber_path: Vec::new(),
            structures: Vec::new(),
            win_condition: WinCondition::Conquest,
            koth_holder: None,
            trade: None,
            recurring_trades: Vec::new(),
            pending_recurring_trade: None,
            next_recurring_trade_id: 1,
            next_piece_id: 1,
            bank_trades_this_turn: 0,
            tide_offering_used_this_turn: false,
            events: Vec::new(),
            event_seq: 0,
        }
    }

    /// Ensures deserialized `tile_buildings` length matches `board.tiles.len()`
    /// and every player holds a unique [`PlayerColor`] and valid [`TeamId`].
    pub fn ensure_invariants(&mut self) {
        if self.tile_buildings.len() < self.board.tiles.len() {
            self.tile_buildings.resize(self.board.tiles.len(), None);
        }
        let mut used_colors = Vec::with_capacity(self.players.len());
        for (i, p) in self.players.iter_mut().enumerate() {
            if !p.team_id.is_valid() {
                p.team_id = TeamId::from_index(i);
            }
            if used_colors.contains(&p.color) {
                p.color = PlayerColor::ALL
                    .into_iter()
                    .find(|c| !used_colors.contains(c))
                    .unwrap_or_else(|| PlayerColor::from_index(i));
            }
            used_colors.push(p.color);
        }
    }

    pub fn setup_order(&self) -> Vec<PlayerId> {
        let n = self.players.len() as u8;
        (0..n).chain((0..n).rev()).map(PlayerId).collect()
    }

    pub fn setup_building_kind(&self, step: usize) -> BuildingKind {
        if step < self.players.len() { BuildingKind::Town } else { BuildingKind::Outpost }
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(id.index())
    }

    /// Unique visual color assigned to `player` (independent of [`Self::team_of`]).
    pub fn color_of(&self, player: PlayerId) -> PlayerColor {
        self.players.get(player.index()).map_or_else(|| PlayerColor::from_index(player.index()), |p| p.color)
    }

    /// Team identifier assigned to `player` (independent of [`Self::color_of`]).
    pub fn team_of(&self, player: PlayerId) -> TeamId {
        self.players.get(player.index()).map_or_else(|| TeamId::from_index(player.index()), |p| p.team_id)
    }

    /// Playable faction assigned to `player` (`Human` by default).
    pub fn faction_of(&self, player: PlayerId) -> Faction {
        self.players.get(player.index()).map_or(Faction::Human, |p| p.faction)
    }

    /// True if `player` commands the Undead (Salt-Bound) faction.
    pub fn is_undead(&self, player: PlayerId) -> bool {
        self.faction_of(player) == Faction::Undead
    }

    /// True if `a` and `b` are the same player or share the same [`TeamId`].
    pub fn are_allies(&self, a: PlayerId, b: PlayerId) -> bool {
        a == b || self.team_of(a) == self.team_of(b)
    }

    /// True if `a` and `b` belong to opposing teams.
    pub fn are_enemies(&self, a: PlayerId, b: PlayerId) -> bool {
        !self.are_allies(a, b)
    }

    /// True if `a` and `b` are hostile to one another (opposing teams).
    pub fn are_hostile(&self, a: PlayerId, b: PlayerId) -> bool {
        self.are_enemies(a, b)
    }

    pub fn team_members(&self, team_id: TeamId) -> Vec<PlayerId> {
        self.players.iter().filter(|p| p.team_id == team_id).map(|p| p.id).collect()
    }

    /// True when at least two players share the same team.
    pub fn is_team_game(&self) -> bool {
        TeamId::ALL.into_iter().any(|t| self.players.iter().filter(|p| p.team_id == t).count() > 1)
    }

    /// Distinct teams with at least one active (non-forfeited, non-eliminated) player.
    pub fn active_teams(&self) -> Vec<TeamId> {
        let mut teams = Vec::new();
        for p in self.active_players() {
            let t = self.team_of(p);
            if !teams.contains(&t) {
                teams.push(t);
            }
        }
        teams
    }

    pub fn winning_team(&self) -> Option<TeamId> {
        self.winner().map(|w| self.team_of(w))
    }

    pub fn is_winner(&self, player: PlayerId) -> bool {
        self.winning_team().is_some_and(|t| self.team_of(player) == t)
    }

    pub fn is_forfeited(&self, player: PlayerId) -> bool {
        self.players.get(player.index()).is_some_and(|p| p.forfeited)
    }

    pub fn is_eliminated(&self, player: PlayerId) -> bool {
        self.players.get(player.index()).is_some_and(|p| p.eliminated)
    }

    pub fn is_inactive_player(&self, player: PlayerId) -> bool {
        self.is_forfeited(player) || self.is_eliminated(player)
    }

    pub fn active_players(&self) -> Vec<PlayerId> {
        self.players.iter().filter(|p| !p.forfeited && !p.eliminated).map(|p| p.id).collect()
    }

    pub fn trade_recipients(&self, offer: &TradeOffer) -> Vec<PlayerId> {
        offer.recipients(self.players.len()).filter(|&p| !self.is_inactive_player(p)).collect()
    }

    pub fn building(&self, v: VertexId) -> Option<Building> {
        self.buildings.get(v.index()).copied().flatten()
    }

    pub fn road(&self, e: EdgeId) -> Option<Road> {
        self.roads.get(e.index()).copied().flatten()
    }

    pub fn road_owner(&self, e: EdgeId) -> Option<PlayerId> {
        self.road(e).map(|r| r.owner)
    }

    pub fn tile_building(&self, tile: TileId) -> Option<TileBuilding> {
        self.tile_buildings.get(tile.index()).copied().flatten()
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    pub fn unit_at(&self, tile: TileId) -> Option<&Unit> {
        self.units.iter().find(|u| u.tile == tile)
    }

    /// All units currently standing on `tile` (up to [`balance::MAX_UNITS_PER_TILE`] friendly units).
    pub fn units_at(&self, tile: TileId) -> impl Iterator<Item = &Unit> + '_ {
        self.units.iter().filter(move |u| u.tile == tile)
    }

    pub fn tile_unit_count(&self, tile: TileId) -> usize {
        self.units.iter().filter(|u| u.tile == tile).count()
    }

    /// Up to `6` friendly Skeletons currently sharing `necro_id`'s tile (which ride with it when it moves).
    pub fn necro_carried_skeletons(&self, owner: PlayerId, necro_id: UnitId) -> Vec<UnitId> {
        let Some(necro) = self.unit(necro_id) else {
            return Vec::new();
        };
        if necro.owner != owner || necro.kind != UnitKind::Necromancer {
            return Vec::new();
        }
        let mut skels: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == owner && u.kind == UnitKind::Skeleton && u.tile == necro.tile)
            .map(|u| u.id)
            .collect();
        skels.sort();
        skels.truncate(self.necro_retinue_max() as usize);
        skels
    }

    /// True if `moving_count` friendly units belonging to `player` (excluding `exclude` from the count)
    /// may stand on or pass through `tile`.
    ///
    /// When `ignore_feral_skeletons` is true (movement), uncontrolled solo feral Skeletons on `tile`
    /// do not block entry (excess feral Skeletons are crumbled on landing). When false (spawning),
    /// all friendly units count strictly against `max_units_per_tile`.
    pub fn can_stack_count_on(
        &self,
        player: PlayerId,
        exclude: &[UnitId],
        moving_count: usize,
        tile: TileId,
        ignore_feral_skeletons: bool,
    ) -> bool {
        if tile.index() >= self.board.tiles.len() || self.robber_at(tile).is_some() {
            return false;
        }
        let mut friendly_count = 0usize;
        for u in self.units_at(tile) {
            if exclude.contains(&u.id) {
                continue;
            }
            if !self.are_allies(u.owner, player) {
                return false;
            }
            if ignore_feral_skeletons && self.is_feral_skeleton(u) {
                continue;
            }
            friendly_count += 1;
        }
        friendly_count + moving_count <= balance::max_units_per_tile(self.faction_of(player))
    }

    /// True if a single unit belonging to `player` (optionally excluding `exclude` from the count)
    /// may stand on or pass through `tile`: no robber, no enemy units, and room within the faction's
    /// stacking limit (`3` Human, `7` Undead). When `exclude` is `Some` (movement), feral Skeletons
    /// do not block entry; when `None` (spawning), all friendly units count strictly.
    pub fn can_stack_unit_on(&self, player: PlayerId, exclude: Option<UnitId>, tile: TileId) -> bool {
        match exclude {
            Some(id) => self.can_stack_count_on(player, &[id], 1, tile, true),
            None => self.can_stack_count_on(player, &[], 1, tile, false),
        }
    }

    /// Crumbles excess previously-standing feral Skeletons on `tile` after friendly unit(s) land there,
    /// keeping total tile occupancy within `max_units_per_tile` while preserving as many as fit.
    pub(super) fn crumble_overflow_feral_skeletons(
        &mut self,
        player: PlayerId,
        tile: TileId,
        preexisting_ferals: &[UnitId],
    ) {
        let max_stack = balance::max_units_per_tile(self.faction_of(player));
        let total = self.units_at(tile).count();
        if total <= max_stack {
            return;
        }
        let mut excess = total - max_stack;
        for &fid in preexisting_ferals {
            if excess == 0 {
                break;
            }
            if self.unit(fid).is_some_and(|u| u.tile == tile && u.kind == UnitKind::Skeleton) {
                self.fall_inner(fid, false);
                excess -= 1;
            }
        }
    }

    pub fn bone_pile_at(&self, tile: TileId) -> Option<&BonePile> {
        self.bone_piles.iter().find(|bp| bp.tile == tile)
    }

    pub fn diseased_tile_at(&self, tile: TileId) -> Option<&DiseasedTile> {
        self.diseased_tiles.iter().find(|dt| dt.tile == tile)
    }

    /// True if `player` controls an active Salt-Crypt (unlocking Wraith auto-spawning on Necromancers).
    pub fn has_active_salt_crypt(&self, player: PlayerId) -> bool {
        self.tile_buildings.iter().flatten().any(|tb| {
            tb.owner == player && tb.kind == TileBuildingKind::SaltCrypt && tb.inactive.is_none()
        })
    }

    /// True when Summer's High Sun dries out Drowned Ground healing.
    pub fn is_dried_mist(&self) -> bool {
        self.season.current == Season::Summer
    }

    /// Active hex pull radius around friendly Necromancers (`1` tile — adjacent solo Skeletons auto-pull in at end of turn).
    pub fn necro_pull_radius(&self) -> u32 {
        balance::NECROMANCER_PULL_RADIUS
    }

    /// True when `tile` lies within an Undead `player`'s Barrow or Bonekeep influence zone (Drowned Ground).
    pub fn is_drowned_ground(&self, player: PlayerId, tile: TileId) -> bool {
        self.is_undead(player) && self.local_unlock_tier(player, tile).is_some()
    }

    /// Returns the first Undead player whose Barrow/Bonekeep turns `tile` into Drowned Ground.
    pub fn drowned_ground_owner(&self, tile: TileId) -> Option<PlayerId> {
        self.players.iter().find(|p| p.faction == Faction::Undead && self.is_drowned_ground(p.id, tile)).map(|p| p.id)
    }

    /// True if `tile` or an adjacent tile holds an active `RuneVault` owned by `player`.
    pub fn is_near_active_rune_vault(&self, player: PlayerId, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() {
            return false;
        }
        std::iter::once(tile).chain(self.board.tile(tile).neighbors.iter().copied()).any(|t| {
            self.tile_building(t).is_some_and(|tb| {
                tb.owner == player && tb.kind == TileBuildingKind::RuneVault && tb.inactive.is_none()
            })
        })
    }

    /// True when `tile` touches a friendly Barrow (`Town`) or Bonekeep (`City`).
    pub fn is_barrow_or_bonekeep_adjacent(&self, player: PlayerId, tile: TileId) -> bool {
        tile.index() < self.board.tiles.len()
            && self.board.tile(tile).vertices.iter().any(|&v| {
                self.building(v).is_some_and(|b| b.owner == player && b.kind.is_settlement())
            })
    }

    /// Maximum Skeletons a Necromancer can carry & auto-raise onto its tile (`6`).
    pub fn necro_retinue_max(&self) -> u32 {
        balance::NECROMANCER_RETINUE_BASE
            + if self.season.current == Season::Winter { balance::NECROMANCER_RETINUE_WINTER_BONUS } else { 0 }
    }

    /// Number of Skeletons currently carried on `necro_id`'s tile (clamped to `necro_retinue_max`).
    pub fn necro_retinue_used(&self, necro_id: UnitId) -> u32 {
        let Some(necro) = self.unit(necro_id) else {
            return 0;
        };
        if necro.kind != UnitKind::Necromancer {
            return 0;
        }
        self.necro_carried_skeletons(necro.owner, necro_id).len() as u32
    }

    /// Total living Skeletons owned by `owner` across the entire map (both herded and feral/wandering).
    pub fn player_skeleton_count(&self, owner: PlayerId) -> u32 {
        self.units
            .iter()
            .filter(|u| u.owner == owner && u.kind == UnitKind::Skeleton)
            .count() as u32
    }

    /// Total Skeleton cap for `owner` (`6 × living Necromancers`); wandering Skeletons count toward this cap.
    pub fn player_skeleton_cap(&self, owner: PlayerId) -> u32 {
        let necros = self
            .units
            .iter()
            .filter(|u| u.owner == owner && u.kind == UnitKind::Necromancer)
            .count() as u32;
        necros * self.necro_retinue_max()
    }

    /// True when `unit` is a solo (feral) Skeleton not sharing a tile with any friendly Necromancer.
    /// Feral Skeletons cannot be commanded by their owner; at end of turn they may wander randomly and bite nearby targets.
    pub fn is_feral_skeleton(&self, unit: &Unit) -> bool {
        if unit.kind != UnitKind::Skeleton {
            return false;
        }
        !self.units_at(unit.tile).any(|n| n.owner == unit.owner && n.kind == UnitKind::Necromancer)
    }

    pub fn robber(&self, id: RobberId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.id == id)
    }

    pub fn robber_at(&self, tile: TileId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.tile == tile)
    }

    pub fn spider_web_at(&self, tile: TileId) -> Option<&SpiderWeb> {
        self.spider_webs.iter().find(|w| w.tile == tile)
    }

    /// The shared hex edge between two adjacent tiles, if any.
    pub fn shared_edge(&self, a: TileId, b: TileId) -> Option<EdgeId> {
        let ea = &self.board.tile(a).edges;
        let eb = &self.board.tile(b).edges;
        ea.iter().copied().find(|e| eb.contains(e))
    }

    /// True when `edge` is currently split by an active Stone Giant seismic crack.
    pub fn is_edge_cracked(&self, edge: EdgeId) -> bool {
        self.earth_cracks.iter().any(|c| c.edges.contains(&edge))
    }

    /// True when adjacent tiles `a` and `b` are separated by an active seismic crack.
    pub fn are_tiles_separated_by_crack(&self, a: TileId, b: TileId) -> bool {
        self.shared_edge(a, b).is_some_and(|e| self.is_edge_cracked(e))
    }

    /// Normalized crack openness (`0.0` = sealed, `1.0` = freshly split) for rendering
    /// gradual per-turn healing along `edge`.
    pub fn edge_crack_openness(&self, edge: EdgeId) -> f32 {
        self.earth_cracks
            .iter()
            .filter(|c| c.edges.contains(&edge) && c.total_rounds > 0)
            .map(|c| (c.rounds_remaining as f32 / c.total_rounds as f32).clamp(0.0, 1.0))
            .fold(0.0_f32, f32::max)
    }

    /// Maximum simultaneous Spiders allowed on this island.
    pub fn max_spider_cap(&self) -> u32 {
        if self.board.tiles.len() >= balance::LARGE_MAP_CREATURE_TILES { 2 } else { 1 }
    }

    /// Maximum simultaneous Stone Giants allowed on this island.
    pub fn max_stone_giant_cap(&self) -> u32 {
        if self.board.tiles.len() >= balance::LARGE_MAP_CREATURE_TILES { 2 } else { 1 }
    }

    pub fn enchantment_at(&self, tile: TileId) -> Option<&Enchantment> {
        self.enchantments.iter().find(|e| e.touches(tile))
    }

    pub fn spells_on_board(&self) -> bool {
        !self.enchantments.is_empty()
    }

    pub fn robber_may_enter(&self, tile: TileId) -> bool {
        !self.occupied(tile)
    }

    pub fn has_city(&self, player: PlayerId) -> bool {
        self.buildings.iter().flatten().any(|b| b.owner == player && b.kind == BuildingKind::City)
    }

    pub fn occupied(&self, tile: TileId) -> bool {
        self.unit_at(tile).is_some() || self.robber_at(tile).is_some()
    }

    pub fn item_at(&self, tile: TileId) -> Option<&Item> {
        self.items.iter().find(|i| i.tile == tile)
    }

    pub fn item_may_appear(&self, tile: TileId) -> bool {
        !self.occupied(tile) && self.item_at(tile).is_none()
    }

    pub fn hide_items(&mut self) {
        for item in &mut self.items {
            if !item.revealed {
                item.kind = None;
            }
        }
    }

    pub fn structure_entry(&self, tile: TileId) -> Option<&Structure> {
        self.structures.iter().find(|s| s.tile == tile)
    }

    pub fn structure_at(&self, tile: TileId) -> Option<StructureKind> {
        self.structure_entry(tile).map(|s| s.kind)
    }

    /// Persistent owner of the structure on `tile`, if any.
    pub fn structure_holder(&self, tile: TileId) -> Option<PlayerId> {
        self.structure_entry(tile).and_then(|s| s.owner)
    }

    /// Player currently standing on `tile` to capture (or steal) its structure after 1 turn.
    pub fn structure_capturer(&self, tile: TileId) -> Option<PlayerId> {
        let st = self.structure_entry(tile)?;
        if let Some(cap) = st.capturing
            && self.units_at(tile).any(|u| u.owner == cap && !u.is_webbed())
            && !st.owner.is_some_and(|o| self.are_allies(o, cap))
        {
            return Some(cap);
        }
        self.units_at(tile)
            .find(|u| !u.is_webbed() && !st.owner.is_some_and(|o| self.are_allies(o, u.owner)))
            .map(|u| u.owner)
    }

    /// True if `tile` holds a structure already owned by `player` or an ally.
    pub fn structure_owned_by_ally(&self, tile: TileId, player: PlayerId) -> bool {
        self.structure_holder(tile).is_some_and(|o| self.are_allies(o, player))
    }

    /// True if a bandit or enemy unit is standing on `tile`, contesting `owner`'s structure harvest.
    pub fn structure_contested_for(&self, tile: TileId, owner: PlayerId) -> bool {
        self.robber_at(tile).is_some_and(|r| r.kind.raids_tiles())
            || self.units_at(tile).any(|u| !u.is_webbed() && !self.are_allies(u.owner, owner))
    }

    pub fn is_shrine(&self, tile: TileId) -> bool {
        self.structure_at(tile) == Some(StructureKind::Shrine)
    }

    pub fn wards_over(&self, tile: TileId) -> impl Iterator<Item = &Enchantment> + '_ {
        self.enchantments.iter().filter(move |e| {
            e.spell.is_ward()
                && (e.tile == tile || (e.spell.is_area_ward() && self.board.are_adjacent(e.tile, tile)))
        })
    }

    pub fn warded_against(&self, tile: TileId, player: PlayerId) -> bool {
        self.wards_over(tile).any(|e| !self.are_allies(e.caster, player))
    }

    pub fn total_settlements(&self) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.kind.is_settlement()).count() as u32
    }

    pub fn player_settlements(&self, player: PlayerId) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.owner == player && b.kind.is_settlement()).count() as u32
    }

    /// Hard population cap on bandits alive simultaneously to prevent runaway spawning.
    pub fn max_robber_cap(&self) -> u32 {
        ((self.board.tiles.len() as u32) / balance::ROBBER_CAP_TILES_DIVISOR)
            .clamp(balance::MIN_ROBBER_CAP, balance::MAX_ROBBERS_HARD_CAP)
    }

    pub fn robber_capacity(&self) -> u32 {
        let base = self.total_settlements() / balance::SETTLEMENTS_PER_ROBBER
            + self.board.tiles.len() as u32 / balance::TILES_PER_EXTRA_ROBBER;
        (base + self.seasonal_modifiers().robber_cap_bonus).min(self.max_robber_cap())
    }

    /// Effective movement / action points per turn for a base unit of `kind` under current seasonal modifiers.
    pub fn unit_max_ap(&self, kind: UnitKind) -> u32 {
        self.seasonal_modifiers().apply_unit_movement_for(kind.max_ap(), self.season.current, kind.faction())
    }

    /// Effective movement / action points per turn for a specific `unit` (including veterancy AP bonuses).
    pub fn unit_max_ap_for(&self, unit: &Unit) -> u32 {
        self.seasonal_modifiers()
            .apply_unit_movement_for(unit.base_max_ap(), self.season.current, self.faction_of(unit.owner))
    }

    /// Effective per-turn upkeep for a unit of `kind` under current seasonal modifiers.
    pub fn unit_upkeep_effective(&self, kind: UnitKind) -> Resources {
        self.seasonal_modifiers().apply_unit_upkeep(balance::unit_upkeep(kind), kind.is_military())
    }

    /// Effective per-turn upkeep for a special tile building of `kind` under current seasonal modifiers.
    pub fn tile_building_upkeep_effective(&self, kind: TileBuildingKind) -> Resources {
        let is_military_spawner = kind.recruits().is_some_and(UnitKind::is_military);
        self.seasonal_modifiers().apply_building_upkeep(balance::tile_building_upkeep(kind), is_military_spawner)
    }

    /// Effective construction cost for a Road under current seasonal modifiers.
    pub fn road_cost(&self) -> Resources {
        self.seasonal_modifiers().apply_construction_cost(balance::ROAD_COST)
    }

    /// Effective construction cost for an Outpost under current seasonal modifiers.
    pub fn outpost_cost(&self) -> Resources {
        self.seasonal_modifiers().apply_construction_cost(balance::OUTPOST_COST)
    }

    /// Effective upgrade target & cost for a corner building under current seasonal modifiers.
    pub fn upgrade_cost(&self, from: BuildingKind) -> Option<(BuildingKind, Resources)> {
        let (to, base) = from.upgrade()?;
        Some((to, self.seasonal_modifiers().apply_construction_cost(base)))
    }

    /// Effective construction cost for a special tile building under current seasonal modifiers.
    pub fn tile_building_cost(&self, kind: TileBuildingKind) -> Resources {
        self.seasonal_modifiers().apply_construction_cost(kind.cost())
    }

    pub fn winner(&self) -> Option<PlayerId> {
        match self.phase {
            Phase::Finished { winner, .. } => Some(winner),
            _ => None,
        }
    }

    pub fn is_active(&self, player: PlayerId) -> bool {
        !matches!(self.phase, Phase::Finished { .. }) && self.current == player && !self.is_inactive_player(player)
    }

    /// The locked starting home island tiles for `player` (empty on unrestricted shapes).
    pub fn home_island(&self, player: PlayerId) -> &[TileId] {
        self.home_islands.get(player.index()).map(Vec::as_slice).unwrap_or(&[])
    }

    /// True when `v` is allowed as a setup building site for `player` under any
    /// home-island restriction (always true when `home_islands` is empty).
    pub fn is_setup_vertex_on_home_island(&self, player: PlayerId, v: VertexId) -> bool {
        let home = self.home_island(player);
        home.is_empty() || self.board.vertex(v).tiles.iter().any(|t| home.contains(t))
    }

    /// True when `e` touches `player`'s locked home island (always true when unrestricted).
    pub fn is_setup_edge_on_home_island(&self, player: PlayerId, e: EdgeId) -> bool {
        let home = self.home_island(player);
        home.is_empty() || self.board.edge(e).tiles.iter().any(|t| home.contains(t))
    }

    pub fn setup_vertices(&self, player: PlayerId) -> Vec<VertexId> {
        match self.phase {
            Phase::Setup { step, placing: SetupPlacing::Building } if self.current == player => {
                let town = self.setup_building_kind(step).is_settlement();
                self.board
                    .vertices
                    .iter()
                    .map(|v| v.id)
                    .filter(|&v| {
                        self.building(v).is_none()
                            && self.is_setup_vertex_on_home_island(player, v)
                            && !(town && self.settlement_nearby(v))
                            && self.board.vertex(v).edges.iter().any(|&e| self.road(e).is_none())
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn setup_edges(&self, player: PlayerId) -> Vec<EdgeId> {
        match self.phase {
            Phase::Setup { placing: SetupPlacing::Road { from }, .. } if self.current == player => {
                let free: Vec<EdgeId> =
                    self.board.vertex(from).edges.iter().copied().filter(|&e| self.road(e).is_none()).collect();
                if self.home_island(player).is_empty() {
                    return free;
                }
                let on_home: Vec<EdgeId> =
                    free.iter().copied().filter(|&e| self.is_setup_edge_on_home_island(player, e)).collect();
                if on_home.is_empty() { free } else { on_home }
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn require_turn(&self, player: PlayerId) -> Result<(), RuleError> {
        match self.phase {
            Phase::Finished { .. } => Err(RuleError::GameOver),
            Phase::Setup { .. } => Err(RuleError::SetupInProgress),
            Phase::Playing if self.is_eliminated(player) => Err(RuleError::PlayerEliminated),
            Phase::Playing if self.current != player => Err(RuleError::NotYourTurn),
            Phase::Playing => Ok(()),
        }
    }

    pub(super) fn require_funds(&self, player: PlayerId, cost: &Resources) -> Result<(), RuleError> {
        let have = &self.players[player.index()].resources;
        if have.covers(cost) {
            Ok(())
        } else if have.mana < cost.mana
            && Resource::TRADEABLE.iter().all(|&r| have.get(r) >= cost.get(r))
        {
            Err(RuleError::InsufficientMana)
        } else {
            Err(RuleError::CannotAfford)
        }
    }

    // ----- Actions -----

    pub fn apply(&mut self, player: PlayerId, action: Action, rng: &mut Rng) -> Result<(), RuleError> {
        if player.index() >= self.players.len() {
            return Err(RuleError::NoSuchPlayer);
        }
        let result = match action {
            Action::SetupBuilding(v) => self.setup_building(player, v),
            Action::SetupRoad(e) => self.setup_road(player, e, rng),
            Action::BuildRoad(e) => {
                self.can_build_road(player, e)?;
                let cost = self.road_cost();
                self.pay(player, &cost);
                self.roads[e.index()] = Some(Road { owner: player, hp: balance::ROAD_HP });
                self.log(Event::BuiltRoad { player, edge: e });
                Ok(())
            }
            Action::BuildOutpost(v) => self.build_outpost(player, v),
            Action::UpgradeTown(v) => self.upgrade(player, v, BuildingKind::Town),
            Action::UpgradeCity(v) => self.upgrade(player, v, BuildingKind::City),
            Action::BuildTileBuilding { kind, tile } => {
                self.can_build_tile_building(player, kind, tile)?;
                let cost = self.tile_building_cost(kind);
                self.pay(player, &cost);
                self.tile_buildings[tile.index()] = Some(TileBuilding::new(player, kind));
                self.adopt_orphaned_units(player, RecruitSource::TileBuilding(tile));
                self.log(Event::TileBuildingBuilt { player, tile, kind });
                Ok(())
            }
            Action::SetTileBuildingPaused { tile, paused } => self.set_tile_building_paused(player, tile, paused),
            Action::MoveUnit { unit, to } => self.move_unit(player, unit, to, rng),
            Action::MoveUnits { units, to } => self.move_units(player, &units, to, rng),
            Action::Attack { unit, target } => self.attack(player, unit, target),
            Action::Repair { unit, target } => self.repair(player, unit, target),
            Action::NecromancerHeal { unit } => self.necromancer_heal(player, unit),
            Action::UpgradeMage { unit, branch } => self.upgrade_mage(player, unit, branch),
            Action::LayBlockade { unit } => {
                self.can_lay_blockade(player, unit)?;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.blockade = Some(Blockade::Holding);
                u.ap = 0;
                u.action_ready = false;
                u.move_anchor = None;
                let tile = u.tile;
                self.log(Event::BlockadeLaid { player, unit, tile });
                Ok(())
            }
            Action::LiftBlockade { unit } => {
                self.can_lift_blockade(player, unit)?;
                let free_after = self.round + balance::BLOCKADE_LIFT_ROUNDS;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.blockade = Some(Blockade::Lifting { free_after });
                u.ap = 0;
                u.action_ready = false;
                u.move_anchor = None;
                let tile = u.tile;
                self.log(Event::BlockadeLifting { player, unit, tile, free_after });
                Ok(())
            }
            Action::CastSpell { spell, tiles } => self.cast(player, spell, &tiles),
            Action::CastMageSpell { unit, spell, target } => self.cast_mage_spell(player, unit, spell, target),
            Action::ProposeTrade { to, give, want } => self.propose_trade(player, to, give, want),
            Action::CancelTrade => self.cancel_trade(player),
            Action::AcceptTrade => self.accept_trade(player),
            Action::DeclineTrade => self.decline_trade(player),
            Action::CounterTrade { give, want } => self.counter_trade(player, give, want),
            Action::ConfirmTrade { with } => self.confirm_trade(player, with),
            Action::TradeWithBank { give, get } => self.trade_with_bank(player, give, get),
            Action::TradeAtMarket { tile, get } => self.trade_at_market(player, tile, get),
            Action::TideOffering => self.tide_offering(player),
            Action::ProposeRecurringTrade { to, give, want } => self.propose_recurring_trade(player, to, give, want),
            Action::AcceptRecurringTrade => self.accept_recurring_trade(player),
            Action::DeclineRecurringTrade => self.decline_recurring_trade(player),
            Action::CancelRecurringTrade { id } => self.cancel_recurring_trade(player, id),
            Action::EndTurn => {
                self.require_turn(player)?;
                self.end_turn(rng);
                Ok(())
            }
            Action::Forfeit => self.forfeit(player, rng),
        };
        if result.is_ok() && matches!(self.phase, Phase::Playing) {
            self.sync_koth_hold();
            self.check_dominion_victory();
        }
        result
    }

    /// Moves a single unit `unit` to `to` (for a Necromancer, moves ONLY the Necromancer,
    /// leaving any Skeletons on its tile behind; use `Action::MoveUnits` to carry Skeletons along).
    fn move_unit(&mut self, player: PlayerId, unit: UnitId, to: TileId, rng: &mut Rng) -> Result<(), RuleError> {
        let dist = self.move_distance(player, unit, to)?;
        let preexisting_ferals: Vec<UnitId> = self
            .units_at(to)
            .filter(|u| u.id != unit && self.are_allies(u.owner, player) && self.is_feral_skeleton(u))
            .map(|u| u.id)
            .collect();
        let (from, new_anchor, new_ap, can_collect, is_necro) = {
            let u = self.unit(unit).expect("checked");
            let anchor = u.move_anchor.unwrap_or(MoveAnchor { origin: u.tile, ap_at_origin: u.ap });
            let new_ap = anchor.ap_at_origin - dist;
            let new_anchor = if to == anchor.origin { None } else { Some(anchor) };
            (u.tile, new_anchor, new_ap, u.kind.can_collect_items(), u.kind == UnitKind::Necromancer)
        };
        let collects_or_tramples_feral = !preexisting_ferals.is_empty()
            && (is_necro || self.units_at(to).count() + 1 > balance::max_units_per_tile(self.faction_of(player)));
        let clears_bone_pile = !self.is_undead(player) && self.bone_pile_at(to).is_some();
        let hits_web = self.spider_web_at(to).is_some();
        let locks_move =
            hits_web
                || self.warded_against(to, player)
                || (can_collect && self.item_at(to).is_some())
                || clears_bone_pile
                || collects_or_tramples_feral;
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.tile = to;
        u.ap = if hits_web { 0 } else { new_ap };
        if hits_web {
            u.action_ready = false;
        }
        u.move_anchor = if locks_move { None } else { new_anchor };
        self.crumble_overflow_feral_skeletons(player, to, &preexisting_ferals);
        self.clear_abandoned_capture(from, player);
        self.log(Event::UnitMoved { player, unit, from, to });
        if hits_web {
            self.snare_units_in_web(player, &[unit], to);
            return Ok(());
        }
        if !self.ward_hits_unit(player, unit, to) {
            return Ok(());
        }
        if clears_bone_pile {
            self.bone_piles.retain(|bp| bp.tile != to);
            self.log(Event::BonePileCleared { player, tile: to });
        }
        self.pick_up(player, unit, to, rng);
        if self.unit(unit).is_some() {
            self.arrived(player, unit, to);
        }
        Ok(())
    }

    /// Moves a group of friendly units atomically to `to`.
    /// When `units` includes friendly Necromancer(s) alongside Skeletons on the same tile
    /// (up to 6 Skeletons per moving Necromancer), the Skeletons ride with the Necromancer(s)
    /// and any overflow feral Skeletons on `to` are crumbled out of the way.
    fn move_units(&mut self, player: PlayerId, units: &[UnitId], to: TileId, rng: &mut Rng) -> Result<(), RuleError> {
        self.can_move_group(player, units, to)?;
        let mut trial = self.clone();
        let mut trial_rng = rng.clone();

        let preexisting_ferals: Vec<UnitId> = trial
            .units_at(to)
            .filter(|u| !units.contains(&u.id) && trial.are_allies(u.owner, player) && trial.is_feral_skeleton(u))
            .map(|u| u.id)
            .collect();
        let will_overflow_feral = trial.units_at(to).filter(|u| !units.contains(&u.id)).count() + units.len()
            > balance::max_units_per_tile(trial.faction_of(player));

        let mut movers: Vec<UnitId> = Vec::new();
        let mut riding_skels: Vec<(UnitId, TileId)> = Vec::new();
        for &uid in units {
            let u = trial.unit(uid).expect("checked");
            if u.kind == UnitKind::Skeleton {
                riding_skels.push((uid, u.tile));
            } else {
                movers.push(uid);
            }
        }

        // Compute each mover's distance against the full group footprint before mutating positions.
        let mut mover_plans: Vec<(UnitId, TileId, Option<MoveAnchor>, u32, bool, bool)> = Vec::new();
        for &uid in &movers {
            let dist = trial.move_distance_for_group(player, uid, units, to)?;
            let u = trial.unit(uid).expect("checked");
            let anchor = u.move_anchor.unwrap_or(MoveAnchor { origin: u.tile, ap_at_origin: u.ap });
            let new_ap = anchor.ap_at_origin - dist;
            let new_anchor = if to == anchor.origin { None } else { Some(anchor) };
            mover_plans.push((uid, u.tile, new_anchor, new_ap, u.kind.can_collect_items(), u.kind == UnitKind::Necromancer));
        }

        let clears_bone_pile = !trial.is_undead(player) && trial.bone_pile_at(to).is_some();
        let warded = trial.warded_against(to, player);
        let has_item = trial.item_at(to).is_some();
        let hits_web = trial.spider_web_at(to).is_some();

        for (uid, from, new_anchor, new_ap, can_collect, is_necro) in &mover_plans {
            let locks = hits_web
                || warded
                || (*can_collect && has_item)
                || clears_bone_pile
                || will_overflow_feral
                || (*is_necro && !preexisting_ferals.is_empty())
                || (*is_necro && !riding_skels.is_empty());
            if let Some(u) = trial.units.iter_mut().find(|u| u.id == *uid) {
                u.tile = to;
                u.ap = if hits_web { 0 } else { *new_ap };
                if hits_web {
                    u.action_ready = false;
                }
                u.move_anchor = if locks { None } else { *new_anchor };
            }
            trial.clear_abandoned_capture(*from, player);
            trial.log(Event::UnitMoved { player, unit: *uid, from: *from, to });
        }
        for &(sid, from) in &riding_skels {
            if let Some(s) = trial.units.iter_mut().find(|u| u.id == sid) {
                s.tile = to;
                s.move_anchor = None;
                if hits_web {
                    s.ap = 0;
                    s.action_ready = false;
                }
            }
            trial.clear_abandoned_capture(from, player);
            trial.log(Event::UnitMoved { player, unit: sid, from, to });
        }

        // Crumble any overflow preexisting feral Skeletons on `to` so total stays <= max_units_per_tile.
        trial.crumble_overflow_feral_skeletons(player, to, &preexisting_ferals);

        if hits_web {
            let mut trapped: Vec<UnitId> = mover_plans.iter().map(|(uid, ..)| *uid).collect();
            trapped.extend(riding_skels.iter().map(|&(sid, _)| sid));
            trial.snare_units_in_web(player, &trapped, to);
            *self = trial;
            *rng = trial_rng;
            return Ok(());
        }

        // Apply ward hits, bone pile clearing, item pickups, and structure arrival.
        let mut bone_cleared = false;
        for (uid, _, _, _, _, _) in &mover_plans {
            if !trial.ward_hits_unit(player, *uid, to) {
                continue;
            }
            if clears_bone_pile && !bone_cleared {
                trial.bone_piles.retain(|bp| bp.tile != to);
                trial.log(Event::BonePileCleared { player, tile: to });
                bone_cleared = true;
            }
            trial.pick_up(player, *uid, to, &mut trial_rng);
            if trial.unit(*uid).is_some() {
                trial.arrived(player, *uid, to);
            }
        }
        for &(sid, _) in &riding_skels {
            let _ = trial.ward_hits_unit(player, sid, to);
        }

        *self = trial;
        *rng = trial_rng;
        Ok(())
    }

    fn forfeit(&mut self, player: PlayerId, rng: &mut Rng) -> Result<(), RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_forfeited(player) {
            return Err(RuleError::AlreadyForfeited);
        }
        if self.is_eliminated(player) {
            return Err(RuleError::PlayerEliminated);
        }
        self.players[player.index()].forfeited = true;
        self.log(Event::PlayerForfeited { player });
        self.cancel_all_recurring_for_player(player);
        if let Some(offer) = self.trade.as_ref() {
            if offer.from == player {
                self.trade = None;
            } else if offer.to.is_none_or(|to| to == player) {
                if let Some(offer) = self.trade.as_mut() {
                    offer.set_answer(player, Answer::Decline);
                }
                let done = self.trade.as_ref().is_some_and(|offer| {
                    let recips = self.trade_recipients(offer);
                    recips.is_empty() || recips.iter().all(|&p| offer.answer(p) == Some(Answer::Decline))
                });
                if done {
                    self.trade = None;
                }
            }
        }
        if self.check_last_survivor_victory() {
            return Ok(());
        }
        if self.current == player {
            match self.phase {
                Phase::Setup { step, .. } => self.advance_setup(step + 1, rng),
                Phase::Playing => self.end_turn(rng),
                Phase::Finished { .. } => {}
            }
        }
        Ok(())
    }

    fn finish_match(&mut self, winner: PlayerId, reason: VictoryReason) {
        self.phase = Phase::Finished { winner, reason };
        self.trade = None;
        self.pending_recurring_trade = None;
        self.log(Event::Won { player: winner, reason });
    }

    /// Weighted settlement score for [`WinCondition::Dominion`]:
    /// Outpost/Cairn = 1, Town/Barrow = 2, Castle/Bonekeep = 3.
    pub const fn building_dominion_points(kind: BuildingKind) -> u32 {
        match kind {
            BuildingKind::Outpost => 1,
            BuildingKind::Town => 2,
            BuildingKind::City => 3,
        }
    }

    /// Weighted Dominion settlement points currently owned by `player`.
    pub fn player_dominion_points(&self, player: PlayerId) -> u32 {
        self.buildings
            .iter()
            .flatten()
            .filter(|b| b.owner == player)
            .map(|b| Self::building_dominion_points(b.kind))
            .sum()
    }

    /// Combined Dominion settlement points across all active (non-eliminated, non-forfeited)
    /// players on `team`.
    pub fn team_dominion_points(&self, team: TeamId) -> u32 {
        self.active_players()
            .into_iter()
            .filter(|&p| self.team_of(p) == team)
            .map(|p| self.player_dominion_points(p))
            .sum()
    }

    /// Returns `(my_team_pts, best_rival_team_pts, target_lead)` when `WinCondition::Dominion` is active.
    pub fn dominion_status(&self, player: PlayerId) -> Option<(u32, u32, u32)> {
        let WinCondition::Dominion { lead } = self.win_condition else {
            return None;
        };
        let my_team = self.team_of(player);
        let my_pts = self.team_dominion_points(my_team);
        let best_rival = self
            .active_teams()
            .into_iter()
            .filter(|&t| t != my_team)
            .map(|t| self.team_dominion_points(t))
            .max()
            .unwrap_or(0);
        Some((my_pts, best_rival, lead))
    }

    /// Total number of Shrines on the island.
    pub fn shrine_count(&self) -> usize {
        self.structures.iter().filter(|s| s.kind == StructureKind::Shrine).count()
    }

    /// Number of Shrines currently owned by `team`.
    pub fn team_shrines_owned(&self, team: TeamId) -> usize {
        self.structures
            .iter()
            .filter(|s| {
                s.kind == StructureKind::Shrine
                    && s.owner.is_some_and(|owner| !self.is_inactive_player(owner) && self.team_of(owner) == team)
            })
            .count()
    }

    /// True when an opposing unit is standing on or actively capturing the Shrine at `tile`.
    pub fn shrine_contested_against(&self, tile: TileId, team: TeamId) -> bool {
        let enemy_unit = self
            .units
            .iter()
            .any(|u| u.tile == tile && !self.is_inactive_player(u.owner) && self.team_of(u.owner) != team);
        if enemy_unit {
            return true;
        }
        self.structures
            .iter()
            .find(|s| s.tile == tile && s.kind == StructureKind::Shrine)
            .and_then(|s| s.capturing)
            .is_some_and(|cap| !self.is_inactive_player(cap) && self.team_of(cap) != team)
    }

    /// Returns `Some(team)` if at least one Shrine exists and `team` owns every Shrine
    /// on the island with zero opposing units contesting any Shrine.
    pub fn uncontested_shrine_king_team(&self) -> Option<TeamId> {
        let mut shrines = self.structures.iter().filter(|s| s.kind == StructureKind::Shrine).peekable();
        let first_owner = shrines.peek()?.owner?;
        if self.is_inactive_player(first_owner) {
            return None;
        }
        let team = self.team_of(first_owner);
        for s in shrines {
            let owner = s.owner?;
            if self.is_inactive_player(owner) || self.team_of(owner) != team {
                return None;
            }
            if self.shrine_contested_against(s.tile, team) {
                return None;
            }
        }
        Some(team)
    }

    /// Returns `(my_team_shrines, total_shrines, koth_holder, my_shrines_contested)` under King of the Hill.
    pub fn koth_status(&self, player: PlayerId) -> Option<(usize, usize, Option<PlayerId>, bool)> {
        if !matches!(self.win_condition, WinCondition::KingOfTheHill) {
            return None;
        }
        let my_team = self.team_of(player);
        let total = self.shrine_count();
        let owned = self.team_shrines_owned(my_team);
        let contested = owned == total
            && total > 0
            && self
                .structures
                .iter()
                .filter(|s| s.kind == StructureKind::Shrine)
                .any(|s| self.shrine_contested_against(s.tile, my_team));
        Some((owned, total, self.koth_holder, contested))
    }

    pub(super) fn sync_koth_hold(&mut self) {
        if !matches!(self.phase, Phase::Playing) || !matches!(self.win_condition, WinCondition::KingOfTheHill) {
            self.koth_holder = None;
            return;
        }
        let Some(king_team) = self.uncontested_shrine_king_team() else {
            self.koth_holder = None;
            return;
        };
        if let Some(holder) = self.koth_holder
            && !self.is_inactive_player(holder)
            && self.team_of(holder) == king_team
        {
            return;
        }
        let holder = if !self.is_inactive_player(self.current) && self.team_of(self.current) == king_team {
            self.current
        } else {
            match self.active_players().into_iter().find(|&p| self.team_of(p) == king_team) {
                Some(p) => p,
                None => {
                    self.koth_holder = None;
                    return;
                }
            }
        };
        self.koth_holder = Some(holder);
    }

    pub(super) fn check_koth_turn_start_victory(&mut self, player: PlayerId) -> bool {
        if !matches!(self.phase, Phase::Playing) || !matches!(self.win_condition, WinCondition::KingOfTheHill) {
            return false;
        }
        let Some(holder) = self.koth_holder else {
            return false;
        };
        if holder != player {
            return false;
        }
        if self.uncontested_shrine_king_team() == Some(self.team_of(player)) {
            self.finish_match(player, VictoryReason::KingOfTheHill);
            true
        } else {
            self.koth_holder = None;
            false
        }
    }

    pub(super) fn check_dominion_victory(&mut self) -> bool {
        if !matches!(self.phase, Phase::Playing) {
            return false;
        }
        let WinCondition::Dominion { lead } = self.win_condition else {
            return false;
        };
        let teams = self.active_teams();
        if teams.len() < 2 {
            return false;
        }
        let mut scores: Vec<(TeamId, u32)> = teams.into_iter().map(|t| (t, self.team_dominion_points(t))).collect();
        scores.sort_by(|a, b| b.1.cmp(&a.1));
        let (top_team, top_pts) = scores[0];
        let second_pts = scores[1].1;
        if top_pts >= second_pts.saturating_add(lead) {
            let winner = if !self.is_inactive_player(self.current) && self.team_of(self.current) == top_team {
                self.current
            } else {
                self.active_players()
                    .into_iter()
                    .filter(|&p| self.team_of(p) == top_team)
                    .max_by_key(|&p| self.player_dominion_points(p))
                    .expect("winning team has an active player")
            };
            self.finish_match(winner, VictoryReason::Dominion { lead });
            true
        } else {
            false
        }
    }

    pub(super) fn check_last_survivor_victory(&mut self) -> bool {
        if matches!(self.phase, Phase::Finished { .. }) {
            return true;
        }
        let teams = self.active_teams();
        if teams.len() == 1 {
            let winning_team = teams[0];
            let winner = self
                .active_players()
                .into_iter()
                .find(|&p| self.team_of(p) == winning_team)
                .expect("active team has an active player");
            self.finish_match(winner, VictoryReason::LastSurvivor);
            true
        } else {
            false
        }
    }

    fn setup_building(&mut self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        let Phase::Setup { step, placing } = self.phase else {
            return Err(RuleError::NotSetup);
        };
        if self.current != player {
            return Err(RuleError::NotYourTurn);
        }
        if placing != SetupPlacing::Building {
            return Err(RuleError::InvalidTarget);
        }
        if v.index() >= self.buildings.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.building(v).is_some() {
            return Err(RuleError::VertexTaken);
        }
        if !self.is_setup_vertex_on_home_island(player, v) {
            return Err(RuleError::InvalidTarget);
        }
        let kind = self.setup_building_kind(step);
        if kind.is_settlement() && self.settlement_nearby(v) {
            return Err(RuleError::SettlementTooClose);
        }
        if !self.board.vertex(v).edges.iter().any(|&e| self.road(e).is_none()) {
            return Err(RuleError::EdgeTaken);
        }
        self.buildings[v.index()] = Some(Building::new(player, kind));
        self.phase = Phase::Setup { step, placing: SetupPlacing::Road { from: v } };
        self.log(Event::Built { player, vertex: v, kind });
        Ok(())
    }

    fn setup_road(&mut self, player: PlayerId, e: EdgeId, rng: &mut Rng) -> Result<(), RuleError> {
        let Phase::Setup { step, placing } = self.phase else {
            return Err(RuleError::NotSetup);
        };
        if self.current != player {
            return Err(RuleError::NotYourTurn);
        }
        let SetupPlacing::Road { from } = placing else {
            return Err(RuleError::InvalidTarget);
        };
        if e.index() >= self.roads.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.road(e).is_some() {
            return Err(RuleError::EdgeTaken);
        }
        if !self.board.edge(e).vertices.contains(&from) {
            return Err(RuleError::NotConnected);
        }
        if !self.setup_edges(player).contains(&e) {
            return Err(RuleError::InvalidTarget);
        }
        self.roads[e.index()] = Some(Road { owner: player, hp: balance::ROAD_HP });
        self.log(Event::BuiltRoad { player, edge: e });
        self.advance_setup(step + 1, rng);
        Ok(())
    }

    fn advance_setup(&mut self, from_step: usize, rng: &mut Rng) {
        let order = self.setup_order();
        let mut next = from_step;
        while next < order.len() && self.is_inactive_player(order[next]) {
            next += 1;
        }
        if next < order.len() {
            self.phase = Phase::Setup { step: next, placing: SetupPlacing::Building };
            self.current = order[next];
        } else {
            self.spawn_starting_villagers();
            self.top_up_items(0, rng);
            self.phase = Phase::Playing;
            self.round = 1;
            let first = self.active_players().into_iter().next().unwrap_or(PlayerId(0));
            self.begin_turn(first, rng);
        }
    }

    fn spawn_starting_villagers(&mut self) {
        let players = self.active_players();
        for player in players {
            let town_v = self
                .buildings
                .iter()
                .enumerate()
                .find_map(|(i, b)| {
                    b.filter(|b| b.owner == player && matches!(b.kind, BuildingKind::Town | BuildingKind::City))
                        .map(|_| VertexId(i as u16))
                });
            let outpost_v = self
                .buildings
                .iter()
                .enumerate()
                .find_map(|(i, b)| b.filter(|b| b.owner == player && b.kind == BuildingKind::Outpost).map(|_| VertexId(i as u16)));

            let town_tiles: Vec<TileId> = town_v.map(|v| self.board.vertex(v).tiles.clone()).unwrap_or_default();
            let outpost_tiles: Vec<TileId> = outpost_v.map(|v| self.board.vertex(v).tiles.clone()).unwrap_or_default();
            let all_tiles: Vec<TileId> = self.board.tile_ids().collect();

            for i in 0..balance::STARTING_VILLAGERS {
                let mut candidates: Vec<TileId> = Vec::new();
                if i % 2 == 0 {
                    candidates.extend_from_slice(&town_tiles);
                    candidates.extend_from_slice(&outpost_tiles);
                } else {
                    candidates.extend_from_slice(&outpost_tiles);
                    candidates.extend_from_slice(&town_tiles);
                }
                candidates.extend_from_slice(&all_tiles);

                let pick = candidates
                    .iter()
                    .copied()
                    .find(|&t| !self.occupied(t) && self.structure_at(t).is_none() && self.item_at(t).is_none())
                    .or_else(|| candidates.iter().copied().find(|&t| !self.occupied(t) && self.item_at(t).is_none()))
                    .or_else(|| {
                        candidates
                            .iter()
                            .copied()
                            .find(|&t| self.can_stack_unit_on(player, None, t) && self.structure_at(t).is_none())
                    })
                    .or_else(|| candidates.iter().copied().find(|&t| self.can_stack_unit_on(player, None, t)));

                if let Some(tile) = pick {
                    let id = UnitId(self.next_id());
                    let kind = UnitKind::civilian_for(self.faction_of(player));
                    let mut unit = Unit::new(id, player, kind, tile);
                    unit.recruit_origin = town_v.map(RecruitOrigin::Settlement);
                    self.units.push(unit);
                }
            }
        }
    }

    pub(super) fn end_turn(&mut self, rng: &mut Rng) {
        let ending = self.current;
        for unit in self.units.iter_mut().filter(|u| u.owner == ending) {
            unit.move_anchor = None;
        }
        // 1. Auto-pull solo Skeletons standing 1 tile adjacent to a friendly Necromancer onto its tile (up to cap 6).
        self.pull_adjacent_skeletons(ending);
        // 2. Remaining solo (feral) Skeletons randomly wander (35%) and may bite nearby enemies/own buildings (50%)
        //    BEFORE new end-of-turn spawns & Fallen Bones raises run.
        self.wander_feral_skeletons(ending, rng);
        // 3. End-of-turn automatic unit spawning for the player finishing their turn.
        self.spawn_units_for_player(ending);
        // Mark any unowned or enemy structures occupied by `ending` as capturing (1 full turn).
        self.begin_structure_captures(ending);
        let n = self.players.len();
        let mut idx = self.current.index();
        let mut wrapped = false;
        for _ in 0..n {
            idx = (idx + 1) % n;
            if idx == 0 {
                wrapped = true;
            }
            if !self.is_inactive_player(PlayerId(idx as u8)) {
                break;
            }
        }
        if wrapped {
            self.end_round(rng);
            self.round += 1;
        }
        self.begin_turn(PlayerId(idx as u8), rng);
    }

    /// Explicit deterministic turn start (GAME_DESIGN.md §9 Phase B).
    pub(super) fn begin_turn(&mut self, player: PlayerId, rng: &mut Rng) {
        self.current = player;
        self.bank_trades_this_turn = 0;
        self.tide_offering_used_this_turn = false;
        self.trade = None;
        self.pending_recurring_trade = None;
        let mods = self.seasonal_modifiers();
        let season = self.season.current;
        let faction = self.faction_of(player);
        let mut freed_from_web: Vec<(UnitId, TileId)> = Vec::new();
        for unit in self.units.iter_mut().filter(|u| u.owner == player) {
            if unit.webbed_turns > 0 {
                unit.webbed_turns -= 1;
                if unit.webbed_turns == 0 {
                    freed_from_web.push((unit.id, unit.tile));
                }
            }
            if unit.webbed_turns > 0 {
                unit.ap = 0;
                unit.action_ready = false;
            } else {
                unit.ap = mods.apply_unit_movement_for(unit.base_max_ap(), season, faction);
                unit.action_ready = true;
            }
            unit.attacked_this_turn = false;
            unit.cast_this_turn = false;
            unit.move_anchor = None;
        }
        self.log(Event::TurnStarted { player, round: self.round });
        for (unit, tile) in freed_from_web {
            self.log(Event::UnitFreedFromWeb { player, unit, tile });
        }

        if self.check_koth_turn_start_victory(player) {
            return;
        }
        self.apply_mire_curse_tick(player);
        self.apply_disease_tick(player);
        self.complete_structure_captures(player);
        self.harvest_turn(player, rng);
        self.resolve_upkeep(player);
        if matches!(self.phase, Phase::Finished { .. }) {
            return;
        }
        self.apply_undead_turn_start_effects(player);
        self.sync_koth_hold();
        self.check_dominion_victory();
    }

    /// Explicit deterministic end-of-round transition (GAME_DESIGN.md §9 Phase D).
    pub fn end_round(&mut self, rng: &mut Rng) {
        let round = self.round;
        self.settle_recurring_trades();
        self.expire_webs_and_cracks(round);
        self.advance_bandits(rng);
        self.expire_enchantments();
        self.expire_disease_and_bone_piles(round);
        self.tick_blockades();
        self.expire_and_replenish_items(rng);
        self.advance_season(rng);
        self.log(Event::RoundEnded { round });
    }

    pub(super) fn pay(&mut self, player: PlayerId, cost: &Resources) {
        self.players[player.index()].resources.remove(cost);
    }

    pub(super) fn next_id(&mut self) -> u32 {
        let id = self.next_piece_id;
        self.next_piece_id += 1;
        id
    }

    pub(super) fn record_event_stats(&mut self, event: &Event) {
        let round = self.round;
        fn bump(players: &mut [Player], p: PlayerId, f: impl FnOnce(&mut PlayerStats)) {
            if let Some(pl) = players.get_mut(p.index()) {
                f(&mut pl.stats);
            }
        }
        match *event {
            Event::Produced { player, amount, .. }
            | Event::ManaGenerated { player, amount, .. }
            | Event::StructurePaid { player, amount, .. } => {
                bump(&mut self.players, player, |s| s.resources_gained += amount);
            }
            Event::SoulTollHarvested { player, mana, .. } | Event::TideOfferingPaid { player, mana, .. } => {
                bump(&mut self.players, player, |s| s.resources_gained += mana);
            }
            Event::WindfallPaid { player, gained } => {
                bump(&mut self.players, player, |s| s.resources_gained += gained.total());
            }
            Event::ItemFound { player, gained, .. } => {
                bump(&mut self.players, player, |s| s.resources_gained += gained.total());
            }
            Event::RobberKilled { by, bounty, .. } => {
                bump(&mut self.players, by, |s| {
                    s.bandits_killed += 1;
                    s.resources_gained += bounty.total();
                });
            }
            Event::UnitDied { player, .. } => {
                bump(&mut self.players, player, |s| s.units_lost += 1);
            }
            Event::Built { player, .. }
            | Event::Upgraded { player, .. }
            | Event::TileBuildingBuilt { player, .. } => {
                bump(&mut self.players, player, |s| s.buildings_built += 1);
            }
            Event::BuiltRoad { player, .. } => {
                bump(&mut self.players, player, |s| s.roads_built += 1);
            }
            Event::BuildingDestroyed { attacker, owner, .. }
            | Event::RoadDestroyed { attacker, owner, .. }
            | Event::TileBuildingDestroyed { attacker, owner, .. } => {
                if attacker != owner {
                    bump(&mut self.players, attacker, |s| s.buildings_razed += 1);
                }
            }
            Event::UnitSpawned { owner, .. } => {
                bump(&mut self.players, owner, |s| s.units_recruited += 1);
            }
            Event::Summoned { player, .. } => {
                bump(&mut self.players, player, |s| s.units_recruited += 1);
            }
            Event::SpellCast { player, .. } | Event::MageSpellCast { player, .. } => {
                bump(&mut self.players, player, |s| s.spells_cast += 1);
            }
            Event::StructureTaken { player, .. } => {
                bump(&mut self.players, player, |s| s.structures_captured += 1);
            }
            Event::Traded { from, to, .. } => {
                bump(&mut self.players, from, |s| s.trades_completed += 1);
                bump(&mut self.players, to, |s| s.trades_completed += 1);
            }
            Event::RecurringTradeSettled { party_a, party_b, .. } => {
                bump(&mut self.players, party_a, |s| s.trades_completed += 1);
                bump(&mut self.players, party_b, |s| s.trades_completed += 1);
            }
            Event::BankTraded { player, .. } => {
                bump(&mut self.players, player, |s| s.trades_completed += 1);
            }
            Event::PlayerEliminated { player, .. } | Event::PlayerForfeited { player } => {
                bump(&mut self.players, player, |s| {
                    if s.eliminated_round.is_none() {
                        s.eliminated_round = Some(round);
                    }
                });
            }
            _ => {}
        }
    }

    pub(super) fn log(&mut self, event: Event) {
        self.record_event_stats(&event);
        self.event_seq += 1;
        self.events.push(LoggedEvent { seq: self.event_seq, event });
        if self.events.len() > balance::EVENT_HISTORY {
            self.events.drain(..self.events.len() - balance::EVENT_HISTORY);
        }
    }
}

#[derive(Copy, Clone)]
pub(super) enum HarvestBlock {
    Robber,
    Blockade(PlayerId),
    Spell(Spell),
}
