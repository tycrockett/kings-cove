//! Magic subsystem (Lane 3B owned): Castle mana generation, shared mana
//! expenditure for Global and Mage spells, Mage specializations, enchantments,
//! wards, and summon dismissal.

use crate::{
    balance,
    game::{
        BuildingKind, Enchantment, Event, Game, MageBranch, MageSpellTarget, RepairTarget, RuleError, Spell,
        TileBuildingKind, Unit, UnitKind,
    },
    types::{PlayerId, Resources, TileId, UnitId},
};

impl Game {
    /// Number of Castles currently owned by `player`.
    pub fn castle_count(&self, player: PlayerId) -> u32 {
        self.buildings
            .iter()
            .flatten()
            .filter(|b| b.owner == player && b.kind == BuildingKind::City)
            .count() as u32
    }

    /// Number of active Arcanums currently owned by `player`.
    pub fn active_arcanum_count(&self, player: PlayerId) -> u32 {
        self.tile_buildings
            .iter()
            .flatten()
            .filter(|tb| tb.owner == player && tb.kind == TileBuildingKind::Arcanum && tb.inactive.is_none())
            .count() as u32
    }

    /// Maximum Mana `player` can accumulate passively (`BASE_MANA_CAPACITY + castles * CASTLE_MANA_CAPACITY`).
    /// Exploration Mana Crystals may exceed this cap.
    pub fn mana_capacity(&self, player: PlayerId) -> u32 {
        balance::BASE_MANA_CAPACITY + self.castle_count(player) * balance::CASTLE_MANA_CAPACITY
    }

    /// Unclamped per-turn Mana generation rate (`BASE_MANA_INCOME + active_arcanums * ARCANUM_MANA_INCOME`).
    pub fn mana_income_rate(&self, player: PlayerId) -> u32 {
        balance::BASE_MANA_INCOME + self.active_arcanum_count(player) * balance::ARCANUM_MANA_INCOME
    }

    /// Passive Mana `player` will generate at the start of their next turn
    /// (`BASE_MANA_INCOME + active_arcanums * ARCANUM_MANA_INCOME`, capped so
    /// passive generation never exceeds `mana_capacity`).
    pub fn projected_mana_income(&self, player: PlayerId) -> u32 {
        let cur = self.player(player).map_or(0, |p| p.resources.mana);
        let cap = self.mana_capacity(player);
        self.mana_income_rate(player).min(cap.saturating_sub(cur))
    }

    /// Turn-start passive mana generation (called by `economy::harvest_turn`).
    pub(super) fn generate_mana(&mut self, player: PlayerId) {
        let amount = self.projected_mana_income(player);
        if amount == 0 {
            return;
        }
        let castles = self.castle_count(player);
        self.players[player.index()].resources.mana += amount;
        self.log(Event::ManaGenerated { player, castles, amount });
    }

    /// Effective mana cost to cast `spell` (`0` if global spell and player holds a matching Scroll).
    pub fn spell_mana_cost(&self, player: PlayerId, spell: Spell) -> u32 {
        if spell.is_global() && self.players.get(player.index()).is_some_and(|p| p.scrolls.contains(&spell)) {
            0
        } else {
            balance::spell_mana_cost(spell)
        }
    }

    /// Cost bundle to cast `spell` (Mana only, or `ZERO` with a matching Scroll).
    pub fn spell_price(&self, player: PlayerId, spell: Spell) -> Resources {
        balance::mana(self.spell_mana_cost(player, spell))
    }

