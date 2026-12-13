//! Authoritative board-first contextual query API consumed by the UI and bots.
//!
//! All legal-action checks, blocker reasons, combat previews, influence overlays,
//! economy projections, and optimistic-prediction rules are computed here so
//! `app/` never duplicates gameplay rules.

use serde::{Deserialize, Serialize};

use crate::{
    balance,
    contracts::{
        ActionEconomyImpact, ActionOption, BlockerReason, BuildingCapacity, CombatPreview, EconomyProjection,
        InfluenceSummary, RecruitSource,
    },
    game::{
        Action, Building, BuildingKind, Enchantment, Game, Item, MageBranch, MageSpellTarget, Phase, RepairTarget, Road,
        Robber, RuleError, SeasonalModifiers, Spell, StarvationWarning, StructureKind, TileBuilding, TileBuildingKind,
        Unit, UnitKind,
    },
    types::{EdgeId, PlayerId, Resource, Resources, TileId, UnitId, VertexId},
};

/// Contextual upgrade details for an owned corner building.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradeContext {
    pub to: BuildingKind,
    pub action: Action,
    pub cost: Resources,
    pub yield_before: u32,
    pub yield_after: u32,
    pub influence_before: usize,
    pub influence_after: usize,
    pub mana_capacity_bonus: u32,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    #[serde(default)]
    pub economy_impact: ActionEconomyImpact,
}

/// Contextual recruitment option for a settlement or special building.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecruitContext {
    pub kind: UnitKind,
    pub cost: Resources,
    pub upkeep: Resources,
    pub capacity: BuildingCapacity,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    pub spawn_tiles: Vec<TileId>,
    #[serde(default)]
    pub economy_impact: ActionEconomyImpact,
}

/// Contextual global spell option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalSpellOption {
    pub spell: Spell,
    pub mana_cost: u32,
    pub has_scroll: bool,
    pub target_count: usize,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
}

/// Contextual Mage spell option for a selected Mage unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MageSpellOption {
    pub spell: Spell,
    pub mana_cost: u32,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    pub targets: Vec<MageSpellTarget>,
    #[serde(default)]
    pub economy_impact: Option<ActionEconomyImpact>,
}

/// Contextual Mage specialization / level upgrade option.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MageUpgradeContext {
    pub current_level: u8,
    pub next_level: Option<u8>,
    pub current_branch: Option<MageBranch>,
    pub xp_cost: Option<u32>,
    pub player_xp: u32,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    pub branches: Vec<MageBranch>,
}

/// Authoritative contextual query result for tapping/inspecting a tile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileContext {
    pub tile: TileId,
    pub resource: Resource,
    pub rich: bool,
    pub barren: bool,
    #[serde(default)]
    pub plains: bool,
    pub structure: Option<StructureKind>,
    pub structure_holder: Option<PlayerId>,
    pub enchantment: Option<Enchantment>,
    pub item: Option<Item>,
    pub robber: Option<Robber>,
    pub unit_id: Option<UnitId>,
    #[serde(default)]
    pub unit_ids: Vec<UnitId>,
    pub tile_building: Option<TileBuilding>,
    pub tile_building_upkeep: Option<Resources>,
    pub tile_building_capacity: Option<BuildingCapacity>,
    pub influence: InfluenceSummary,
    /// Special buildings the viewer could consider constructing on this tile
    /// (locally unlocked buildings, or all buildings with explicit blockers if none unlocked).
    pub build_options: Vec<ActionOption<Action>>,
    /// Direct recruitment option if viewer owns an Armory/Arcanum/Siegeworks here.
    pub recruit_option: Option<RecruitContext>,
    /// Market baseline sell rate for this tile's resource if viewer owns a Market here.
    pub market_rate: Option<u32>,
    /// Per-target-resource seasonal Market exchange rates `(get, rate)` when viewer owns an active Market here.
    #[serde(default)]
    pub market_rates: Vec<(Resource, u32)>,
}

/// Authoritative contextual query result for tapping/inspecting a corner vertex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VertexContext {
    pub vertex: VertexId,
    pub building: Option<Building>,
    pub building_capacity: Option<BuildingCapacity>,
    pub max_hp: u32,
    pub is_final_settlement: bool,
    pub influence_tiles: Vec<TileId>,
    pub build_outpost: Option<ActionOption<Action>>,
    pub upgrade: Option<UpgradeContext>,
    pub recruit_villager: Option<RecruitContext>,
}

