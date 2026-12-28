//! King's Cove: the rules, independent of rendering, networking and UI.

pub mod balance;
pub mod board;
pub mod bot;
pub mod contracts;
pub mod game;
pub mod queries;
pub mod rng;
pub mod scenario;
pub mod tournament;
pub mod types;

pub use balance::WinCondition;
pub use board::{Board, Edge, Tile, Vertex};
pub use contracts::{
    ActionEconomyImpact, ActionOption, BlockerReason, BuildingCapacity, BuildingUpkeepEntry, CombatPreview,
    CombatTargetClass, DeficitConsequence, EconomyProjection, InactiveReason, InfluenceSummary, ProductionBreakdown,
    RecruitOrigin, RecruitSource, RecurringSkipReason, RecurringTradeProjection, ResourceConsumptionSource,
    ResourceDelta, ResourceEconomyBreakdown, ResourceProductionSource, ResourceTradeFlow, SettlementUpkeepEntry,
    StructureIncomeProjection, TileHarvestProjection, UnitDeficit, UnitUpkeepEntry, UpkeepBreakdown, VictoryReason,
};
pub use game::{
    Action, ActiveSeasonalEvent, Answer, Blockade, BonePile, Building, BuildingKind, DiseasedTile, EarthCrack,
    Enchantment, Event, GAME_SCHEMA_VERSION, Game, Item, ItemKind, LoggedEvent, MageBranch, MageSpellTarget,
    MoveAnchor, Phase, Player, PlayerStats, RecurringTrade, RecurringTradeProposal, RepairTarget, Road, Robber,
    RobberKind, RuleError, Season, SeasonState, SeasonalEvent, SeasonalModifiers, SetupPlacing, Spell, SpiderWeb,
    StarvationWarning, Structure, StructureKind, Target, TileBuilding, TileBuildingKind, TradeOffer, Unit, UnitKind,
    suggest_offer,
};
pub use queries::{
    EdgeContext, GlobalSpellOption, MageSpellOption, MageUpgradeContext, PlayerHudSummary, SpawnerStatus, TileContext,
    UnitContext, UpgradeContext, VertexContext,
};
pub use rng::Rng;
pub use scenario::{
    CharacterIntro, CoveLandmarks, CutsceneKind, DialogueLine, ScenarioBark, ScenarioGuidance, ScenarioHint,
    ScenarioHintTarget, ScenarioId, ScenarioObjective, ScenarioSpeaker, ScenarioState, StoryCutscene,
};
pub use types::{
    EdgeId, Faction, PlayerColor, PlayerId, RecurringTradeId, Resource, Resources, RobberId, TeamId, TileId, UnitId,
    VertexId,
};