    /// A non-barren, non-blocked tile touched by at least one of `player`'s
    /// corner buildings (legal target for Global `Luck`).
    pub fn is_luck_tile(&self, player: PlayerId, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() || !self.board.tile(tile).is_productive() {
            return false;
        }
        if self.tile_harvest_blocked(tile).is_some() {
            return false;
        }
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.owner == player))
    }

    pub fn has_spell_target(&self, player: PlayerId, spell: Spell) -> bool {
        if !spell.is_global() || self.require_turn(player).is_err() {
            return false;
        }
        let has_scroll = self.players[player.index()].scrolls.contains(&spell);
        if !has_scroll && self.require_funds(player, &balance::mana(balance::spell_mana_cost(spell))).is_err() {
            return false;
        }
        match spell {
            Spell::Windfall => self.buildings.iter().flatten().any(|b| b.owner == player),
            Spell::Luck => self.board.tile_ids().any(|t| self.is_luck_tile(player, t)),
            Spell::Lure => !self.robbers.is_empty() && self.board.tile_ids().any(|t| !self.occupied(t)),
            _ => false,
        }
    }

    pub fn can_cast(&self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !spell.is_global() {
            return Err(RuleError::SpellNotKnown);
        }
        if tiles.len() != spell.targets() || tiles.iter().any(|t| t.index() >= self.board.tiles.len()) {
            return Err(RuleError::InvalidTarget);
        }
        match spell {
            Spell::Windfall => {
                if !self.buildings.iter().flatten().any(|b| b.owner == player) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Luck => {
                if !self.is_luck_tile(player, tiles[0]) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Lure => {
                self.robber_at(tiles[0]).ok_or(RuleError::NoSuchRobber)?;
                if self.occupied(tiles[1]) {
                    return Err(RuleError::TileOccupied);
                }
            }
            _ => return Err(RuleError::SpellNotKnown),
        }
        if self.players[player.index()].scrolls.contains(&spell) {
            Ok(())
        } else {
            self.require_funds(player, &balance::mana(balance::spell_mana_cost(spell)))
        }
    }

    pub(super) fn cast(&mut self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.can_cast(player, spell, tiles)?;
        if let Some(i) = self.players[player.index()].scrolls.iter().position(|&s| s == spell) {
            self.players[player.index()].scrolls.remove(i);
        } else {
            self.pay(player, &balance::mana(balance::spell_mana_cost(spell)));
        }
        self.log(Event::SpellCast { player, spell, tiles: tiles.to_vec() });
        match spell {
            Spell::Windfall => {
                let mut gained = Resources::ZERO;
                let mut per_tile: Vec<(TileId, u32)> = Vec::new();
                for (v, b) in self.buildings.iter().enumerate() {
                    let Some(b) = b else { continue };
                    if b.owner != player {
                        continue;
                    }
                    let adj: Vec<TileId> = self.board.vertices[v].tiles.clone();
                    for t in adj {
                        if !self.board.tile(t).is_productive() || self.tile_harvest_blocked(t).is_some() {
                            continue;
                        }
                        let amt = self.tile_yield_for(player, t, b.kind);
                        if let Some(entry) = per_tile.iter_mut().find(|(id, _)| *id == t) {
                            entry.1 += amt;
                        } else {
                            per_tile.push((t, amt));
                        }
                    }
                }
                if per_tile.len() > balance::WINDFALL_MAX_TILES {
                    per_tile.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                    per_tile.truncate(balance::WINDFALL_MAX_TILES);
                }
                per_tile.sort_by_key(|(t, _)| *t);
                for (tile, amount) in per_tile {
                    if amount == 0 {
                        continue;
                    }
                    let resource = self.board.tile(tile).resource;
                    *gained.get_mut(resource) += amount;
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
                self.log(Event::WindfallPaid { player, gained });
            }
            Spell::Luck => {
                let tile = tiles[0];
                let resource = self.board.tile(tile).resource;
                let mut amount = 0u32;
                for &v in &self.board.tile(tile).vertices {
                    if let Some(b) = self.building(v)
                        && b.owner == player
                    {
                        amount += self.tile_yield_for(player, tile, b.kind) * balance::LUCK_MULTIPLIER;
                    }
                }
                if amount > 0 {
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
            }
            Spell::Lure => {
                let (from, to) = (tiles[0], tiles[1]);
                let round = self.round;
                let r = self.robbers.iter_mut().find(|r| r.tile == from).expect("checked");
                r.tile = to;
                r.frozen_through_round = round;
                let robber = r.id;
                self.log(Event::RobberRelocated { player, robber, from, to });
                self.robber_landed(to);
            }
            _ => {}
        }
        Ok(())
    }

    pub fn can_upgrade_mage(
        &self,
        player: PlayerId,
        id: UnitId,
        branch: Option<MageBranch>,
    ) -> Result<(MageBranch, u8, u32), RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.kind != UnitKind::Mage {
            return Err(RuleError::InvalidTarget);
        }
        match unit.level {
            1 => {
                let b = branch.ok_or(RuleError::InvalidTarget)?;
                let cost = balance::MAGE_LV2_XP;
                if unit.xp < cost {
                    return Err(RuleError::NotEnoughXp);
                }
                let target_level = if unit.xp >= balance::MAGE_LV3_XP { 3 } else { 2 };
                Ok((b, target_level, cost))
            }
            2 => {
                // Lv 3 normally auto-unlocks on hitting MAGE_LV3_XP once a branch is picked;
                // allow manual unlock only if somehow at Lv 2 with >= MAGE_LV3_XP.
                let b = unit.mage_branch.ok_or(RuleError::InvalidTarget)?;
                let cost = balance::MAGE_LV3_XP;
                if unit.xp < cost {
                    return Err(RuleError::NotEnoughXp);
                }
                Ok((b, 3, cost))
            }
            _ => Err(RuleError::MageMaxLevel),
        }
    }

    pub(super) fn upgrade_mage(
        &mut self,
        player: PlayerId,
        unit: UnitId,
        branch: Option<MageBranch>,
    ) -> Result<(), RuleError> {
        let (chosen_branch, level, _cost) = self.can_upgrade_mage(player, unit, branch)?;
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.mage_branch = Some(chosen_branch);
        u.level = level;
        self.log(Event::MageUpgraded { player, unit, branch: chosen_branch, level });
        Ok(())
    }

    pub fn can_cast_mage_spell(
        &self,
        player: PlayerId,
        id: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        if !spell.is_mage() {
            return Err(RuleError::SpellNotKnown);
        }
        let unit = self.owned_unit(player, id)?;
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        if unit.kind != UnitKind::Mage {
            return Err(RuleError::InvalidTarget);
        }
        if !unit.knows_spell(spell) {
            return Err(RuleError::SpellNotKnown);
        }
        if unit.cast_this_turn {
            return Err(RuleError::AlreadyCastThisTurn);
        }
        if !unit.action_ready {
            return Err(RuleError::UnitExhausted);
        }
        self.require_funds(player, &balance::mana(balance::spell_mana_cost(spell)))?;

        let in_tile_range = |t: TileId| t == unit.tile || self.board.are_adjacent(unit.tile, t);
        match (spell, target) {
            (Spell::Frost | Spell::Bounty, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                if !self.board.tile(t).is_productive() || self.structure_at(t).is_some() {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::Ward, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            (Spell::Mend, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                let unit_hurt = self.units_at(t).any(|u| self.are_allies(u.owner, player) && u.hp < u.max_hp());
                let tb_hurt = self
                    .tile_building(t)
                    .is_some_and(|tb| self.are_allies(tb.owner, player) && tb.hp < tb.kind.max_hp());
                if unit_hurt || tb_hurt { Ok(()) } else { Err(RuleError::NotDamaged) }
            }
            (Spell::Mend, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if !self.are_allies(b.owner, player) || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if b.hp >= self.building_max_hp(v) {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Mend, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if !self.are_allies(r.owner, player) || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if r.hp >= balance::ROAD_HP {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Bolt, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.units_at(t).any(|u| !self.are_allies(u.owner, player)) || self.robber_at(t).is_some();
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.units_at(t).any(|u| !self.are_allies(u.owner, player))
                    || self.robber_at(t).is_some()
                    || self.tile_building(t).is_some_and(|tb| !self.are_allies(tb.owner, player));
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if self.are_allies(b.owner, player) || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::Shatter, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if self.are_allies(r.owner, player) || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::SummonWolf | Spell::SummonGiant, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                if !self.can_stack_unit_on(player, None, t) {
                    return Err(RuleError::TileOccupied);
                }
                Ok(())
            }
            _ => Err(RuleError::SpellTarget),
        }
    }

    pub fn mage_spell_targets(&self, player: PlayerId, id: UnitId, spell: Spell) -> Vec<MageSpellTarget> {
        let Some(unit) = self.unit(id) else { return Vec::new() };
        let tile = self.board.tile(unit.tile);
        let mut out = Vec::new();
        for t in std::iter::once(unit.tile).chain(tile.neighbors.iter().copied()) {
            let mt = MageSpellTarget::Tile(t);
            if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                out.push(mt);
            }
        }
        if matches!(spell, Spell::Mend | Spell::Shatter) {
            for &v in &tile.vertices {
                let mt = MageSpellTarget::Building(v);
                if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                    out.push(mt);
                }
            }
            for &e in &tile.edges {
                let mt = MageSpellTarget::Road(e);
                if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                    out.push(mt);
                }
            }
        }
        out
    }

    pub(super) fn cast_mage_spell(
        &mut self,
        player: PlayerId,
        unit: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        self.can_cast_mage_spell(player, unit, spell, target)?;
        self.pay(player, &balance::mana(balance::spell_mana_cost(spell)));
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.action_ready = false;
        u.cast_this_turn = true;
        u.move_anchor = None;
        self.log(Event::MageSpellCast { player, unit, spell, target });
        self.award_unit_xp(unit, balance::XP_MAGE_SPELL);

        if let Some(dur) = spell.duration_rounds()
            && let MageSpellTarget::Tile(t) = target
        {
            while let Some(i) = self.enchantments.iter().position(|e| e.touches(t)) {
                self.lift(i);
            }
            let last_round = self.round + dur - 1;
            self.enchantments.push(Enchantment { tile: t, spell, caster: player, last_round });
            if spell == Spell::Ward {
                self.ward_strike(t, player);
            }
            return Ok(());
        }

        match (spell, target) {
            (Spell::Mend, MageSpellTarget::Tile(t)) => {
                let target_id = self
                    .units_at(t)
                    .find(|u| self.are_allies(u.owner, player) && u.hp < u.max_hp())
                    .map(|u| u.id);
                if let Some(target_id) = target_id {
                    let u = self.units.iter_mut().find(|u| u.id == target_id).expect("exists");
                    let cap = u.max_hp();
                    u.hp = (u.hp + balance::MEND_HEAL).min(cap);
                    let hp = u.hp;
                    let target_owner = u.owner;
                    self.log(Event::UnitHealed { player: target_owner, unit: target_id, tile: t, hp });
                } else if self
                    .tile_building(t)
                    .is_some_and(|tb| self.are_allies(tb.owner, player) && tb.hp < tb.kind.max_hp())
                    && let Some(tb) = self.tile_buildings[t.index()].as_mut()
                {
                    tb.hp = (tb.hp + balance::MEND_HEAL).min(tb.kind.max_hp());
                    let hp = tb.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::TileBuilding(t), hp });
                }
            }
            (Spell::Mend, MageSpellTarget::Building(v)) => {
                let max_hp = self.building_max_hp(v);
                if let Some(b) = self.buildings[v.index()].as_mut() {
                    b.hp = (b.hp + balance::MEND_HEAL).min(max_hp);
                    let hp = b.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Building(v), hp });
                }
            }
            (Spell::Mend, MageSpellTarget::Road(e)) => {
                if let Some(r) = self.roads[e.index()].as_mut() {
                    r.hp = (r.hp + balance::MEND_HEAL).min(balance::ROAD_HP);
                    let hp = r.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Road(e), hp });
                }
            }
            (Spell::Bolt, MageSpellTarget::Tile(t)) => {
                self.damage_tile_occupant(player, Some(unit), t, balance::BOLT_DAMAGE);
            }
            (Spell::Shatter, MageSpellTarget::Tile(t)) => {
                if self.units_at(t).any(|u| !self.are_allies(u.owner, player)) || self.robber_at(t).is_some() {
                    self.damage_tile_occupant(player, Some(unit), t, balance::SHATTER_DAMAGE);
                } else if self.tile_building(t).is_some_and(|tb| !self.are_allies(tb.owner, player)) {
                    self.damage_tile_building(player, Some(unit), t, balance::SHATTER_DAMAGE);
                }
            }
            (Spell::Shatter, MageSpellTarget::Building(v)) => {
                self.damage_building(player, Some(unit), v, balance::SHATTER_DAMAGE);
            }
            (Spell::Shatter, MageSpellTarget::Road(e)) => {
                self.damage_road(player, Some(unit), e, balance::SHATTER_DAMAGE);
            }
            (Spell::SummonWolf | Spell::SummonGiant, MageSpellTarget::Tile(t)) => {
                let kind = if spell == Spell::SummonWolf { UnitKind::Wolf } else { UnitKind::Giant };
                // Dismiss any existing summon belonging to this mage (max 1 per mage).
                self.dismiss_summons_of(unit);
                let id = UnitId(self.next_id());
                let mut summoned = Unit::new(id, player, kind, t);
                summoned.summoner = Some(unit);
                self.units.push(summoned);
                self.log(Event::Summoned { player, mage: unit, unit: id, kind, tile: t });
                if self.ward_hits_unit(player, id, t) {
                    self.arrived(player, id, t);
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn lift(&mut self, index: usize) {
        let e = self.enchantments.remove(index);
        self.log(Event::SpellFaded { tile: e.tile, spell: e.spell });
    }

    pub(super) fn expire_enchantments(&mut self) {
        let round = self.round;
        while let Some(i) = self.enchantments.iter().position(|e| e.last_round <= round) {
            self.lift(i);
        }
    }

    pub(super) fn ward_strike(&mut self, tile: TileId, caster: PlayerId) {
        let zone: Vec<TileId> = std::iter::once(tile).chain(self.board.tile(tile).neighbors.iter().copied()).collect();
        for t in zone {
            if let Some(rid) = self.robber_at(t).map(|r| r.id) {
                self.log(Event::WardStruck { caster, tile: t, victim: None, damage: balance::WARD_DAMAGE });
                self.damage_robber(caster, None, rid, balance::WARD_DAMAGE);
            }
            let victims: Vec<(UnitId, PlayerId)> =
                self.units_at(t).filter(|u| !self.are_allies(u.owner, caster)).map(|u| (u.id, u.owner)).collect();
            for (unit, owner) in victims {
                self.log(Event::WardStruck { caster, tile: t, victim: Some(owner), damage: balance::WARD_DAMAGE });
                self.damage_unit(Some(caster), None, unit, balance::WARD_DAMAGE);
            }
        }
    }

    pub(super) fn ward_hits_unit(&mut self, player: PlayerId, unit: UnitId, tile: TileId) -> bool {
        let ward = self.wards_over(tile).find(|e| !self.are_allies(e.caster, player)).map(|e| e.caster);
        let Some(caster) = ward else { return true };
        self.log(Event::WardStruck { caster, tile, victim: Some(player), damage: balance::WARD_DAMAGE });
        self.damage_unit(Some(caster), None, unit, balance::WARD_DAMAGE)
    }

    /// Dismiss a summoned unit (e.g. mana collapse or replacement).
    pub(super) fn dismiss_summon(&mut self, unit_id: UnitId) {
        if let Some(idx) = self.units.iter().position(|u| u.id == unit_id) {
            let old = self.units.remove(idx);
            self.clear_abandoned_capture(old.tile, old.owner);
            self.log(Event::SummonDismissed { player: old.owner, unit: old.id, tile: old.tile });
        }
    }

    /// Dismiss any active summons conjured by `mage_id` (called when a Mage dies).
    pub(super) fn dismiss_summons_of(&mut self, mage_id: UnitId) {
        let ids: Vec<UnitId> = self.units.iter().filter(|u| u.summoner == Some(mage_id)).map(|u| u.id).collect();
        for id in ids {
            self.dismiss_summon(id);
        }
    }
}
