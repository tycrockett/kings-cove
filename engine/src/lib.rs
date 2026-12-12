//! King's Cove: the rules, independent of rendering, networking and UI.

pub mod balance;
pub mod board;
pub mod bot;
pub mod contracts;
pub mod game;
pub mod queries;
pub mod rng;
pub mod tournament;
pub mod types;

pub use board::{Board, Edge, Tile, Vertex};
pub use contracts::{
    ActionOption, BlockerReason, BuildingUpkeepEntry, CombatPreview, CombatTargetClass, EconomyProjection,
    InactiveReason, InfluenceSummary, ProductionBreakdown, RecruitSource, RecurringSkipReason,
    RecurringTradeProjection, ResourceDelta, StructureIncomeProjection, TileHarvestProjection, UnitDeficit,
    UnitUpkeepEntry, UpkeepBreakdown, VictoryReason,
};
pub use game::{
    Action, Answer, Blockade, Building, BuildingKind, Enchantment, Event, GAME_SCHEMA_VERSION, Game, Item, ItemKind,
    LoggedEvent, MageBranch, MageSpellTarget, Phase, Player, RecurringTrade, RecurringTradeProposal, RepairTarget,
    Road, Robber, RuleError, SetupPlacing, Spell, Structure, StructureKind, Target, TileBuilding, TileBuildingKind,
    TradeOffer, Unit, UnitKind, suggest_offer,
};
pub use queries::{
    EdgeContext, GlobalSpellOption, MageSpellOption, MageUpgradeContext, PlayerHudSummary, RecruitContext, TileContext,
    UnitContext, UpgradeContext, VertexContext,
};
pub use rng::Rng;
pub use types::{EdgeId, PlayerId, RecurringTradeId, Resource, Resources, RobberId, TileId, UnitId, VertexId};
