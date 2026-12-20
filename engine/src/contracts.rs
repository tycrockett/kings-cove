//! Frozen shared contracts between engine subsystems, bots, server, and UI.

use serde::{Deserialize, Serialize};

use crate::{
    game::{BuildingKind, RuleError, Season, SeasonalEvent, StructureKind, Target, TileBuildingKind, UnitKind},
    types::{PlayerId, RecurringTradeId, Resource, Resources, TileId, UnitId, VertexId},
};

/// Signed per-resource delta used for net income and trade balance projections.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceDelta {
    pub wood: i32,
    pub stone: i32,
    pub food: i32,
    pub iron: i32,
    #[serde(default)]
    pub mana: i32,
}

impl ResourceDelta {
    pub const ZERO: ResourceDelta = ResourceDelta { wood: 0, stone: 0, food: 0, iron: 0, mana: 0 };

    pub fn from_resources(r: &Resources) -> Self {
        ResourceDelta {
            wood: r.wood as i32,
            stone: r.stone as i32,
            food: r.food as i32,
            iron: r.iron as i32,
            mana: r.mana as i32,
        }
    }

    pub fn get(&self, resource: Resource) -> i32 {
        match resource {
            Resource::Wood => self.wood,
            Resource::Stone => self.stone,
            Resource::Food => self.food,
            Resource::Iron => self.iron,
            Resource::Mana => self.mana,
        }
    }

    pub fn get_mut(&mut self, resource: Resource) -> &mut i32 {
        match resource {
            Resource::Wood => &mut self.wood,
            Resource::Stone => &mut self.stone,
            Resource::Food => &mut self.food,
            Resource::Iron => &mut self.iron,
            Resource::Mana => &mut self.mana,
        }
    }

    pub fn add_resources(&mut self, r: &Resources) {
        for k in Resource::ALL {
            *self.get_mut(k) += r.get(k) as i32;
        }
    }

    pub fn sub_resources(&mut self, r: &Resources) {
        for k in Resource::ALL {
            *self.get_mut(k) -= r.get(k) as i32;
        }
    }

    pub fn add_delta(&mut self, other: &ResourceDelta) {
        for k in Resource::ALL {
            *self.get_mut(k) += other.get(k);
        }
    }

    pub fn sub_delta(&mut self, other: &ResourceDelta) {
        for k in Resource::ALL {
            *self.get_mut(k) -= other.get(k);
        }
    }

    pub fn diff_resources(after: &Resources, before: &Resources) -> Self {
        let mut d = ResourceDelta::from_resources(after);
        d.sub_resources(before);
        d
    }
}

/// How the match was won.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VictoryReason {
    /// All other players were eliminated (0 corner buildings remaining) or forfeited.
    #[default]
    #[serde(alias = "victory_points")]
    LastSurvivor,
    /// Winning team held a weighted settlement point lead of at least `lead` over every rival team.
    Dominion { lead: u32 },
    /// Winning team held uncontested control of every Shrine on the island until their next turn.
    KingOfTheHill,
}

/// Where a directly recruited unit is trained from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecruitSource {
    /// Town or Castle recruiting a Villager/Thrall onto an adjacent tile.
    Settlement(VertexId),
    /// Active Armory, Arcanum, Siegeworks, Rune-Vault, or Wreck-Yard recruiting its specialist unit.
    TileBuilding(TileId),
    /// Funded Undead Necromancer auto-raising a Skeleton or Wraith around itself.
    Necromancer(UnitId),
}

/// Originating recruitment building association stored on each directly recruited unit.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecruitOrigin {
    /// Associated with a standing settlement (`Town` or `City`) at `VertexId`.
    Settlement(VertexId),
    /// Associated with a standing recruiting special building at `TileId`.
    TileBuilding(TileId),
    /// Auto-raised by a Necromancer (`UnitId`) and counted against its retinue cap.
    Necromancer(UnitId),
    /// Originating recruitment building was destroyed while this unit survived.
    /// The unit stays alive and functional and is automatically adopted by the
    /// owner's next newly built or upgraded compatible recruitment building.
    Orphaned,
}