/// Authoritative contextual query result for tapping/inspecting an edge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeContext {
    pub edge: EdgeId,
    pub road: Option<Road>,
    pub max_hp: u32,
    pub build_road: Option<ActionOption<Action>>,
}

/// Authoritative contextual query result for a selected unit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitContext {
    pub unit: Unit,
    pub max_hp: u32,
    pub max_ap: u32,
    pub upkeep: Resources,
    pub move_targets: Vec<TileId>,
    /// Anchor origin tile when this unit has an uncommitted move this turn and may
    /// freely reposition within its original movement bubble.
    #[serde(default)]
    pub move_origin: Option<TileId>,
    pub attack_previews: Vec<CombatPreview>,
    pub repair_targets: Vec<RepairTarget>,
    pub can_lay_blockade: bool,
    pub can_lift_blockade: bool,
    #[serde(default)]
    pub blockade_impact: Option<ActionEconomyImpact>,
    pub mage_spells: Vec<MageSpellOption>,
    pub mage_upgrade: Option<MageUpgradeContext>,
    /// True while this unit still has at least one meaningful legal action this turn.
    pub has_remaining_actions: bool,
}

impl UnitContext {
    /// True when the player can interact with this unit on the board — either it has
    /// unspent actions, or it has an uncommitted move that can still be repositioned.
    pub fn can_interact(&self) -> bool {
        self.has_remaining_actions || !self.move_targets.is_empty()
    }
}

/// Compact HUD summary for `viewer` (no duplicated client math).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerHudSummary {
    pub economy: EconomyProjection,
    /// True once Mana is relevant (during active play, or if holding Mana / Castle / Arcanum / arcane unit).
    pub show_mana: bool,
    /// Current bank sell rates for the 4 tradeable resources (`Wood`, `Stone`, `Food`, `Iron`).
    pub bank_rates: [(Resource, u32); 4],
    pub has_active_market: bool,
    pub can_propose_recurring_trade: bool,
    /// Authoritative signal for whether the active player still has meaningful actions before ending turn.
    pub has_meaningful_actions: bool,
    /// Total remaining corner buildings (Outposts + Towns + Castles) owned by `viewer`.
    #[serde(default)]
    pub buildings: u32,
    /// Active global seasonal modifiers (season + any active seasonal event).
    #[serde(default)]
    pub seasonal_modifiers: SeasonalModifiers,
    /// Clear pre-attrition starvation warning when unit Food obligations are at risk.
    #[serde(default)]
    pub starvation_warning: Option<StarvationWarning>,
    /// Remaining Bank/Market trades this turn when Winter rationing is active (`None` outside Winter).
    #[serde(default)]
    pub winter_trades_remaining: Option<u32>,
}

impl Game {
    /// Converts an engine `RuleError` plus optional cost context into a structured `BlockerReason`.
    pub fn blocker_for(&self, player: PlayerId, err: RuleError, cost: Option<&Resources>) -> BlockerReason {
        match err {
            RuleError::NotYourTurn | RuleError::GameOver | RuleError::PlayerEliminated => BlockerReason::NotYourTurn,
            RuleError::SetupInProgress => BlockerReason::SetupInProgress,
            RuleError::CannotAfford => {
                let shortfall = match (self.player(player), cost) {
                    (Some(p), Some(c)) => p.resources.shortfall(c),
                    _ => Resources::ZERO,
                };
                BlockerReason::InsufficientResources { shortfall }
            }
            RuleError::InsufficientMana => {
                let have = self.player(player).map(|p| p.resources.mana).unwrap_or(0);
                let need = cost.map(|c| c.mana).unwrap_or(0);
                BlockerReason::InsufficientMana { need, have }
            }
            RuleError::BuildingInactive(reason) => BlockerReason::BuildingInactive(reason),
            RuleError::SettlementCold => BlockerReason::SettlementCold,
            RuleError::WinterTradeLimitReached => {
                BlockerReason::WinterTradeLimitReached { limit: balance::WINTER_BANK_TRADE_LIMIT }
            }
            RuleError::AlreadyRecruitedThisTurn => BlockerReason::AlreadyRecruitedThisTurn,
            RuleError::TileOccupied | RuleError::VertexTaken | RuleError::EdgeTaken => BlockerReason::TileOccupied,
            RuleError::SettlementTooClose => BlockerReason::SettlementTooClose,
            RuleError::NotConnected => BlockerReason::NotConnected,
            RuleError::UnitExhausted => BlockerReason::UnitExhausted,
            RuleError::AlreadyAttackedThisTurn => BlockerReason::AlreadyAttackedThisTurn,
            RuleError::AlreadyCastThisTurn => BlockerReason::AlreadyCastThisTurn,
            RuleError::MageMaxLevel => BlockerReason::MageMaxLevel,
            RuleError::RequiresActiveMarket => BlockerReason::RequiresActiveMarket,
            RuleError::ClearUnitFirst => BlockerReason::ClearUnitFirst,
            other => BlockerReason::Rule(other),
        }
    }

