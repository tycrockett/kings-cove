//! Economy subsystem (Lane 2A owned): distributed harvesting, upkeep, deficit
//! resolution, and authoritative economic projections.

use crate::{
    balance,
    contracts::{
        BuildingUpkeepEntry, EconomyProjection, InactiveReason, ProductionBreakdown, ResourceDelta,
        StructureIncomeProjection, TileHarvestProjection, UnitDeficit, UnitUpkeepEntry, UpkeepBreakdown,
    },
    game::{BuildingKind, Event, Game, HarvestBlock, Structure, StructureKind, UnitKind},
    rng::Rng,
    types::{PlayerId, Resource, Resources, TileId, UnitId, VertexId},
};

/// Resource-specific upkeep deficit and HP damage for mortal units.
fn mortal_deficit_for(resource: Resource) -> (UnitDeficit, u32) {
    match resource {
        Resource::Food => (UnitDeficit::Starving, balance::STARVATION_DAMAGE),
        Resource::Wood => (UnitDeficit::Disrepair, balance::DISREPAIR_DAMAGE),
        Resource::Iron => (UnitDeficit::EquipmentDegraded, 0),
        Resource::Stone => (UnitDeficit::Disrepair, 0),
        Resource::Mana => (UnitDeficit::ManaCollapse, 0),
    }
}

