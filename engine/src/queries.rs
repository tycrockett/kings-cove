//! Authoritative board-first contextual query API consumed by the UI and bots.
//!
//! All legal-action checks, blocker reasons, combat previews, influence overlays,
//! economy projections, and optimistic-prediction rules are computed here so
//! `app/` never duplicates gameplay rules.

use serde::{Deserialize, Serialize};

use crate::{
    balance,
    contracts::{ActionOption, BlockerReason, CombatPreview, EconomyProjection, InfluenceSummary},
    game::{
        Action, Building, BuildingKind, Enchantment, Game, Item, MageBranch, MageSpellTarget, Phase, RepairTarget, Road,
        Robber, RuleError, Spell, StructureKind, TileBuilding, TileBuildingKind, Unit, UnitKind,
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
    pub mana_per_turn_after: u32,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
}

/// Contextual recruitment option for a settlement or special building.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecruitContext {
    pub kind: UnitKind,
    pub cost: Resources,
    pub upkeep: Resources,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
    pub spawn_tiles: Vec<TileId>,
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
    pub structure: Option<StructureKind>,
    pub structure_holder: Option<PlayerId>,
    pub enchantment: Option<Enchantment>,
    pub item: Option<Item>,
    pub robber: Option<Robber>,
    pub unit_id: Option<UnitId>,
    pub tile_building: Option<TileBuilding>,
    pub tile_building_upkeep: Option<Resources>,
    pub influence: InfluenceSummary,
    /// Special buildings the viewer could consider constructing on this tile
    /// (locally unlocked buildings, or all buildings with explicit blockers if none unlocked).
    pub build_options: Vec<ActionOption<Action>>,
    /// Direct recruitment option if viewer owns an Armory/Arcanum/Siegeworks here.
    pub recruit_option: Option<RecruitContext>,
    /// Market bank sell rate for this tile's resource if viewer owns a Market here.
    pub market_rate: Option<u32>,
}

/// Authoritative contextual query result for tapping/inspecting a corner vertex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VertexContext {
    pub vertex: VertexId,
    pub building: Option<Building>,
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
    pub attack_previews: Vec<CombatPreview>,
    pub repair_targets: Vec<RepairTarget>,
    pub can_lay_blockade: bool,
    pub can_lift_blockade: bool,
    pub mage_spells: Vec<MageSpellOption>,
    pub mage_upgrade: Option<MageUpgradeContext>,
    /// True while this unit still has at least one meaningful legal action this turn.
    pub has_remaining_actions: bool,
}