    /// True if `action` can be safely predicted optimistically on the client with
    /// deterministic `Rng::new(0)` without diverging from the server.
    pub fn can_predict_action(&self, player: PlayerId, action: &Action) -> bool {
        match action {
            Action::EndTurn | Action::Forfeit => false,
            // SetupRoad on the very last step spawns random items and starts Turn 1.
            Action::SetupRoad(_) => match self.phase {
                Phase::Setup { step, .. } => step + 1 < self.setup_order().len(),
                _ => false,
            },
            // Moving onto an item tile rolls random item effects (Supplies/Scroll/Hoard).
            Action::MoveUnit { unit, to } => {
                let collects = self.unit(*unit).is_some_and(|u| u.kind.can_collect_items());
                !collects || self.item_at(*to).is_none()
            }
            // All other actions (build, upgrade, recruit, attack, repair, spells, trades, blockades) are deterministic.
            _ => !self.is_inactive_player(player),
        }
    }

    /// Authoritative HUD summary for `viewer`.
    pub fn hud_summary(&self, viewer: PlayerId) -> PlayerHudSummary {
        let economy = self.economy_projection(viewer);
        let p = self.player(viewer);
        let has_castle = self.has_city(viewer);
        let has_mana = p.is_some_and(|p| p.resources.mana > 0);
        let has_arcanum = self
            .tile_buildings
            .iter()
            .flatten()
            .any(|tb| tb.owner == viewer && tb.kind == TileBuildingKind::Arcanum);
        let has_arcane_unit =
            self.units.iter().any(|u| u.owner == viewer && (u.kind == UnitKind::Mage || u.kind.is_summon()));
        let show_mana =
            !matches!(self.phase, Phase::Setup { .. }) || has_castle || has_mana || has_arcanum || has_arcane_unit;

        let bank_rates = [
            (Resource::Wood, self.bank_rate(viewer, Resource::Wood).unwrap_or(balance::BANK_TRADE_RATE)),
            (Resource::Stone, self.bank_rate(viewer, Resource::Stone).unwrap_or(balance::BANK_TRADE_RATE)),
            (Resource::Food, self.bank_rate(viewer, Resource::Food).unwrap_or(balance::BANK_TRADE_RATE)),
            (Resource::Iron, self.bank_rate(viewer, Resource::Iron).unwrap_or(balance::BANK_TRADE_RATE)),
        ];

        let has_active_market = self.has_active_market(viewer);
        let can_propose_recurring_trade = matches!(self.phase, Phase::Playing)
            && self.current == viewer
            && has_active_market
            && self.pending_recurring_trade.is_none()
            && self.active_players().len() > 1;

        let has_meaningful_actions = self.has_meaningful_actions(viewer);
        let seasonal_modifiers = self.seasonal_modifiers();
        let starvation_warning = self.starvation_warning_from(viewer, &economy);
        let winter_trades_remaining = (self.current == viewer)
            .then(|| self.winter_bank_trades_remaining())
            .flatten();

        PlayerHudSummary {
            economy,
            show_mana,
            bank_rates,
            has_active_market,
            can_propose_recurring_trade,
            has_meaningful_actions,
            buildings: self.player_corner_buildings(viewer),
            seasonal_modifiers,
            starvation_warning,
            winter_trades_remaining,
        }
    }

    /// True if `player` is active in `Phase::Playing` and still has at least one
    /// meaningful action available (unit order, build, upgrade, recruit, mage upgrade,
    /// global spell, or confirmable trade).
    pub fn has_meaningful_actions(&self, player: PlayerId) -> bool {
        self.has_meaningful_actions_ignoring(player, &[])
    }

