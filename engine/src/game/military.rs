//! Military subsystem (Lane 3A owned): direct recruitment, recruitment timing,
//! flexible deterministic combat, final-settlement defense, elimination,
//! conquest victory, repair, and blockades.

use std::collections::{BTreeMap, VecDeque};

use crate::{
    balance,
    contracts::{BuildingCapacity, CombatPreview, CombatTargetClass, RecruitOrigin, RecruitSource},
    game::{
        Answer, Blockade, BonePile, Event, Game, MoveAnchor, RepairTarget, RuleError, Target, Unit, UnitKind,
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

    pub(super) fn owned_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        Ok(unit)
    }

    pub(super) fn ready_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        let unit = self.owned_unit(player, id)?;
        if unit.is_webbed() {
            return Err(RuleError::UnitWebbed);
        }
        if !unit.action_ready {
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
    /// recruitment building stands there (empty, Outpost, or Market).
    /// Applies active seasonal recruitment capacity modifiers (e.g. Spring +25%).
    /// When temporary modifiers expire, existing living units are never removed;
    /// `occupied` may exceed `max`, pausing new recruitment until below `max`.
    pub fn building_capacity(&self, source: RecruitSource) -> Option<BuildingCapacity> {
        let mods = self.seasonal_modifiers();
        let season = self.season.current;
        match source {
            RecruitSource::Settlement(v) => {
                let b = self.building(v)?;
                let base_max = balance::settlement_recruit_capacity(b.kind);
                if base_max == 0 {
                    return None;
                }
                let faction = self.faction_of(b.owner);
                let unit_kind = UnitKind::civilian_for(faction);
                let max = mods.apply_recruitment_capacity_for(base_max, season, faction, false);
                let occupied = self
                    .units
                    .iter()
                    .filter(|u| {
                        u.owner == b.owner
                            && u.kind == unit_kind
                            && u.recruit_origin == Some(RecruitOrigin::Settlement(v))
                    })
                    .count() as u32;
                Some(BuildingCapacity { unit_kind, occupied, max })
            }
            RecruitSource::TileBuilding(tile) => {
                let tb = self.tile_building(tile)?;
                let unit_kind = tb.kind.recruits()?;
                let base_max = balance::tile_building_recruit_capacity(tb.kind);
                if base_max == 0 {
                    return None;
                }
                let faction = self.faction_of(tb.owner);
                let max = mods.apply_recruitment_capacity_for(base_max, season, faction, unit_kind.is_military());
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
            RecruitSource::Necromancer(necro_id) => {
                let necro = self.unit(necro_id)?;
                if necro.kind != UnitKind::Necromancer {
                    return None;
                }
                Some(BuildingCapacity {
                    unit_kind: UnitKind::Skeleton,
                    occupied: self.necro_retinue_used(necro_id),
                    max: self.necro_retinue_max(),
                })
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
        if matches!(source, RecruitSource::Necromancer(_)) {
            return;
        }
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

    /// True when `unit`'s originating spawner is unfunded, has lost influence,
    /// is paused, or was destroyed (orphaned), applying the `-1 dmg` Unsupplied penalty.
    pub fn is_unit_unsupplied(&self, unit: &Unit) -> bool {
        if unit.kind == UnitKind::Necromancer {
            return unit.necro_unfunded;
        }
        if unit.kind.attack_range() == 0 || unit.is_spell_summon() {
            return false;
        }
        match unit.recruit_origin {
            Some(RecruitOrigin::TileBuilding(tile)) => {
                self.tile_building(tile).is_none_or(|tb| tb.owner != unit.owner || tb.inactive.is_some())
            }
            Some(RecruitOrigin::Orphaned) => !unit.kind.is_tethered_minion(),
            Some(RecruitOrigin::Settlement(_)) | Some(RecruitOrigin::Necromancer(_)) | None => false,
        }
    }

    /// Deterministic spawn tile choice for an auto-spawning building.
    ///
    /// Special spawner buildings (`TileBuilding`) always spawn on their own tile
    /// while it has room (< `MAX_UNITS_PER_TILE`, no enemy/robber/item, unwarded),
    /// spilling out to an adjacent tile only when the building's tile is full or blocked.
    fn auto_spawn_tile(&self, owner: PlayerId, source: RecruitSource) -> Option<TileId> {
        match source {
            RecruitSource::Settlement(v) => {
                if v.index() >= self.board.vertices.len() {
                    return None;
                }
                let mut candidates = self.board.vertex(v).tiles.clone();
                candidates.sort();
                candidates.dedup();
                candidates.retain(|&t| {
                    self.can_stack_unit_on(owner, None, t)
                        && self.item_at(t).is_none()
                        && self.spider_web_at(t).is_none()
                });
                candidates
                    .iter()
                    .copied()
                    .find(|&t| !self.warded_against(t, owner) && self.tile_unit_count(t) == 0)
                    .or_else(|| candidates.iter().copied().find(|&t| !self.warded_against(t, owner)))
                    .or_else(|| candidates.first().copied())
            }
            RecruitSource::TileBuilding(tb_tile) => {
                if tb_tile.index() >= self.board.tiles.len() {
                    return None;
                }
                let tb_valid = self.can_stack_unit_on(owner, None, tb_tile)
                    && self.item_at(tb_tile).is_none()
                    && self.spider_web_at(tb_tile).is_none();
                if tb_valid && !self.warded_against(tb_tile, owner) {
                    return Some(tb_tile);
                }
                let mut nbs = self.board.tile(tb_tile).neighbors.clone();
                nbs.sort();
                nbs.dedup();
                nbs.retain(|&t| {
                    self.can_stack_unit_on(owner, None, t)
                        && self.item_at(t).is_none()
                        && self.spider_web_at(t).is_none()
                });
                nbs.iter()
                    .copied()
                    .find(|&t| !self.warded_against(t, owner) && self.tile_unit_count(t) == 0)
                    .or_else(|| nbs.iter().copied().find(|&t| !self.warded_against(t, owner)))
                    .or_else(|| tb_valid.then_some(tb_tile))
                    .or_else(|| nbs.first().copied())
            }
            RecruitSource::Necromancer(necro_id) => {
                let n = self.unit(necro_id)?;
                if n.is_webbed() {
                    return None;
                }
                let n_tile = n.tile;
                let self_valid = self.can_stack_unit_on(owner, None, n_tile) && self.item_at(n_tile).is_none();
                if self_valid && !self.warded_against(n_tile, owner) {
                    Some(n_tile)
                } else {
                    None
                }
            }
        }
    }

    /// Runs end-of-turn automatic unit spawning for `owner`'s active
    /// settlements and military spawner buildings.
    pub(super) fn spawn_units_for_player(&mut self, owner: PlayerId) {
        if self.is_inactive_player(owner) {
            return;
        }
        // Snapshot already-standing funded Necromancers BEFORE Step 2 so a newly spawned
        // Necromancer enters solo and begins raising minions starting on the following turn.
        let mut necro_ids: Vec<UnitId> = if self.is_undead(owner) {
            let mut ids: Vec<UnitId> = self
                .units
                .iter()
                .filter(|u| u.owner == owner && u.kind == UnitKind::Necromancer && !u.necro_unfunded)
                .map(|u| u.id)
                .collect();
            ids.sort();
            ids
        } else {
            Vec::new()
        };

        // 1. Settlements (Towns & Castles -> Villagers, ascending VertexId).
        for idx in 0..self.buildings.len() {
            let Some(b) = self.buildings[idx] else { continue };
            if b.owner != owner || !b.kind.is_settlement() || b.cold {
                continue;
            }
            let v = VertexId(idx as u16);
            let source = RecruitSource::Settlement(v);
            let Some(cap) = self.building_capacity(source) else { continue };
            if cap.is_full() {
                continue;
            }
            if b.spawn_cooldown > 0 {
                if let Some(slot) = self.buildings[idx].as_mut() {
                    slot.spawn_cooldown -= 1;
                }
                continue;
            }
            let Some(tile) = self.auto_spawn_tile(owner, source) else { continue };
            let id = UnitId(self.next_id());
            let civilian = UnitKind::civilian_for(self.faction_of(owner));
            let mut unit = Unit::new(id, owner, civilian, tile);
            unit.recruit_origin = Some(RecruitOrigin::Settlement(v));
            self.units.push(unit);
            self.log(Event::UnitSpawned { unit: id, owner, kind: civilian, source, tile });
            if self.ward_hits_unit(owner, id, tile) {
                self.arrived(owner, id, tile);
            }
        }

        // 2. Military spawner TileBuildings (ascending TileId).
        for idx in 0..self.tile_buildings.len() {
            let Some(tb) = self.tile_buildings[idx] else { continue };
            if tb.owner != owner || tb.inactive.is_some() {
                continue;
            }
            let Some(kind) = tb.kind.recruits() else { continue };
            let tb_tile = TileId(idx as u16);
            let source = RecruitSource::TileBuilding(tb_tile);
            let Some(cap) = self.building_capacity(source) else { continue };
            if cap.is_full() {
                continue;
            }
            if tb.spawn_cooldown > 0 {
                if let Some(slot) = self.tile_buildings[idx].as_mut() {
                    slot.spawn_cooldown -= 1;
                }
                continue;
            }
            let Some(tile) = self.auto_spawn_tile(owner, source) else { continue };
            let id = UnitId(self.next_id());
            let mut unit = Unit::new(id, owner, kind, tile);
            unit.recruit_origin = Some(RecruitOrigin::TileBuilding(tb_tile));
            self.units.push(unit);
            self.log(Event::UnitSpawned { unit: id, owner, kind, source, tile });
            if self.ward_hits_unit(owner, id, tile) {
                self.arrived(owner, id, tile);
            }
        }

        // 3. Existing funded Undead Necromancers: auto-spawn 1 Skeleton per turn onto their own tile
        //    (up to 6 carried per Necromancer, and wandering Skeletons count toward the player's
        //    `6 * living_necromancers` cap).
        if !self.is_undead(owner) {
            return;
        }
        // Retain only Necromancers still alive after earlier spawn steps.
        necro_ids.retain(|id| self.unit(*id).is_some());

        let max_retinue = self.necro_retinue_max();
        let global_cap = self.player_skeleton_cap(owner);
        let mut total_skels = self.player_skeleton_count(owner);

        for &necro_id in &necro_ids {
            if total_skels >= global_cap {
                break;
            }
            let Some(n_tile) = self.unit(necro_id).map(|u| u.tile) else {
                continue;
            };
            let on_tile = self
                .units
                .iter()
                .filter(|u| u.owner == owner && u.kind == UnitKind::Skeleton && u.tile == n_tile)
                .count() as u32;
            if on_tile >= max_retinue {
                continue;
            }
            let batch = balance::NECROMANCER_AUTO_SPAWN_COUNT
                .min(max_retinue - on_tile)
                .min(global_cap - total_skels);
            let source = RecruitSource::Necromancer(necro_id);

            for _ in 0..batch {
                let Some(tile) = self.auto_spawn_tile(owner, source) else {
                    break;
                };
                let id = UnitId(self.next_id());
                let mut unit = Unit::new(id, owner, UnitKind::Skeleton, tile);
                unit.recruit_origin = Some(RecruitOrigin::Necromancer(necro_id));
                self.units.push(unit);
                total_skels += 1;
                self.log(Event::UnitSpawned { unit: id, owner, kind: UnitKind::Skeleton, source, tile });
                if self.ward_hits_unit(owner, id, tile) {
                    self.arrived(owner, id, tile);
                }
            }
        }

        // 4. Fallen Bones: every Bone Pile within 1 tile of a funded Necromancer rises as a
        //    tethered Skeleton at end of turn (in addition to auto-spawning, with no retinue cap).
        let bone_r = balance::NECROMANCER_BONE_RAISE_RADIUS;
        for necro_id in necro_ids {
            let Some(n_tile) = self.unit(necro_id).map(|u| u.tile) else { continue };
            let mut pile_tiles: Vec<TileId> = self
                .bone_piles
                .iter()
                .map(|bp| bp.tile)
                .filter(|&t| {
                    self.board.tile_hex_distance(n_tile, t) <= bone_r
                        && self.can_stack_unit_on(owner, None, t)
                        && !self.warded_against(t, owner)
                })
                .collect();
            pile_tiles.sort();
            pile_tiles.dedup();
            for tile in pile_tiles {
                if !self.can_stack_unit_on(owner, None, tile) {
                    continue;
                }
                self.bone_piles.retain(|bp| bp.tile != tile);
                let id = UnitId(self.next_id());
                let mut unit = Unit::new(id, owner, UnitKind::Skeleton, tile);
                unit.recruit_origin = Some(RecruitOrigin::Necromancer(necro_id));
                self.units.push(unit);
                self.log(Event::BonePileRaised { player: owner, necromancer: necro_id, unit: id, tile });
                self.log(Event::UnitSpawned {
                    unit: id,
                    owner,
                    kind: UnitKind::Skeleton,
                    source: RecruitSource::Necromancer(necro_id),
                    tile,
                });
                if self.ward_hits_unit(owner, id, tile) {
                    self.arrived(owner, id, tile);
                }
            }
        }
    }

    /// Auto-pulls solo Skeletons standing 1 tile adjacent to a friendly Necromancer onto
    /// that Necromancer's tile at end of turn (up to the 6-Skeleton carry cap and tile limit).
    pub(super) fn pull_adjacent_skeletons(&mut self, owner: PlayerId) {
        if !self.is_undead(owner) || self.is_inactive_player(owner) {
            return;
        }
        let max_carry = self.necro_retinue_max() as usize;
        let mut necro_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == owner && u.kind == UnitKind::Necromancer && !u.is_webbed())
            .map(|u| u.id)
            .collect();
        necro_ids.sort();

        for nid in necro_ids {
            let Some(n_tile) = self.unit(nid).map(|u| u.tile) else { continue };
            let nbs = self.board.tile(n_tile).neighbors.clone();
            loop {
                let on_tile = self
                    .units_at(n_tile)
                    .filter(|u| u.owner == owner && u.kind == UnitKind::Skeleton)
                    .count();
                if on_tile >= max_carry || !self.can_stack_unit_on(owner, None, n_tile) {
                    break;
                }
                let mut adj_skels: Vec<(UnitId, TileId)> = self
                    .units
                    .iter()
                    .filter(|u| {
                        u.owner == owner
                            && u.kind == UnitKind::Skeleton
                            && !u.is_webbed()
                            && nbs.contains(&u.tile)
                            && !self.are_tiles_separated_by_crack(u.tile, n_tile)
                            && !self.units_at(u.tile).any(|n| n.owner == owner && n.kind == UnitKind::Necromancer)
                    })
                    .map(|u| (u.id, u.tile))
                    .collect();
                adj_skels.sort_by_key(|&(id, _)| id);
                let Some((sid, from)) = adj_skels.first().copied() else { break };
                if let Some(s) = self.units.iter_mut().find(|u| u.id == sid) {
                    s.tile = n_tile;
                    s.move_anchor = None;
                }
                self.clear_abandoned_capture(from, owner);
                self.log(Event::UnitMoved { player: owner, unit: sid, from, to: n_tile });
                if self.ward_hits_unit(owner, sid, n_tile) && self.unit(sid).is_some() {
                    self.arrived(owner, sid, n_tile);
                }
            }
        }
    }

    /// Remaining solo (feral) Skeletons randomly wander (`FERAL_WANDER_CHANCE_PCT`) and
    /// probabilistically (`FERAL_BITE_CHANCE_PCT`) bite a random adjacent enemy or own building.
    pub(super) fn wander_feral_skeletons(&mut self, owner: PlayerId, rng: &mut crate::rng::Rng) {
        if !self.is_undead(owner) || self.is_inactive_player(owner) {
            return;
        }
        let mut feral_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == owner && !u.is_webbed() && self.is_feral_skeleton(u))
            .map(|u| u.id)
            .collect();
        feral_ids.sort();

        #[derive(Copy, Clone)]
        enum FeralTarget {
            EnemyUnit(UnitId, TileId),
            Bandit(RobberId, TileId),
            EnemyBuilding(VertexId),
            OwnBuilding(VertexId),
            EnemyTileBuilding(TileId),
            OwnTileBuilding(TileId),
            EnemyRoad(EdgeId),
            OwnRoad(EdgeId),
        }

        for sid in feral_ids {
            if matches!(self.phase, crate::Phase::Finished { .. }) {
                break;
            }
            let Some(from) = self.unit(sid).map(|u| u.tile) else { continue };
            if self.units_at(from).any(|n| n.owner == owner && n.kind == UnitKind::Necromancer) {
                continue;
            }
            let mut cur_tile = from;
            if rng.chance(balance::FERAL_WANDER_CHANCE_PCT, 100) {
                let mut nbs: Vec<TileId> = self
                    .board
                    .tile(from)
                    .neighbors
                    .iter()
                    .copied()
                    .filter(|&nb| {
                        self.can_stack_unit_on(owner, Some(sid), nb)
                            && !self.are_tiles_separated_by_crack(from, nb)
                    })
                    .collect();
                nbs.sort();
                if let Some(dest) = rng.pick(&nbs) {
                    let hits_web = self.spider_web_at(dest).is_some();
                    if let Some(s) = self.units.iter_mut().find(|u| u.id == sid) {
                        s.tile = dest;
                        s.move_anchor = None;
                    }
                    cur_tile = dest;
                    self.clear_abandoned_capture(from, owner);
                    self.log(Event::UnitMoved { player: owner, unit: sid, from, to: dest });
                    if hits_web {
                        self.snare_units_in_web(owner, &[sid], dest);
                        continue;
                    }
                    if !self.ward_hits_unit(owner, sid, dest) {
                        continue;
                    }
                    if self.unit(sid).is_some() {
                        self.arrived(owner, sid, dest);
                    }
                }
            }
            // If it stumbled onto a friendly Necromancer's tile, it is re-herded and won't bite.
            if self.units_at(cur_tile).any(|n| n.owner == owner && n.kind == UnitKind::Necromancer) {
                continue;
            }
            if !rng.chance(balance::FERAL_BITE_CHANCE_PCT, 100) {
                continue;
            }
            let adj_tiles = self.board.tile(cur_tile).neighbors.clone();
            let mut targets: Vec<FeralTarget> = Vec::new();
            for &nt in &adj_tiles {
                if self.are_tiles_separated_by_crack(cur_tile, nt) {
                    continue;
                }
                if let Some(r) = self.robber_at(nt) {
                    targets.push(FeralTarget::Bandit(r.id, nt));
                }
                for u in self.units_at(nt) {
                    if !u.is_webbed() && !self.are_allies(u.owner, owner) {
                        targets.push(FeralTarget::EnemyUnit(u.id, nt));
                    }
                }
            }
            for &v in &self.board.tile(cur_tile).vertices {
                if let Some(b) = self.building(v) {
                    if !self.are_allies(b.owner, owner) {
                        targets.push(FeralTarget::EnemyBuilding(v));
                    } else {
                        targets.push(FeralTarget::OwnBuilding(v));
                    }
                }
            }
            for t in std::iter::once(cur_tile).chain(
                adj_tiles
                    .iter()
                    .copied()
                    .filter(|&nt| !self.are_tiles_separated_by_crack(cur_tile, nt)),
            ) {
                if let Some(tb) = self.tile_building(t) {
                    if !self.are_allies(tb.owner, owner) {
                        targets.push(FeralTarget::EnemyTileBuilding(t));
                    } else {
                        targets.push(FeralTarget::OwnTileBuilding(t));
                    }
                }
            }
            for &e in &self.board.tile(cur_tile).edges {
                if let Some(r) = self.road(e) {
                    if !self.are_allies(r.owner, owner) {
                        targets.push(FeralTarget::EnemyRoad(e));
                    } else {
                        targets.push(FeralTarget::OwnRoad(e));
                    }
                }
            }

            let Some(chosen) = rng.pick(&targets) else { continue };
            match chosen {
                FeralTarget::EnemyUnit(uid, to) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to, friendly_fire: false });
                    let _ = self.damage_unit(Some(owner), Some(sid), uid, 1);
                }
                FeralTarget::Bandit(rid, to) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to, friendly_fire: false });
                    self.damage_robber(owner, Some(sid), rid, 1);
                }
                FeralTarget::EnemyBuilding(v) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: cur_tile, friendly_fire: false });
                    self.damage_building(owner, Some(sid), v, 1);
                }
                FeralTarget::OwnBuilding(v) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: cur_tile, friendly_fire: true });
                    self.damage_building(owner, Some(sid), v, 1);
                }
                FeralTarget::EnemyTileBuilding(t) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: t, friendly_fire: false });
                    self.damage_tile_building(owner, Some(sid), t, 1);
                }
                FeralTarget::OwnTileBuilding(t) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: t, friendly_fire: true });
                    self.damage_tile_building(owner, Some(sid), t, 1);
                }
                FeralTarget::EnemyRoad(e) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: cur_tile, friendly_fire: false });
                    self.damage_road(owner, Some(sid), e, 1);
                }
                FeralTarget::OwnRoad(e) => {
                    self.log(Event::FeralBite { player: owner, unit: sid, from: cur_tile, to: cur_tile, friendly_fire: true });
                    self.damage_road(owner, Some(sid), e, 1);
                }
            }
        }
    }

    /// Turn-start Undead effects:
    /// 1. Wounded Necromancers standing on or adjacent to an active friendly Rune-Vault heal `+1 HP` (all seasons).
    /// 2. Other surviving non-feral Undead units standing on friendly Drowned Ground regenerate `+1 HP` outside Summer.
    pub(super) fn apply_undead_turn_start_effects(&mut self, player: PlayerId) {
        if !self.is_undead(player) {
            return;
        }

        let mut necro_heal_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| {
                u.owner == player
                    && u.kind == UnitKind::Necromancer
                    && u.hp < u.max_hp()
                    && self.is_near_active_rune_vault(player, u.tile)
            })
            .map(|u| u.id)
            .collect();
        necro_heal_ids.sort();
        for uid in necro_heal_ids {
            if let Some(u) = self.units.iter_mut().find(|u| u.id == uid) {
                let before = u.hp;
                u.hp = (u.hp + balance::RUNE_VAULT_NECRO_HEAL).min(u.max_hp());
                if u.hp > before {
                    let tile = u.tile;
                    let hp = u.hp;
                    self.log(Event::UnitHealed { player, unit: uid, tile, hp });
                }
            }
        }

        if !self.is_dried_mist() {
            let mut heal_ids: Vec<UnitId> = self
                .units
                .iter()
                .filter(|u| {
                    u.owner == player
                        && u.kind != UnitKind::Necromancer
                        && !self.is_feral_skeleton(u)
                        && self.is_drowned_ground(player, u.tile)
                        && u.hp < u.max_hp()
                })
                .map(|u| u.id)
                .collect();
            heal_ids.sort();
            for uid in heal_ids {
                if let Some(u) = self.units.iter_mut().find(|u| u.id == uid) {
                    let before = u.hp;
                    u.hp = (u.hp + balance::DROWNED_GROUND_HEAL).min(u.max_hp());
                    let gained = u.hp - before;
                    if gained > 0 {
                        let tile = u.tile;
                        let hp = u.hp;
                        self.log(Event::UnitHealed { player, unit: uid, tile, hp });
                    }
                }
            }
        }
    }

    /// Awards per-unit XP to `unit_id` and triggers automatic Lv 2 / Lv 3 promotions
    /// (for Knights, Archers, Rams) or automatic Lv 3 unlock for already-branched Mages.
    pub(super) fn award_unit_xp(&mut self, unit_id: UnitId, amount: u32) {
        if amount == 0 {
            return;
        }
        let Some(idx) = self.units.iter().position(|u| u.id == unit_id) else { return };
        if !self.units[idx].kind.can_level_up() {
            return;
        }
        self.units[idx].xp += amount;
        let kind = self.units[idx].kind;
        let owner = self.units[idx].owner;

        if kind.is_caster() {
            if self.units[idx].level == 2
                && let Some(branch) = self.units[idx].mage_branch
                && self.units[idx].xp >= balance::MAGE_LV3_XP
            {
                self.units[idx].level = 3;
                self.log(Event::MageUpgraded { player: owner, unit: unit_id, branch, level: 3 });
            }
            return;
        }

        loop {
            let level = self.units[idx].level;
            let xp = self.units[idx].xp;
            if level == 1 && xp >= balance::UNIT_LV2_XP {
                self.units[idx].level = 2;
                self.log(Event::UnitPromoted { player: owner, unit: unit_id, kind, level: 2 });
            } else if level == 2 && xp >= balance::UNIT_LV3_XP {
                let old_max = self.units[idx].max_hp();
                self.units[idx].level = 3;
                let hp_gain = self.units[idx].max_hp().saturating_sub(old_max);
                self.units[idx].hp += hp_gain;
                self.log(Event::UnitPromoted { player: owner, unit: unit_id, kind, level: 3 });
            } else {
                break;
            }
        }
    }

    /// Heals `unit_id` by up to `amount` HP (capped at its current `max_hp`), emitting `Event::UnitHealed`.
    pub(super) fn heal_unit_from_kill(&mut self, unit_id: UnitId, amount: u32) {
        if amount == 0 {
            return;
        }
        let Some(idx) = self.units.iter().position(|u| u.id == unit_id) else { return };
        let max_hp = self.units[idx].max_hp();
        let before = self.units[idx].hp;
        let after = (before + amount).min(max_hp);
        if after > before {
            self.units[idx].hp = after;
            let owner = self.units[idx].owner;
            let tile = self.units[idx].tile;
            self.log(Event::UnitHealed { player: owner, unit: unit_id, tile, hp: after });
        }
    }

    /// Awards Soul Toll Mana to an Undead player on a military kill or structure raze
    /// (may exceed passive Mana capacity, just like Mana Crystals).
    pub(super) fn harvest_soul_toll(&mut self, player: PlayerId, unit: Option<UnitId>, tile: TileId, mana: u32) {
        if mana == 0 {
            return;
        }
        if let Some(p) = self.players.get_mut(player.index()) {
            p.resources.mana += mana;
        }
        self.log(Event::SoulTollHarvested { player, unit, tile, mana });
    }

    fn movable_unit(&self, player: PlayerId, id: UnitId) -> Result<(&Unit, MoveAnchor), RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.kind == UnitKind::Skeleton {
            return Err(RuleError::InvalidTarget);
        }
        if unit.is_webbed() {
            return Err(RuleError::UnitWebbed);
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
        self.move_distances_for_group(player, id, &[id])
    }

    /// Shortest valid path distance for mover `id` when moving together with `group`
    /// (so stacking checks account for `group.len()` units, while ignoring uncontrolled feral Skeletons).
    pub fn move_distances_for_group(&self, player: PlayerId, id: UnitId, group: &[UnitId]) -> BTreeMap<TileId, u32> {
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
                if self.are_tiles_separated_by_crack(cur, nb) {
                    continue;
                }
                if !self.can_stack_count_on(player, group, group.len(), nb, true) {
                    continue;
                }
                let next_d = d + 1;
                seen.insert(nb, next_d);
                let stops = self.spider_web_at(nb).is_some()
                    || self.warded_against(nb, player)
                    || (can_collect && self.item_at(nb).is_some());
                if !stops {
                    queue.push_back((nb, next_d));
                }
            }
        }

        // Remove the unit's current tile, and only allow returning to origin if origin has room.
        seen.remove(&unit.tile);
        if anchor.origin != unit.tile && !self.can_stack_count_on(player, group, group.len(), anchor.origin, true) {
            seen.remove(&anchor.origin);
        }
        seen
    }

    /// Valid movement step cost for mover `id` traveling as part of `group` to `to`.
    pub fn move_distance_for_group(
        &self,
        player: PlayerId,
        id: UnitId,
        group: &[UnitId],
        to: TileId,
    ) -> Result<u32, RuleError> {
        let (unit, _) = self.movable_unit(player, id)?;
        if to.index() >= self.board.tiles.len() || to == unit.tile {
            return Err(RuleError::InvalidTarget);
        }
        if !self.can_stack_count_on(player, group, group.len(), to, true) {
            return Err(RuleError::TileOccupied);
        }
        self.move_distances_for_group(player, id, group)
            .get(&to)
            .copied()
            .ok_or(RuleError::NotAdjacent)
    }

    /// Valid movement step cost (distance from anchor origin) to move `id` solo to `to`.
    pub fn move_distance(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<u32, RuleError> {
        self.move_distance_for_group(player, id, &[id], to)
    }

    pub fn can_move(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<(), RuleError> {
        self.move_distance(player, id, to).map(|_| ())
    }

    pub fn move_targets(&self, player: PlayerId, id: UnitId) -> Vec<TileId> {
        self.move_distances(player, id).into_keys().collect()
    }

    /// Validates whether `units` may move atomically together to `to`.
    /// Skeletons in `units` must share their tile with at least one Necromancer also in `units`
    /// (up to `necro_retinue_max` Skeletons per moving Necromancer on that tile).
    pub fn can_move_group(&self, player: PlayerId, units: &[UnitId], to: TileId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if units.is_empty() || to.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        for (i, &u) in units.iter().enumerate() {
            if units[..i].contains(&u) {
                return Err(RuleError::InvalidTarget);
            }
        }
        let mut movers = Vec::new();
        let mut skels_by_tile: BTreeMap<TileId, u32> = BTreeMap::new();
        let mut necros_by_tile: BTreeMap<TileId, u32> = BTreeMap::new();
        for &uid in units {
            let u = self.unit(uid).ok_or(RuleError::NoSuchUnit)?;
            if u.owner != player {
                return Err(RuleError::NotYourUnit);
            }
            if u.tile == to {
                return Err(RuleError::InvalidTarget);
            }
            if u.kind == UnitKind::Skeleton {
                *skels_by_tile.entry(u.tile).or_insert(0) += 1;
            } else {
                if u.kind == UnitKind::Necromancer {
                    *necros_by_tile.entry(u.tile).or_insert(0) += 1;
                }
                movers.push(uid);
            }
        }
        if movers.is_empty() {
            return Err(RuleError::InvalidTarget);
        }
        let cap_per_necro = self.necro_retinue_max();
        for (tile, skel_count) in skels_by_tile {
            let necros = necros_by_tile.get(&tile).copied().unwrap_or(0);
            if necros == 0 || skel_count > necros * cap_per_necro {
                return Err(RuleError::InvalidTarget);
            }
        }
        if !self.can_stack_count_on(player, units, units.len(), to, true) {
            return Err(RuleError::TileOccupied);
        }
        for uid in movers {
            self.move_distance_for_group(player, uid, units, to)?;
        }
        Ok(())
    }

    /// All tiles legally reachable by moving `units` together via `Action::MoveUnits`.
    pub fn group_move_targets(&self, player: PlayerId, units: &[UnitId]) -> Vec<TileId> {
        let mut common: Option<Vec<TileId>> = None;
        for &uid in units {
            let Some(u) = self.unit(uid) else { return Vec::new() };
            if u.kind == UnitKind::Skeleton {
                continue;
            }
            let tiles: Vec<TileId> = self.move_distances_for_group(player, uid, units).into_keys().collect();
            match &mut common {
                None => common = Some(tiles),
                Some(shared) => shared.retain(|t| tiles.contains(t)),
            }
        }
        common
            .unwrap_or_default()
            .into_iter()
            .filter(|&to| self.can_move_group(player, units, to).is_ok())
            .collect()
    }

    /// Validates that `id` is a wounded friendly Necromancer that has not moved or acted
    /// yet this turn, allowing it to spend its entire turn healing to full HP for 0 Mana.
    pub fn can_necromancer_heal(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if unit.kind != UnitKind::Necromancer {
            return Err(RuleError::InvalidTarget);
        }
        if unit.hp >= unit.max_hp() {
            return Err(RuleError::NotDamaged);
        }
        if unit.cast_this_turn
            || unit.attacked_this_turn
            || unit.move_anchor.is_some()
            || unit.ap < self.unit_max_ap_for(unit)
        {
            return Err(RuleError::UnitExhausted);
        }
        Ok(())
    }

    /// Spends the Necromancer's entire turn (all MP + action, 0 Mana) to heal to full HP.
    pub(super) fn necromancer_heal(&mut self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        self.can_necromancer_heal(player, id)?;
        let idx = self.units.iter().position(|u| u.id == id).expect("checked");
        let max_hp = self.units[idx].max_hp();
        let tile = self.units[idx].tile;
        self.units[idx].hp = max_hp;
        self.units[idx].ap = 0;
        self.units[idx].action_ready = false;
        self.units[idx].cast_this_turn = true;
        self.units[idx].move_anchor = None;
        self.log(Event::UnitHealed { player, unit: id, tile, hp: max_hp });
        Ok(())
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
                if !self.are_allies(b.owner, player) {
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
                if !self.are_allies(r.owner, player) {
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
                if !self.are_allies(tb.owner, player) {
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
        u.action_ready = false;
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

    /// Deterministic spillover priority for melee cleave on stacked tiles:
    /// frontline combat units absorb spillover first, protecting Necromancers/Mages and civilians behind them.
    fn spillover_priority(kind: UnitKind) -> u8 {
        if kind.is_caster() {
            1
        } else if !kind.is_military() {
            2
        } else {
            0
        }
    }

    /// Computes leftover melee cleave damage `(unit_id, damage)` spilling onto other enemy units
    /// sharing `primary_uid`'s tile. Only melee attacks (`attack_range() == 1`) cleave.
    fn melee_spillover_plan(&self, attacker: &Unit, primary_uid: UnitId, total_damage: u32) -> Vec<(UnitId, u32)> {
        if attacker.kind.attack_range() != 1 {
            return Vec::new();
        }
        let Some(primary) = self.unit(primary_uid) else {
            return Vec::new();
        };
        if total_damage <= primary.hp {
            return Vec::new();
        }
        let mut rem = total_damage - primary.hp;
        let mut others: Vec<&Unit> = self
            .units_at(primary.tile)
            .filter(|u| {
                u.id != primary_uid
                    && !u.is_webbed()
                    && u.summoner != Some(primary_uid)
                    && !self.are_allies(u.owner, attacker.owner)
            })
            .collect();
        others.sort_by_key(|u| (Self::spillover_priority(u.kind), u.hp, u.id.0));
        let mut hits = Vec::new();
        for u in others {
            if rem == 0 {
                break;
            }
            let hit = rem.min(u.hp);
            if hit > 0 {
                hits.push((u.id, hit));
                rem -= hit;
            }
        }
        hits
    }

    fn validate_attack_geometry(&self, attacker: &Unit, target: Target) -> Result<ResolvedAttack, RuleError> {
        let range = attacker.kind.attack_range();
        let undead_attacker = self.is_undead(attacker.owner);
        let (class, target_hp_before, final_stand, eliminates_owner, kill_xp, kill_heal, soul_toll) = match target {
            Target::Robber(rid) => {
                if attacker.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let robber = self.robber(rid).ok_or(RuleError::NoSuchRobber)?;
                let dist = self.board.tile_hex_distance(attacker.tile, robber.tile);
                if dist == 0 || dist > range {
                    return Err(RuleError::NotAdjacent);
                }
                if range == 1 && self.are_tiles_separated_by_crack(attacker.tile, robber.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                let (heal, toll) = if undead_attacker {
                    (0, robber.kind.soul_toll())
                } else {
                    (robber.kind.kill_heal(), 0)
                };
                (
                    CombatTargetClass::UnitOrRobber,
                    robber.hp,
                    false,
                    None,
                    robber.kind.kill_xp(),
                    heal,
                    toll,
                )
            }
            Target::Unit(uid) => {
                if attacker.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let other = self.unit(uid).ok_or(RuleError::NoSuchUnit)?;
                if self.are_allies(other.owner, attacker.owner) {
                    return Err(RuleError::InvalidTarget);
                }
                if other.is_webbed() {
                    return Err(RuleError::UnitWebbed);
                }
                let dist = self.board.tile_hex_distance(attacker.tile, other.tile);
                if dist == 0 || dist > range {
                    return Err(RuleError::NotAdjacent);
                }
                if range == 1 && self.are_tiles_separated_by_crack(attacker.tile, other.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                let (heal, toll) = if undead_attacker {
                    (0, balance::soul_toll_amount(other.kind))
                } else {
                    (balance::kill_heal_amount(other.kind), 0)
                };
                (
                    CombatTargetClass::UnitOrRobber,
                    other.hp,
                    false,
                    None,
                    balance::kill_xp(other.kind),
                    heal,
                    toll,
                )
            }
            Target::Building(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                let class = if b.kind.is_settlement() {
                    CombatTargetClass::Settlement
                } else {
                    CombatTargetClass::LightStructure
                };
                if self.are_allies(b.owner, attacker.owner) || attacker.kind.base_damage(class) == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let in_range =
                    self.board.vertex(v).tiles.iter().any(|&t| self.board.tile_hex_distance(attacker.tile, t) < range);
                if !in_range {
                    return Err(RuleError::NotAdjacent);
                }
                let is_final = self.is_final_settlement(v);
                let heal = if !undead_attacker && attacker.kind == UnitKind::BatteringRam {
                    balance::RAM_RAZE_SETTLEMENT_HEAL
                } else {
                    0
                };
                let toll = if undead_attacker { balance::structure_soul_toll_amount(class) } else { 0 };
                (class, b.hp, is_final, is_final.then_some(b.owner), balance::XP_DESTROY_BUILDING, heal, toll)
            }
            Target::Road(e) => {
                let r = self.road(e).ok_or(RuleError::InvalidTarget)?;
                if self.are_allies(r.owner, attacker.owner) || attacker.kind.road_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let in_range =
                    self.board.edge(e).tiles.iter().any(|&t| self.board.tile_hex_distance(attacker.tile, t) < range);
                if !in_range {
                    return Err(RuleError::NotAdjacent);
                }
                let heal = if !undead_attacker && attacker.kind == UnitKind::BatteringRam {
                    balance::RAM_RAZE_LIGHT_HEAL
                } else {
                    0
                };
                let toll = if undead_attacker {
                    balance::structure_soul_toll_amount(CombatTargetClass::LightStructure)
                } else {
                    0
                };
                (CombatTargetClass::LightStructure, r.hp, false, None, balance::XP_DESTROY_ROAD, heal, toll)
            }
            Target::TileBuilding(t) => {
                let tb = self.tile_building(t).ok_or(RuleError::InvalidTarget)?;
                if self.are_allies(tb.owner, attacker.owner) || attacker.kind.tile_building_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                if self.board.tile_hex_distance(attacker.tile, t) > range {
                    return Err(RuleError::NotAdjacent);
                }
                if range == 1 && attacker.tile != t && self.are_tiles_separated_by_crack(attacker.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                let heal = if !undead_attacker && attacker.kind == UnitKind::BatteringRam {
                    balance::RAM_RAZE_LIGHT_HEAL
                } else {
                    0
                };
                let toll = if undead_attacker {
                    balance::structure_soul_toll_amount(CombatTargetClass::LightStructure)
                } else {
                    0
                };
                (CombatTargetClass::LightStructure, tb.hp, false, None, balance::XP_DESTROY_BUILDING, heal, toll)
            }
            Target::SpiderWeb(t) => {
                if attacker.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let web = self.spider_web_at(t).ok_or(RuleError::InvalidTarget)?;
                if self.units_at(t).next().is_some() {
                    return Err(RuleError::InvalidTarget);
                }
                let dist = self.board.tile_hex_distance(attacker.tile, t);
                if dist == 0 || dist > range {
                    return Err(RuleError::NotAdjacent);
                }
                if range == 1 && self.are_tiles_separated_by_crack(attacker.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                (CombatTargetClass::UnitOrRobber, web.hp, false, None, 0, 0, 0)
            }
        };

        let unsupplied = self.is_unit_unsupplied(attacker);
        let raw_damage = balance::effective_attack_damage(attacker.kind, attacker.level, class, unsupplied);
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
        let mut xp_gained = if destroys_target && attacker.kind.can_level_up() { kill_xp } else { 0 };
        let mut heal_on_kill = if destroys_target { kill_heal } else { 0 };
        let mut soul_toll_on_kill = if destroys_target { soul_toll } else { 0 };
        let mut spillover_damage = 0u32;
        let mut spillover_kills = 0u32;

        if let Target::Unit(uid) = target {
            for (spill_uid, spill_hit) in self.melee_spillover_plan(attacker, uid, damage) {
                spillover_damage += spill_hit;
                if let Some(su) = self.unit(spill_uid)
                    && spill_hit >= su.hp
                {
                    spillover_kills += 1;
                    if attacker.kind.can_level_up() {
                        xp_gained += balance::kill_xp(su.kind);
                    }
                    if undead_attacker {
                        soul_toll_on_kill += balance::soul_toll_amount(su.kind);
                    } else {
                        // Kill-healing applies at most once per attack (highest single victim heal).
                        heal_on_kill = heal_on_kill.max(balance::kill_heal_amount(su.kind));
                    }
                }
            }
        }
        let promotes_attacker = attacker.next_level_xp().is_some_and(|need| attacker.xp + xp_gained >= need);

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
                attacker_unsupplied: unsupplied,
                heal_on_kill,
                soul_toll_on_kill,
                xp_gained,
                promotes_attacker,
                spillover_damage,
                spillover_kills,
            },
            raw_damage,
        })
    }

    pub fn can_attack(&self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let attacker = self.owned_unit(player, id)?;
        if self.is_feral_skeleton(attacker) {
            return Err(RuleError::InvalidTarget);
        }
        if attacker.is_webbed() {
            return Err(RuleError::UnitWebbed);
        }
        if attacker.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        if attacker.attacked_this_turn {
            return Err(RuleError::AlreadyAttackedThisTurn);
        }
        if !attacker.action_ready {
            return Err(RuleError::UnitExhausted);
        }
        self.validate_attack_geometry(attacker, target).map(|_| ())
    }

    pub fn attack_targets(&self, player: PlayerId, id: UnitId) -> Vec<Target> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        if unit.is_webbed() {
            return Vec::new();
        }
        let range = unit.kind.attack_range();
        if range == 0 {
            return Vec::new();
        }
        let in_range = self.board.tiles_in_range(unit.tile, range);
        let mut candidates: Vec<Target> = Vec::new();
        candidates.extend(self.robbers.iter().filter(|r| in_range.contains(&r.tile)).map(|r| Target::Robber(r.id)));
        candidates.extend(self.units.iter().filter(|u| in_range.contains(&u.tile)).map(|u| Target::Unit(u.id)));
        candidates.extend(
            self.spider_webs
                .iter()
                .filter(|w| in_range.contains(&w.tile) && self.units_at(w.tile).next().is_none())
                .map(|w| Target::SpiderWeb(w.tile)),
        );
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
        if unit.is_webbed() {
            return Err(RuleError::UnitWebbed);
        }
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        if unit.attacked_this_turn {
            return Err(RuleError::AlreadyAttackedThisTurn);
        }
        if !unit.action_ready {
            return Err(RuleError::UnitExhausted);
        }
        self.validate_attack_geometry(unit, target).map(|r| r.preview)
    }

    pub(super) fn attack(&mut self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let (attacker_tile, resolved) = {
            let attacker = self.owned_unit(player, id)?;
            if self.is_feral_skeleton(attacker) {
                return Err(RuleError::InvalidTarget);
            }
            if attacker.is_webbed() {
                return Err(RuleError::UnitWebbed);
            }
            if attacker.blockade.is_some() {
                return Err(RuleError::Blockading);
            }
            if attacker.attacked_this_turn {
                return Err(RuleError::AlreadyAttackedThisTurn);
            }
            if !attacker.action_ready {
                return Err(RuleError::UnitExhausted);
            }
            let resolved = self.validate_attack_geometry(attacker, target)?;
            (attacker.tile, resolved)
        };
        if let Some(u) = self.units.iter_mut().find(|u| u.id == id) {
            u.action_ready = false;
            u.attacked_this_turn = true;
            u.move_anchor = None;
        }
        match target {
            Target::Robber(rid) => {
                let tile = self.robber(rid).expect("checked").tile;
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: tile, damage: dmg });
                self.damage_robber(player, Some(id), rid, dmg);
            }
            Target::Unit(uid) => {
                let tile = self.unit(uid).expect("checked").tile;
                let dmg = resolved.preview.damage;
                let attacker_snapshot = self.unit(id).expect("checked").clone();
                let spillover = self.melee_spillover_plan(&attacker_snapshot, uid, dmg);
                let primary_hit = if spillover.is_empty() {
                    dmg
                } else {
                    self.unit(uid).map_or(dmg, |u| dmg.min(u.hp))
                };
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: tile, damage: dmg });
                let mut best_kill_heal = 0u32;
                let primary_kind = self.unit(uid).map(|u| u.kind);
                let survived = self.damage_unit_inner(Some(player), Some(id), uid, primary_hit, false);
                if !survived && !self.is_undead(player) && let Some(pk) = primary_kind {
                    best_kill_heal = best_kill_heal.max(balance::kill_heal_amount(pk));
                }
                for (spill_uid, spill_hit) in spillover {
                    let spill_kind = self.unit(spill_uid).map(|u| u.kind);
                    let spill_survived = self.damage_unit_inner(Some(player), Some(id), spill_uid, spill_hit, false);
                    if !spill_survived && !self.is_undead(player) && let Some(sk) = spill_kind {
                        best_kill_heal = best_kill_heal.max(balance::kill_heal_amount(sk));
                    }
                }
                if best_kill_heal > 0 {
                    self.heal_unit_from_kill(id, best_kill_heal);
                }
            }
            Target::Building(v) => {
                self.damage_building(player, Some(id), v, resolved.raw_damage);
            }
            Target::Road(e) => {
                self.damage_road(player, Some(id), e, resolved.preview.damage);
            }
            Target::TileBuilding(t) => {
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: t, damage: dmg });
                self.damage_tile_building(player, Some(id), t, dmg);
            }
            Target::SpiderWeb(t) => {
                let dmg = resolved.preview.damage;
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker_tile, to: t, damage: dmg });
                self.damage_spider_web(player, t, dmg);
            }
        }
        Ok(())
    }

    pub(super) fn damage_tile_occupant(
        &mut self,
        attacker: PlayerId,
        attacker_unit: Option<UnitId>,
        tile: TileId,
        damage: u32,
    ) {
        let enemy_unit = self
            .units_at(tile)
            .find(|u| !u.is_webbed() && !self.are_allies(u.owner, attacker))
            .map(|u| u.id);
        if let Some(uid) = enemy_unit {
            self.damage_unit(Some(attacker), attacker_unit, uid, damage);
        } else if let Some(rid) = self.robber_at(tile).map(|r| r.id) {
            self.damage_robber(attacker, attacker_unit, rid, damage);
        } else if self.spider_web_at(tile).is_some() && self.units_at(tile).next().is_none() {
            self.damage_spider_web(attacker, tile, damage);
        }
    }

    pub(super) fn damage_unit(
        &mut self,
        attacker: Option<PlayerId>,
        attacker_unit: Option<UnitId>,
        unit_id: UnitId,
        damage: u32,
    ) -> bool {
        self.damage_unit_inner(attacker, attacker_unit, unit_id, damage, true)
    }

    fn damage_unit_inner(
        &mut self,
        attacker: Option<PlayerId>,
        attacker_unit: Option<UnitId>,
        unit_id: UnitId,
        damage: u32,
        apply_kill_heal: bool,
    ) -> bool {
        let Some(i) = self.units.iter().position(|u| u.id == unit_id) else { return false };
        let owner = self.units[i].owner;
        let victim_kind = self.units[i].kind;
        let tile = self.units[i].tile;
        let hp_left = self.units[i].hp.saturating_sub(damage);
        self.units[i].hp = hp_left;
        if let Some(by) = attacker
            && by != owner
            && let Some(pl) = self.players.get_mut(by.index())
        {
            pl.stats.damage_dealt += damage;
            if hp_left == 0 {
                pl.stats.units_killed += 1;
            }
        }
        self.log(Event::UnitDamaged { player: owner, unit: unit_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.fall(unit_id);
            if let Some(by) = attacker
                && by != owner
            {
                if let Some(killer) = attacker_unit {
                    self.award_unit_xp(killer, balance::kill_xp(victim_kind));
                }
                if self.is_undead(by) {
                    self.harvest_soul_toll(by, attacker_unit, tile, balance::soul_toll_amount(victim_kind));
                } else if apply_kill_heal
                    && let Some(killer) = attacker_unit
                {
                    self.heal_unit_from_kill(killer, balance::kill_heal_amount(victim_kind));
                }
            }
            false
        } else {
            true
        }
    }

    /// Modest resource bounty granted when defeating a neutral creature of `kind` standing on `tile`.
    pub fn robber_bounty_for(&self, kind: crate::game::RobberKind, tile: TileId) -> Resources {
        match kind {
            crate::game::RobberKind::Bandit => self.robber_bounty(tile),
            crate::game::RobberKind::Spider => balance::SPIDER_BOUNTY,
            crate::game::RobberKind::StoneGiant => balance::STONE_GIANT_BOUNTY,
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

    pub(super) fn damage_robber(
        &mut self,
        attacker: PlayerId,
        attacker_unit: Option<UnitId>,
        robber_id: RobberId,
        damage: u32,
    ) {
        let Some(i) = self.robbers.iter().position(|r| r.id == robber_id) else { return };
        let tile = self.robbers[i].tile;
        let kind = self.robbers[i].kind;
        let hp_left = self.robbers[i].hp.saturating_sub(damage);
        self.robbers[i].hp = hp_left;
        if let Some(pl) = self.players.get_mut(attacker.index()) {
            pl.stats.damage_dealt += damage;
        }
        self.log(Event::RobberDamaged { robber: robber_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.robbers.remove(i);
            match kind {
                crate::game::RobberKind::Bandit => {
                    let cooldown = self.seasonal_modifiers().robber_respawn_rounds;
                    self.robbers_quiet_until = self.round + cooldown;
                }
                crate::game::RobberKind::Spider => {
                    self.spiders_quiet_until = self.round + balance::SPIDER_RESPAWN_ROUNDS;
                }
                crate::game::RobberKind::StoneGiant => {
                    self.stone_giants_quiet_until = self.round + balance::STONE_GIANT_RESPAWN_ROUNDS;
                }
            }
            let bounty = self.robber_bounty_for(kind, tile);
            self.players[attacker.index()].resources.add(&bounty);
            self.log(Event::RobberKilled { by: attacker, robber: robber_id, tile, bounty });
            if !matches!(kind, crate::game::RobberKind::StoneGiant) && self.bone_pile_at(tile).is_none() {
                self.bone_piles.push(BonePile { tile, last_round: self.round + balance::BONE_PILE_DURATION });
                self.log(Event::BonePileDropped { tile });
            }
            if let Some(killer) = attacker_unit {
                self.award_unit_xp(killer, kind.kill_xp());
            }
            if self.is_undead(attacker) {
                self.harvest_soul_toll(attacker, attacker_unit, tile, kind.soul_toll());
            } else if let Some(killer) = attacker_unit {
                self.heal_unit_from_kill(killer, kind.kill_heal());
            }
        }
    }

    pub(super) fn damage_building(
        &mut self,
        attacker: PlayerId,
        attacker_unit: Option<UnitId>,
        v: VertexId,
        raw_damage: u32,
    ) {
        let Some(mut b) = self.building(v) else { return };
        let (damage, _) = if self.is_final_settlement(v) {
            balance::apply_final_stand_reduction(raw_damage)
        } else {
            (raw_damage, 0)
        };
        b.hp = b.hp.saturating_sub(damage);
        if attacker != b.owner
            && let Some(pl) = self.players.get_mut(attacker.index())
        {
            pl.stats.damage_dealt += damage;
        }
        self.log(Event::BuildingDamaged { owner: b.owner, vertex: v, kind: b.kind, damage, hp_left: b.hp });
        if b.hp == 0 {
            let victim = b.owner;
            self.buildings[v.index()] = None;
            self.orphan_units_of(victim, RecruitSource::Settlement(v));
            self.log(Event::BuildingDestroyed { attacker, owner: victim, vertex: v, kind: b.kind });
            if attacker != victim {
                if let Some(killer) = attacker_unit {
                    self.award_unit_xp(killer, balance::XP_DESTROY_BUILDING);
                }
                if self.is_undead(attacker) {
                    let class = if b.kind.is_settlement() {
                        CombatTargetClass::Settlement
                    } else {
                        CombatTargetClass::LightStructure
                    };
                    let tile = self.board.vertex(v).tiles.first().copied().unwrap_or(TileId(0));
                    self.harvest_soul_toll(attacker, attacker_unit, tile, balance::structure_soul_toll_amount(class));
                } else if let Some(killer) = attacker_unit
                    && self.unit(killer).is_some_and(|u| u.kind == UnitKind::BatteringRam)
                {
                    self.heal_unit_from_kill(killer, balance::RAM_RAZE_SETTLEMENT_HEAL);
                }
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
        for st in &mut self.structures {
            if st.owner == Some(victim) {
                st.owner = None;
            }
            if st.capturing == Some(victim) {
                st.capturing = None;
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

    pub(super) fn damage_road(
        &mut self,
        attacker: PlayerId,
        attacker_unit: Option<UnitId>,
        e: EdgeId,
        damage: u32,
    ) {
        let Some(mut r) = self.road(e) else { return };
        r.hp = r.hp.saturating_sub(damage);
        if attacker != r.owner
            && let Some(pl) = self.players.get_mut(attacker.index())
        {
            pl.stats.damage_dealt += damage;
        }
        self.log(Event::RoadDamaged { owner: r.owner, edge: e, damage, hp_left: r.hp });
        if r.hp == 0 {
            self.roads[e.index()] = None;
            self.log(Event::RoadDestroyed { attacker, owner: r.owner, edge: e });
            if attacker != r.owner {
                if let Some(killer) = attacker_unit {
                    self.award_unit_xp(killer, balance::XP_DESTROY_ROAD);
                }
                if self.is_undead(attacker) {
                    let tile = self.board.edge(e).tiles.first().copied().unwrap_or(TileId(0));
                    self.harvest_soul_toll(
                        attacker,
                        attacker_unit,
                        tile,
                        balance::structure_soul_toll_amount(CombatTargetClass::LightStructure),
                    );
                } else if let Some(killer) = attacker_unit
                    && self.unit(killer).is_some_and(|u| u.kind == UnitKind::BatteringRam)
                {
                    self.heal_unit_from_kill(killer, balance::RAM_RAZE_LIGHT_HEAL);
                }
            }
        } else {
            self.roads[e.index()] = Some(r);
        }
    }

    pub(super) fn damage_tile_building(
        &mut self,
        attacker: PlayerId,
        attacker_unit: Option<UnitId>,
        tile: TileId,
        damage: u32,
    ) {
        let Some(mut tb) = self.tile_building(tile) else { return };
        tb.hp = tb.hp.saturating_sub(damage);
        if attacker != tb.owner
            && let Some(pl) = self.players.get_mut(attacker.index())
        {
            pl.stats.damage_dealt += damage;
        }
        self.log(Event::TileBuildingDamaged { owner: tb.owner, tile, kind: tb.kind, damage, hp_left: tb.hp });
        if tb.hp == 0 {
            self.tile_buildings[tile.index()] = None;
            self.orphan_units_of(tb.owner, RecruitSource::TileBuilding(tile));
            self.log(Event::TileBuildingDestroyed { attacker, owner: tb.owner, tile, kind: tb.kind });
            if attacker != tb.owner {
                if let Some(killer) = attacker_unit {
                    self.award_unit_xp(killer, balance::XP_DESTROY_BUILDING);
                }
                if self.is_undead(attacker) {
                    self.harvest_soul_toll(
                        attacker,
                        attacker_unit,
                        tile,
                        balance::structure_soul_toll_amount(CombatTargetClass::LightStructure),
                    );
                } else if let Some(killer) = attacker_unit
                    && self.unit(killer).is_some_and(|u| u.kind == UnitKind::BatteringRam)
                {
                    self.heal_unit_from_kill(killer, balance::RAM_RAZE_LIGHT_HEAL);
                }
            }
        } else {
            self.tile_buildings[tile.index()] = Some(tb);
        }
    }

    /// Expires old diseased tiles, and turns any uncleared Fallen Bones piles whose
    /// timer elapsed into temporary Diseased tiles (`DISEASED_TILE_DURATION` rounds).
    pub(super) fn expire_disease_and_bone_piles(&mut self, round: u32) {
        let mut cleared_tiles = Vec::new();
        self.diseased_tiles.retain(|dt| {
            if dt.last_round <= round {
                cleared_tiles.push(dt.tile);
                false
            } else {
                true
            }
        });
        for tile in cleared_tiles {
            self.log(Event::DiseaseCleared { tile });
        }

        let mut rotted_tiles = Vec::new();
        self.bone_piles.retain(|bp| {
            if bp.last_round <= round {
                rotted_tiles.push(bp.tile);
                false
            } else {
                true
            }
        });
        for tile in rotted_tiles {
            let last_round = round + balance::DISEASED_TILE_DURATION;
            if let Some(existing) = self.diseased_tiles.iter_mut().find(|dt| dt.tile == tile) {
                existing.last_round = existing.last_round.max(last_round);
            } else {
                self.diseased_tiles.push(crate::DiseasedTile { tile, last_round });
            }
            self.log(Event::TileDiseased { tile, last_round });
        }
    }

    /// Living (non-Undead) units starting their turn on a Diseased tile lose `DISEASED_TILE_DAMAGE` HP.
    /// Disease deaths do not drop a fresh Bone Pile (preventing infinite loops).
    pub(super) fn apply_disease_tick(&mut self, player: PlayerId) {
        let victims: Vec<(UnitId, TileId)> = self
            .units
            .iter()
            .filter(|u| {
                u.owner == player && !u.is_webbed() && !u.kind.is_undead() && self.diseased_tile_at(u.tile).is_some()
            })
            .map(|u| (u.id, u.tile))
            .collect();
        let dmg = balance::DISEASED_TILE_DAMAGE;
        for (uid, tile) in victims {
            let Some(i) = self.units.iter().position(|u| u.id == uid) else { continue };
            let hp_left = self.units[i].hp.saturating_sub(dmg);
            self.units[i].hp = hp_left;
            let destroyed = hp_left == 0;
            self.log(Event::UnitDamaged { player, unit: uid, tile, damage: dmg, hp_left });
            self.log(Event::DiseaseStruck { player, unit: uid, tile, damage: dmg, destroyed });
            if destroyed {
                self.fall_inner(uid, false);
            }
        }
    }

    pub(super) fn fall(&mut self, id: UnitId) {
        self.fall_inner(id, true);
    }

    pub(super) fn fall_inner(&mut self, id: UnitId, drop_bone_pile: bool) {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return };
        let unit = self.units.remove(i);
        // If a unit dies during its own owner's turn (e.g. Ward/Trap), skip the immediate
        // end-of-turn spawn so the owner plays one full turn down that slot before respawning.
        if self.current == unit.owner {
            match unit.recruit_origin {
                Some(RecruitOrigin::Settlement(v)) => {
                    if let Some(b) = self.buildings.get_mut(v.index()).and_then(|s| s.as_mut()) {
                        b.spawn_cooldown = b.spawn_cooldown.max(1);
                    }
                }
                Some(RecruitOrigin::TileBuilding(t)) => {
                    if let Some(tb) = self.tile_buildings.get_mut(t.index()).and_then(|s| s.as_mut()) {
                        tb.spawn_cooldown = tb.spawn_cooldown.max(1);
                    }
                }
                _ => {}
            }
        }
        self.clear_abandoned_capture(unit.tile, unit.owner);
        self.log(Event::UnitDied { player: unit.owner, unit: unit.id, tile: unit.tile, kind: unit.kind });
        // Only Human units and Necromancers drop Fallen Bones (plus Bandits in `damage_robber`);
        // Skeletons, Wraiths, Thralls, Catapults, and spell summons do not drop bones.
        let drops_bones = matches!(
            unit.kind,
            UnitKind::Villager
                | UnitKind::Scout
                | UnitKind::Knight
                | UnitKind::Archer
                | UnitKind::Mage
                | UnitKind::BatteringRam
                | UnitKind::Necromancer
        );
        if drop_bone_pile && drops_bones && self.bone_pile_at(unit.tile).is_none() {
            self.bone_piles.push(BonePile { tile: unit.tile, last_round: self.round + balance::BONE_PILE_DURATION });
            self.log(Event::BonePileDropped { tile: unit.tile });
        }
        if unit.kind.is_caster() {
            self.dismiss_summons_of(unit.id);
            if unit.kind == UnitKind::Necromancer {
                self.orphan_units_of(unit.owner, RecruitSource::Necromancer(unit.id));
            }
        }
    }
}