impl From<RecruitSource> for RecruitOrigin {
    fn from(source: RecruitSource) -> Self {
        match source {
            RecruitSource::Settlement(v) => RecruitOrigin::Settlement(v),
            RecruitSource::TileBuilding(t) => RecruitOrigin::TileBuilding(t),
            RecruitSource::Necromancer(u) => RecruitOrigin::Necromancer(u),
        }
    }
}

/// Authoritative local recruitment capacity status for a single recruitment building.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BuildingCapacity {
    pub unit_kind: UnitKind,
    pub occupied: u32,
    pub max: u32,
}

impl BuildingCapacity {
    pub const fn remaining(self) -> u32 {
        self.max.saturating_sub(self.occupied)
    }

    pub const fn is_full(self) -> bool {
        self.occupied >= self.max
    }
}

/// Target category for the centralized deterministic combat effectiveness matrix.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatTargetClass {
    /// Units and wandering bandits.
    UnitOrRobber,
    /// Outposts, roads, and special tile buildings.
    LightStructure,
    /// Fortified Towns and Castles.
    Settlement,
}

/// Why a special tile building is temporarily inactive.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InactiveReason {
    /// No owned settlement of the required tier currently influences this tile.
    NoInfluence,
    /// Player could not cover the building's recurring upkeep this turn.
    Unfunded,
    /// Owner voluntarily paused this spawner to save upkeep.
    Paused,
}

/// Resource-specific consequence applied to an unfunded unit during upkeep.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitDeficit {
    /// Food upkeep unpaid: unit suffers starvation damage.
    Starving,
    /// Iron upkeep unpaid: combat damage reduced for the turn.
    EquipmentDegraded,
    /// Wood upkeep unpaid: siege equipment suffers disrepair damage.
    Disrepair,
    /// Mana upkeep unpaid: summoned creature suffers mana collapse damage.
    ManaCollapse,
    /// Iron or Mana upkeep unpaid on a Necromancer: auto-spawning halted until funded.
    UnfundedNecromancer,
}

/// Why a recurring trade agreement skipped automatic settlement at round end.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurringSkipReason {
    /// One of the parties is eliminated or forfeited.
    PartyInactive,
    /// Neither party currently holds an active Market.
    NoActiveMarket,
    /// At least one party lacked full resources to execute atomically.
    InsufficientResources,
}

/// Per-tile projected harvest contribution for a player.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileHarvestProjection {
    pub tile: TileId,
    pub resource: Resource,
    pub amount: u32,
    pub rich: bool,
    pub ringed: bool,
    pub bounty: bool,
    pub blocked: bool,
}

/// Projected income from a held neutral structure (Mine or Lumber Mill).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureIncomeProjection {
    pub tile: TileId,
    pub kind: StructureKind,
    /// Deterministic resource if fixed (e.g. Wood for Lumber Mill); `None` when
    /// randomly chosen (Mine: Iron or Stone).
    pub resource: Option<Resource>,
    pub amount: u32,
}

/// Gross production breakdown for a player's next turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionBreakdown {
    pub total: Resources,
    #[serde(default)]
    pub seasonal_delta: ResourceDelta,
    pub passive_mana: u32,
    pub tiles: Vec<TileHarvestProjection>,
    pub structures: Vec<StructureIncomeProjection>,
}

/// Projected Winter upkeep entry for an owned Town or Castle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettlementUpkeepEntry {
    pub vertex: VertexId,
    pub kind: BuildingKind,
    pub cost: Resources,
    pub funded: bool,
}

/// Projected upkeep entry for an owned special tile building.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingUpkeepEntry {
    pub tile: TileId,
    pub kind: TileBuildingKind,
    pub cost: Resources,
    pub supported: bool,
    pub funded: bool,
}

/// Projected upkeep entry for an owned unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitUpkeepEntry {
    pub unit: UnitId,
    pub cost: Resources,
    pub deficits: Vec<UnitDeficit>,
}

/// Gross upkeep breakdown for a player's next turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpkeepBreakdown {
    pub total: Resources,
    #[serde(default)]
    pub settlements: Vec<SettlementUpkeepEntry>,
    pub buildings: Vec<BuildingUpkeepEntry>,
    pub units: Vec<UnitUpkeepEntry>,
}

