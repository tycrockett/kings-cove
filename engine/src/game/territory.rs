//! Territory subsystem (Lane 2B owned): settlement influence, local unlocks,
//! placement validation, influence loss/restoration, production rings, and roads.

use std::collections::VecDeque;

use crate::{
    balance,
    contracts::{InactiveReason, InfluenceSummary, RecruitSource},
    game::{Building, BuildingKind, Event, Game, RuleError, TileBuildingKind},
    types::{EdgeId, PlayerId, TileId, VertexId},
};

fn tier_satisfies(have: BuildingKind, required: BuildingKind) -> bool {
    match required {
        BuildingKind::Outpost => true,
        BuildingKind::Town => matches!(have, BuildingKind::Town | BuildingKind::City),
        BuildingKind::City => have == BuildingKind::City,
    }
}

impl Game {
    pub(super) fn touches_own_road(&self, player: PlayerId, v: VertexId) -> bool {
        self.board.vertex(v).edges.iter().any(|&e| self.road_owner(e) == Some(player))
    }

    /// True if vertex `v` holds a corner building owned by `player`, or can
    /// reach at least one corner building owned by `player` along `player`'s
    /// roads. Ensures disconnected/orphaned road fragments cannot be expanded
    /// until reconnected to an owned corner building (Edge Case #8).
    pub fn is_connected_to_settlement(&self, player: PlayerId, v: VertexId) -> bool {
        if v.index() >= self.board.vertices.len() {
            return false;
        }
        if self.building(v).is_some_and(|b| b.owner == player) {
            return true;
        }
        let mut visited = vec![false; self.board.vertices.len()];
        let mut queue = VecDeque::new();
        visited[v.index()] = true;
        queue.push_back(v);
        while let Some(curr) = queue.pop_front() {
            for &e in &self.board.vertex(curr).edges {
                if self.road_owner(e) != Some(player) {
                    continue;
                }
                for &next in &self.board.edge(e).vertices {
                    if !visited[next.index()] {
                        if self.building(next).is_some_and(|b| b.owner == player) {
                            return true;
                        }
                        visited[next.index()] = true;
                        queue.push_back(next);
                    }
                }
            }
        }
        false
    }

    pub fn road_connects(&self, player: PlayerId, e: EdgeId) -> bool {
        self.board.edge(e).vertices.iter().any(|&v| self.is_connected_to_settlement(player, v))
    }

    pub fn can_build_road(&self, player: PlayerId, e: EdgeId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if e.index() >= self.roads.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.road(e).is_some() {
            return Err(RuleError::EdgeTaken);
        }
        if self.is_edge_cracked(e) {
            return Err(RuleError::EdgeCracked);
        }
        if !self.road_connects(player, e) {
            return Err(RuleError::NotConnected);
        }
        let cost = self.road_cost();
        self.require_funds(player, &cost)
    }

    pub fn can_build_outpost(&self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if v.index() >= self.buildings.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.building(v).is_some() {
            return Err(RuleError::VertexTaken);
        }
        if !self.touches_own_road(player, v) || !self.is_connected_to_settlement(player, v) {
            return Err(RuleError::NotConnected);
        }
        let cost = self.outpost_cost();
        self.require_funds(player, &cost)
    }

    pub fn can_upgrade(&self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.require_turn(player)?;
        let building = self.building(v).ok_or(RuleError::NotUpgradable)?;
        if building.owner != player {
            return Err(RuleError::NotUpgradable);
        }
        match self.upgrade_cost(building.kind) {
            Some((next, cost)) if next == to => {
                if self.settlement_nearby(v) {
                    return Err(RuleError::SettlementTooClose);
                }
                self.require_funds(player, &cost)
            }
            _ => Err(RuleError::NotUpgradable),
        }
    }

    pub fn settlement_nearby(&self, v: VertexId) -> bool {
        self.board.vertex_neighbors(v).any(|n| self.building(n).is_some_and(|b| b.kind.is_settlement()))
    }

