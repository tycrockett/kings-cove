//! Military subsystem (Lane 3A owned): direct recruitment, recruitment timing,
//! flexible deterministic combat, final-settlement defense, elimination,
//! conquest victory, defense towers, repair, and blockades.

use crate::{
    balance,
    contracts::{CombatPreview, RecruitSource},
    game::{Blockade, Event, Game, Item, ItemKind, RepairTarget, RuleError, Target, TileBuildingKind, Unit, UnitKind},
    types::{EdgeId, PlayerId, RobberId, TileId, UnitId, VertexId},
};

impl Game {
    pub fn player_corner_buildings(&self, player: PlayerId) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.owner == player).count() as u32
    }

    /// True if `v` holds its owner's sole remaining corner building (Final Stand).
    pub fn is_final_settlement(&self, v: VertexId) -> bool {
        let Some(b) = self.building(v) else { return false };
        self.player_corner_buildings(b.owner) == 1
    }

    /// Effective max HP of the building at `v` (includes Final Stand bonus when granted).
    pub fn building_max_hp(&self, v: VertexId) -> u32 {
        let Some(b) = self.building(v) else { return 0 };
        b.kind.max_hp() + if b.final_stand_granted { balance::FINAL_SETTLEMENT_BONUS_HP } else { 0 }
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

    pub fn can_recruit(
        &self,
        _player: PlayerId,
        _kind: UnitKind,
        _source: RecruitSource,
        _tile: TileId,
    ) -> Result<(), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3A
    }

    pub fn recruit_tiles(&self, _player: PlayerId, _kind: UnitKind, _source: RecruitSource) -> Vec<TileId> {
        Vec::new() // Implemented by Lane 3A
    }

    pub(super) fn recruit(
        &mut self,
        _player: PlayerId,
        _kind: UnitKind,
        _source: RecruitSource,
        _tile: TileId,
    ) -> Result<(), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3A
    }

    pub fn can_move(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if to.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, to) {
            return Err(RuleError::NotAdjacent);
        }
        if self.occupied(to) {
            return Err(RuleError::TileOccupied);
        }
        Ok(())
    }

    pub fn move_targets(&self, player: PlayerId, id: UnitId) -> Vec<TileId> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        self.board.tile(unit.tile).neighbors.iter().copied().filter(|&t| self.can_move(player, id, t).is_ok()).collect()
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
        self.unit_at(tile).is_some_and(|u| u.blockade.is_some())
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

    pub fn can_attack(&self, _player: PlayerId, _id: UnitId, _target: Target) -> Result<(), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3A
    }

    pub fn attack_targets(&self, player: PlayerId, id: UnitId) -> Vec<Target> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        let tile = self.board.tile(unit.tile);
        let near = &tile.neighbors;
        let mut candidates: Vec<Target> = Vec::new();
        candidates.extend(self.robbers.iter().filter(|r| near.contains(&r.tile)).map(|r| Target::Robber(r.id)));
        candidates.extend(self.units.iter().filter(|u| near.contains(&u.tile)).map(|u| Target::Unit(u.id)));
        candidates.extend(tile.vertices.iter().copied().map(Target::Building));
        candidates.extend(tile.edges.iter().copied().map(Target::Road));
        candidates.extend(std::iter::once(unit.tile).chain(near.iter().copied()).map(Target::TileBuilding));
        candidates.into_iter().filter(|&t| self.can_attack(player, id, t).is_ok()).collect()
    }

    pub fn combat_preview(&self, _attacker: UnitId, _target: Target) -> Result<CombatPreview, RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3A
    }

    pub(super) fn attack(&mut self, _player: PlayerId, _id: UnitId, _target: Target) -> Result<(), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3A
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
                let has_enemy = self.unit_at(to).is_some_and(|u| u.owner != player) || self.robber_at(to).is_some();
                if has_enemy {
                    self.log(Event::TowerFired { player, from, to, damage: balance::TOWER_DAMAGE });
                    self.damage_tile_occupant(player, to, balance::TOWER_DAMAGE);
                }
            }
        }
    }

    pub(super) fn damage_tile_occupant(&mut self, attacker: PlayerId, tile: TileId, damage: u32) {
        if let Some(uid) = self.unit_at(tile).filter(|u| u.owner != attacker).map(|u| u.id) {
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

    pub(super) fn damage_robber(&mut self, attacker: PlayerId, robber_id: RobberId, damage: u32) {
        let Some(i) = self.robbers.iter().position(|r| r.id == robber_id) else { return };
        let tile = self.robbers[i].tile;
        let hp_left = self.robbers[i].hp.saturating_sub(damage);
        self.robbers[i].hp = hp_left;
        self.log(Event::RobberDamaged { robber: robber_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.robbers.remove(i);
            self.robbers_quiet_until = self.round + balance::ROBBER_RESPAWN_ROUNDS;
            self.log(Event::RobberKilled { by: attacker, robber: robber_id, tile });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        }
    }

    pub(super) fn damage_building(&mut self, attacker: PlayerId, v: VertexId, damage: u32) {
        let Some(mut b) = self.building(v) else { return };
        b.hp = b.hp.saturating_sub(damage);
        self.log(Event::BuildingDamaged { owner: b.owner, vertex: v, kind: b.kind, damage, hp_left: b.hp });
        if b.hp == 0 {
            self.buildings[v.index()] = None;
            self.log(Event::BuildingDestroyed { attacker, owner: b.owner, vertex: v, kind: b.kind });
            self.award_xp(attacker, balance::XP_PER_ACTION);
            self.reconcile_influence();
            self.check_victory(attacker);
        } else {
            self.buildings[v.index()] = Some(b);
        }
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
        if unit.relics > 0 {
            self.items.push(Item {
                tile: unit.tile,
                kind: Some(ItemKind::Relic),
                revealed: true,
                count: unit.relics,
                last_round: self.round + balance::ITEM_ROUNDS,
            });
            self.log(Event::RelicDropped { player: unit.owner, tile: unit.tile, count: unit.relics });
        }
        if unit.kind == UnitKind::Mage {
            self.dismiss_summons_of(unit.id);
        }
    }
}