/// Projected recurring trade entry for a player's upcoming round-end settlement.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringTradeProjection {
    pub id: RecurringTradeId,
    pub partner: PlayerId,
    pub give: Resources,
    pub receive: Resources,
    pub delta: ResourceDelta,
    pub expected_to_settle: bool,
    pub skip_reason: Option<RecurringSkipReason>,
}

/// Authoritative economic projection for a player's upcoming turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EconomyProjection {
    pub stockpile: Resources,
    #[serde(default)]
    pub storage_capacity: u32,
    #[serde(default)]
    pub mana_capacity: u32,
    pub production: ProductionBreakdown,
    pub recurring_trades: Vec<RecurringTradeProjection>,
    pub upkeep: UpkeepBreakdown,
    pub net_income: ResourceDelta,
    pub projected_stockpile: Resources,
    #[serde(default)]
    pub projected_cold_settlements: Vec<VertexId>,
    pub projected_inactive_buildings: Vec<TileId>,
    pub projected_unit_deficits: Vec<(UnitId, Vec<UnitDeficit>)>,
}

/// A single production source contributing to one resource's per-turn output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceProductionSource {
    TileHarvest {
        tile: TileId,
        amount: u32,
        rich: bool,
        ringed: bool,
        bounty: bool,
        blocked: bool,
    },
    PassiveMana {
        amount: u32,
        capacity: u32,
        at_cap: bool,
    },
    HeldStructure {
        tile: TileId,
        kind: StructureKind,
        amount: u32,
        /// True for Mines whose output randomly rolls Iron or Stone (excluded from deterministic total).
        random_pool: bool,
    },
    SeasonalModifier {
        season: Season,
        #[serde(default)]
        event: Option<SeasonalEvent>,
        delta_pct: i32,
        delta: i32,
    },
}

/// A single recurring consumption (upkeep) source for one resource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceConsumptionSource {
    Settlement {
        vertex: VertexId,
        kind: BuildingKind,
        amount: u32,
        funded: bool,
    },
    SpecialBuilding {
        tile: TileId,
        kind: TileBuildingKind,
        amount: u32,
        supported: bool,
        funded: bool,
    },
    Unit {
        unit: UnitId,
        kind: UnitKind,
        amount: u32,
        deficit: Option<UnitDeficit>,
    },
}

/// One incoming or outgoing recurring trade flow for a single resource.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceTradeFlow {
    pub id: RecurringTradeId,
    pub partner: PlayerId,
    pub amount: u32,
    pub expected_to_settle: bool,
    pub skip_reason: Option<RecurringSkipReason>,
}

/// Applicable consequence when reserves cannot cover a resource's recurring obligations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeficitConsequence {
    /// Owned Towns/Castles requiring this resource in Winter turn cold (recruitment locked; -1 HP decay after 1 grace turn, min 1 HP).
    SettlementCold { kind: BuildingKind, count: u32, next_turn_count: u32 },
    /// Owned special buildings requiring this resource turn Inactive when unfunded.
    BuildingInactive { kind: TileBuildingKind, count: u32, next_turn_count: u32 },
    /// Owned units requiring this resource suffer a resource-specific penalty when unfunded.
    UnitPenalty { deficit: UnitDeficit, damage: u32, count: u32, next_turn_count: u32 },
    /// Outgoing recurring trade agreements skip when reserves cannot cover them.
    RecurringTradeSkips { count: u32, next_turn_count: u32 },
}

/// Authoritative per-resource economic breakdown for a player's contextual HUD disclosure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceEconomyBreakdown {
    pub resource: Resource,
    pub reserves: u32,
    #[serde(default)]
    pub capacity: Option<u32>,
    pub total_production: u32,
    pub production_sources: Vec<ResourceProductionSource>,
    pub total_consumption: u32,
    pub consumption_sources: Vec<ResourceConsumptionSource>,
    pub total_incoming_trades: u32,
    pub incoming_trades: Vec<ResourceTradeFlow>,
    pub total_outgoing_trades: u32,
    pub outgoing_trades: Vec<ResourceTradeFlow>,
    pub net_income: i32,
    pub projected_reserves: u32,
    /// Projected turns until reserves are insufficient when operating at a deficit (`net_income < 0`).
    /// `Some(1)` means reserves will already be insufficient on the next turn.
    pub turns_until_insufficient: Option<u32>,
    /// True if any obligation for this resource is already projected to go unfunded on the next turn.
    pub immediate_deficit: bool,
    pub deficit_consequences: Vec<DeficitConsequence>,
}