    /// Same as `has_meaningful_actions`, excluding units in `ignored_units` (e.g.
    /// units the player chose to hold for this turn in the client HUD).
    pub fn has_meaningful_actions_ignoring(&self, player: PlayerId, ignored_units: &[UnitId]) -> bool {
        if !matches!(self.phase, Phase::Playing) || self.current != player || self.is_inactive_player(player) {
            return false;
        }
        // Any non-ignored unit with remaining meaningful actions.
        if self.units.iter().any(|u| {
            u.owner == player
                && !ignored_units.contains(&u.id)
                && self.unit_context(player, u.id).is_some_and(|ctx| ctx.has_remaining_actions)
        }) {
            return true;
        }
        // Any build / upgrade / special building.
        if self.has_road_spot(player)
            || self.has_outpost_spot(player)
            || self.has_upgrade_spot(player, BuildingKind::Town)
            || self.has_upgrade_spot(player, BuildingKind::City)
            || TileBuildingKind::ALL.iter().any(|&k| self.has_tile_building_spot(player, k))
        {
            return true;
        }
        // Any direct recruitment.
        if self.has_any_recruit_option(player) {
            return true;
        }
        // Any global spell castable.
        if Spell::GLOBAL.iter().any(|&s| self.has_spell_target(player, s)) {
            return true;
        }
        // Open trade with an accepted/countered answer ready to confirm.
        if let Some(offer) = self.trade.as_ref()
            && offer.from == player
            && self
                .trade_recipients(offer)
                .into_iter()
                .any(|r| matches!(offer.answer(r), Some(crate::Answer::Accept | crate::Answer::Counter { .. })))
        {
            return true;
        }
        false
    }

    fn has_any_recruit_option(&self, player: PlayerId) -> bool {
        for (i, slot) in self.buildings.iter().enumerate() {
            if let Some(b) = slot
                && b.owner == player
                && b.kind.is_settlement()
                && !self
                    .recruit_tiles(player, UnitKind::Villager, crate::RecruitSource::Settlement(VertexId(i as u16)))
                    .is_empty()
            {
                return true;
            }
        }
        for (i, slot) in self.tile_buildings.iter().enumerate() {
            if let Some(tb) = slot
                && tb.owner == player
                && let Some(kind) = tb.kind.recruits()
                && !self
                    .recruit_tiles(player, kind, crate::RecruitSource::TileBuilding(TileId(i as u16)))
                    .is_empty()
            {
                return true;
            }
        }
        false
    }

    /// Authoritative global spell options for `viewer`.
    pub fn global_spell_options(&self, viewer: PlayerId) -> Vec<GlobalSpellOption> {
        let scrolls = self.player(viewer).map(|p| p.scrolls.as_slice()).unwrap_or(&[]);
        Spell::GLOBAL
            .into_iter()
            .map(|spell| {
                let has_scroll = scrolls.contains(&spell);
                let mana_cost = if has_scroll { 0 } else { balance::spell_mana_cost(spell) };
                let cost = balance::mana(mana_cost);
                let (available, blocker) = if let Err(err) = self.require_turn(viewer) {
                    (false, Some(self.blocker_for(viewer, err, Some(&cost))))
                } else if !has_scroll
                    && let Err(err) = self.require_funds(viewer, &cost)
                {
                    (false, Some(self.blocker_for(viewer, err, Some(&cost))))
                } else if !self.has_spell_target(viewer, spell) {
                    (false, Some(BlockerReason::NoValidTarget))
                } else {
                    (true, None)
                };
                GlobalSpellOption {
                    spell,
                    mana_cost,
                    has_scroll,
                    target_count: spell.targets(),
                    available,
                    blocker,
                }
            })
            .collect()
    }