    /// Tiles influenced by a corner building of `kind` placed at vertex `v`:
    /// Outpost = 0 tiles, Town = up to 3 adjacent tiles, Castle (`City`) = up
    /// to 6 nearby tiles.
    pub fn settlement_influence_tiles(&self, v: VertexId, kind: BuildingKind) -> Vec<TileId> {
        match kind {
            BuildingKind::Outpost => Vec::new(),
            BuildingKind::Town => self.board.town_influence_tiles(v),
            BuildingKind::City => self.board.castle_influence_tiles(v),
        }
    }

    /// Tiles influenced by whatever corner building currently stands at `v`
    /// (empty if none or if it is an Outpost).
    pub fn settlement_influence(&self, v: VertexId) -> Vec<TileId> {
        match self.building(v) {
            Some(b) => self.settlement_influence_tiles(v, b.kind),
            None => Vec::new(),
        }
    }

    /// Highest local settlement tier (`Town` or `City`) with which `player`
    /// influences `tile`. Overlapping owned settlements yield the highest tier
    /// (`City > Town`).
    pub fn local_unlock_tier(&self, player: PlayerId, tile: TileId) -> Option<BuildingKind> {
        if tile.index() >= self.board.tiles.len() {
            return None;
        }
        let mut best: Option<BuildingKind> = None;
        for &v in &self.board.tile(tile).vertices {
            if let Some(b) = self.building(v)
                && b.owner == player
            {
                match b.kind {
                    BuildingKind::City => return Some(BuildingKind::City),
                    BuildingKind::Town => best = Some(BuildingKind::Town),
                    BuildingKind::Outpost => {}
                }
            }
            for n in self.board.vertex_neighbors(v) {
                if let Some(b) = self.building(n)
                    && b.owner == player
                    && b.kind == BuildingKind::City
                {
                    return Some(BuildingKind::City);
                }
            }
        }
        best
    }

    /// Full territorial influence summary for `tile` from `viewer`'s perspective.
    pub fn influence_at(&self, tile: TileId, viewer: PlayerId) -> InfluenceSummary {
        let mut owner_tiers: Vec<(PlayerId, BuildingKind)> = self
            .players
            .iter()
            .filter_map(|p| self.local_unlock_tier(p.id, tile).map(|tier| (p.id, tier)))
            .collect();
        owner_tiers.sort_by_key(|&(player, _)| player);
        let viewer_tier = self.local_unlock_tier(viewer, tile);
        let viewer_faction = self.faction_of(viewer);
        let unlocked_for_viewer = TileBuildingKind::for_faction(viewer_faction)
            .iter()
            .copied()
            .filter(|&kind| viewer_tier.is_some_and(|tier| tier_satisfies(tier, kind.required_tier())))
            .collect();
        InfluenceSummary { tile, owner_tiers, unlocked_for_viewer, ring_owner: self.ring_owner(tile) }
    }

    /// Sorted, deduplicated union of all tiles influenced by `player`'s Towns
    /// (3 tiles each) and Castles (6 tiles each). Production rings do NOT expand
    /// territorial influence.
    pub fn tile_building_zone(&self, player: PlayerId) -> Vec<TileId> {
        let mut tiles: Vec<TileId> = Vec::new();
        for v in &self.board.vertices {
            if let Some(b) = self.building(v.id)
                && b.owner == player
            {
                tiles.extend(self.settlement_influence_tiles(v.id, b.kind));
            }
        }
        tiles.sort();
        tiles.dedup();
        tiles
    }

    /// Sorted, deduplicated tiles where `player`'s local settlement tier
    /// satisfies `kind.required_tier()`.
    pub fn tile_building_zone_for(&self, player: PlayerId, kind: TileBuildingKind) -> Vec<TileId> {
        let required = kind.required_tier();
        let mut tiles: Vec<TileId> = Vec::new();
        for v in &self.board.vertices {
            if let Some(b) = self.building(v.id)
                && b.owner == player
                && tier_satisfies(b.kind, required)
            {
                tiles.extend(self.settlement_influence_tiles(v.id, b.kind));
            }
        }
        tiles.sort();
        tiles.dedup();
        tiles
    }

