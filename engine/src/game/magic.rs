//! Magic subsystem (Lane 3B owned): Castle mana generation, shared mana
//! expenditure for Global and Mage spells, Mage specializations, enchantments,
//! wards, and summon dismissal.

use crate::{
    balance,
    game::{
        BuildingKind, Enchantment, Event, Game, MageBranch, MageSpellTarget, RepairTarget, RuleError, Spell,
        TileBuildingKind, Unit, UnitKind,
    },
    types::{PlayerId, Resource, Resources, TileId, UnitId},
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

    /// Number of active Undead Rune-Vaults currently owned by `player`.
    pub fn active_rune_vault_count(&self, player: PlayerId) -> u32 {
        self.tile_buildings
            .iter()
            .flatten()
            .filter(|tb| tb.owner == player && tb.kind == TileBuildingKind::RuneVault && tb.inactive.is_none())
            .count() as u32
    }

    /// Maximum Mana `player` can accumulate passively (`BASE_MANA_CAPACITY + castles * per_castle`).
    /// Human Castles grant `+3`; Undead Bonekeeps grant `+4`.
    /// Exploration Mana Crystals and Soul Toll may exceed this cap.
    pub fn mana_capacity(&self, player: PlayerId) -> u32 {
        let per_castle = if self.is_undead(player) {
            balance::BONEKEEP_MANA_CAPACITY
        } else {
            balance::CASTLE_MANA_CAPACITY
        };
        balance::BASE_MANA_CAPACITY + self.castle_count(player) * per_castle
    }

    /// Unclamped per-turn Mana generation rate (`BASE_MANA_INCOME + active_arcanums * 1 + active_rune_vaults * 2`).
    pub fn mana_income_rate(&self, player: PlayerId) -> u32 {
        balance::BASE_MANA_INCOME
            + self.active_arcanum_count(player) * balance::ARCANUM_MANA_INCOME
            + self.active_rune_vault_count(player) * balance::RUNE_VAULT_MANA_INCOME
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
    /// corner buildings (legal target for Global `Luck` and own-tile `SeaMist`).
    pub fn is_luck_tile(&self, player: PlayerId, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() || !self.board.tile(tile).is_productive() {
            return false;
        }
        if self.tile_harvest_blocked(tile).is_some() {
            return false;
        }
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.owner == player))
    }

    /// A valid target for Undead Global `SeaMist`: either an unblocked productive tile
    /// touched by `player`'s settlement (pays 2x harvest) OR a productive non-structure
    /// tile touched by an enemy settlement (applies a 2-round Sea-Mist harvest block & curse).
    pub fn is_sea_mist_tile(&self, player: PlayerId, tile: TileId) -> bool {
        if self.is_luck_tile(player, tile) {
            return true;
        }
        if tile.index() >= self.board.tiles.len()
            || !self.board.tile(tile).is_productive()
            || self.structure_at(tile).is_some()
        {
            return false;
        }
        self.board
            .tile(tile)
            .vertices
            .iter()
            .any(|&v| self.building(v).is_some_and(|b| !self.are_allies(b.owner, player)))
    }

    pub fn has_spell_target(&self, player: PlayerId, spell: Spell) -> bool {
        if !spell.is_global() || self.require_turn(player).is_err() {
            return false;
        }
        let has_scroll = self.players[player.index()].scrolls.contains(&spell);
        if !has_scroll && spell.faction() != self.faction_of(player) {
            return false;
        }
        if !has_scroll && self.require_funds(player, &balance::mana(balance::spell_mana_cost(spell))).is_err() {
            return false;
        }
        match spell {
            Spell::Windfall | Spell::TideReap => self.buildings.iter().flatten().any(|b| b.owner == player),
            Spell::Luck => self.board.tile_ids().any(|t| self.is_luck_tile(player, t)),
            Spell::SeaMist => self.board.tile_ids().any(|t| self.is_sea_mist_tile(player, t)),
            Spell::Lure => {
                self.robbers.iter().any(|r| r.kind.affected_by_lure_and_press_gang())
                    && self.board.tile_ids().any(|t| !self.occupied(t))
            }
            Spell::PressGang => self.robbers.iter().any(|r| r.kind.affected_by_lure_and_press_gang()),
            _ => false,
        }
    }

    pub fn can_cast(&self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !spell.is_global() {
            return Err(RuleError::SpellNotKnown);
        }
        let has_scroll = self.players[player.index()].scrolls.contains(&spell);
        if !has_scroll && spell.faction() != self.faction_of(player) {
            return Err(RuleError::WrongFaction);
        }
        if tiles.len() != spell.targets() || tiles.iter().any(|t| t.index() >= self.board.tiles.len()) {
            return Err(RuleError::InvalidTarget);
        }
        match spell {
            Spell::Windfall | Spell::TideReap => {
                if !self.buildings.iter().flatten().any(|b| b.owner == player) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Luck => {
                if !self.is_luck_tile(player, tiles[0]) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::SeaMist => {
                if !self.is_sea_mist_tile(player, tiles[0]) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Lure => {
                let r = self.robber_at(tiles[0]).ok_or(RuleError::NoSuchRobber)?;
                if !r.kind.affected_by_lure_and_press_gang() {
                    return Err(RuleError::SpellTarget);
                }
                if self.occupied(tiles[1]) {
                    return Err(RuleError::TileOccupied);
                }
            }
            Spell::PressGang => {
                let r = self.robber_at(tiles[0]).ok_or(RuleError::NoSuchRobber)?;
                if !r.kind.affected_by_lure_and_press_gang() {
                    return Err(RuleError::SpellTarget);
                }
            }
            _ => return Err(RuleError::SpellNotKnown),
        }
        if has_scroll {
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
            Spell::Windfall | Spell::TideReap => {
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
                let mods = self.seasonal_modifiers();
                for r in Resource::TRADEABLE {
                    if mods.production_pct_for(r) == 0 {
                        continue;
                    }
                    let idxs: Vec<usize> = per_tile
                        .iter()
                        .enumerate()
                        .filter(|(_, (t, amt))| *amt > 0 && self.board.tile(*t).resource == r)
                        .map(|(i, _)| i)
                        .collect();
                    if idxs.is_empty() {
                        continue;
                    }
                    let weights: Vec<u32> = idxs.iter().map(|&i| per_tile[i].1).collect();
                    let raw_total: u32 = weights.iter().copied().sum();
                    let adj_total = mods.apply_production(r, raw_total);
                    let allocated = super::economy::allocate_seasonal_total(&weights, adj_total);
                    for (slot, &i) in idxs.iter().enumerate() {
                        per_tile[i].1 = allocated[slot];
                    }
                }
                for (tile, amount) in per_tile {
                    if amount == 0 {
                        continue;
                    }
                    let resource = self.board.tile(tile).resource;
                    *gained.get_mut(resource) += amount;
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
                if spell == Spell::TideReap && gained.food >= balance::TIDE_REAP_FOOD_PER_MANA {
                    let bonus_mana = gained.food / balance::TIDE_REAP_FOOD_PER_MANA;
                    gained.mana += bonus_mana;
                    self.players[player.index()].resources.mana += bonus_mana;
                }
                self.log(Event::WindfallPaid { player, gained });
            }
            Spell::Luck => {
                let tile = tiles[0];
                let resource = self.board.tile(tile).resource;
                let mut raw = 0u32;
                for &v in &self.board.tile(tile).vertices {
                    if let Some(b) = self.building(v)
                        && b.owner == player
                    {
                        raw += self.tile_yield_for(player, tile, b.kind) * balance::LUCK_MULTIPLIER;
                    }
                }
                let amount = self.seasonal_modifiers().apply_production(resource, raw);
                if amount > 0 {
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
            }
            Spell::SeaMist => {
                let tile = tiles[0];
                if self.is_luck_tile(player, tile) {
                    let resource = self.board.tile(tile).resource;
                    let mut raw = 0u32;
                    for &v in &self.board.tile(tile).vertices {
                        if let Some(b) = self.building(v)
                            && b.owner == player
                        {
                            raw += self.tile_yield_for(player, tile, b.kind) * balance::LUCK_MULTIPLIER;
                        }
                    }
                    let amount = self.seasonal_modifiers().apply_production(resource, raw);
                    if amount > 0 {
                        *self.players[player.index()].resources.get_mut(resource) += amount;
                        self.log(Event::Produced { player, tile, resource, amount });
                    }
                } else {
                    while let Some(i) = self.enchantments.iter().position(|e| e.touches(tile)) {
                        self.lift(i);
                    }
                    let last_round = self.round + balance::FROST_ROUNDS - 1;
                    self.enchantments.push(Enchantment {
                        tile,
                        spell: Spell::SeaMist,
                        caster: player,
                        last_round,
                    });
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
            Spell::PressGang => {
                let tile = tiles[0];
                if let Some(i) = self.robbers.iter().position(|r| r.tile == tile) {
                    let robber = self.robbers.remove(i);
                    match robber.kind {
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
                    self.log(Event::RobberKilled {
                        by: player,
                        robber: robber.id,
                        tile,
                        bounty: Resources::ZERO,
                    });
                    let id = UnitId(self.next_id());
                    let unit = Unit::new(id, player, UnitKind::Skeleton, tile);
                    self.units.push(unit);
                    self.log(Event::Summoned { player, mage: id, unit: id, kind: UnitKind::Skeleton, tile });
                    if self.ward_hits_unit(player, id, tile) {
                        self.arrived(player, id, tile);
                    }
                }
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
        if !unit.kind.is_caster() {
            return Err(RuleError::InvalidTarget);
        }
        match unit.level {
            1 => {
                let b = branch.ok_or(RuleError::InvalidTarget)?;
                if b.faction() != unit.kind.faction() {
                    return Err(RuleError::WrongFaction);
                }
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
        if unit.is_webbed() {
            return Err(RuleError::UnitWebbed);
        }
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        if !unit.kind.is_caster() {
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
            (Spell::HexWard | Spell::GraveHex | Spell::Ward | Spell::FogShroud, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            (Spell::Mend | Spell::KnitBone, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                let unit_hurt = self.units_at(t).any(|u| self.are_allies(u.owner, player) && u.hp < u.max_hp());
                let tb_hurt = self
                    .tile_building(t)
                    .is_some_and(|tb| self.are_allies(tb.owner, player) && tb.hp < tb.kind.max_hp());
                if unit_hurt || tb_hurt { Ok(()) } else { Err(RuleError::NotDamaged) }
            }
            (Spell::Mend | Spell::KnitBone, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if !self.are_allies(b.owner, player) || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if b.hp >= self.building_max_hp(v) {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Mend | Spell::KnitBone, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if !self.are_allies(r.owner, player) || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if r.hp >= balance::ROAD_HP {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Bolt | Spell::Siphon, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.units_at(t).any(|u| !u.is_webbed() && !self.are_allies(u.owner, player))
                    || self.robber_at(t).is_some()
                    || (self.spider_web_at(t).is_some() && self.units_at(t).next().is_none());
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.units_at(t).any(|u| !u.is_webbed() && !self.are_allies(u.owner, player))
                    || self.robber_at(t).is_some()
                    || self.tile_building(t).is_some_and(|tb| !self.are_allies(tb.owner, player))
                    || (self.spider_web_at(t).is_some() && self.units_at(t).next().is_none());
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if self.are_allies(b.owner, player) || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if self.are_allies(r.owner, player) || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::RaiseDead, MageSpellTarget::Tile(t)) => {
                if t != unit.tile {
                    return Err(RuleError::SpellTarget);
                }
                let on_tile = self
                    .units_at(t)
                    .filter(|u| u.owner == player && u.kind == UnitKind::Skeleton)
                    .count() as u32;
                if on_tile >= self.necro_retinue_max() || !self.can_stack_unit_on(player, None, t) {
                    return Err(RuleError::TileOccupied);
                }
                Ok(())
            }
            (
                Spell::SummonWolf
                | Spell::SummonGiant
                | Spell::RaiseSeaColossus,
                MageSpellTarget::Tile(t),
            ) => {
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
        if matches!(spell, Spell::Mend | Spell::Shatter | Spell::KnitBone | Spell::RuinTide) {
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
            if spell.is_ward() {
                self.ward_strike(t, player, spell.is_area_ward());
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
            (Spell::KnitBone, MageSpellTarget::Tile(t)) => {
                let wounded_ids: Vec<UnitId> = self
                    .units_at(t)
                    .filter(|u| self.are_allies(u.owner, player) && u.hp < u.max_hp())
                    .map(|u| u.id)
                    .collect();
                if !wounded_ids.is_empty() {
                    for target_id in wounded_ids {
                        if let Some(u) = self.units.iter_mut().find(|u| u.id == target_id) {
                            let cap = u.max_hp();
                            u.hp = (u.hp + balance::KNIT_BONE_STACK_HEAL).min(cap);
                            let hp = u.hp;
                            let target_owner = u.owner;
                            self.log(Event::UnitHealed { player: target_owner, unit: target_id, tile: t, hp });
                        }
                    }
                } else if self
                    .tile_building(t)
                    .is_some_and(|tb| self.are_allies(tb.owner, player) && tb.hp < tb.kind.max_hp())
                    && let Some(tb) = self.tile_buildings[t.index()].as_mut()
                {
                    tb.hp = (tb.hp + balance::KNIT_BONE_STRUCT_HEAL).min(tb.kind.max_hp());
                    let hp = tb.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::TileBuilding(t), hp });
                }
            }
            (Spell::Mend | Spell::KnitBone, MageSpellTarget::Building(v)) => {
                let heal = if spell == Spell::KnitBone { balance::KNIT_BONE_STRUCT_HEAL } else { balance::MEND_HEAL };
                let max_hp = self.building_max_hp(v);
                if let Some(b) = self.buildings[v.index()].as_mut() {
                    b.hp = (b.hp + heal).min(max_hp);
                    let hp = b.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Building(v), hp });
                }
            }
            (Spell::Mend | Spell::KnitBone, MageSpellTarget::Road(e)) => {
                let heal = if spell == Spell::KnitBone { balance::KNIT_BONE_STRUCT_HEAL } else { balance::MEND_HEAL };
                if let Some(r) = self.roads[e.index()].as_mut() {
                    r.hp = (r.hp + heal).min(balance::ROAD_HP);
                    let hp = r.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Road(e), hp });
                }
            }
            (Spell::Bolt, MageSpellTarget::Tile(t)) => {
                self.damage_tile_occupant(player, Some(unit), t, balance::BOLT_DAMAGE);
            }
            (Spell::Siphon, MageSpellTarget::Tile(t)) => {
                let enemy_unit = self
                    .units_at(t)
                    .find(|u| !u.is_webbed() && !self.are_allies(u.owner, player))
                    .map(|u| u.id);
                let killed = if let Some(uid) = enemy_unit {
                    !self.damage_unit(Some(player), Some(unit), uid, balance::SIPHON_DAMAGE)
                } else if let Some(rid) = self.robber_at(t).map(|r| r.id) {
                    self.damage_robber(player, Some(unit), rid, balance::SIPHON_DAMAGE);
                    self.robber(rid).is_none()
                } else if self.spider_web_at(t).is_some() && self.units_at(t).next().is_none() {
                    self.damage_spider_web(player, t, balance::SIPHON_DAMAGE);
                    false
                } else {
                    false
                };
                if killed {
                    self.harvest_soul_toll(player, Some(unit), t, balance::SIPHON_KILL_MANA);
                }
            }
            (Spell::Shatter, MageSpellTarget::Tile(t)) => {
                if self.units_at(t).any(|u| !u.is_webbed() && !self.are_allies(u.owner, player))
                    || self.robber_at(t).is_some()
                {
                    self.damage_tile_occupant(player, Some(unit), t, balance::SHATTER_DAMAGE);
                } else if self.tile_building(t).is_some_and(|tb| !self.are_allies(tb.owner, player)) {
                    self.damage_tile_building(player, Some(unit), t, balance::SHATTER_DAMAGE);
                } else if self.spider_web_at(t).is_some() && self.units_at(t).next().is_none() {
                    self.damage_spider_web(player, t, balance::SHATTER_DAMAGE);
                }
            }
            (Spell::RuinTide, MageSpellTarget::Tile(t)) => {
                let enemy_units: Vec<UnitId> = self
                    .units_at(t)
                    .filter(|u| !u.is_webbed() && !self.are_allies(u.owner, player))
                    .map(|u| u.id)
                    .collect();
                let robber = self.robber_at(t).map(|r| r.id);
                if !enemy_units.is_empty() || robber.is_some() {
                    for uid in enemy_units {
                        self.damage_unit(Some(player), Some(unit), uid, balance::RUIN_TIDE_UNIT_DAMAGE);
                    }
                    if let Some(rid) = robber {
                        self.damage_robber(player, Some(unit), rid, balance::RUIN_TIDE_UNIT_DAMAGE);
                    }
                } else if self.tile_building(t).is_some_and(|tb| !self.are_allies(tb.owner, player)) {
                    self.damage_tile_building(player, Some(unit), t, balance::RUIN_TIDE_STRUCT_DAMAGE);
                } else if self.spider_web_at(t).is_some() && self.units_at(t).next().is_none() {
                    self.damage_spider_web(player, t, balance::RUIN_TIDE_UNIT_DAMAGE);
                }
            }
            (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Building(v)) => {
                let dmg = if spell == Spell::RuinTide {
                    balance::RUIN_TIDE_STRUCT_DAMAGE
                } else {
                    balance::SHATTER_DAMAGE
                };
                self.damage_building(player, Some(unit), v, dmg);
            }
            (Spell::Shatter | Spell::RuinTide, MageSpellTarget::Road(e)) => {
                let dmg = if spell == Spell::RuinTide {
                    balance::RUIN_TIDE_STRUCT_DAMAGE
                } else {
                    balance::SHATTER_DAMAGE
                };
                self.damage_road(player, Some(unit), e, dmg);
            }
            (Spell::RaiseDead, MageSpellTarget::Tile(t)) => {
                let max_carry = self.necro_retinue_max();
                let on_tile = self
                    .units_at(t)
                    .filter(|u| u.owner == player && u.kind == UnitKind::Skeleton)
                    .count() as u32;
                let count = balance::RAISE_DEAD_COUNT.min(max_carry.saturating_sub(on_tile));
                let source = crate::contracts::RecruitSource::Necromancer(unit);
                for _ in 0..count {
                    if !self.can_stack_unit_on(player, None, t) {
                        break;
                    }
                    let id = UnitId(self.next_id());
                    let mut skel = Unit::new(id, player, UnitKind::Skeleton, t);
                    skel.recruit_origin = Some(crate::contracts::RecruitOrigin::Necromancer(unit));
                    skel.action_ready = true;
                    self.units.push(skel);
                    self.log(Event::UnitSpawned { unit: id, owner: player, kind: UnitKind::Skeleton, source, tile: t });
                    if self.ward_hits_unit(player, id, t) {
                        self.arrived(player, id, t);
                    }
                }
            }
            (
                Spell::SummonWolf
                | Spell::SummonGiant
                | Spell::RaiseSeaColossus,
                MageSpellTarget::Tile(t),
            ) => {
                let kind = match spell {
                    Spell::SummonWolf => UnitKind::Wolf,
                    Spell::SummonGiant => UnitKind::Giant,
                    Spell::RaiseSeaColossus => UnitKind::SeaColossus,
                    _ => unreachable!(),
                };
                // Dismiss any existing summon belonging to this caster (max 1 per caster).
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

    /// Turn-start tick for Undead `SeaMist` enemy-tile curse: deals `MIRE_CURSE_DAMAGE` to any
    /// non-ally living unit starting its turn on a Sea-Mist cursed tile.
    pub(super) fn apply_mire_curse_tick(&mut self, player: PlayerId) {
        let victims: Vec<(UnitId, PlayerId, TileId)> = self
            .units
            .iter()
            .filter(|u| u.owner == player && !u.is_webbed() && !u.kind.is_undead())
            .filter_map(|u| {
                let e = self.enchantment_at(u.tile)?;
                if e.spell == Spell::SeaMist && !self.are_allies(e.caster, player) {
                    Some((u.id, e.caster, u.tile))
                } else {
                    None
                }
            })
            .collect();
        for (uid, caster, tile) in victims {
            self.log(Event::MireCurseStruck {
                caster,
                tile,
                victim: player,
                damage: balance::MIRE_CURSE_DAMAGE,
            });
            self.damage_unit(Some(caster), None, uid, balance::MIRE_CURSE_DAMAGE);
        }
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

    pub(super) fn ward_strike(&mut self, tile: TileId, caster: PlayerId, area: bool) {
        let zone: Vec<TileId> = if area {
            std::iter::once(tile).chain(self.board.tile(tile).neighbors.iter().copied()).collect()
        } else {
            vec![tile]
        };
        for t in zone {
            if let Some(rid) = self.robber_at(t).map(|r| r.id) {
                self.log(Event::WardStruck { caster, tile: t, victim: None, damage: balance::WARD_DAMAGE });
                self.damage_robber(caster, None, rid, balance::WARD_DAMAGE);
            }
            let victims: Vec<(UnitId, PlayerId)> = self
                .units_at(t)
                .filter(|u| !u.is_webbed() && !self.are_allies(u.owner, caster))
                .map(|u| (u.id, u.owner))
                .collect();
            for (unit, owner) in victims {
                self.log(Event::WardStruck { caster, tile: t, victim: Some(owner), damage: balance::WARD_DAMAGE });
                self.damage_unit(Some(caster), None, unit, balance::WARD_DAMAGE);
            }
        }
    }

    pub(super) fn ward_hits_unit(&mut self, player: PlayerId, unit: UnitId, tile: TileId) -> bool {
        if self.unit(unit).is_some_and(Unit::is_webbed) {
            return true;
        }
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