/// Mana collapse damage applied when a summoned unit's upkeep is unpaid.
fn summon_collapse_damage(kind: UnitKind) -> u32 {
    match kind {
        UnitKind::Wolf => balance::WOLF_MANA_COLLAPSE_DAMAGE,
        UnitKind::Giant => balance::GIANT_MANA_COLLAPSE_DAMAGE,
        _ => 0,
    }
}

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
    /// Rich tile — Towns & Castles only — and Bounty multipliers, without
    /// player-specific ring bonuses).
    pub fn tile_yield(&self, tile: TileId, kind: BuildingKind) -> u32 {
        let base = kind.yield_per_tile();
        let rich_base = if self.board.tile(tile).rich && kind != BuildingKind::Outpost {
            base * balance::RICH_TILE_MULTIPLIER
        } else {
            base
        };
        let bounty_mult = if self.enchantment_at(tile).is_some_and(|e| e.spell.doubles()) {
            balance::BOUNTY_MULTIPLIER
        } else {
            1
        };
        rich_base * bounty_mult
    }

    /// Resources harvested from `tile` by `player`'s building of `kind`,
    /// applying the exact deterministic formula:
    /// `(rich_base + ring_bonus) * bounty_mult`.
    pub fn tile_yield_for(&self, player: PlayerId, tile: TileId, kind: BuildingKind) -> u32 {
        let base = kind.yield_per_tile();
        let rich_base = if self.board.tile(tile).rich && kind != BuildingKind::Outpost {
            base * balance::RICH_TILE_MULTIPLIER
        } else {
            base
        };
        let ring_bonus = if self.ring_owner(tile) == Some(player) {
            balance::RING_PRODUCTION_BONUS
        } else {
            0
        };
        let bounty_mult = if self.enchantment_at(tile).is_some_and(|e| e.spell.doubles()) {
            balance::BOUNTY_MULTIPLIER
        } else {
            1
        };
        (rich_base + ring_bonus) * bounty_mult
    }

    /// Turn-start distributed harvesting & held-structure income (runs starting Round 1).
    pub(super) fn harvest_turn(&mut self, player: PlayerId, rng: &mut Rng) {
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
            for tile in adj {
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
        }

        blocked_tiles.sort_by_key(|(t, _)| *t);
        for (tile, block) in blocked_tiles {
            match block {
                HarvestBlock::Robber => self.log(Event::ProductionBlocked { tile }),
                HarvestBlock::Blockade(owner) => self.log(Event::ProductionBlockaded { player: owner, tile }),
                HarvestBlock::Spell(spell) => self.log(Event::ProductionStopped { tile, spell }),
            }
        }

        produced.sort_by_key(|(t, _)| *t);
        for (tile, amount) in produced {
            if amount == 0 {
                continue;
            }
            let resource = self.board.tile(tile).resource;
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::Produced { player, tile, resource, amount });
        }

        // Castle mana generation (Phase 3B hook).
        self.generate_castle_mana(player);

        // Held neutral structures (Mines and Lumber Mills), sorted deterministically by TileId.
        let mut held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .collect();
        held.sort_by_key(|s| s.tile);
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

    /// Turn-start recurring upkeep & deterministic deficit resolution:
    /// 1. Influence-supported Special Buildings (`TileId` ascending)
    /// 2. Mortal Units (`UnitId` ascending)
    /// 3. Summoned Units (`UnitId` ascending)
    pub(super) fn resolve_upkeep(&mut self, player: PlayerId) {
        let mut upkeep_paid = Resources::ZERO;

        // Step 1 — Special Buildings (sorted by TileId ascending).
        for idx in 0..self.tile_buildings.len() {
            let Some(tb) = self.tile_buildings[idx] else { continue };
            if tb.owner != player || tb.inactive == Some(InactiveReason::NoInfluence) {
                continue;
            }
            let tile = TileId(idx as u16);
            let cost = balance::tile_building_upkeep(tb.kind);
            if cost.is_empty() || self.players[player.index()].resources.covers(&cost) {
                if !cost.is_empty() {
                    self.players[player.index()].resources.remove(&cost);
                    upkeep_paid.add(&cost);
                }
                if tb.inactive == Some(InactiveReason::Unfunded) {
                    if let Some(slot) = self.tile_buildings[idx].as_mut() {
                        slot.inactive = None;
                    }
                    self.log(Event::TileBuildingStatusChanged { tile, owner: player, kind: tb.kind, inactive: None });
                }
            } else if tb.inactive != Some(InactiveReason::Unfunded) {
                if let Some(slot) = self.tile_buildings[idx].as_mut() {
                    slot.inactive = Some(InactiveReason::Unfunded);
                }
                self.log(Event::TileBuildingStatusChanged {
                    tile,
                    owner: player,
                    kind: tb.kind,
                    inactive: Some(InactiveReason::Unfunded),
                });
            }
        }

        // Step 2 — Mortal Units (sorted by UnitId ascending).
        let mut mortal_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == player && !u.kind.is_summon())
            .map(|u| u.id)
            .collect();
        mortal_ids.sort();
        for unit_id in mortal_ids {
            let Some(kind) = self.unit(unit_id).map(|u| u.kind) else { continue };
            let cost = balance::unit_upkeep(kind);
            let mut died = false;
            for r in Resource::ALL {
                let need = cost.get(r);
                if need == 0 {
                    continue;
                }
                if self.players[player.index()].resources.get(r) >= need {
                    *self.players[player.index()].resources.get_mut(r) -= need;
                    *upkeep_paid.get_mut(r) += need;
                } else {
                    let (deficit, damage) = mortal_deficit_for(r);
                    if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                        if deficit == UnitDeficit::EquipmentDegraded {
                            u.equipment_degraded = true;
                        }
                        if damage > 0 {
                            u.hp = u.hp.saturating_sub(damage);
                            if u.hp == 0 {
                                died = true;
                            }
                        }
                    }
                    self.log(Event::UnitUpkeepDeficit { unit: unit_id, owner: player, deficit, damage });
                }
            }
            if died {
                self.fall(unit_id);
            }
        }

        // Step 3 — Summoned Units (sorted by UnitId ascending; Mana upkeep wired in Phase 3B).
        let mut summon_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.kind.is_summon())
            .map(|u| u.id)
            .collect();
        summon_ids.sort();
        for unit_id in summon_ids {
            let Some(kind) = self.unit(unit_id).map(|u| u.kind) else { continue };
            let cost = balance::unit_upkeep(kind);
            if cost.is_empty() {
                continue;
            }
            if self.players[player.index()].resources.covers(&cost) {
                self.players[player.index()].resources.remove(&cost);
                upkeep_paid.add(&cost);
            } else {
                let damage = summon_collapse_damage(kind);
                let mut died = false;
                if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id)
                    && damage > 0
                {
                    u.hp = u.hp.saturating_sub(damage);
                    if u.hp == 0 {
                        died = true;
                    }
                }
                self.log(Event::UnitUpkeepDeficit {
                    unit: unit_id,
                    owner: player,
                    deficit: UnitDeficit::ManaCollapse,
                    damage,
                });
                if died {
                    self.dismiss_summon(unit_id);
                }
            }
        }

        if !upkeep_paid.is_empty() {
            self.log(Event::UpkeepPaid { player, resources: upkeep_paid });
        }
    }

    /// Authoritative economic projection for `player`'s next turn.
    pub fn economy_projection(&self, player: PlayerId) -> EconomyProjection {
        let Some(p) = self.player(player) else {
            return EconomyProjection::default();
        };
        let stockpile = p.resources;

        // 1. Production breakdown (tiles + held neutral structures).
        let mut tile_amounts: Vec<(TileId, u32)> = Vec::new();
        for (i, b) in self.buildings.iter().enumerate() {
            let Some(b) = b else { continue };
            if b.owner != player {
                continue;
            }
            let v = VertexId(i as u16);
            for &tile in &self.board.vertex(v).tiles {
                if self.board.tile(tile).barren {
                    continue;
                }
                let blocked = self.tile_harvest_blocked(tile).is_some();
                let add = if blocked { 0 } else { self.tile_yield_for(player, tile, b.kind) };
                if let Some(entry) = tile_amounts.iter_mut().find(|(t, _)| *t == tile) {
                    entry.1 += add;
                } else {
                    tile_amounts.push((tile, add));
                }
            }
        }
        tile_amounts.sort_by_key(|(t, _)| *t);

        let mut production = ProductionBreakdown::default();
        for (tile, amount) in tile_amounts {
            let tile_info = self.board.tile(tile);
            let blocked = self.tile_harvest_blocked(tile).is_some();
            let rich = tile_info.rich;
            let ringed = self.ring_owner(tile) == Some(player);
            let bounty = self.enchantment_at(tile).is_some_and(|e| e.spell.doubles());
            if !blocked && amount > 0 {
                *production.total.get_mut(tile_info.resource) += amount;
            }
            production.tiles.push(TileHarvestProjection {
                tile,
                resource: tile_info.resource,
                amount,
                rich,
                ringed,
                bounty,
                blocked,
            });
        }

        let mut held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .collect();
        held.sort_by_key(|s| s.tile);
        for Structure { kind, tile } in held {
            match kind {
                StructureKind::Shrine => {}
                StructureKind::Mine => {
                    production.structures.push(StructureIncomeProjection {
                        tile,
                        kind,
                        resource: None,
                        amount: balance::MINE_YIELD,
                    });
                }
                StructureKind::LumberMill => {
                    *production.total.get_mut(Resource::Wood) += balance::MILL_YIELD;
                    production.structures.push(StructureIncomeProjection {
                        tile,
                        kind,
                        resource: Some(Resource::Wood),
                        amount: balance::MILL_YIELD,
                    });
                }
            }
        }

        // Castle mana income (Phase 3B hook).
        let castle_mana = self.projected_castle_mana(player);
        production.castle_mana = castle_mana;
        production.total.mana += castle_mana;

        // 2. Recurring trades expected at End-of-Round (Phase 3C hook).
        let recurring_trades = self.project_recurring_trades(player);

        // 3. Simulate exact Step 1 -> Step 2 -> Step 3 upkeep against `stockpile + expected_trades + production.total`.
        let mut sim_stock = stockpile;
        for rt in &recurring_trades {
            if rt.expected_to_settle {
                for r in Resource::TRADEABLE {
                    let cur = sim_stock.get(r) as i32 + rt.delta.get(r);
                    *sim_stock.get_mut(r) = cur.max(0) as u32;
                }
            }
        }
        sim_stock.add(&production.total);
        let mut upkeep = UpkeepBreakdown::default();
        let mut projected_inactive_buildings: Vec<TileId> = Vec::new();
        let mut projected_unit_deficits: Vec<(UnitId, Vec<UnitDeficit>)> = Vec::new();

        // Step 1 — Special Buildings (`TileId` ascending).
        for (idx, slot) in self.tile_buildings.iter().enumerate() {
            let Some(tb) = slot else { continue };
            if tb.owner != player {
                continue;
            }
            let tile = TileId(idx as u16);
            let supported = tb.inactive != Some(InactiveReason::NoInfluence);
            if !supported {
                upkeep.buildings.push(BuildingUpkeepEntry {
                    tile,
                    kind: tb.kind,
                    cost: Resources::ZERO,
                    supported: false,
                    funded: false,
                });
                continue;
            }
            let cost = balance::tile_building_upkeep(tb.kind);
            upkeep.total.add(&cost);
            let funded = if cost.is_empty() || sim_stock.covers(&cost) {
                if !cost.is_empty() {
                    sim_stock.remove(&cost);
                }
                true
            } else {
                projected_inactive_buildings.push(tile);
                false
            };
            upkeep.buildings.push(BuildingUpkeepEntry { tile, kind: tb.kind, cost, supported: true, funded });
        }

        // Step 2 — Mortal Units (`UnitId` ascending).
        let mut mortals: Vec<(UnitId, UnitKind)> = self
            .units
            .iter()
            .filter(|u| u.owner == player && !u.kind.is_summon())
            .map(|u| (u.id, u.kind))
            .collect();
        mortals.sort_by_key(|(id, _)| *id);
        for (unit, kind) in mortals {
            let cost = balance::unit_upkeep(kind);
            upkeep.total.add(&cost);
            let mut deficits = Vec::new();
            for r in Resource::ALL {
                let need = cost.get(r);
                if need == 0 {
                    continue;
                }
                if sim_stock.get(r) >= need {
                    *sim_stock.get_mut(r) -= need;
                } else {
                    let (deficit, _) = mortal_deficit_for(r);
                    deficits.push(deficit);
                }
            }
            if !deficits.is_empty() {
                projected_unit_deficits.push((unit, deficits.clone()));
            }
            upkeep.units.push(UnitUpkeepEntry { unit, cost, deficits });
        }

        // Step 3 — Summoned Units (`UnitId` ascending).
        let mut summons: Vec<(UnitId, UnitKind)> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.kind.is_summon())
            .map(|u| (u.id, u.kind))
            .collect();
        summons.sort_by_key(|(id, _)| *id);
        for (unit, kind) in summons {
            let cost = balance::unit_upkeep(kind);
            upkeep.total.add(&cost);
            let mut deficits = Vec::new();
            if !cost.is_empty() {
                if sim_stock.covers(&cost) {
                    sim_stock.remove(&cost);
                } else {
                    deficits.push(UnitDeficit::ManaCollapse);
                }
            }
            if !deficits.is_empty() {
                projected_unit_deficits.push((unit, deficits.clone()));
            }
            upkeep.units.push(UnitUpkeepEntry { unit, cost, deficits });
        }

        // 4. Signed net income (`production.total + expected_recurring_trades - upkeep.total`).
        let mut net_income = ResourceDelta::from_resources(&production.total);
        for rt in &recurring_trades {
            if rt.expected_to_settle {
                net_income.add_delta(&rt.delta);
            }
        }
        net_income.sub_resources(&upkeep.total);

        EconomyProjection {
            stockpile,
            production,
            recurring_trades,
            upkeep,
            net_income,
            projected_stockpile: sim_stock,
            projected_inactive_buildings,
            projected_unit_deficits,
        }
    }
}