    /// Authoritative board-first context when selecting/inspecting a tile.
    pub fn tile_context(&self, viewer: PlayerId, tile: TileId) -> TileContext {
        let info = self.board.tile(tile);
        let influence = self.influence_at(tile, viewer);
        let tb = self.tile_building(tile);
        let tile_building_upkeep = tb.map(|b| self.tile_building_upkeep_effective(b.kind));
        let tile_building_capacity = self.building_capacity(RecruitSource::TileBuilding(tile));

        // Build options: show all special buildings on any empty tile inside viewer's
        // territory, surfacing higher-tier buildings as dimmed with a local-influence blocker.
        let mut build_options = Vec::new();
        if tb.is_none() && !info.barren && self.structure_at(tile).is_none() && !influence.unlocked_for_viewer.is_empty()
        {
            for kind in TileBuildingKind::ALL {
                if kind == TileBuildingKind::Market && info.plains {
                    continue;
                }
                let cost = self.tile_building_cost(kind);
                let blocker = if !influence.unlocked_for_viewer.contains(&kind) {
                    Some(BlockerReason::NoLocalInfluence { required_tier: kind.required_tier() })
                } else {
                    self.can_build_tile_building(viewer, kind, tile).err().map(|e| match e {
                        RuleError::LocalUnlockRequired => BlockerReason::NoLocalInfluence {
                            required_tier: kind.required_tier(),
                        },
                        other => self.blocker_for(viewer, other, Some(&cost)),
                    })
                };
                let action = Action::BuildTileBuilding { kind, tile };
                let economy_impact = self.action_economy_impact(viewer, &action);
                build_options.push(ActionOption {
                    action,
                    cost,
                    available: blocker.is_none(),
                    blocker,
                    economy_impact,
                });
            }
        }

        // Direct recruitment option if viewer owns a recruiting special building here.
        let recruit_option = tb.and_then(|b| {
            if b.owner != viewer {
                return None;
            }
            let unit_kind = b.kind.recruits()?;
            let cost = balance::unit_recruit_cost(unit_kind)?;
            let source = RecruitSource::TileBuilding(tile);
            let capacity = tile_building_capacity?;
            let spawn_tiles = self.recruit_tiles(viewer, unit_kind, source);
            let blocker = if !spawn_tiles.is_empty() {
                None
            } else if let Err(err) = self.require_turn(viewer) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else if let Some(reason) = b.inactive {
                Some(BlockerReason::BuildingInactive(reason))
            } else if capacity.is_full() {
                Some(BlockerReason::BuildingCapacityFull { occupied: capacity.occupied, max: capacity.max })
            } else if b.recruited_this_turn {
                Some(BlockerReason::AlreadyRecruitedThisTurn)
            } else if let Err(err) = self.require_funds(viewer, &cost) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else {
                Some(BlockerReason::NoValidTarget)
            };
            let preview_tile = spawn_tiles.first().copied().unwrap_or(tile);
            let economy_impact =
                self.action_economy_impact(viewer, &Action::Recruit { kind: unit_kind, source, tile: preview_tile });
            Some(RecruitContext {
                kind: unit_kind,
                cost,
                upkeep: self.unit_upkeep_effective(unit_kind),
                capacity,
                available: blocker.is_none(),
                blocker,
                spawn_tiles,
                economy_impact,
            })
        });

        let active_own_market = tb.is_some_and(|b| {
            b.owner == viewer && b.kind == TileBuildingKind::Market && b.inactive.is_none() && info.is_productive()
        });
        let market_rates: Vec<(Resource, u32)> = if active_own_market {
            Resource::TRADEABLE
                .into_iter()
                .filter(|&get| get != info.resource)
                .filter_map(|get| self.market_exchange_rate(viewer, info.resource, get).ok().map(|rate| (get, rate)))
                .collect()
        } else {
            Vec::new()
        };
        let market_rate = active_own_market
            .then(|| {
                let reference = if info.resource == Resource::Wood { Resource::Stone } else { Resource::Wood };
                self.market_exchange_rate(viewer, info.resource, reference).ok()
            })
            .flatten();

        TileContext {
            tile,
            resource: info.resource,
            rich: info.rich,
            barren: info.barren,
            plains: info.plains,
            structure: self.structure_at(tile),
            structure_holder: self.structure_holder(tile),
            enchantment: self.enchantment_at(tile).copied(),
            item: self.item_at(tile).copied(),
            robber: self.robber_at(tile).cloned(),
            unit_id: self.unit_at(tile).map(|u| u.id),
            unit_ids: self.units_at(tile).map(|u| u.id).collect(),
            tile_building: tb,
            tile_building_upkeep,
            tile_building_capacity,
            influence,
            build_options,
            recruit_option,
            market_rate,
            market_rates,
        }
    }