    /// Reconciles special building support status after settlement construction,
    /// upgrade, or destruction.
    ///
    /// - Unsupported buildings transition to `Some(InactiveReason::NoInfluence)` (and clear `resume_pending`).
    /// - Supported buildings that were `Some(InactiveReason::NoInfluence)`
    ///   immediately reactivate (`None`).
    /// - `Some(InactiveReason::Unfunded)` and `Some(InactiveReason::Paused)` are preserved when influence is present.
    pub(super) fn reconcile_influence(&mut self) {
        let mut changes: Vec<(TileId, PlayerId, TileBuildingKind, Option<InactiveReason>)> = Vec::new();
        for i in 0..self.tile_buildings.len() {
            let Some(tb) = self.tile_buildings[i] else {
                continue;
            };
            let tile = TileId(i as u16);
            let supported = self
                .local_unlock_tier(tb.owner, tile)
                .is_some_and(|tier| tier_satisfies(tier, tb.kind.required_tier()));
            if !supported {
                if tb.inactive != Some(InactiveReason::NoInfluence) {
                    changes.push((tile, tb.owner, tb.kind, Some(InactiveReason::NoInfluence)));
                }
            } else if tb.inactive == Some(InactiveReason::NoInfluence) {
                changes.push((tile, tb.owner, tb.kind, None));
            }
        }
        for (tile, owner, kind, inactive) in changes {
            if let Some(tb) = self.tile_buildings[tile.index()].as_mut() {
                tb.inactive = inactive;
                if inactive == Some(InactiveReason::NoInfluence) {
                    tb.unfunded_turns = 0;
                    tb.resume_pending = false;
                }
            }
            self.log(Event::TileBuildingStatusChanged { tile, owner, kind, inactive });
        }
    }

    pub fn can_set_tile_building_paused(
        &self,
        player: PlayerId,
        tile: TileId,
        paused: bool,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        let tb = self.tile_building(tile).ok_or(RuleError::InvalidTarget)?;
        if tb.owner != player || tb.kind.recruits().is_none() {
            return Err(RuleError::InvalidTarget);
        }
        if tb.inactive == Some(InactiveReason::NoInfluence) {
            return Err(RuleError::BuildingInactive(InactiveReason::NoInfluence));
        }
        if paused {
            if tb.inactive == Some(InactiveReason::Paused) && !tb.resume_pending {
                return Err(RuleError::InvalidTarget);
            }
        } else if tb.inactive != Some(InactiveReason::Paused) || tb.resume_pending {
            return Err(RuleError::InvalidTarget);
        }
        Ok(())
    }

    pub(super) fn set_tile_building_paused(
        &mut self,
        player: PlayerId,
        tile: TileId,
        paused: bool,
    ) -> Result<(), RuleError> {
        self.can_set_tile_building_paused(player, tile, paused)?;
        let tb = self.tile_buildings[tile.index()].as_mut().expect("checked");
        let kind = tb.kind;
        let resume_pending = if paused {
            tb.inactive = Some(InactiveReason::Paused);
            tb.resume_pending = false;
            tb.unfunded_turns = 0;
            false
        } else {
            // Option B: resuming queues reactivation for next turn-start upkeep payment.
            tb.resume_pending = true;
            true
        };
        self.log(Event::TileBuildingPauseChanged { tile, owner: player, kind, paused, resume_pending });
        Ok(())
    }

