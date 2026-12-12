//! Frozen shared contracts between engine subsystems, bots, server, and UI.

use serde::{Deserialize, Serialize};

use crate::{
    game::{BuildingKind, StructureKind, TileBuildingKind},
    types::{PlayerId, Resource, Resources, TileId, UnitId},
};

/// Signed per-resource delta used for net income and trade balance projections.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResourceDelta {
    pub wood: i32,
    pub stone: i32,
    pub food: i32,
    pub iron: i32,
}

impl ResourceDelta {
    pub const ZERO: ResourceDelta = ResourceDelta { wood: 0, stone: 0, food: 0, iron: 0 };

    pub fn from_resources(r: &Resources) -> Self {
        ResourceDelta {
            wood: r.wood as i32,
            stone: r.stone as i32,
            food: r.food as i32,
            iron: r.iron as i32,
        }
    }

    pub fn get(&self, resource: Resource) -> i32 {
        match resource {
            Resource::Wood => self.wood,
            Resource::Stone => self.stone,
            Resource::Food => self.food,
            Resource::Iron => self.iron,
        }
    }

    pub fn get_mut(&mut self, resource: Resource) -> &mut i32 {
        match resource {
            Resource::Wood => &mut self.wood,
            Resource::Stone => &mut self.stone,
            Resource::Food => &mut self.food,
            Resource::Iron => &mut self.iron,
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
}

/// Why a special tile building is temporarily inactive.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InactiveReason {
    /// No owned settlement of the required tier currently influences this tile.
    NoInfluence,
    /// Player could not cover the building's recurring upkeep this turn.
    Unfunded,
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
    pub tiles: Vec<TileHarvestProjection>,
    pub structures: Vec<StructureIncomeProjection>,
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
    pub buildings: Vec<BuildingUpkeepEntry>,
    pub units: Vec<UnitUpkeepEntry>,
}

/// Projected recurring trade entry (populated in Phase 3C).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringTradeProjection {
    pub delta: ResourceDelta,
    pub expected_to_settle: bool,
}

/// Authoritative economic projection for a player's upcoming turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EconomyProjection {
    pub stockpile: Resources,
    pub production: ProductionBreakdown,
    pub recurring_trades: Vec<RecurringTradeProjection>,
    pub upkeep: UpkeepBreakdown,
    pub net_income: ResourceDelta,
    pub projected_stockpile: Resources,
    pub projected_inactive_buildings: Vec<TileId>,
    pub projected_unit_deficits: Vec<(UnitId, Vec<UnitDeficit>)>,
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
