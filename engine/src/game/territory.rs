//! Territory subsystem (Lane 2B owned): settlement influence, local unlocks,
//! placement validation, influence loss/restoration, production rings, and roads.

use std::collections::VecDeque;

use crate::{
    balance,
    contracts::InfluenceSummary,
    game::{Building, BuildingKind, Event, Game, RuleError, TileBuildingKind},
    types::{EdgeId, PlayerId, TileId, VertexId},
};

impl Game {
    pub(super) fn touches_own_road(&self, player: PlayerId, v: VertexId) -> bool {
        self.board.vertex(v).edges.iter().any(|&e| self.road_owner(e) == Some(player))
    }

    pub fn road_connects(&self, player: PlayerId, e: EdgeId) -> bool {
        self.board
            .edge(e)
            .vertices
            .iter()
            .any(|&v| self.building(v).is_some_and(|b| b.owner == player) || self.touches_own_road(player, v))
    }

    pub fn can_build_road(&self, player: PlayerId, e: EdgeId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if e.index() >= self.roads.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.road(e).is_some() {
            return Err(RuleError::EdgeTaken);
        }
        if !self.road_connects(player, e) {
            return Err(RuleError::NotConnected);
        }
        self.require_funds(player, &balance::ROAD_COST)
    }

    pub fn can_build_outpost(&self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if v.index() >= self.buildings.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.building(v).is_some() {
            return Err(RuleError::VertexTaken);
        }
        if !self.touches_own_road(player, v) {
            return Err(RuleError::NotConnected);
        }
        self.require_funds(player, &balance::OUTPOST_COST)
    }

    pub fn can_upgrade(&self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.require_turn(player)?;
        let building = self.building(v).ok_or(RuleError::NotUpgradable)?;
        if building.owner != player {
            return Err(RuleError::NotUpgradable);
        }
        match building.kind.upgrade() {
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

    /// Tiles where `player` may construct specialist tile buildings (pre-flight
    /// legacy baseline; replaced by local influence rules in Lane 2B).
    pub fn tile_building_zone(&self, player: PlayerId) -> Vec<TileId> {
        let mut tiles: Vec<TileId> = Vec::new();
        for v in &self.board.vertices {
            if self.building(v.id).is_some_and(|b| b.owner == player && b.kind == BuildingKind::City) {
                tiles.extend_from_slice(&v.tiles);
            }
        }
        for ringed in self.ringed_tiles(player) {
            if self.city_on(ringed) {
                tiles.push(ringed);
                tiles.extend_from_slice(&self.board.tile(ringed).neighbors);
            }
        }
        tiles.sort();
        tiles.dedup();
        tiles
    }

    /// Highest local settlement tier (`Town` or `City`) with which `player`
    /// influences `tile` (stub; implemented by Lane 2B).
    pub fn local_unlock_tier(&self, player: PlayerId, tile: TileId) -> Option<BuildingKind> {
        if self.tile_building_zone(player).contains(&tile) {
            Some(BuildingKind::City)
        } else {
            None
        }
    }

    /// Full territorial influence summary for `tile` from `viewer`'s perspective
    /// (stub; implemented by Lane 2B).
    pub fn influence_at(&self, tile: TileId, viewer: PlayerId) -> InfluenceSummary {
        InfluenceSummary {
            tile,
            owner_tiers: Vec::new(),
            unlocked_for_viewer: if self.local_unlock_tier(viewer, tile).is_some() {
                TileBuildingKind::ALL.to_vec()
            } else {
                Vec::new()
            },
            ring_owner: self.ring_owner(tile),
        }
    }

    /// Reconciles special building support status after settlement changes
    /// (stub; implemented by Lane 2B).
    pub(super) fn reconcile_influence(&mut self) {}

    pub fn can_build_tile_building(
        &self,
        player: PlayerId,
        kind: TileBuildingKind,
        tile: TileId,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !self.has_city(player) {
            return Err(RuleError::RequiresCastle);
        }
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.board.tile(tile).barren || self.structure_at(tile).is_some() {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        if self.tile_building(tile).is_some() {
            return Err(RuleError::TileOccupied);
        }
        if self.robber_at(tile).is_some() || self.unit_at(tile).is_some_and(|u| u.owner != player) {
            return Err(RuleError::TileOccupied);
        }
        if !self.tile_building_zone(player).contains(&tile) {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        self.require_funds(player, &kind.cost())
    }

    pub fn tile_building_spots(&self, player: PlayerId, kind: TileBuildingKind) -> Vec<TileId> {
        self.tile_building_zone(player)
            .into_iter()
            .filter(|&t| self.can_build_tile_building(player, kind, t).is_ok())
            .collect()
    }

    pub fn has_tile_building_spot(&self, player: PlayerId, kind: TileBuildingKind) -> bool {
        self.tile_building_zone(player).into_iter().any(|t| self.can_build_tile_building(player, kind, t).is_ok())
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
        self.pay(player, &balance::OUTPOST_COST);
        self.buildings[v.index()] = Some(Building { owner: player, kind: BuildingKind::Outpost, hp: balance::OUTPOST_HP });
        self.log(Event::Built { player, vertex: v, kind: BuildingKind::Outpost });
        self.reconcile_influence();
        self.check_victory(player);
        Ok(())
    }

    pub(super) fn upgrade(&mut self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.can_upgrade(player, v, to)?;
        let (_, cost) = self.building(v).and_then(|b| b.kind.upgrade()).expect("checked");
        self.pay(player, &cost);
        self.buildings[v.index()] = Some(Building { owner: player, kind: to, hp: to.max_hp() });
        self.log(Event::Upgraded { player, vertex: v, to });
        self.reconcile_influence();
        self.check_victory(player);
        Ok(())
    }

    /// Supply-line rule (legacy; removed by Lane 2B per Edge Case #8).
    pub(super) fn collapse_orphaned_roads(&mut self, owner: PlayerId) {
        let mut visited_v = vec![false; self.board.vertices.len()];
        let mut reachable_e = vec![false; self.board.edges.len()];
        let mut queue = VecDeque::new();
        for (i, b) in self.buildings.iter().enumerate() {
            if b.is_some_and(|b| b.owner == owner) {
                visited_v[i] = true;
                queue.push_back(VertexId(i as u16));
            }
        }
        while let Some(v) = queue.pop_front() {
            for &e in &self.board.vertex(v).edges {
                if self.road_owner(e) == Some(owner) {
                    reachable_e[e.index()] = true;
                    for &next_v in &self.board.edge(e).vertices {
                        if !visited_v[next_v.index()] {
                            visited_v[next_v.index()] = true;
                            queue.push_back(next_v);
                        }
                    }
                }
            }
        }
        let orphaned: Vec<EdgeId> = (0..self.roads.len())
            .filter(|&i| self.roads[i].is_some_and(|r| r.owner == owner) && !reachable_e[i])
            .map(|i| EdgeId(i as u16))
            .collect();
        for edge in orphaned {
            self.roads[edge.index()] = None;
            self.log(Event::RoadCollapsed { owner, edge });
        }
    }
}
