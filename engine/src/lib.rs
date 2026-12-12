//! King's Cove: the rules, independent of rendering, networking and UI.

pub mod balance;
pub mod board;
pub mod bot;
pub mod contracts;
pub mod game;
pub mod rng;
pub mod tournament;
pub mod types;

pub use board::{Board, Edge, Tile, Vertex};
pub use contracts::{
    BuildingUpkeepEntry, EconomyProjection, InactiveReason, InfluenceSummary, ProductionBreakdown,
    RecurringTradeProjection, ResourceDelta, StructureIncomeProjection, TileHarvestProjection, UnitDeficit,
    UnitUpkeepEntry, UpkeepBreakdown,
};
pub use game::{
    Action, Answer, Blockade, Building, BuildingKind, Cards, Enchantment, Event, Game, Item, ItemKind, LoggedEvent,
    MageBranch, MageSpellTarget, Market, Phase, Player, RepairTarget, Road, Robber, RuleError, SetupPlacing, Spell,
    Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TradeOffer, Unit, UnitKind, suggest_offer,
};
pub use rng::Rng;
pub use types::{EdgeId, PlayerId, Resource, Resources, RobberId, TileId, UnitId, VertexId};
