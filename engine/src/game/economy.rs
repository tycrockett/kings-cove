//! Economy subsystem (Lane 2A owned): distributed harvesting, upkeep, deficit
//! resolution, and authoritative economic projections.

use crate::{
    balance,
    contracts::EconomyProjection,
    game::{BuildingKind, Event, Game, HarvestBlock, Structure, StructureKind},
    rng::Rng,
    types::{PlayerId, Resource, TileId, VertexId},
};

impl Game {
    pub(super) fn tile_harvest_blocked(&self, tile: TileId) -> Option<HarvestBlock> {
        if self.robber_at(tile).is_some() {
            Some(HarvestBlock::Robber)
        } else if let Some(u) = self.unit_at(tile).filter(|u| u.blockade.is_some()) {
            Some(HarvestBlock::Blockade(u.owner))
        } else if let Some(e) = self.enchantment_at(tile).filter(|e| e.spell.stops()) {
            Some(HarvestBlock::Spell(e.spell))
        } else {
            None
        }
    }

    /// Resources harvested from `tile` by a building of `kind` (accounting for
    /// Rich tile — Towns & Castles only — and Bounty multipliers).
    pub fn tile_yield(&self, tile: TileId, kind: BuildingKind) -> u32 {
        let rich = if kind != BuildingKind::Outpost && self.board.tile(tile).rich {
            balance::RICH_TILE_MULTIPLIER
        } else {
            1
        };
        let bounty = if self.enchantment_at(tile).is_some_and(|e| e.spell.doubles()) {
            balance::BOUNTY_MULTIPLIER
        } else {
            1
        };
        kind.yield_per_tile() * rich * bounty
    }

    /// Resources harvested from `tile` by `player`'s building of `kind`,
    /// including any production-ring bonus owned by `player`.
    pub fn tile_yield_for(&self, _player: PlayerId, tile: TileId, kind: BuildingKind) -> u32 {
        self.tile_yield(tile, kind)
    }

    /// Turn-start harvesting & resource income (pre-flight legacy baseline;
    /// replaced by Lane 2A).
    pub(super) fn harvest_turn(&mut self, player: PlayerId, rng: &mut Rng) {
        if self.round < 2 {
            return;
        }
        let mut produced: Vec<(TileId, u32)> = Vec::new();
        let mut blocked_tiles: Vec<(TileId, HarvestBlock)> = Vec::new();
        let my_buildings: Vec<(VertexId, BuildingKind)> = self
            .buildings
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.filter(|b| b.owner == player).map(|b| (VertexId(i as u16), b.kind)))
            .collect();
        for (v, kind) in my_buildings {
            let adj: Vec<TileId> =
                self.board.vertex(v).tiles.iter().copied().filter(|&t| !self.board.tile(t).barren).collect();
            let Some(tile) = rng.pick(&adj) else { continue };
            if let Some(block) = self.tile_harvest_blocked(tile) {
                if !blocked_tiles.iter().any(|(t, _)| *t == tile) {
                    blocked_tiles.push((tile, block));
                }
                continue;
            }
            let amount = self.tile_yield_for(player, tile, kind);
            if let Some(entry) = produced.iter_mut().find(|(t, _)| *t == tile) {
                entry.1 += amount;
            } else {
                produced.push((tile, amount));
            }
        }
        for (tile, block) in blocked_tiles {
            match block {
                HarvestBlock::Robber => self.log(Event::ProductionBlocked { tile }),
                HarvestBlock::Blockade(owner) => self.log(Event::ProductionBlockaded { player: owner, tile }),
                HarvestBlock::Spell(spell) => self.log(Event::ProductionStopped { tile, spell }),
            }
        }
        for (tile, amount) in produced {
            let resource = self.board.tile(tile).resource;
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::Produced { player, tile, resource, amount });
        }

        // Legacy ring income (removed by Lane 2A).
        for tile in self.ringed_tiles(player) {
            if self.board.tile(tile).barren || !self.city_on(tile) || self.tile_harvest_blocked(tile).is_some() {
                continue;
            }
            let resource = self.board.tile(tile).resource;
            let amount = balance::RING_INCOME;
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::RingPaid { player, tile, resource, amount });
        }

        // Held mines and lumber mills.
        let held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .collect();
        for Structure { kind, tile } in held {
            let (resource, amount) = match kind {
                StructureKind::Shrine => continue,
                StructureKind::Mine => {
                    (rng.pick(&[Resource::Iron, Resource::Stone]).expect("two ores"), balance::MINE_YIELD)
                }
                StructureKind::LumberMill => (Resource::Wood, balance::MILL_YIELD),
            };
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::StructurePaid { player, tile, kind, resource, amount });
        }
    }

    /// Turn-start recurring upkeep & deficit resolution (stub; implemented by Lane 2A).
    pub(super) fn resolve_upkeep(&mut self, _player: PlayerId) {}

    /// Authoritative economic projection for `player`'s next turn (stub; implemented by Lane 2A).
    pub fn economy_projection(&self, player: PlayerId) -> EconomyProjection {
        let stockpile = self.player(player).map(|p| p.resources).unwrap_or_default();
        EconomyProjection { stockpile, projected_stockpile: stockpile, ..Default::default() }
    }
}
