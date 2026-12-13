//! Military subsystem (Lane 3A owned): direct recruitment, recruitment timing,
//! flexible deterministic combat, final-settlement defense, elimination,
//! conquest victory, defense towers, repair, and blockades.

use std::collections::{BTreeMap, VecDeque};

use crate::{
    balance,
    contracts::{BuildingCapacity, CombatPreview, CombatTargetClass, RecruitOrigin, RecruitSource},
    game::{
        Answer, Blockade, Event, Game, MoveAnchor, RepairTarget, RuleError, Target, TileBuildingKind, Unit, UnitKind,
    },
    types::{EdgeId, PlayerId, Resources, RobberId, TileId, UnitId, VertexId},
};

struct ResolvedAttack {
    preview: CombatPreview,
    raw_damage: u32,
}

impl Game {
    pub fn player_corner_buildings(&self, player: PlayerId) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.owner == player).count() as u32
    }

    /// True if `v` holds its owner's sole remaining corner building (Final Stand).
    pub fn is_final_settlement(&self, v: VertexId) -> bool {
        let Some(b) = self.building(v) else { return false };
        self.player_corner_buildings(b.owner) == 1
    }

    /// Effective max HP of the building at `v` (includes Final Stand bonus while it remains the owner's last building).
    pub fn building_max_hp(&self, v: VertexId) -> u32 {
        let Some(b) = self.building(v) else { return 0 };
        let bonus = if b.final_stand_granted && self.is_final_settlement(v) {
            balance::FINAL_SETTLEMENT_BONUS_HP
        } else {
            0
        };
        b.kind.max_hp() + bonus
    }

    pub(super) fn ready_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.ap == 0 {
            return Err(RuleError::UnitExhausted);
        }
        Ok(unit)
    }

    pub(super) fn free_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        Ok(unit)
    }

    /// Authoritative local recruitment capacity for `source`, or `None` if no
    /// recruitment building stands there (empty, Outpost, Market, or Tower).
    /// Applies active seasonal recruitment capacity modifiers (e.g. Spring +25%).
    /// When temporary modifiers expire, existing living units are never removed;
    /// `occupied` may exceed `max`, pausing new recruitment until below `max`.
    pub fn building_capacity(&self, source: RecruitSource) -> Option<BuildingCapacity> {
        let mods = self.seasonal_modifiers();
        match source {
            RecruitSource::Settlement(v) => {
                let b = self.building(v)?;
                let base_max = balance::settlement_recruit_capacity(b.kind);
                if base_max == 0 {
                    return None;
                }
                let max = mods.apply_recruitment_capacity(base_max);
                let occupied = self
                    .units
                    .iter()
                    .filter(|u| {
                        u.owner == b.owner
                            && u.kind == UnitKind::Villager
                            && u.recruit_origin == Some(RecruitOrigin::Settlement(v))
                    })
                    .count() as u32;
                Some(BuildingCapacity { unit_kind: UnitKind::Villager, occupied, max })
            }
            RecruitSource::TileBuilding(tile) => {
                let tb = self.tile_building(tile)?;
                let unit_kind = tb.kind.recruits()?;
                let base_max = balance::tile_building_recruit_capacity(tb.kind);
                if base_max == 0 {
                    return None;
                }
                let max = mods.apply_recruitment_capacity(base_max);
                let occupied = self
                    .units
                    .iter()
                    .filter(|u| {
                        u.owner == tb.owner
                            && u.kind == unit_kind
                            && u.recruit_origin == Some(RecruitOrigin::TileBuilding(tile))
                    })
                    .count() as u32;
                Some(BuildingCapacity { unit_kind, occupied, max })
            }
        }
    }

    /// Transitions living units associated with a destroyed recruitment building
    /// to [`RecruitOrigin::Orphaned`] so they stay alive and functional without
    /// spilling into other standing buildings.
    pub(super) fn orphan_units_of(&mut self, owner: PlayerId, source: RecruitSource) {
        let origin = RecruitOrigin::from(source);
        for u in &mut self.units {
            if u.owner == owner && u.recruit_origin == Some(origin) {
                u.recruit_origin = Some(RecruitOrigin::Orphaned);
            }
        }
    }

    /// Automatically adopts up to `remaining` living [`RecruitOrigin::Orphaned`]
    /// units of `owner` and matching `UnitKind` (in deterministic ascending
    /// `UnitId` order) when a recruitment building is constructed or upgraded.
    /// Prevents demolition/destruction + reconstruction capacity exploits.
    pub(super) fn adopt_orphaned_units(&mut self, owner: PlayerId, source: RecruitSource) {
        let Some(cap) = self.building_capacity(source) else { return };
        let mut slots = cap.remaining();
        if slots == 0 {
            return;
        }
        let target_origin = RecruitOrigin::from(source);
        let mut orphan_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| {
                u.owner == owner
                    && u.kind == cap.unit_kind
                    && u.recruit_origin == Some(RecruitOrigin::Orphaned)
            })
            .map(|u| u.id)
            .collect();
        orphan_ids.sort();
        for uid in orphan_ids {
            if slots == 0 {
                break;
            }
            if let Some(u) = self.units.iter_mut().find(|u| u.id == uid) {
                u.recruit_origin = Some(target_origin);
                slots -= 1;
            }
        }
    }

    pub fn can_recruit(
        &self,
        player: PlayerId,
        kind: UnitKind,
        source: RecruitSource,
        tile: TileId,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        let cost = balance::unit_recruit_cost(kind).ok_or(RuleError::InvalidTarget)?;
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        match source {
            RecruitSource::Settlement(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                if b.owner != player || !b.kind.is_settlement() || kind != UnitKind::Villager {
                    return Err(RuleError::InvalidTarget);
                }
                if b.cold {
                    return Err(RuleError::SettlementCold);
                }
                if self.building_capacity(source).is_some_and(BuildingCapacity::is_full) {
                    return Err(RuleError::BuildingCapacityFull);
                }
                if b.recruited_this_turn {
                    return Err(RuleError::AlreadyRecruitedThisTurn);
                }
                if !self.board.vertex(v).tiles.contains(&tile) {
                    return Err(RuleError::NotAdjacent);
                }
            }
            RecruitSource::TileBuilding(tb_tile) => {
                let tb = self.tile_building(tb_tile).ok_or(RuleError::InvalidTarget)?;
                if tb.owner != player || tb.kind.recruits() != Some(kind) {
                    return Err(RuleError::InvalidTarget);
                }
                if let Some(reason) = tb.inactive {
                    return Err(RuleError::BuildingInactive(reason));
                }
                if self.building_capacity(source).is_some_and(BuildingCapacity::is_full) {
                    return Err(RuleError::BuildingCapacityFull);
                }
                if tb.recruited_this_turn {
                    return Err(RuleError::AlreadyRecruitedThisTurn);
                }
                if tile != tb_tile && !self.board.are_adjacent(tb_tile, tile) {
                    return Err(RuleError::NotAdjacent);
                }
            }
        }
        if !self.can_stack_unit_on(player, None, tile) || self.item_at(tile).is_some() {
            return Err(RuleError::TileOccupied);
        }
        self.require_funds(player, &cost)
    }

    pub fn recruit_tiles(&self, player: PlayerId, kind: UnitKind, source: RecruitSource) -> Vec<TileId> {
        let mut candidates: Vec<TileId> = match source {
            RecruitSource::Settlement(v) => {
                if v.index() >= self.board.vertices.len() {
                    return Vec::new();
                }
                self.board.vertex(v).tiles.clone()
            }
            RecruitSource::TileBuilding(tb_tile) => {
                if tb_tile.index() >= self.board.tiles.len() {
                    return Vec::new();
                }
                std::iter::once(tb_tile).chain(self.board.tile(tb_tile).neighbors.iter().copied()).collect()
            }
        };
        candidates.retain(|&t| self.can_recruit(player, kind, source, t).is_ok());
        candidates.sort();
        candidates.dedup();
        candidates
    }

    pub(super) fn recruit(
        &mut self,
        player: PlayerId,
        kind: UnitKind,
        source: RecruitSource,
        tile: TileId,
    ) -> Result<(), RuleError> {
        self.can_recruit(player, kind, source, tile)?;
        let cost = balance::unit_recruit_cost(kind).expect("checked");
        self.pay(player, &cost);
        match source {
            RecruitSource::Settlement(v) => {
                self.buildings[v.index()].as_mut().expect("checked").recruited_this_turn = true;
            }
            RecruitSource::TileBuilding(tb_tile) => {
                self.tile_buildings[tb_tile.index()].as_mut().expect("checked").recruited_this_turn = true;
            }
        }
        let id = UnitId(self.next_id());
        let mut unit = Unit::new(id, player, kind, tile);
        unit.recruit_origin = Some(RecruitOrigin::from(source));
        self.units.push(unit);
        self.log(Event::UnitRecruited { unit: id, owner: player, kind, source, tile });
        if self.ward_hits_unit(player, id, tile) {
            self.arrived(player, id, tile);
        }
        Ok(())
    }

    fn movable_unit(&self, player: PlayerId, id: UnitId) -> Result<(&Unit, MoveAnchor), RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        let anchor = unit.move_anchor.unwrap_or(MoveAnchor { origin: unit.tile, ap_at_origin: unit.ap });
        if anchor.ap_at_origin == 0 {
            return Err(RuleError::UnitExhausted);
        }
        Ok((unit, anchor))
    }

    /// Shortest valid path distance from `unit`'s movement anchor to every reachable
    /// tile within `anchor.ap_at_origin` steps (excluding `unit.tile` itself).
    ///
    /// Pathing respects non-moveable tiles (robbers, enemy units, or tiles already
    /// holding [`balance::MAX_UNITS_PER_TILE`] other friendly units). Enemy wards and
    /// collectable items may be landed on (locking in the move), but cannot be skipped
    /// through without stopping.
    pub fn move_distances(&self, player: PlayerId, id: UnitId) -> BTreeMap<TileId, u32> {
        let Ok((unit, anchor)) = self.movable_unit(player, id) else {
            return BTreeMap::new();
        };
        let can_collect = unit.kind.can_collect_items();
        let mut seen: BTreeMap<TileId, u32> = BTreeMap::new();
        let mut queue: VecDeque<(TileId, u32)> = VecDeque::new();
        seen.insert(anchor.origin, 0);
        queue.push_back((anchor.origin, 0));

        while let Some((cur, d)) = queue.pop_front() {
            if d >= anchor.ap_at_origin {
                continue;
            }
            for &nb in &self.board.tile(cur).neighbors {
                if seen.contains_key(&nb) {
                    continue;
                }
                if !self.can_stack_unit_on(player, Some(id), nb) {
                    continue;
                }
                let next_d = d + 1;
                seen.insert(nb, next_d);
                let stops = self.warded_against(nb, player) || (can_collect && self.item_at(nb).is_some());
                if !stops {
                    queue.push_back((nb, next_d));
                }
            }
        }

        // Remove the unit's current tile, and only allow returning to origin if origin has room.
        seen.remove(&unit.tile);
        if anchor.origin != unit.tile && !self.can_stack_unit_on(player, Some(id), anchor.origin) {
            seen.remove(&anchor.origin);
        }
        seen
    }

    /// Valid movement step cost (distance from anchor origin) to move `id` to `to`.
    pub fn move_distance(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<u32, RuleError> {
        let (unit, _) = self.movable_unit(player, id)?;
        if to.index() >= self.board.tiles.len() || to == unit.tile {
            return Err(RuleError::InvalidTarget);
        }
        if !self.can_stack_unit_on(player, Some(id), to) {
            return Err(RuleError::TileOccupied);
        }
        self.move_distances(player, id).get(&to).copied().ok_or(RuleError::NotAdjacent)
    }

    pub fn can_move(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<(), RuleError> {
        self.move_distance(player, id, to).map(|_| ())
    }

    pub fn move_targets(&self, player: PlayerId, id: UnitId) -> Vec<TileId> {
        self.move_distances(player, id).into_keys().collect()
    }

    pub fn can_lay_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if !unit.kind.can_blockade() {
            return Err(RuleError::InvalidTarget);
        }
        Ok(())
    }

    pub fn can_lift_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade != Some(Blockade::Holding) {
            return Err(RuleError::NotBlockading);
        }
        Ok(())
    }

    pub fn blockaded(&self, tile: TileId) -> bool {
        self.units_at(tile).any(|u| u.blockade.is_some())
    }

    pub(super) fn tick_blockades(&mut self) {
        let round = self.round;
        for i in 0..self.units.len() {
            if let Some(Blockade::Lifting { free_after }) = self.units[i].blockade
                && free_after <= round
            {
                self.units[i].blockade = None;
                let Unit { owner: player, id: unit, tile, .. } = self.units[i];
                self.log(Event::BlockadeEnded { player, unit, tile });
            }
        }
    }

    pub fn can_repair(&self, player: PlayerId, id: UnitId, target: RepairTarget) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if !unit.kind.can_repair() {
            return Err(RuleError::InvalidTarget);
        }
        match target {
            RepairTarget::Building(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                if b.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                if b.hp >= self.building_max_hp(v) {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            RepairTarget::Road(e) => {
                let r = self.road(e).ok_or(RuleError::InvalidTarget)?;
                if r.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                if r.hp >= balance::ROAD_HP {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            RepairTarget::TileBuilding(t) => {
                let tb = self.tile_building(t).ok_or(RuleError::InvalidTarget)?;
                if tb.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if t != unit.tile && !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                if tb.hp >= tb.kind.max_hp() {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
        }
    }

    pub fn repair_targets(&self, player: PlayerId, id: UnitId) -> Vec<RepairTarget> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        if !unit.kind.can_repair() {
            return Vec::new();
        }
        let tile = self.board.tile(unit.tile);
        let mut out = Vec::new();
        for &v in &tile.vertices {
            let t = RepairTarget::Building(v);
            if self.can_repair(player, id, t).is_ok() {
                out.push(t);
            }
        }
        for &e in &tile.edges {
            let t = RepairTarget::Road(e);
            if self.can_repair(player, id, t).is_ok() {
                out.push(t);
            }
        }
        for t in std::iter::once(unit.tile).chain(tile.neighbors.iter().copied()) {
            let rt = RepairTarget::TileBuilding(t);
            if self.can_repair(player, id, rt).is_ok() {
                out.push(rt);
            }
        }
        out
    }

    pub(super) fn repair(&mut self, player: PlayerId, unit: UnitId, target: RepairTarget) -> Result<(), RuleError> {
        self.can_repair(player, unit, target)?;
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.ap = 0;
        u.move_anchor = None;
        let hp = match target {
            RepairTarget::Building(v) => {
                let max_hp = self.building_max_hp(v);
                let b = self.buildings[v.index()].as_mut().expect("checked");
                b.hp = (b.hp + balance::REPAIR_AMOUNT).min(max_hp);
                b.hp
            }
            RepairTarget::Road(e) => {
                let r = self.roads[e.index()].as_mut().expect("checked");
                r.hp = (r.hp + balance::REPAIR_AMOUNT).min(balance::ROAD_HP);
                r.hp
            }
            RepairTarget::TileBuilding(t) => {
                let tb = self.tile_buildings[t.index()].as_mut().expect("checked");
                tb.hp = (tb.hp + balance::REPAIR_AMOUNT).min(tb.kind.max_hp());
                tb.hp
            }
        };
        self.log(Event::Repaired { player, target, hp });
        Ok(())
    }

    fn validate_attack_geometry(&self, attacker: &Unit, target: Target) -> Result<ResolvedAttack, RuleError> {
        let range = attacker.kind.attack_range();
        let (class, target_hp_before, final_stand, eliminates_owner) = match target {
            Target::Robber(rid) => {
                if attacker.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let robber = self.robber(rid).ok_or(RuleError::NoSuchRobber)?;
                let dist = self.board.tile_hex_distance(attacker.tile, robber.tile);
                if dist == 0 || dist > range {
                    return Err(RuleError::NotAdjacent);
                }
                (CombatTargetClass::UnitOrRobber, robber.hp, false, None)
            }
            Target::Unit(uid) => {
                if attacker.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let other = self.unit(uid).ok_or(RuleError::NoSuchUnit)?;
                if other.owner == attacker.owner {
                    return Err(RuleError::InvalidTarget);
                }
                let dist = self.board.tile_hex_distance(attacker.tile, other.tile);
                if dist == 0 || dist > range {
                    return Err(RuleError::NotAdjacent);
                }
                (CombatTargetClass::UnitOrRobber, other.hp, false, None)
            }
            Target::Building(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                let class = if b.kind.is_settlement() {
                    CombatTargetClass::Settlement
                } else {
                    CombatTargetClass::LightStructure
                };
                if b.owner == attacker.owner || attacker.kind.base_damage(class) == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let in_range =
                    self.board.vertex(v).tiles.iter().any(|&t| self.board.tile_hex_distance(attacker.tile, t) < range);
                if !in_range {
                    return Err(RuleError::NotAdjacent);
                }
                let is_final = self.is_final_settlement(v);
                (class, b.hp, is_final, is_final.then_some(b.owner))
            }
            Target::Road(e) => {
                let r = self.road(e).ok_or(RuleError::InvalidTarget)?;
                if r.owner == attacker.owner || attacker.kind.road_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let in_range =
                    self.board.edge(e).tiles.iter().any(|&t| self.board.tile_hex_distance(attacker.tile, t) < range);
                if !in_range {
                    return Err(RuleError::NotAdjacent);
                }
                (CombatTargetClass::LightStructure, r.hp, false, None)
            }
            Target::TileBuilding(t) => {
                let tb = self.tile_building(t).ok_or(RuleError::InvalidTarget)?;
                if tb.owner == attacker.owner || attacker.kind.tile_building_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                if self.board.tile_hex_distance(attacker.tile, t) > range {
                    return Err(RuleError::NotAdjacent);
                }
                (CombatTargetClass::LightStructure, tb.hp, false, None)
            }
        };

        let raw_damage = balance::effective_attack_damage(attacker.kind, class, attacker.equipment_degraded);
        if raw_damage == 0 {
            return Err(RuleError::InvalidTarget);
        }
        let (damage, final_stand_reduction) = if final_stand {
            balance::apply_final_stand_reduction(raw_damage)
        } else {
            (raw_damage, 0)
        };
        let target_hp_after = target_hp_before.saturating_sub(damage);
        let destroys_target = target_hp_after == 0;
        let eliminates_player = if destroys_target { eliminates_owner } else { None };
        let xp_gained = if destroys_target { balance::XP_PER_ACTION } else { 0 };

        Ok(ResolvedAttack {
            preview: CombatPreview {
                attacker: attacker.id,
                target,
                damage,
                target_hp_before,
                target_hp_after,
                destroys_target,
                eliminates_player,
                final_stand_reduction,
                attacker_degraded: attacker.equipment_degraded,
                xp_gained,
            },
            raw_damage,
        })
    }

    pub fn can_attack(&self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let attacker = self.free_unit(player, id)?;
        if attacker.attacked_this_turn {
            return Err(RuleError::AlreadyAttackedThisTurn);
        }
        self.validate_attack_geometry(attacker, target).map(|_| ())
    }

    pub fn attack_targets(&self, player: PlayerId, id: UnitId) -> Vec<Target> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        let range = unit.kind.attack_range();
        if range == 0 {
            return Vec::new();
        }
        let in_range = self.board.tiles_in_range(unit.tile, range);
        let mut candidates: Vec<Target> = Vec::new();
        candidates.extend(self.robbers.iter().filter(|r| in_range.contains(&r.tile)).map(|r| Target::Robber(r.id)));
        candidates.extend(self.units.iter().filter(|u| in_range.contains(&u.tile)).map(|u| Target::Unit(u.id)));
        let mut vertices: Vec<VertexId> = Vec::new();
        let mut edges: Vec<EdgeId> = Vec::new();
        let reach_tiles =
            std::iter::once(unit.tile).chain(self.board.tiles_in_range(unit.tile, range.saturating_sub(1)));
        for t in reach_tiles {
            let info = self.board.tile(t);
            vertices.extend_from_slice(&info.vertices);
            edges.extend_from_slice(&info.edges);
        }
        vertices.sort();
        vertices.dedup();
        edges.sort();
        edges.dedup();
        candidates.extend(vertices.into_iter().map(Target::Building));
        candidates.extend(edges.into_iter().map(Target::Road));
        candidates.extend(std::iter::once(unit.tile).chain(in_range).map(Target::TileBuilding));
        candidates.into_iter().filter(|&t| self.can_attack(player, id, t).is_ok()).collect()
    }

    pub fn combat_preview(&self, attacker: UnitId, target: Target) -> Result<CombatPreview, RuleError> {
        let unit = self.unit(attacker).ok_or(RuleError::NoSuchUnit)?;
        if unit.ap == 0 {
            return Err(RuleError::UnitExhausted);
        }
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        if unit.attacked_this_turn {
            return Err(RuleError::AlreadyAttackedThisTurn);
        }
        self.validate_attack_geometry(unit, target).map(|r| r.preview)
    }

    pub(super) fn attack(&mut self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let (attacker_tile, resolved) = {
            let attacker = self.free_unit(player, id)?;
            if attacker.attacked_this_turn {
                return Err(RuleError::AlreadyAttackedThisTurn);
            }
            let resolved = self.validate_attack_geometry(attacker, target)?;
            (attacker.tile, resolved)
        };
        if let Some(u) = self.units.iter_mut().find(|u| u.id == id) {
            u.ap = u.ap.saturating_sub(1);
            u.attacked_this_turn = true;
            u.move_anchor = None;
        }
        match target {
            Target::Robber(rid) => {
                let tile = self.robber(rid).expect("checked").tile;
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: tile, damage: dmg });
                self.damage_robber(player, rid, dmg);
            }
            Target::Unit(uid) => {
                let tile = self.unit(uid).expect("checked").tile;
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: tile, damage: dmg });
                self.damage_unit(Some(player), uid, dmg);
            }
            Target::Building(v) => {
                self.damage_building(player, v, resolved.raw_damage);
            }
            Target::Road(e) => {
                self.damage_road(player, e, resolved.preview.damage);
            }
            Target::TileBuilding(t) => {
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: t, damage: dmg });
                self.damage_tile_building(player, t, dmg);
            }
        }
        Ok(())
    }

    pub(super) fn fire_active_towers(&mut self, player: PlayerId) {
        let towers: Vec<TileId> = self
            .tile_buildings
            .iter()
            .enumerate()
            .filter_map(|(i, tb)| {
                tb.filter(|tb| tb.owner == player && tb.kind == TileBuildingKind::Tower && tb.inactive.is_none())
                    .map(|_| TileId(i as u16))
            })
            .collect();
        for from in towers {
            let neighbors = self.board.tile(from).neighbors.clone();
            for to in neighbors {
                let has_enemy = self.units_at(to).any(|u| u.owner != player) || self.robber_at(to).is_some();
                if has_enemy {
                    self.log(Event::TowerFired { player, from, to, damage: balance::TOWER_DAMAGE });
                    self.damage_tile_occupant(player, to, balance::TOWER_DAMAGE);
                }
            }
        }
    }

    pub(super) fn damage_tile_occupant(&mut self, attacker: PlayerId, tile: TileId, damage: u32) {
        let enemy_unit = self.units_at(tile).find(|u| u.owner != attacker).map(|u| u.id);
        if let Some(uid) = enemy_unit {
            self.damage_unit(Some(attacker), uid, damage);
        } else if let Some(rid) = self.robber_at(tile).map(|r| r.id) {
            self.damage_robber(attacker, rid, damage);
        }
    }

    pub(super) fn damage_unit(&mut self, attacker: Option<PlayerId>, unit_id: UnitId, damage: u32) -> bool {
        let Some(i) = self.units.iter().position(|u| u.id == unit_id) else { return false };
        let owner = self.units[i].owner;
        let tile = self.units[i].tile;
        let hp_left = self.units[i].hp.saturating_sub(damage);
        self.units[i].hp = hp_left;
        self.log(Event::UnitDamaged { player: owner, unit: unit_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.fall(unit_id);
            if let Some(by) = attacker
                && by != owner
            {
                self.award_xp(by, balance::XP_PER_ACTION);
            }
            false
        } else {
            true
        }
    }

    /// Modest resource bounty granted when defeating a bandit standing on `tile`.
    pub fn robber_bounty(&self, tile: TileId) -> Resources {
        let info = self.board.tile(tile);
        if info.is_productive() && info.resource.is_tradeable() {
            let mut r = Resources::ZERO;
            *r.get_mut(info.resource) = balance::ROBBER_BOUNTY_AMOUNT;
            r
        } else {
            let half = balance::ROBBER_BOUNTY_AMOUNT / 2;
            let rest = balance::ROBBER_BOUNTY_AMOUNT - half;
            Resources { wood: half, stone: 0, food: rest, iron: 0, mana: 0 }
        }
    }

    pub(super) fn damage_robber(&mut self, attacker: PlayerId, robber_id: RobberId, damage: u32) {
        let Some(i) = self.robbers.iter().position(|r| r.id == robber_id) else { return };
        let tile = self.robbers[i].tile;
        let hp_left = self.robbers[i].hp.saturating_sub(damage);
        self.robbers[i].hp = hp_left;
        self.log(Event::RobberDamaged { robber: robber_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.robbers.remove(i);
            let cooldown = self.seasonal_modifiers().robber_respawn_rounds;
            self.robbers_quiet_until = self.round + cooldown;
            let bounty = self.robber_bounty(tile);
            self.players[attacker.index()].resources.add(&bounty);
            self.log(Event::RobberKilled { by: attacker, robber: robber_id, tile, bounty });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        }
    }

    pub(super) fn damage_building(&mut self, attacker: PlayerId, v: VertexId, raw_damage: u32) {
        let Some(mut b) = self.building(v) else { return };
        let (damage, _) = if self.is_final_settlement(v) {
            balance::apply_final_stand_reduction(raw_damage)
        } else {
            (raw_damage, 0)
        };
        b.hp = b.hp.saturating_sub(damage);
        self.log(Event::BuildingDamaged { owner: b.owner, vertex: v, kind: b.kind, damage, hp_left: b.hp });
        if b.hp == 0 {
            let victim = b.owner;
            self.buildings[v.index()] = None;
            self.orphan_units_of(victim, RecruitSource::Settlement(v));
            self.log(Event::BuildingDestroyed { attacker, owner: victim, vertex: v, kind: b.kind });
            if attacker != victim {
                self.award_xp(attacker, balance::XP_PER_ACTION);
            }
            self.reconcile_influence();
            match self.player_corner_buildings(victim) {
                1 => self.check_final_stand(victim),
                0 => self.eliminate_player(victim, Some(attacker)),
                _ => {}
            }
        } else {
            self.buildings[v.index()] = Some(b);
        }
    }

    /// Grants the one-time Final Stand HP fortification when `owner` is reduced
    /// to a single surviving corner building.
    pub(super) fn check_final_stand(&mut self, owner: PlayerId) {
        if self.player_corner_buildings(owner) != 1 {
            return;
        }
        let Some(v_idx) = self.buildings.iter().position(|b| b.is_some_and(|b| b.owner == owner)) else {
            return;
        };
        let b = self.buildings[v_idx].as_mut().expect("found");
        if b.final_stand_granted {
            return;
        }
        b.final_stand_granted = true;
        b.hp += balance::FINAL_SETTLEMENT_BONUS_HP;
        self.log(Event::FinalStandActivated {
            vertex: VertexId(v_idx as u16),
            owner,
            bonus_hp: balance::FINAL_SETTLEMENT_BONUS_HP,
        });
    }

    /// Eliminates `victim` after their last corner building is destroyed:
    /// clears remaining units/roads/tile buildings, cancels trades,
    /// logs `PlayerEliminated`, and checks `LastSurvivor`.
    pub(super) fn eliminate_player(&mut self, victim: PlayerId, by: Option<PlayerId>) {
        if self.players[victim.index()].eliminated {
            return;
        }
        self.players[victim.index()].eliminated = true;

        self.units.retain(|u| u.owner != victim);

        for slot in &mut self.roads {
            if slot.is_some_and(|r| r.owner == victim) {
                *slot = None;
            }
        }
        for slot in &mut self.tile_buildings {
            if slot.is_some_and(|tb| tb.owner == victim) {
                *slot = None;
            }
        }
        while let Some(i) = self.enchantments.iter().position(|e| e.caster == victim) {
            self.lift(i);
        }

        if let Some(offer) = self.trade.as_ref() {
            if offer.from == victim || offer.to == Some(victim) {
                self.trade = None;
            } else if offer.to.is_none() {
                let done = {
                    let recips = self.trade_recipients(offer);
                    recips.is_empty() || recips.iter().all(|&p| offer.answer(p) == Some(Answer::Decline))
                };
                if done {
                    self.trade = None;
                }
            }
        }
        self.cancel_all_recurring_for_player(victim);

        self.log(Event::PlayerEliminated { player: victim, by });
        self.check_last_survivor_victory();
    }

    pub(super) fn damage_road(&mut self, attacker: PlayerId, e: EdgeId, damage: u32) {
        let Some(mut r) = self.road(e) else { return };
        r.hp = r.hp.saturating_sub(damage);
        self.log(Event::RoadDamaged { owner: r.owner, edge: e, damage, hp_left: r.hp });
        if r.hp == 0 {
            self.roads[e.index()] = None;
            self.log(Event::RoadDestroyed { attacker, owner: r.owner, edge: e });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        } else {
            self.roads[e.index()] = Some(r);
        }
    }

    pub(super) fn damage_tile_building(&mut self, attacker: PlayerId, tile: TileId, damage: u32) {
        let Some(mut tb) = self.tile_building(tile) else { return };
        tb.hp = tb.hp.saturating_sub(damage);
        self.log(Event::TileBuildingDamaged { owner: tb.owner, tile, kind: tb.kind, damage, hp_left: tb.hp });
        if tb.hp == 0 {
            self.tile_buildings[tile.index()] = None;
            self.orphan_units_of(tb.owner, RecruitSource::TileBuilding(tile));
            self.log(Event::TileBuildingDestroyed { attacker, owner: tb.owner, tile, kind: tb.kind });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        } else {
            self.tile_buildings[tile.index()] = Some(tb);
        }
    }

    pub(super) fn fall(&mut self, id: UnitId) {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return };
        let unit = self.units.remove(i);
        self.log(Event::UnitDied { player: unit.owner, unit: unit.id, tile: unit.tile, kind: unit.kind });
        if unit.kind == UnitKind::Mage {
            self.dismiss_summons_of(unit.id);
        }
    }
}