/// Authoritative recurring-economy impact preview for a candidate action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionEconomyImpact {
    pub one_time_cost: Resources,
    pub production_delta: ResourceDelta,
    pub upkeep_delta: ResourceDelta,
    pub trade_delta: ResourceDelta,
    pub net_before: ResourceDelta,
    pub net_after: ResourceDelta,
}

impl ActionEconomyImpact {
    /// True if this action changes projected production, upkeep, recurring trades, or net income.
    pub fn affects_recurring(&self) -> bool {
        self.production_delta != ResourceDelta::ZERO
            || self.upkeep_delta != ResourceDelta::ZERO
            || self.trade_delta != ResourceDelta::ZERO
            || self.net_before != self.net_after
    }

    /// Resources whose recurring production, upkeep, trade flow, or net income changes.
    pub fn affected_resources(&self) -> Vec<Resource> {
        Resource::ALL
            .into_iter()
            .filter(|&r| {
                self.production_delta.get(r) != 0
                    || self.upkeep_delta.get(r) != 0
                    || self.trade_delta.get(r) != 0
                    || self.net_before.get(r) != self.net_after.get(r)
            })
            .collect()
    }

    /// True if any affected resource has negative projected net income after the action.
    pub fn introduces_deficit(&self) -> bool {
        self.affected_resources().into_iter().any(|r| self.net_after.get(r) < 0)
    }
}

/// Territorial influence summary for a single tile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfluenceSummary {
    pub tile: TileId,
    /// Highest settlement tier (`Town` or `City`) influencing this tile per player.
    pub owner_tiers: Vec<(PlayerId, BuildingKind)>,
    /// Special buildings the queried viewer is locally unlocked to build on this tile.
    pub unlocked_for_viewer: Vec<TileBuildingKind>,
    /// Owner of a completed production ring enclosing this tile, if any.
    pub ring_owner: Option<PlayerId>,
}

/// Authoritative deterministic combat outcome preview (consumed by UI and AI).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatPreview {
    pub attacker: UnitId,
    pub target: Target,
    pub damage: u32,
    pub target_hp_before: u32,
    pub target_hp_after: u32,
    pub destroys_target: bool,
    pub eliminates_player: Option<PlayerId>,
    pub final_stand_reduction: u32,
    pub attacker_unsupplied: bool,
    #[serde(default)]
    pub heal_on_kill: u32,
    #[serde(default)]
    pub soul_toll_on_kill: u32,
    pub xp_gained: u32,
    #[serde(default)]
    pub promotes_attacker: bool,
    /// Leftover melee cleave damage that spills over onto other enemies on the same tile.
    #[serde(default)]
    pub spillover_damage: u32,
    /// Additional enemy units killed on the same tile by melee cleave spillover.
    #[serde(default)]
    pub spillover_kills: u32,
}

/// Structured reason why a contextual action is unavailable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockerReason {
    NotYourTurn,
    SetupInProgress,
    InsufficientResources { shortfall: Resources },
    InsufficientMana { need: u32, have: u32 },
    NoLocalInfluence { required_tier: BuildingKind },
    BuildingInactive(InactiveReason),
    SettlementCold,
    WinterTradeLimitReached { limit: u32 },
    BuildingCapacityFull { occupied: u32, max: u32 },
    AlreadyRecruitedThisTurn,
    NoValidTarget,
    TileOccupied,
    SettlementTooClose,
    NotConnected,
    UnitExhausted,
    AlreadyAttackedThisTurn,
    AlreadyCastThisTurn,
    NotEnoughXp { need: u32, have: u32 },
    MageMaxLevel,
    RequiresActiveMarket,
    ClearUnitFirst,
    Rule(RuleError),
}

/// A contextual legal/blocked action entry returned by engine queries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionOption<A> {
    pub action: A,
    pub cost: Resources,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    #[serde(default)]
    pub economy_impact: ActionEconomyImpact,
}
