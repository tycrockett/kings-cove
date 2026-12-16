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
    balance::{self, Settings},
    board::Board,
    contracts::{
        CombatTargetClass, InactiveReason, RecruitOrigin, RecruitSource, RecurringSkipReason, UnitDeficit,
        VictoryReason,
    },
    rng::Rng,
    types::{
        EdgeId, PlayerColor, PlayerId, RecurringTradeId, Resource, Resources, RobberId, TeamId, TileId, UnitId,
        VertexId,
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
        match self {
            BuildingKind::Outpost => "outpost",
            BuildingKind::Town => "town",
            BuildingKind::City => "castle",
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
    /// Town-tier: grants 2:1 bank exchange for underlying tile resource & unlocks recurring trades.
    Market,
    /// Town-tier: directly recruits Knights.
    Armory,
    /// Town-tier: directly recruits Archers.
    ArcheryRange,
    /// Castle-tier: generates +1 Mana/turn while active and directly recruits Mages.
    Arcanum,
    /// Castle-tier: directly recruits Battering Rams.
    Siegeworks,
}

impl TileBuildingKind {
    pub const ALL: [TileBuildingKind; 5] = [
        TileBuildingKind::Market,
        TileBuildingKind::Armory,
        TileBuildingKind::ArcheryRange,
        TileBuildingKind::Arcanum,
        TileBuildingKind::Siegeworks,
    ];

    pub fn cost(self) -> Resources {
        match self {
            TileBuildingKind::Market => balance::MARKET_COST,
            TileBuildingKind::Armory => balance::ARMORY_COST,
            TileBuildingKind::ArcheryRange => balance::ARCHERY_RANGE_COST,
            TileBuildingKind::Arcanum => balance::ARCANUM_COST,
            TileBuildingKind::Siegeworks => balance::SIEGEWORKS_COST,
        }
    }

    pub fn max_hp(self) -> u32 {
        balance::TILE_BUILDING_HP
    }

    pub fn required_tier(self) -> BuildingKind {
        match self {
            TileBuildingKind::Market | TileBuildingKind::Armory | TileBuildingKind::ArcheryRange => BuildingKind::Town,
            TileBuildingKind::Arcanum | TileBuildingKind::Siegeworks => BuildingKind::City,
        }
    }

    /// Unit directly recruited by this special building, if any.
    pub fn recruits(self) -> Option<UnitKind> {
        match self {
            TileBuildingKind::Armory => Some(UnitKind::Knight),
            TileBuildingKind::ArcheryRange => Some(UnitKind::Archer),
            TileBuildingKind::Arcanum => Some(UnitKind::Mage),
            TileBuildingKind::Siegeworks => Some(UnitKind::BatteringRam),
            TileBuildingKind::Market => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TileBuildingKind::Market => "market",
            TileBuildingKind::Armory => "armory",
            TileBuildingKind::ArcheryRange => "archery range",
            TileBuildingKind::Arcanum => "arcanum",
            TileBuildingKind::Siegeworks => "siegeworks",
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
}

impl UnitKind {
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
        }
    }

    /// Maximum attack range in hex tiles (`0` for non-attacking units, `1` for melee, `2` for Archers).
    pub fn attack_range(self) -> u32 {
        match self {
            UnitKind::Villager | UnitKind::Scout | UnitKind::Mage => 0,
            UnitKind::Archer => balance::ARCHER_ATTACK_RANGE,
            UnitKind::Knight | UnitKind::BatteringRam | UnitKind::Wolf | UnitKind::Giant => 1,
        }
    }

    pub fn is_summon(self) -> bool {
        matches!(self, UnitKind::Wolf | UnitKind::Giant)
    }

    /// True for combat and arcane military units (distinct from civilian Villagers and Scouts).
    pub fn is_military(self) -> bool {
        !matches!(self, UnitKind::Villager | UnitKind::Scout)
    }

    /// True for unit types that accrue per-unit veterancy XP and levels (`Lv 1..=3`).
    pub fn can_level_up(self) -> bool {
        matches!(self, UnitKind::Knight | UnitKind::Archer | UnitKind::BatteringRam | UnitKind::Mage)
    }

    pub fn can_collect_items(self) -> bool {
        !self.is_summon()
    }

    pub fn can_blockade(self) -> bool {
        self == UnitKind::Knight
    }

    pub fn can_repair(self) -> bool {
        self == UnitKind::Villager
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
        }
    }
}