/// Compact HUD summary for `viewer` (no duplicated client math).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerHudSummary {
    pub economy: EconomyProjection,
    /// True once Mana is relevant (owns a Castle, holds Mana > 0, owns an Arcanum, or owns a Mage/summon).
    pub show_mana: bool,
    /// Current bank sell rates for the 4 tradeable resources (`Wood`, `Stone`, `Food`, `Iron`).
    pub bank_rates: [(Resource, u32); 4],
    pub has_active_market: bool,
    pub can_propose_recurring_trade: bool,
    /// Authoritative signal for whether the active player still has meaningful actions before ending turn.
    pub has_meaningful_actions: bool,
    pub points: u32,
    pub victory_points: u32,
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
            RuleError::AlreadyRecruitedThisTurn => BlockerReason::AlreadyRecruitedThisTurn,
            RuleError::TileOccupied | RuleError::VertexTaken | RuleError::EdgeTaken => BlockerReason::TileOccupied,
            RuleError::SettlementTooClose => BlockerReason::SettlementTooClose,
            RuleError::NotConnected => BlockerReason::NotConnected,
            RuleError::UnitExhausted => BlockerReason::UnitExhausted,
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
        let show_mana = has_castle || has_mana || has_arcanum || has_arcane_unit;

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

        PlayerHudSummary {
            economy,
            show_mana,
            bank_rates,
            has_active_market,
            can_propose_recurring_trade,
            has_meaningful_actions,
            points: self.points(viewer),
            victory_points: self.victory_points,
        }
    }

    /// True if `player` is active in `Phase::Playing` and still has at least one
    /// meaningful action available (unit order, build, upgrade, recruit, mage upgrade,
    /// global spell, or confirmable trade).
    pub fn has_meaningful_actions(&self, player: PlayerId) -> bool {
        if !matches!(self.phase, Phase::Playing) || self.current != player || self.is_inactive_player(player) {
            return false;
        }
        // Any unit with remaining meaningful actions.
        if self.units.iter().any(|u| {
            u.owner == player && self.unit_context(player, u.id).is_some_and(|ctx| ctx.has_remaining_actions)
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
        let tile_building_upkeep = tb.map(|b| balance::tile_building_upkeep(b.kind));

        // Build options: show when tile has no special building and is non-barren/structure-free.
        let mut build_options = Vec::new();
        if tb.is_none() && !info.barren && self.structure_at(tile).is_none() && !influence.unlocked_for_viewer.is_empty()
        {
            for &kind in &influence.unlocked_for_viewer {
                let cost = kind.cost();
                let res = self.can_build_tile_building(viewer, kind, tile);
                let blocker = res.err().map(|e| match e {
                    RuleError::LocalUnlockRequired => BlockerReason::NoLocalInfluence {
                        required_tier: kind.required_tier(),
                    },
                    other => self.blocker_for(viewer, other, Some(&cost)),
                });
                build_options.push(ActionOption {
                    action: Action::BuildTileBuilding { kind, tile },
                    cost,
                    available: blocker.is_none(),
                    blocker,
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
            let source = crate::RecruitSource::TileBuilding(tile);
            let spawn_tiles = self.recruit_tiles(viewer, unit_kind, source);
            let blocker = if !spawn_tiles.is_empty() {
                None
            } else if let Err(err) = self.require_turn(viewer) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else if let Some(reason) = b.inactive {
                Some(BlockerReason::BuildingInactive(reason))
            } else if b.recruited_this_turn {
                Some(BlockerReason::AlreadyRecruitedThisTurn)
            } else if let Err(err) = self.require_funds(viewer, &cost) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else {
                Some(BlockerReason::NoValidTarget)
            };
            Some(RecruitContext {
                kind: unit_kind,
                cost,
                upkeep: balance::unit_upkeep(unit_kind),
                available: blocker.is_none(),
                blocker,
                spawn_tiles,
            })
        });

        let market_rate = tb
            .filter(|b| b.owner == viewer && b.kind == TileBuildingKind::Market && b.inactive.is_none() && !info.barren)
            .and_then(|_| self.bank_rate(viewer, info.resource).ok());

        TileContext {
            tile,
            resource: info.resource,
            rich: info.rich,
            barren: info.barren,
            structure: self.structure_at(tile),
            structure_holder: self.structure_holder(tile),
            enchantment: self.enchantment_at(tile).copied(),
            item: self.item_at(tile).copied(),
            robber: self.robber_at(tile).cloned(),
            unit_id: self.unit_at(tile).map(|u| u.id),
            tile_building: tb,
            tile_building_upkeep,
            influence,
            build_options,
            recruit_option,
            market_rate,
        }
    }

    /// Authoritative board-first context when selecting/inspecting a corner vertex.
    pub fn vertex_context(&self, viewer: PlayerId, vertex: VertexId) -> VertexContext {
        let b = self.building(vertex);
        let max_hp = self.building_max_hp(vertex);
        let is_final_settlement = self.is_final_settlement(vertex);
        let influence_tiles = self.settlement_influence(vertex);

        let build_outpost = if b.is_none() {
            let cost = balance::OUTPOST_COST;
            let res = self.can_build_outpost(viewer, vertex);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            Some(ActionOption {
                action: Action::BuildOutpost(vertex),
                cost,
                available: blocker.is_none(),
                blocker,
            })
        } else {
            None
        };

        let upgrade = b.and_then(|b| {
            if b.owner != viewer {
                return None;
            }
            let (to, cost) = b.kind.upgrade()?;
            let action = match to {
                BuildingKind::Town => Action::UpgradeTown(vertex),
                BuildingKind::City => Action::UpgradeCity(vertex),
                BuildingKind::Outpost => return None,
            };
            let res = self.can_upgrade(viewer, vertex, to);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            let influence_before = self.settlement_influence_tiles(vertex, b.kind).len();
            let influence_after = self.settlement_influence_tiles(vertex, to).len();
            let mana_per_turn_after = if to == BuildingKind::City { balance::CASTLE_MANA_INCOME } else { 0 };
            Some(UpgradeContext {
                to,
                action,
                cost,
                yield_before: b.kind.yield_per_tile(),
                yield_after: to.yield_per_tile(),
                influence_before,
                influence_after,
                mana_per_turn_after,
                available: blocker.is_none(),
                blocker,
            })
        });

        let recruit_villager = b.and_then(|b| {
            if b.owner != viewer || !b.kind.is_settlement() {
                return None;
            }
            let cost = balance::VILLAGER_RECRUIT_COST;
            let source = crate::RecruitSource::Settlement(vertex);
            let spawn_tiles = self.recruit_tiles(viewer, UnitKind::Villager, source);
            let blocker = if !spawn_tiles.is_empty() {
                None
            } else if let Err(err) = self.require_turn(viewer) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else if b.recruited_this_turn {
                Some(BlockerReason::AlreadyRecruitedThisTurn)
            } else if let Err(err) = self.require_funds(viewer, &cost) {
                Some(self.blocker_for(viewer, err, Some(&cost)))
            } else {
                Some(BlockerReason::NoValidTarget)
            };
            Some(RecruitContext {
                kind: UnitKind::Villager,
                cost,
                upkeep: balance::unit_upkeep(UnitKind::Villager),
                available: blocker.is_none(),
                blocker,
                spawn_tiles,
            })
        });

        VertexContext {
            vertex,
            building: b,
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
            let cost = balance::ROAD_COST;
            let res = self.can_build_road(viewer, edge);
            let blocker = res.err().map(|e| self.blocker_for(viewer, e, Some(&cost)));
            Some(ActionOption {
                action: Action::BuildRoad(edge),
                cost,
                available: blocker.is_none(),
                blocker,
            })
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
                    } else if unit.ap == 0 {
                        Some(BlockerReason::UnitExhausted)
                    } else if unit.cast_this_turn {
                        Some(BlockerReason::AlreadyCastThisTurn)
                    } else if let Err(err) = self.require_funds(viewer, &cost) {
                        Some(self.blocker_for(viewer, err, Some(&cost)))
                    } else {
                        Some(BlockerReason::NoValidTarget)
                    };
                    MageSpellOption {
                        spell,
                        mana_cost,
                        available: blocker.is_none(),
                        blocker,
                        targets,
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
            && (!move_targets.is_empty()
                || !attack_previews.is_empty()
                || !repair_targets.is_empty()
                || can_lay_blockade
                || can_lift_blockade
                || mage_spells.iter().any(|s| s.available)
                || mage_upgrade.as_ref().is_some_and(|u| u.available));

        Some(UnitContext {
            max_hp: unit.kind.max_hp(),
            max_ap: unit.kind.max_ap(),
            upkeep: balance::unit_upkeep(unit.kind),
            unit,
            move_targets,
            attack_previews,
            repair_targets,
            can_lay_blockade,
            can_lift_blockade,
            mage_spells,
            mage_upgrade,
            has_remaining_actions,
        })
    }
}