    /// Authoritative board-first context when selecting/inspecting a corner vertex.
    pub fn vertex_context(&self, viewer: PlayerId, vertex: VertexId) -> VertexContext {
        let b = self.building(vertex);
        let building_capacity = self.building_capacity(RecruitSource::Settlement(vertex));
        let max_hp = self.building_max_hp(vertex);
        let is_final_settlement = self.is_final_settlement(vertex);
        let influence_tiles = self.settlement_influence(vertex);

        let build_outpost = if b.is_none() {
            let cost = self.outpost_cost();
            let action = Action::BuildOutpost(vertex);
            let res = self.can_build_outpost(viewer, vertex);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            let economy_impact = self.action_economy_impact(viewer, &action);
            Some(ActionOption { action, cost, available: blocker.is_none(), blocker, economy_impact })
        } else {
            None
        };

        let upgrade = b.and_then(|b| {
            if b.owner != viewer {
                return None;
            }
            let (to, cost) = self.upgrade_cost(b.kind)?;
            let action = match to {
                BuildingKind::Town => Action::UpgradeTown(vertex),
                BuildingKind::City => Action::UpgradeCity(vertex),
                BuildingKind::Outpost => return None,
            };
            let res = self.can_upgrade(viewer, vertex, to);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            let influence_before = self.settlement_influence_tiles(vertex, b.kind).len();
            let influence_after = self.settlement_influence_tiles(vertex, to).len();
            let mana_capacity_bonus = if to == BuildingKind::City { balance::CASTLE_MANA_CAPACITY } else { 0 };
            let economy_impact = self.action_economy_impact(viewer, &action);
            Some(UpgradeContext {
                to,
                action,
                cost,
                yield_before: b.kind.yield_per_tile(),
                yield_after: to.yield_per_tile(),
                influence_before,
                influence_after,
                mana_capacity_bonus,
                available: blocker.is_none(),
                blocker,
                economy_impact,
            })
        });

        let recruit_villager = b.and_then(|b| {
            if b.owner != viewer || !b.kind.is_settlement() {
                return None;
            }
            let cost = balance::VILLAGER_RECRUIT_COST;
            let source = RecruitSource::Settlement(vertex);
            let capacity = building_capacity?;
            let spawn_tiles = self.recruit_tiles(viewer, UnitKind::Villager, source);
            let blocker = if !spawn_tiles.is_empty() {
                None
            } else if let Err(err) = self.require_turn(viewer) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else if b.cold {
                Some(BlockerReason::SettlementCold)
            } else if capacity.is_full() {
                Some(BlockerReason::BuildingCapacityFull { occupied: capacity.occupied, max: capacity.max })
            } else if b.recruited_this_turn {
                Some(BlockerReason::AlreadyRecruitedThisTurn)
            } else if let Err(err) = self.require_funds(viewer, &cost) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else {
                Some(BlockerReason::NoValidTarget)
            };
            let preview_tile = spawn_tiles
                .first()
                .copied()
                .or_else(|| self.board.vertex(vertex).tiles.first().copied())
                .unwrap_or(TileId(0));
            let economy_impact = self.action_economy_impact(
                viewer,
                &Action::Recruit { kind: UnitKind::Villager, source, tile: preview_tile },
            );
            Some(RecruitContext {
                kind: UnitKind::Villager,
                cost,
                upkeep: self.unit_upkeep_effective(UnitKind::Villager),
                capacity,
                available: blocker.is_none(),
                blocker,
                spawn_tiles,
                economy_impact,
            })
        });

        VertexContext {
            vertex,
            building: b,
            building_capacity,
            max_hp,
            is_final_settlement,
            influence_tiles,
            build_outpost,
            upgrade,
            recruit_villager,
        }
    }

    /// Authoritative board-first context when selecting/inspecting a road edge.
    pub fn edge_context(&self, viewer: PlayerId, edge: EdgeId) -> EdgeContext {
        let road = self.road(edge);
        let build_road = if road.is_none() {
            let cost = self.road_cost();
            let action = Action::BuildRoad(edge);
            let res = self.can_build_road(viewer, edge);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            let economy_impact = self.action_economy_impact(viewer, &action);
            Some(ActionOption { action, cost, available: blocker.is_none(), blocker, economy_impact })
        } else {
            None
        };
        EdgeContext { edge, road, max_hp: balance::ROAD_HP, build_road }
    }