/// Specialization chosen when a Mage upgrades from Lv 1 to Lv 2.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MageBranch {
    Warden,
    Battlemage,
    Summoner,
}

impl MageBranch {
    pub const ALL: [MageBranch; 3] = [MageBranch::Warden, MageBranch::Battlemage, MageBranch::Summoner];

    pub fn lv2_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Mend,
            MageBranch::Battlemage => Spell::Bolt,
            MageBranch::Summoner => Spell::SummonWolf,
        }
    }

    pub fn lv3_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Ward,
            MageBranch::Battlemage => Spell::Shatter,
            MageBranch::Summoner => Spell::SummonGiant,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MageBranch::Warden => "Warden",
            MageBranch::Battlemage => "Battlemage",
            MageBranch::Summoner => "Summoner",
        }
    }
}

/// Spells: Global spells and Mage spells all draw from the player's shared Mana pool.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Spell {
    // Global spells
    Windfall,
    Luck,
    Lure,
    // Mage base spells (Lv 1)
    Frost,
    Bounty,
    // Warden branch (Lv 2 / Lv 3)
    Mend,
    Ward,
    // Battlemage branch (Lv 2 / Lv 3)
    Bolt,
    Shatter,
    // Summoner branch (Lv 2 / Lv 3)
    SummonWolf,
    SummonGiant,
}

impl Spell {
    pub const GLOBAL: [Spell; 3] = [Spell::Windfall, Spell::Luck, Spell::Lure];

    pub const MAGE: [Spell; 8] = [
        Spell::Frost,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
    ];

    pub const ALL: [Spell; 11] = [
        Spell::Windfall,
        Spell::Luck,
        Spell::Lure,
        Spell::Frost,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
    ];

    pub fn is_global(self) -> bool {
        matches!(self, Spell::Windfall | Spell::Luck | Spell::Lure)
    }

