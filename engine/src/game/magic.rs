//! Magic subsystem (Lane 3B owned): Castle mana generation, shared mana
//! expenditure for Global and Mage spells, Mage specializations, enchantments,
//! wards, and summon dismissal.

use crate::{
    balance,
    game::{Event, Game, MageBranch, MageSpellTarget, RuleError, Spell},
    types::{PlayerId, Resources, TileId, UnitId},
};

impl Game {
    /// Mana that `player`'s owned Castles will generate on their next turn.
    pub fn projected_castle_mana(&self, _player: PlayerId) -> u32 {
        0 // Implemented by Lane 3B
    }

    /// Turn-start Castle mana generation (called by `economy::harvest_turn`).
    pub(super) fn generate_castle_mana(&mut self, _player: PlayerId) {
        // Implemented by Lane 3B
    }

    /// Effective mana cost to cast `spell` (`0` if global spell and player holds a matching Scroll).
    pub fn spell_mana_cost(&self, player: PlayerId, spell: Spell) -> u32 {
        if spell.is_global() && self.players[player.index()].scrolls.contains(&spell) {
            0
        } else {
            balance::spell_mana_cost(spell)
        }
    }

    /// Cost bundle to cast `spell` (Mana only, or `ZERO` with a matching Scroll).
    pub fn spell_price(&self, player: PlayerId, spell: Spell) -> Resources {
        balance::mana(self.spell_mana_cost(player, spell))
    }

    pub fn is_luck_tile(&self, player: PlayerId, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() || self.board.tile(tile).barren {
            return false;
        }
        if self.tile_harvest_blocked(tile).is_some() {
            return false;
        }
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.owner == player))
    }

    pub fn has_spell_target(&self, _player: PlayerId, _spell: Spell) -> bool {
        false // Implemented by Lane 3B
    }

    pub fn can_cast(&self, _player: PlayerId, _spell: Spell, _tiles: &[TileId]) -> Result<(), RuleError> {
        Err(RuleError::SpellTarget) // Implemented by Lane 3B
    }

    pub(super) fn cast(&mut self, _player: PlayerId, _spell: Spell, _tiles: &[TileId]) -> Result<(), RuleError> {
        Err(RuleError::SpellTarget) // Implemented by Lane 3B
    }

    pub fn can_upgrade_mage(
        &self,
        _player: PlayerId,
        _id: UnitId,
        _branch: Option<MageBranch>,
    ) -> Result<(MageBranch, u8, u32), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3B
    }

    pub(super) fn upgrade_mage(
        &mut self,
        _player: PlayerId,
        _unit: UnitId,
        _branch: Option<MageBranch>,
    ) -> Result<(), RuleError> {
        Err(RuleError::InvalidTarget) // Implemented by Lane 3B
    }

    pub fn can_cast_mage_spell(
        &self,
        _player: PlayerId,
        _id: UnitId,
        _spell: Spell,
        _target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        Err(RuleError::SpellTarget) // Implemented by Lane 3B
    }

    pub fn mage_spell_targets(&self, _player: PlayerId, _id: UnitId, _spell: Spell) -> Vec<MageSpellTarget> {
        Vec::new() // Implemented by Lane 3B
    }

    pub(super) fn cast_mage_spell(
        &mut self,
        _player: PlayerId,
        _unit: UnitId,
        _spell: Spell,
        _target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        Err(RuleError::SpellTarget) // Implemented by Lane 3B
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
                self.damage_robber(caster, rid, balance::WARD_DAMAGE);
            }
            if let Some((unit, owner)) = self.unit_at(t).filter(|u| u.owner != caster).map(|u| (u.id, u.owner)) {
                self.log(Event::WardStruck { caster, tile: t, victim: Some(owner), damage: balance::WARD_DAMAGE });
                self.damage_unit(Some(caster), unit, balance::WARD_DAMAGE);
            }
        }
    }

    pub(super) fn ward_hits_unit(&mut self, player: PlayerId, unit: UnitId, tile: TileId) -> bool {
        let ward = self.wards_over(tile).find(|e| e.caster != player).map(|e| e.caster);
        let Some(caster) = ward else { return true };
        self.log(Event::WardStruck { caster, tile, victim: Some(player), damage: balance::WARD_DAMAGE });
        self.damage_unit(Some(caster), unit, balance::WARD_DAMAGE)
    }

    /// Dismiss a summoned unit (e.g. mana collapse or replacement).
    pub(super) fn dismiss_summon(&mut self, unit_id: UnitId) {
        if let Some(idx) = self.units.iter().position(|u| u.id == unit_id) {
            let old = self.units.remove(idx);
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