    /// Authoritative board-first context for a unit (moves, combat previews, repairs,
    /// blockades, mage spells, mage upgrades, and whether meaningful actions remain).
    pub fn unit_context(&self, viewer: PlayerId, id: UnitId) -> Option<UnitContext> {
        let unit = self.unit(id)?.clone();
        let own = unit.owner == viewer;
        let move_targets = if own { self.move_targets(viewer, id) } else { Vec::new() };
        let attack_previews = if own {
            self.attack_targets(viewer, id)
                .into_iter()
                .filter_map(|t| self.combat_preview(id, t).ok())
                .collect()
        } else {
            Vec::new()
        };
        let repair_targets = if own { self.repair_targets(viewer, id) } else { Vec::new() };
        let can_lay_blockade = own && self.can_lay_blockade(viewer, id).is_ok();
        let can_lift_blockade = own && self.can_lift_blockade(viewer, id).is_ok();
        let blockade_impact = can_lay_blockade.then(|| self.action_economy_impact(viewer, &Action::LayBlockade { unit: id }));

        let mage_spells = if own && unit.kind == UnitKind::Mage {
            unit.known_spells()
                .into_iter()
                .map(|spell| {
                    let mana_cost = balance::spell_mana_cost(spell);
                    let cost = balance::mana(mana_cost);
                    let targets = self.mage_spell_targets(viewer, id, spell);
                    let blocker = if !targets.is_empty() {
                        None
                    } else if let Err(err) = self.require_turn(viewer) {
                        Some(self.blocker_for(viewer, err, Some(&cost)))
                    } else if unit.cast_this_turn {
                        Some(BlockerReason::AlreadyCastThisTurn)
                    } else if !unit.action_ready {
                        Some(BlockerReason::UnitExhausted)
                    } else if let Err(err) = self.require_funds(viewer, &cost) {
                        Some(self.blocker_for(viewer, err, Some(&cost)))
                    } else {
                        Some(BlockerReason::NoValidTarget)
                    };
                    let economy_impact = matches!(spell, Spell::SummonWolf | Spell::SummonGiant).then(|| {
                        let preview_target =
                            targets.first().copied().unwrap_or(MageSpellTarget::Tile(unit.tile));
                        self.action_economy_impact(
                            viewer,
                            &Action::CastMageSpell { unit: id, spell, target: preview_target },
                        )
                    });
                    MageSpellOption {
                        spell,
                        mana_cost,
                        available: blocker.is_none(),
                        blocker,
                        targets,
                        economy_impact,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };

        let mage_upgrade = if own && unit.kind == UnitKind::Mage {
            let player_xp = self.player(viewer).map(|p| p.xp).unwrap_or(0);
            let xp_cost = unit.next_upgrade_xp();
            let next_level = xp_cost.map(|_| unit.mage_level + 1);
            let branches = if unit.mage_level == 1 {
                MageBranch::ALL.to_vec()
            } else {
                unit.mage_branch.into_iter().collect()
            };
            let (available, blocker) = if xp_cost.is_none() {
                (false, Some(BlockerReason::MageMaxLevel))
            } else if let Err(err) = self.require_turn(viewer) {
                (false, Some(self.blocker_for(viewer, err, None)))
            } else if let Some(need) = xp_cost
                && player_xp < need
            {
                (false, Some(BlockerReason::NotEnoughXp { need, have: player_xp }))
            } else {
                (true, None)
            };
            Some(MageUpgradeContext {
                current_level: unit.mage_level,
                next_level,
                current_branch: unit.mage_branch,
                xp_cost,
                player_xp,
                available,
                blocker,
                branches,
            })
        } else {
            None
        };

        let has_remaining_actions = own
            && matches!(self.phase, Phase::Playing)
            && self.current == viewer
            && ((unit.ap > 0 && !move_targets.is_empty())
                || !attack_previews.is_empty()
                || !repair_targets.is_empty()
                || can_lay_blockade
                || can_lift_blockade
                || mage_spells.iter().any(|s| s.available)
                || mage_upgrade.as_ref().is_some_and(|u| u.available));

        let move_origin = own.then(|| unit.move_anchor.map(|a| a.origin)).flatten();
        Some(UnitContext {
            max_hp: unit.kind.max_hp(),
            max_ap: self.unit_max_ap(unit.kind),
            upkeep: self.unit_upkeep_effective(unit.kind),
            unit,
            move_targets,
            move_origin,
            attack_previews,
            repair_targets,
            can_lay_blockade,
            can_lift_blockade,
            blockade_impact,
            mage_spells,
            mage_upgrade,
            has_remaining_actions,
        })
    }
}