    pub fn is_mage(self) -> bool {
        !self.is_global()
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
            Spell::Windfall => 0,
            Spell::Luck => 1,
            Spell::Lure => 2,
            _ => 1,
        }
    }

    pub fn stops(self) -> bool {
        self == Spell::Frost
    }

    pub fn doubles(self) -> bool {
        self == Spell::Bounty
    }

    pub fn duration_rounds(self) -> Option<u32> {
        match self {
            Spell::Frost => Some(balance::FROST_ROUNDS),
            Spell::Bounty => Some(balance::BOUNTY_ROUNDS),
            Spell::Ward => Some(balance::WARD_ROUNDS),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Spell::Windfall => "Windfall",
            Spell::Luck => "Luck",
            Spell::Lure => "Lure",
            Spell::Frost => "Frost",
            Spell::Bounty => "Bounty",
            Spell::Mend => "Mend",
            Spell::Ward => "Ward",
            Spell::Bolt => "Bolt",
            Spell::Shatter => "Shatter",
            Spell::SummonWolf => "Summon Wolf",
            Spell::SummonGiant => "Summon Giant",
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
    #[serde(default)]
    pub move_anchor: Option<MoveAnchor>,
}

impl Unit {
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
            move_anchor: None,
        }
    }

    pub fn known_spells(&self) -> Vec<Spell> {
        if self.kind != UnitKind::Mage {
            return Vec::new();
        }
        let mut spells = vec![Spell::Frost, Spell::Bounty];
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
        if self.kind != UnitKind::Mage {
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
    pub tile: TileId,
    pub hp: u32,
    pub frozen_through_round: u32,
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
    /// Pause or queue-resume an owned spawner tile building (Armory, ArcheryRange, Arcanum, Siegeworks).
    SetTileBuildingPaused { tile: TileId, paused: bool },
    MoveUnit { unit: UnitId, to: TileId },
    MoveUnits { units: Vec<UnitId>, to: TileId },
    Attack { unit: UnitId, target: Target },
    Repair { unit: UnitId, target: RepairTarget },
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
    RobberRelocated { player: PlayerId, robber: RobberId, from: TileId, to: TileId },
    RobberWandered { robber: RobberId, from: TileId, to: TileId },
    RobberSpawned { robber: RobberId, tile: TileId },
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
            | Action::TradeWithBank { .. }
            | Action::TradeAtMarket { .. }
            | Action::LayBlockade { .. }
            | Action::LiftBlockade { .. }
            | Action::MoveUnit { .. }
            | Action::MoveUnits { .. } => true,
            Action::CastSpell { spell, .. } => *spell != Spell::Lure,
            Action::CastMageSpell { spell, .. } => {
                matches!(spell, Spell::Frost | Spell::Bounty | Spell::Mend)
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
    pub enchantments: Vec<Enchantment>,
    #[serde(default)]
    pub items: Vec<Item>,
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
        let board = Board::layout(settings.map_size, settings.map_shape, rng);
        let mut game = Game::with_board_teams_and_colors(names, teams, colors, board);
        let tiles = game.board.tiles.len();
        let mut kinds = Vec::new();
        kinds.extend(std::iter::repeat_n(StructureKind::Shrine, settings.shrines.count(tiles)));
        kinds.extend(std::iter::repeat_n(StructureKind::Mine, settings.mines.count(tiles)));
        kinds.extend(std::iter::repeat_n(StructureKind::LumberMill, settings.mills.count(tiles)));
        game.raise_structures(kinds, rng);
        let barren: Vec<TileId> = game.structures.iter().map(|s| s.tile).collect();
        game.board.deal_out(&barren, rng);
        let free: Vec<TileId> = game.board.tile_ids().filter(|&t| game.structure_at(t).is_none()).collect();
        if let Some(tile) = rng.pick(&free) {
            let id = RobberId(game.next_id());
            game.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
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
        assert!((balance::MIN_PLAYERS..=balance::MAX_PLAYERS).contains(&names.len()));
        assert_eq!(names.len(), teams.len());
        assert_eq!(names.len(), colors.len());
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
            enchantments: Vec::new(),
            items: Vec::new(),
            fixed_items: false,
            scripted_robber_path: Vec::new(),
            structures: Vec::new(),
            trade: None,
            recurring_trades: Vec::new(),
            pending_recurring_trade: None,
            next_recurring_trade_id: 1,
            next_piece_id: 1,
            bank_trades_this_turn: 0,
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

    /// True if a unit belonging to `player` (optionally excluding `exclude` from the count)
    /// may stand on or pass through `tile`: no robber, no enemy units, and fewer than
    /// [`balance::MAX_UNITS_PER_TILE`] other friendly/allied units already on `tile`.
    pub fn can_stack_unit_on(&self, player: PlayerId, exclude: Option<UnitId>, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() || self.robber_at(tile).is_some() {
            return false;
        }
        let mut friendly_count = 0usize;
        for u in self.units_at(tile) {
            if Some(u.id) == exclude {
                continue;
            }
            if !self.are_allies(u.owner, player) {
                return false;
            }
            friendly_count += 1;
        }
        friendly_count < balance::MAX_UNITS_PER_TILE
    }

    pub fn robber(&self, id: RobberId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.id == id)
    }

    pub fn robber_at(&self, tile: TileId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.tile == tile)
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
            && self.units_at(tile).any(|u| u.owner == cap)
            && !st.owner.is_some_and(|o| self.are_allies(o, cap))
        {
            return Some(cap);
        }
        self.units_at(tile)
            .find(|u| !st.owner.is_some_and(|o| self.are_allies(o, u.owner)))
            .map(|u| u.owner)
    }

    /// True if `tile` holds a structure already owned by `player` or an ally.
    pub fn structure_owned_by_ally(&self, tile: TileId, player: PlayerId) -> bool {
        self.structure_holder(tile).is_some_and(|o| self.are_allies(o, player))
    }

    /// True if a bandit or enemy unit is standing on `tile`, contesting `owner`'s structure harvest.
    pub fn structure_contested_for(&self, tile: TileId, owner: PlayerId) -> bool {
        self.robber_at(tile).is_some() || self.units_at(tile).any(|u| !self.are_allies(u.owner, owner))
    }

    pub fn is_shrine(&self, tile: TileId) -> bool {
        self.structure_at(tile) == Some(StructureKind::Shrine)
    }

    pub fn wards_over(&self, tile: TileId) -> impl Iterator<Item = &Enchantment> + '_ {
        self.enchantments
            .iter()
            .filter(move |e| e.spell == Spell::Ward && (e.tile == tile || self.board.are_adjacent(e.tile, tile)))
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
        self.seasonal_modifiers().apply_unit_movement(kind.max_ap())
    }

    /// Effective movement / action points per turn for a specific `unit` (including veterancy AP bonuses).
    pub fn unit_max_ap_for(&self, unit: &Unit) -> u32 {
        self.seasonal_modifiers().apply_unit_movement(unit.base_max_ap())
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

    pub fn setup_vertices(&self, player: PlayerId) -> Vec<VertexId> {
        match self.phase {
            Phase::Setup { step, placing: SetupPlacing::Building } if self.current == player => {
                let town = self.setup_building_kind(step).is_settlement();
                self.board
                    .vertices
                    .iter()
                    .map(|v| v.id)
                    .filter(|&v| self.building(v).is_none() && !(town && self.settlement_nearby(v)))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn setup_edges(&self, player: PlayerId) -> Vec<EdgeId> {
        match self.phase {
            Phase::Setup { placing: SetupPlacing::Road { from }, .. } if self.current == player => {
                self.board.vertex(from).edges.iter().copied().filter(|&e| self.road(e).is_none()).collect()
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
        match action {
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
        }
    }

    fn move_unit(&mut self, player: PlayerId, unit: UnitId, to: TileId, rng: &mut Rng) -> Result<(), RuleError> {
        let dist = self.move_distance(player, unit, to)?;
        let (from, new_anchor, new_ap, can_collect) = {
            let u = self.unit(unit).expect("checked");
            let anchor = u.move_anchor.unwrap_or(MoveAnchor { origin: u.tile, ap_at_origin: u.ap });
            let new_ap = anchor.ap_at_origin - dist;
            let new_anchor = if to == anchor.origin { None } else { Some(anchor) };
            (u.tile, new_anchor, new_ap, u.kind.can_collect_items())
        };
        let locks_move = self.warded_against(to, player) || (can_collect && self.item_at(to).is_some());
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.tile = to;
        u.ap = new_ap;
        u.move_anchor = if locks_move { None } else { new_anchor };
        self.clear_abandoned_capture(from, player);
        self.log(Event::UnitMoved { player, unit, from, to });
        if !self.ward_hits_unit(player, unit, to) {
            return Ok(());
        }
        self.pick_up(player, unit, to, rng);
        if self.unit(unit).is_some() {
            self.arrived(player, unit, to);
        }
        Ok(())
    }

    fn move_units(&mut self, player: PlayerId, units: &[UnitId], to: TileId, rng: &mut Rng) -> Result<(), RuleError> {
        if units.is_empty() {
            return Err(RuleError::InvalidTarget);
        }
        for (i, &u) in units.iter().enumerate() {
            if units[..i].contains(&u) {
                return Err(RuleError::InvalidTarget);
            }
        }
        let mut trial = self.clone();
        let mut trial_rng = rng.clone();
        for &unit in units {
            trial.move_unit(player, unit, to, &mut trial_rng)?;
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
            self.phase = Phase::Finished { winner, reason: VictoryReason::LastSurvivor };
            self.trade = None;
            self.pending_recurring_trade = None;
            self.log(Event::Won { player: winner, reason: VictoryReason::LastSurvivor });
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
        let kind = self.setup_building_kind(step);
        if kind.is_settlement() && self.settlement_nearby(v) {
            return Err(RuleError::SettlementTooClose);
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
                    let mut unit = Unit::new(id, player, UnitKind::Villager, tile);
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
        // End-of-turn automatic unit spawning for the player finishing their turn.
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
        self.trade = None;
        self.pending_recurring_trade = None;
        let mods = self.seasonal_modifiers();
        for unit in self.units.iter_mut().filter(|u| u.owner == player) {
            unit.ap = mods.apply_unit_movement(unit.base_max_ap());
            unit.action_ready = true;
            unit.attacked_this_turn = false;
            unit.cast_this_turn = false;
            unit.move_anchor = None;
        }
        self.log(Event::TurnStarted { player, round: self.round });

        self.complete_structure_captures(player);
        self.harvest_turn(player, rng);
        self.resolve_upkeep(player);
    }

    /// Explicit deterministic end-of-round transition (GAME_DESIGN.md §9 Phase D).
    pub fn end_round(&mut self, rng: &mut Rng) {
        let round = self.round;
        self.settle_recurring_trades();
        self.advance_bandits(rng);
        self.expire_enchantments();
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