    pub fn can_build_tile_building(
        &self,
        player: PlayerId,
        kind: TileBuildingKind,
        tile: TileId,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if kind.faction() != self.faction_of(player) {
            return Err(RuleError::WrongFaction);
        }
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.board.tile(tile).barren || self.structure_at(tile).is_some() {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        if kind.is_market_like() && self.board.tile(tile).plains {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        if self.tile_building(tile).is_some() {
            return Err(RuleError::TileOccupied);
        }
        if self.robber_at(tile).is_some() || self.units_at(tile).any(|u| !self.are_allies(u.owner, player)) {
            return Err(RuleError::TileOccupied);
        }
        if !self.local_unlock_tier(player, tile).is_some_and(|tier| tier_satisfies(tier, kind.required_tier())) {
            return Err(RuleError::LocalUnlockRequired);
        }
        let cost = self.tile_building_cost(kind);
        self.require_funds(player, &cost)
    }

    pub fn tile_building_spots(&self, player: PlayerId, kind: TileBuildingKind) -> Vec<TileId> {
        self.tile_building_zone_for(player, kind)
            .into_iter()
            .filter(|&t| self.can_build_tile_building(player, kind, t).is_ok())
            .collect()
    }

    pub fn has_tile_building_spot(&self, player: PlayerId, kind: TileBuildingKind) -> bool {
        self.tile_building_zone_for(player, kind)
            .into_iter()
            .any(|t| self.can_build_tile_building(player, kind, t).is_ok())
    }

    pub fn has_road_spot(&self, player: PlayerId) -> bool {
        self.board.edges.iter().any(|e| self.can_build_road(player, e.id).is_ok())
    }

    pub fn has_outpost_spot(&self, player: PlayerId) -> bool {
        self.board.vertices.iter().any(|v| self.can_build_outpost(player, v.id).is_ok())
    }

    pub fn has_upgrade_spot(&self, player: PlayerId, to: BuildingKind) -> bool {
        self.board.vertices.iter().any(|v| self.can_upgrade(player, v.id, to).is_ok())
    }

    pub fn ring_owner(&self, tile: TileId) -> Option<PlayerId> {
        if tile.index() >= self.board.tiles.len() {
            return None;
        }
        let t = self.board.tile(tile);
        let owner = self.road_owner(t.edges[0])?;
        (t.edges[1..].iter().all(|&e| self.road_owner(e) == Some(owner))
            && t.vertices.iter().all(|&v| self.building(v).is_some_and(|b| b.owner == owner)))
        .then_some(owner)
    }

    pub fn ringed_tiles(&self, player: PlayerId) -> Vec<TileId> {
        self.board.tile_ids().filter(|&t| self.ring_owner(t) == Some(player)).collect()
    }

    pub fn city_on(&self, tile: TileId) -> bool {
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.kind == BuildingKind::City))
    }

    pub(super) fn build_outpost(&mut self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.can_build_outpost(player, v)?;
        let cost = self.outpost_cost();
        self.pay(player, &cost);
        self.buildings[v.index()] = Some(Building::new(player, BuildingKind::Outpost));
        // If the player recovered from Final Stand (now > 1 corner building), clamp any
        // formerly-fortified building back to its normal max HP (retaining `final_stand_granted`
        // so the one-time bonus cannot be farmed).
        if self.player_corner_buildings(player) > 1 {
            for slot in &mut self.buildings {
                if let Some(b) = slot.as_mut()
                    && b.owner == player
                    && b.hp > b.kind.max_hp()
                {
                    b.hp = b.kind.max_hp();
                }
            }
        }
        self.log(Event::Built { player, vertex: v, kind: BuildingKind::Outpost });
        self.reconcile_influence();
        Ok(())
    }

    pub(super) fn upgrade(&mut self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.can_upgrade(player, v, to)?;
        let prev = self.building(v).expect("checked");
        let (_, cost) = self.upgrade_cost(prev.kind).expect("checked");
        self.pay(player, &cost);
        let bonus = if prev.final_stand_granted && self.is_final_settlement(v) {
            balance::FINAL_SETTLEMENT_BONUS_HP
        } else {
            0
        };
        self.buildings[v.index()] = Some(Building {
            owner: player,
            kind: to,
            hp: to.max_hp() + bonus,
            spawn_cooldown: prev.spawn_cooldown,
            final_stand_granted: prev.final_stand_granted,
            cold: prev.cold,
            winter_unfunded_turns: prev.winter_unfunded_turns,
        });
        self.adopt_orphaned_units(player, RecruitSource::Settlement(v));
        self.log(Event::Upgraded { player, vertex: v, to });
        self.reconcile_influence();
        Ok(())
    }
}
