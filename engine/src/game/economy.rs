//! Economy subsystem (Lane 2A owned): distributed harvesting, upkeep, deficit
//! resolution, and authoritative economic projections.

use crate::{
    balance,
    contracts::{
        ActionEconomyImpact, BuildingUpkeepEntry, DeficitConsequence, EconomyProjection, InactiveReason,
        ProductionBreakdown, RecurringSkipReason, ResourceConsumptionSource, ResourceDelta, ResourceEconomyBreakdown,
        ResourceProductionSource, ResourceTradeFlow, SettlementUpkeepEntry, StructureIncomeProjection,
        TileHarvestProjection, UnitDeficit, UnitUpkeepEntry, UpkeepBreakdown,
    },
    game::{
        Action, Blockade, Building, BuildingKind, Event, Game, HarvestBlock, MageSpellTarget, RecruitSource, Road,
        Season, SeasonalModifiers, Spell, StarvationWarning, Structure, StructureKind, TileBuilding, TileBuildingKind,
        Unit, UnitKind,
    },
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
        UnitKind::RisenCrewman | UnitKind::Wraith => balance::UNDEAD_LIGHT_SUMMON_COLLAPSE_DAMAGE,
        UnitKind::SeaColossus => balance::SEA_COLOSSUS_MANA_COLLAPSE_DAMAGE,
        _ => 0,
    }
}

/// Deterministically distributes a seasonally adjusted resource total across
/// contributing sources proportionally to their base `weights` (Hamilton /
/// largest-remainder method, tie-breaking by lowest index).
/// Guarantees `sum(out) == target` when `sum(weights) > 0`, and `weights[i] == 0 => out[i] == 0`.
pub(super) fn allocate_seasonal_total(weights: &[u32], target: u32) -> Vec<u32> {
    let total_w: u64 = weights.iter().map(|&w| u64::from(w)).sum();
    if total_w == 0 || target == 0 {
        return vec![0; weights.len()];
    }
    let target_u64 = u64::from(target);
    if total_w == target_u64 {
        return weights.to_vec();
    }
    let mut out = vec![0u32; weights.len()];
    let mut remainders: Vec<(u64, usize)> = Vec::with_capacity(weights.len());
    let mut assigned: u64 = 0;
    for (i, &w) in weights.iter().enumerate() {
        if w == 0 {
            continue;
        }
        let num = u64::from(w) * target_u64;
        let q = num / total_w;
        let r = num % total_w;
        out[i] = q as u32;
        assigned += q;
        remainders.push((r, i));
    }
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let leftover = (target_u64 - assigned) as usize;
    for &(_, idx) in remainders.iter().take(leftover) {
        out[idx] += 1;
    }
    out
}

impl Game {
    pub(super) fn tile_harvest_blocked(&self, tile: TileId) -> Option<HarvestBlock> {
        if self.robber_at(tile).is_some() {
            Some(HarvestBlock::Robber)
        } else if let Some(u) = self.units_at(tile).find(|u| u.blockade.is_some()) {
            Some(HarvestBlock::Blockade(u.owner))
        } else if let Some(e) = self.enchantment_at(tile).filter(|e| e.spell.stops()) {
            Some(HarvestBlock::Spell(e.spell))
        } else {
            None
        }
    }

    /// True if harvest on `tile` is currently blocked by a bandit, blockade, or Frost.
    pub fn is_tile_harvest_blocked(&self, tile: TileId) -> bool {
        self.tile_harvest_blocked(tile).is_some()
    }

    /// Per-resource storage capacity for tradeable resources (`Wood`, `Stone`, `Food`, `Iron`):
    /// `min(BASE_STORAGE_CAPACITY + towns * TOWN_STORAGE_CAPACITY + castles * CASTLE_STORAGE_CAPACITY, MAX_STORAGE_CAPACITY)`.
    pub fn storage_capacity(&self, player: PlayerId) -> u32 {
        let mut towns = 0u32;
        let mut castles = 0u32;
        for b in self.buildings.iter().flatten() {
            if b.owner == player {
                match b.kind {
                    BuildingKind::Town => towns += 1,
                    BuildingKind::City => castles += 1,
                    BuildingKind::Outpost => {}
                }
            }
        }
        (balance::BASE_STORAGE_CAPACITY
            + towns * balance::TOWN_STORAGE_CAPACITY
            + castles * balance::CASTLE_STORAGE_CAPACITY)
            .min(balance::MAX_STORAGE_CAPACITY)
    }

    /// Winter-only per-turn upkeep for a corner building (`Town`: 1 Food, `Castle`: 1 Wood + 1 Food; `0` outside Winter).
    pub fn settlement_upkeep_effective(&self, kind: BuildingKind) -> Resources {
        if self.season.current != Season::Winter {
            return Resources::ZERO;
        }
        match kind {
            BuildingKind::Outpost => Resources::ZERO,
            BuildingKind::Town => balance::WINTER_TOWN_UPKEEP,
            BuildingKind::City => balance::WINTER_CASTLE_UPKEEP,
        }
    }

    /// Faction-aware seasonal settlement upkeep:
    /// - Human Towns & Castles require Winter heating upkeep (`WINTER_TOWN_UPKEEP` / `WINTER_CASTLE_UPKEEP`).
    /// - Undead Barrows & Bonekeeps require Summer shade upkeep (`SUMMER_BARROW_UPKEEP` / `SUMMER_BONEKEEP_UPKEEP`).
    pub fn settlement_upkeep_for(&self, player: PlayerId, kind: BuildingKind) -> Resources {
        if self.is_undead(player) {
            if self.season.current == Season::Summer {
                match kind {
                    BuildingKind::Outpost => Resources::ZERO,
                    BuildingKind::Town => balance::SUMMER_BARROW_UPKEEP,
                    BuildingKind::City => balance::SUMMER_BONEKEEP_UPKEEP,
                }
            } else {
                Resources::ZERO
            }
        } else {
            self.settlement_upkeep_effective(kind)
        }
    }

    /// Base resources harvested from `tile` by a building of `kind` (accounting for
    /// Rich tile — Towns & Castles only — and Bounty, before player-specific ring
    /// bonuses and per-resource seasonal production totals).
    pub fn tile_yield(&self, tile: TileId, kind: BuildingKind) -> u32 {
        if !self.board.tile(tile).is_productive() {
            return 0;
        }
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

    /// Base resources harvested from `tile` by `player`'s building of `kind`,
    /// before per-resource seasonal production totals:
    /// `(rich_base + ring_bonus) * bounty_mult`.
    pub fn tile_yield_for(&self, player: PlayerId, tile: TileId, kind: BuildingKind) -> u32 {
        if !self.board.tile(tile).is_productive() {
            return 0;
        }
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
                self.board.vertex(v).tiles.iter().copied().filter(|&t| self.board.tile(t).is_productive()).collect();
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

        // Owned neutral structures (Shrines, Mines, and Lumber Mills), sorted deterministically by TileId.
        // Structures pay their owner even after units leave, unless contested by an enemy unit or robber.
        let mut held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| s.owner == Some(player) && !self.structure_contested_for(s.tile, player))
            .collect();
        held.sort_by_key(|s| s.tile);

        // Apply seasonal production modifiers to each resource's total production
        // (tiles + deterministic structures such as Lumber Mills), then allocate the
        // adjusted total deterministically back across contributing sources.
        let mods = self.seasonal_modifiers();
        let mut mill_payouts: Vec<(TileId, u32)> = held
            .iter()
            .filter(|s| s.kind == StructureKind::LumberMill)
            .map(|s| (s.tile, balance::MILL_YIELD))
            .collect();
        for r in Resource::TRADEABLE {
            if mods.production_pct_for(r) == 0 {
                continue;
            }
            let tile_indices: Vec<usize> = produced
                .iter()
                .enumerate()
                .filter(|(_, (t, amt))| *amt > 0 && self.board.tile(*t).resource == r)
                .map(|(idx, _)| idx)
                .collect();
            let mill_count = if r == Resource::Wood { mill_payouts.len() } else { 0 };
            if tile_indices.is_empty() && mill_count == 0 {
                continue;
            }
            let mut weights: Vec<u32> = Vec::with_capacity(tile_indices.len() + mill_count);
            for &idx in &tile_indices {
                weights.push(produced[idx].1);
            }
            if r == Resource::Wood {
                for &(_, amt) in &mill_payouts {
                    weights.push(amt);
                }
            }
            let raw_total: u32 = weights.iter().copied().sum();
            let adjusted_total = mods.apply_production(r, raw_total);
            let allocated = allocate_seasonal_total(&weights, adjusted_total);
            for (slot, &idx) in tile_indices.iter().enumerate() {
                produced[idx].1 = allocated[slot];
            }
            if r == Resource::Wood {
                let offset = tile_indices.len();
                for (slot, entry) in mill_payouts.iter_mut().enumerate() {
                    entry.1 = allocated[offset + slot];
                }
            }
        }

        for (tile, amount) in produced {
            if amount == 0 {
                continue;
            }
            let resource = self.board.tile(tile).resource;
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::Produced { player, tile, resource, amount });
        }

        // Passive mana generation (flat +1/turn, capped at mana_capacity).
        self.generate_mana(player);

        for Structure { kind, tile, .. } in held {
            let (resource, amount) = match kind {
                StructureKind::Shrine => (Resource::Mana, balance::SHRINE_YIELD),
                StructureKind::Mine => {
                    (rng.pick(&[Resource::Iron, Resource::Stone]).expect("two ores"), balance::MINE_YIELD)
                }
                StructureKind::LumberMill => (
                    Resource::Wood,
                    mill_payouts.iter().find(|(t, _)| *t == tile).map_or(balance::MILL_YIELD, |&(_, amt)| amt),
                ),
            };
            if amount == 0 {
                continue;
            }
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::StructurePaid { player, tile, kind, resource, amount });
        }
    }

    /// Turn-start recurring upkeep & deterministic deficit resolution:
    /// 0. Winter-only Settlement Upkeep (`VertexId` ascending, Towns & Castles)
    /// 1. Influence-supported Special Buildings (`TileId` ascending)
    /// 2. Mortal Units (`UnitId` ascending)
    /// 3. Summoned Units (`UnitId` ascending)
    /// Followed by clamping excess tradeable surplus to [`Game::storage_capacity`].
    pub(super) fn resolve_upkeep(&mut self, player: PlayerId) {
        let mut upkeep_paid = Resources::ZERO;

        // Step 0 — Seasonal Settlement Upkeep (Human Winter heating / Undead Summer shade; VertexId ascending).
        let seasonal_settlement_upkeep = (self.season.current == Season::Winter && !self.is_undead(player))
            || (self.season.current == Season::Summer && self.is_undead(player));
        if seasonal_settlement_upkeep {
            for idx in 0..self.buildings.len() {
                let Some(b) = self.buildings[idx] else { continue };
                if b.owner != player || !b.kind.is_settlement() {
                    continue;
                }
                let cost = self.settlement_upkeep_for(player, b.kind);
                if cost.is_empty() {
                    continue;
                }
                let mut fully_paid = true;
                for r in Resource::TRADEABLE {
                    let need = cost.get(r);
                    if need == 0 {
                        continue;
                    }
                    let have = self.players[player.index()].resources.get(r);
                    let paid = have.min(need);
                    *self.players[player.index()].resources.get_mut(r) -= paid;
                    *upkeep_paid.get_mut(r) += paid;
                    if paid < need {
                        fully_paid = false;
                    }
                }
                if fully_paid {
                    if let Some(slot) = self.buildings[idx].as_mut() {
                        slot.cold = false;
                        slot.winter_unfunded_turns = 0;
                    }
                } else {
                    let next_unfunded = b.winter_unfunded_turns.saturating_add(1);
                    let mut damage = 0u32;
                    let mut hp_left = b.hp;
                    if next_unfunded > balance::SETTLEMENT_WINTER_UNFUNDED_GRACE_TURNS && hp_left > 1 {
                        let reduced = hp_left.saturating_sub(balance::SETTLEMENT_WINTER_DECAY_DAMAGE).max(1);
                        damage = hp_left - reduced;
                        hp_left = reduced;
                    }
                    if let Some(slot) = self.buildings[idx].as_mut() {
                        slot.cold = true;
                        slot.winter_unfunded_turns = next_unfunded;
                        slot.hp = hp_left;
                    }
                    self.log(Event::SettlementWinterDeficit {
                        vertex: VertexId(idx as u16),
                        owner: player,
                        kind: b.kind,
                        damage,
                        hp_left,
                    });
                }
            }
        } else {
            for slot in self.buildings.iter_mut().flatten() {
                if slot.owner == player {
                    slot.cold = false;
                    slot.winter_unfunded_turns = 0;
                }
            }
        }

        // Step 1 — Special Buildings (sorted by TileId ascending).
        for idx in 0..self.tile_buildings.len() {
            let Some(tb) = self.tile_buildings[idx] else { continue };
            if tb.owner != player || tb.inactive == Some(InactiveReason::NoInfluence) {
                continue;
            }
            if tb.inactive == Some(InactiveReason::Paused) && !tb.resume_pending {
                continue;
            }
            let tile = TileId(idx as u16);
            let resuming = tb.inactive == Some(InactiveReason::Paused) && tb.resume_pending;
            if resuming && let Some(slot) = self.tile_buildings[idx].as_mut() {
                slot.resume_pending = false;
            }
            let cost = self.tile_building_upkeep_effective(tb.kind);
            if cost.is_empty() || self.players[player.index()].resources.covers(&cost) {
                if !cost.is_empty() {
                    self.players[player.index()].resources.remove(&cost);
                    upkeep_paid.add(&cost);
                }
                if let Some(slot) = self.tile_buildings[idx].as_mut() {
                    slot.unfunded_turns = 0;
                    if matches!(tb.inactive, Some(InactiveReason::Unfunded | InactiveReason::Paused)) {
                        slot.inactive = None;
                    }
                }
                if matches!(tb.inactive, Some(InactiveReason::Unfunded | InactiveReason::Paused)) {
                    self.log(Event::TileBuildingStatusChanged { tile, owner: player, kind: tb.kind, inactive: None });
                }
            } else {
                let next_unfunded = tb.unfunded_turns.saturating_add(1);
                if let Some(slot) = self.tile_buildings[idx].as_mut() {
                    slot.unfunded_turns = next_unfunded;
                    slot.inactive = Some(InactiveReason::Unfunded);
                }
                if tb.inactive != Some(InactiveReason::Unfunded) {
                    self.log(Event::TileBuildingStatusChanged {
                        tile,
                        owner: player,
                        kind: tb.kind,
                        inactive: Some(InactiveReason::Unfunded),
                    });
                }
                if next_unfunded > balance::BUILDING_UNFUNDED_GRACE_TURNS {
                    let damage = balance::BUILDING_DECAY_DAMAGE;
                    let remaining_hp = tb.hp.saturating_sub(damage);
                    let destroyed = remaining_hp == 0;
                    if destroyed {
                        self.tile_buildings[idx] = None;
                        self.orphan_units_of(player, RecruitSource::TileBuilding(tile));
                    } else if let Some(slot) = self.tile_buildings[idx].as_mut() {
                        slot.hp = remaining_hp;
                    }
                    self.log(Event::TileBuildingDecayed {
                        tile,
                        owner: player,
                        kind: tb.kind,
                        damage,
                        destroyed,
                    });
                }
            }
        }

        // Step 2 — Living Necromancers (sorted by UnitId ascending; Iron + Mana upkeep).
        let mut necro_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.kind == UnitKind::Necromancer)
            .map(|u| u.id)
            .collect();
        necro_ids.sort();
        for unit_id in necro_ids {
            let cost = balance::NECROMANCER_UPKEEP;
            if self.players[player.index()].resources.covers(&cost) {
                self.players[player.index()].resources.remove(&cost);
                upkeep_paid.add(&cost);
                if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                    u.necro_unfunded = false;
                }
            } else {
                if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                    u.necro_unfunded = true;
                }
                self.log(Event::UnitUpkeepDeficit {
                    unit: unit_id,
                    owner: player,
                    deficit: UnitDeficit::UnfundedNecromancer,
                    damage: 0,
                });
            }
        }

        // Step 3 — Spell-Summoned Units (sorted by UnitId ascending; Mana upkeep).
        let mut summon_ids: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.is_spell_summon())
            .map(|u| u.id)
            .collect();
        summon_ids.sort();
        for unit_id in summon_ids {
            let Some(kind) = self.unit(unit_id).map(|u| u.kind) else { continue };
            let cost = self.unit_upkeep_effective(kind);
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

        // Clamp excess tradeable surplus to storage capacity after harvest + upkeep.
        let cap = self.storage_capacity(player);
        let mut lost = Resources::ZERO;
        for r in Resource::TRADEABLE {
            let slot = self.players[player.index()].resources.get_mut(r);
            if *slot > cap {
                *lost.get_mut(r) = *slot - cap;
                *slot = cap;
            }
        }
        if !lost.is_empty() {
            self.log(Event::StorageClamped { player, lost });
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
                if !self.board.tile(tile).is_productive() {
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

        // Structures expected to pay on `player`'s next turn:
        // - Already owned by `player` and not currently contested by an enemy unit or robber, OR
        // - Currently being captured by `player`'s unit standing on an unowned/enemy structure.
        let mut held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| {
                let owned_uncontested = s.owner == Some(player) && !self.structure_contested_for(s.tile, player);
                let capturing_now = self.units_at(s.tile).any(|u| u.owner == player)
                    && !s.owner.is_some_and(|o| self.are_allies(o, player));
                owned_uncontested || capturing_now
            })
            .collect();
        held.sort_by_key(|s| s.tile);
        for Structure { kind, tile, .. } in held {
            match kind {
                StructureKind::Shrine => {
                    *production.total.get_mut(Resource::Mana) += balance::SHRINE_YIELD;
                    production.structures.push(StructureIncomeProjection {
                        tile,
                        kind,
                        resource: Some(Resource::Mana),
                        amount: balance::SHRINE_YIELD,
                    });
                }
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

        // Apply seasonal production modifiers to each tradeable resource's total
        // (matching `harvest_turn` so projection and payout stay 100% identical).
        let mods = self.seasonal_modifiers();
        for r in Resource::TRADEABLE {
            let raw = production.total.get(r);
            let adj = mods.apply_production(r, raw);
            *production.total.get_mut(r) = adj;
            *production.seasonal_delta.get_mut(r) = adj as i32 - raw as i32;
        }

        // Passive mana income (flat +1/turn, capped at mana_capacity).
        let mana_capacity = self.mana_capacity(player);
        let passive_mana = self.projected_mana_income(player);
        production.passive_mana = passive_mana;
        production.total.mana += passive_mana;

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
        let storage_capacity = self.storage_capacity(player);
        let mut upkeep = UpkeepBreakdown::default();
        let mut projected_cold_settlements: Vec<VertexId> = Vec::new();
        let mut projected_inactive_buildings: Vec<TileId> = Vec::new();
        let mut projected_unit_deficits: Vec<(UnitId, Vec<UnitDeficit>)> = Vec::new();

        // Step 0 — Seasonal Settlement Upkeep (Human Winter heating / Undead Summer shade; `VertexId` ascending).
        let seasonal_settlement_upkeep = (self.season.current == Season::Winter && !self.is_undead(player))
            || (self.season.current == Season::Summer && self.is_undead(player));
        if seasonal_settlement_upkeep {
            for (idx, slot) in self.buildings.iter().enumerate() {
                let Some(b) = slot else { continue };
                if b.owner != player || !b.kind.is_settlement() {
                    continue;
                }
                let cost = self.settlement_upkeep_for(player, b.kind);
                if cost.is_empty() {
                    continue;
                }
                let vertex = VertexId(idx as u16);
                upkeep.total.add(&cost);
                let mut funded = true;
                for r in Resource::TRADEABLE {
                    let need = cost.get(r);
                    if need == 0 {
                        continue;
                    }
                    let have = sim_stock.get(r);
                    let paid = have.min(need);
                    *sim_stock.get_mut(r) -= paid;
                    if paid < need {
                        funded = false;
                    }
                }
                if !funded {
                    projected_cold_settlements.push(vertex);
                }
                upkeep.settlements.push(SettlementUpkeepEntry { vertex, kind: b.kind, cost, funded });
            }
        }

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
            if tb.inactive == Some(InactiveReason::Paused) && !tb.resume_pending {
                upkeep.buildings.push(BuildingUpkeepEntry {
                    tile,
                    kind: tb.kind,
                    cost: Resources::ZERO,
                    supported: true,
                    funded: true,
                });
                continue;
            }
            let cost = self.tile_building_upkeep_effective(tb.kind);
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

        // Step 2 — Living Necromancers (`UnitId` ascending; Iron + Mana upkeep).
        let mut necros: Vec<UnitId> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.kind == UnitKind::Necromancer)
            .map(|u| u.id)
            .collect();
        necros.sort();
        for unit in necros {
            let cost = balance::NECROMANCER_UPKEEP;
            upkeep.total.add(&cost);
            let mut deficits = Vec::new();
            if sim_stock.covers(&cost) {
                sim_stock.remove(&cost);
            } else {
                deficits.push(UnitDeficit::UnfundedNecromancer);
            }
            if !deficits.is_empty() {
                projected_unit_deficits.push((unit, deficits.clone()));
            }
            upkeep.units.push(UnitUpkeepEntry { unit, cost, deficits });
        }

        // Step 3 — Spell-Summoned Units (`UnitId` ascending).
        let mut summons: Vec<(UnitId, UnitKind)> = self
            .units
            .iter()
            .filter(|u| u.owner == player && u.is_spell_summon())
            .map(|u| (u.id, u.kind))
            .collect();
        summons.sort_by_key(|(id, _)| *id);
        for (unit, kind) in summons {
            let cost = self.unit_upkeep_effective(kind);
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

        // Clamp projected tradeable surplus to storage capacity (matches `resolve_upkeep`).
        for r in Resource::TRADEABLE {
            let slot = sim_stock.get_mut(r);
            if *slot > storage_capacity {
                *slot = storage_capacity;
            }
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
            storage_capacity,
            mana_capacity,
            production,
            recurring_trades,
            upkeep,
            net_income,
            projected_stockpile: sim_stock,
            projected_cold_settlements,
            projected_inactive_buildings,
            projected_unit_deficits,
        }
    }

    /// Authoritative per-resource economic breakdown for `player`, derived directly
    /// from [`Game::economy_projection`].
    pub fn resource_breakdown(&self, player: PlayerId, resource: Resource) -> ResourceEconomyBreakdown {
        let eco = self.economy_projection(player);
        self.resource_breakdown_from(player, &eco, resource)
    }

    /// Authoritative per-resource economic breakdown derived from an already-computed
    /// [`EconomyProjection`] for `player`.
    pub fn resource_breakdown_from(
        &self,
        player: PlayerId,
        eco: &EconomyProjection,
        resource: Resource,
    ) -> ResourceEconomyBreakdown {
        let reserves = eco.stockpile.get(resource);
        let total_production = eco.production.total.get(resource);
        let mut production_sources = Vec::new();

        for t in &eco.production.tiles {
            if t.resource == resource {
                production_sources.push(ResourceProductionSource::TileHarvest {
                    tile: t.tile,
                    amount: t.amount,
                    rich: t.rich,
                    ringed: t.ringed,
                    bounty: t.bounty,
                    blocked: t.blocked,
                });
            }
        }
        if resource == Resource::Mana {
            production_sources.push(ResourceProductionSource::PassiveMana {
                amount: eco.production.passive_mana,
                capacity: eco.mana_capacity,
                at_cap: reserves >= eco.mana_capacity,
            });
        }
        for st in &eco.production.structures {
            if st.resource == Some(resource) {
                production_sources.push(ResourceProductionSource::HeldStructure {
                    tile: st.tile,
                    kind: st.kind,
                    amount: st.amount,
                    random_pool: false,
                });
            } else if st.resource.is_none()
                && st.kind == StructureKind::Mine
                && matches!(resource, Resource::Iron | Resource::Stone)
            {
                production_sources.push(ResourceProductionSource::HeldStructure {
                    tile: st.tile,
                    kind: st.kind,
                    amount: st.amount,
                    random_pool: true,
                });
            }
        }
        let mods = self.seasonal_modifiers();
        let delta_pct = mods.production_pct_for(resource);
        let seasonal_delta = eco.production.seasonal_delta.get(resource);
        let raw_total = (total_production as i32 - seasonal_delta).max(0) as u32;
        if delta_pct != 0 && (raw_total > 0 || seasonal_delta != 0) {
            let base_season_pct = SeasonalModifiers::compute(self.season.current, None).production_pct_for(resource);
            let event = self.season.active_event.map(|e| e.event).filter(|_| base_season_pct != delta_pct);
            production_sources.push(ResourceProductionSource::SeasonalModifier {
                season: self.season.current,
                event,
                delta_pct,
                delta: seasonal_delta,
            });
        }

        let total_consumption = eco.upkeep.total.get(resource);
        let mut consumption_sources = Vec::new();
        let mut immediate_deficit = false;

        // Track applicable deficit consequences grouped deterministically.
        let mut avail_r = reserves + total_production;
        let mut settlement_groups: Vec<(BuildingKind, u32, u32)> = Vec::new();
        for s in &eco.upkeep.settlements {
            let amount = s.cost.get(resource);
            if amount == 0 {
                continue;
            }
            let short_here = !s.funded && avail_r < amount;
            avail_r = avail_r.saturating_sub(amount);
            if short_here {
                immediate_deficit = true;
            }
            if let Some(entry) = settlement_groups.iter_mut().find(|(k, _, _)| *k == s.kind) {
                entry.1 += 1;
                if short_here {
                    entry.2 += 1;
                }
            } else {
                settlement_groups.push((s.kind, 1, u32::from(short_here)));
            }
            consumption_sources.push(ResourceConsumptionSource::Settlement {
                vertex: s.vertex,
                kind: s.kind,
                amount,
                funded: s.funded,
            });
        }

        let mut building_groups: Vec<(TileBuildingKind, u32, u32)> = Vec::new();
        for b in &eco.upkeep.buildings {
            let nominal = self.tile_building_upkeep_effective(b.kind).get(resource);
            if nominal == 0 {
                continue;
            }
            let amount = if b.supported { b.cost.get(resource) } else { 0 };
            if b.supported {
                let short_here = !b.funded && avail_r < amount;
                if b.funded {
                    avail_r = avail_r.saturating_sub(amount);
                }
                if short_here {
                    immediate_deficit = true;
                }
                if let Some(entry) = building_groups.iter_mut().find(|(k, _, _)| *k == b.kind) {
                    entry.1 += 1;
                    if short_here {
                        entry.2 += 1;
                    }
                } else {
                    building_groups.push((b.kind, 1, u32::from(short_here)));
                }
            }
            consumption_sources.push(ResourceConsumptionSource::SpecialBuilding {
                tile: b.tile,
                kind: b.kind,
                amount,
                supported: b.supported,
                funded: b.funded,
            });
        }

        let mut unit_groups: Vec<(UnitDeficit, u32, u32, u32)> = Vec::new();
        for u in &eco.upkeep.units {
            let amount = u.cost.get(resource);
            if amount == 0 {
                continue;
            }
            let Some(unit) = self.unit(u.unit) else { continue };
            let (expected_def, damage) = if unit.kind == UnitKind::Necromancer {
                (UnitDeficit::UnfundedNecromancer, 0)
            } else if unit.is_spell_summon() {
                (UnitDeficit::ManaCollapse, summon_collapse_damage(unit.kind))
            } else {
                mortal_deficit_for(resource)
            };
            let deficit = u.deficits.contains(&expected_def).then_some(expected_def);
            if deficit.is_some() {
                immediate_deficit = true;
            }
            if let Some(entry) = unit_groups.iter_mut().find(|(d, dmg, _, _)| *d == expected_def && *dmg == damage) {
                entry.2 += 1;
                if deficit.is_some() {
                    entry.3 += 1;
                }
            } else {
                unit_groups.push((expected_def, damage, 1, u32::from(deficit.is_some())));
            }
            consumption_sources.push(ResourceConsumptionSource::Unit {
                unit: u.unit,
                kind: unit.kind,
                amount,
                deficit,
            });
        }

        let mut incoming_trades = Vec::new();
        let mut outgoing_trades = Vec::new();
        let mut total_incoming_trades = 0u32;
        let mut total_outgoing_trades = 0u32;

        for rt in &eco.recurring_trades {
            let inc = rt.receive.get(resource);
            if inc > 0 {
                if rt.expected_to_settle {
                    total_incoming_trades += inc;
                }
                incoming_trades.push(ResourceTradeFlow {
                    id: rt.id,
                    partner: rt.partner,
                    amount: inc,
                    expected_to_settle: rt.expected_to_settle,
                    skip_reason: rt.skip_reason,
                });
            }
            let out = rt.give.get(resource);
            if out > 0 {
                if rt.expected_to_settle {
                    total_outgoing_trades += out;
                }
                outgoing_trades.push(ResourceTradeFlow {
                    id: rt.id,
                    partner: rt.partner,
                    amount: out,
                    expected_to_settle: rt.expected_to_settle,
                    skip_reason: rt.skip_reason,
                });
            }
        }

        let mut deficit_consequences = Vec::new();
        for (kind, count, next_turn_count) in settlement_groups {
            deficit_consequences.push(DeficitConsequence::SettlementCold { kind, count, next_turn_count });
        }
        for (kind, count, next_turn_count) in building_groups {
            deficit_consequences.push(DeficitConsequence::BuildingInactive { kind, count, next_turn_count });
        }
        for (deficit, damage, count, next_turn_count) in unit_groups {
            deficit_consequences.push(DeficitConsequence::UnitPenalty { deficit, damage, count, next_turn_count });
        }
        if !outgoing_trades.is_empty() {
            let count = outgoing_trades.len() as u32;
            let next_turn_count = outgoing_trades
                .iter()
                .filter(|t| t.skip_reason == Some(RecurringSkipReason::InsufficientResources))
                .count() as u32;
            if next_turn_count > 0 && reserves < outgoing_trades.iter().map(|t| t.amount).sum::<u32>() {
                immediate_deficit = true;
            }
            deficit_consequences.push(DeficitConsequence::RecurringTradeSkips { count, next_turn_count });
        }

        let net_income = eco.net_income.get(resource);
        let projected_reserves = eco.projected_stockpile.get(resource);
        let turns_until_insufficient = if resource == Resource::Mana {
            let mana_rate = self.mana_income_rate(player);
            if immediate_deficit {
                Some(1)
            } else if total_consumption > mana_rate {
                let cap = eco.mana_capacity;
                let mut stock = reserves;
                let mut turn = 0u32;
                loop {
                    turn += 1;
                    stock += mana_rate.min(cap.saturating_sub(stock));
                    if stock < total_consumption {
                        break Some(turn);
                    }
                    stock -= total_consumption;
                }
            } else {
                None
            }
        } else if net_income < 0 {
            let d = (-net_income) as u32;
            let turns = if immediate_deficit || reserves < d {
                1
            } else {
                let t_upkeep = reserves / d + 1;
                if total_outgoing_trades > 0 {
                    let t_trade = if reserves < total_outgoing_trades {
                        1
                    } else {
                        (reserves - total_outgoing_trades) / d + 2
                    };
                    t_upkeep.min(t_trade)
                } else {
                    t_upkeep
                }
            };
            Some(turns)
        } else {
            None
        };

        ResourceEconomyBreakdown {
            resource,
            reserves,
            capacity: Some(if resource == Resource::Mana { eco.mana_capacity } else { eco.storage_capacity }),
            total_production,
            production_sources,
            total_consumption,
            consumption_sources,
            total_incoming_trades,
            incoming_trades,
            total_outgoing_trades,
            outgoing_trades,
            net_income,
            projected_reserves,
            turns_until_insufficient,
            immediate_deficit,
            deficit_consequences,
        }
    }

    /// Authoritative recurring-economy impact preview for a candidate action.
    ///
    /// Evaluates the structural production, upkeep, and recurring-trade changes
    /// against `self.economy_projection(player)` so the UI never duplicates
    /// economic math.
    pub fn action_economy_impact(&self, player: PlayerId, action: &Action) -> ActionEconomyImpact {
        let before = self.economy_projection(player);
        let one_time_cost = match action {
            Action::BuildRoad(_) => self.road_cost(),
            Action::BuildOutpost(_) => self.outpost_cost(),
            Action::UpgradeTown(_) => {
                self.upgrade_cost(BuildingKind::Outpost).map(|(_, c)| c).unwrap_or(balance::TOWN_UPGRADE_COST)
            }
            Action::UpgradeCity(_) => {
                self.upgrade_cost(BuildingKind::Town).map(|(_, c)| c).unwrap_or(balance::CITY_UPGRADE_COST)
            }
            Action::BuildTileBuilding { kind, .. } => self.tile_building_cost(*kind),
            Action::CastMageSpell { spell, .. } => balance::mana(balance::spell_mana_cost(*spell)),
            Action::CastSpell { spell, .. } => {
                let has_scroll = self.player(player).is_some_and(|p| p.scrolls.contains(spell));
                if has_scroll { Resources::ZERO } else { balance::mana(balance::spell_mana_cost(*spell)) }
            }
            _ => Resources::ZERO,
        };

        // Steady-state recurring trade proposal / acceptance preview.
        match action {
            Action::ProposeRecurringTrade { give, want, .. } => {
                let mut trade_delta = ResourceDelta::from_resources(want);
                trade_delta.sub_resources(give);
                let mut net_after = before.net_income;
                net_after.add_delta(&trade_delta);
                return ActionEconomyImpact {
                    one_time_cost: Resources::ZERO,
                    production_delta: ResourceDelta::ZERO,
                    upkeep_delta: ResourceDelta::ZERO,
                    trade_delta,
                    net_before: before.net_income,
                    net_after,
                };
            }
            Action::AcceptRecurringTrade => {
                if let Some(prop) = &self.pending_recurring_trade {
                    let (give, receive) =
                        if player == prop.to { (prop.want, prop.give) } else { (prop.give, prop.want) };
                    let mut trade_delta = ResourceDelta::from_resources(&receive);
                    trade_delta.sub_resources(&give);
                    let mut net_after = before.net_income;
                    net_after.add_delta(&trade_delta);
                    return ActionEconomyImpact {
                        one_time_cost: Resources::ZERO,
                        production_delta: ResourceDelta::ZERO,
                        upkeep_delta: ResourceDelta::ZERO,
                        trade_delta,
                        net_before: before.net_income,
                        net_after,
                    };
                }
                return ActionEconomyImpact {
                    one_time_cost: Resources::ZERO,
                    net_before: before.net_income,
                    net_after: before.net_income,
                    ..Default::default()
                };
            }
            _ => {}
        }

        let mut sim = self.clone();
        let mutated = match action {
            Action::BuildRoad(edge) => {
                if edge.index() < sim.roads.len() {
                    sim.roads[edge.index()] = Some(Road { owner: player, hp: balance::ROAD_HP });
                    true
                } else {
                    false
                }
            }
            Action::BuildOutpost(vertex) => {
                if vertex.index() < sim.buildings.len() {
                    sim.buildings[vertex.index()] = Some(Building::new(player, BuildingKind::Outpost));
                    sim.reconcile_influence();
                    true
                } else {
                    false
                }
            }
            Action::UpgradeTown(vertex) => {
                if vertex.index() < sim.buildings.len() {
                    sim.buildings[vertex.index()] = Some(Building::new(player, BuildingKind::Town));
                    sim.reconcile_influence();
                    true
                } else {
                    false
                }
            }
            Action::UpgradeCity(vertex) => {
                if vertex.index() < sim.buildings.len() {
                    sim.buildings[vertex.index()] = Some(Building::new(player, BuildingKind::City));
                    sim.reconcile_influence();
                    true
                } else {
                    false
                }
            }
            Action::BuildTileBuilding { kind, tile } => {
                if tile.index() < sim.tile_buildings.len() {
                    sim.tile_buildings[tile.index()] = Some(TileBuilding::new(player, *kind));
                    sim.reconcile_influence();
                    true
                } else {
                    false
                }
            }
            Action::SetTileBuildingPaused { tile, paused } => {
                if let Some(tb) = sim.tile_buildings.get_mut(tile.index()).and_then(|s| s.as_mut()) {
                    if *paused {
                        tb.inactive = Some(InactiveReason::Paused);
                        tb.resume_pending = false;
                    } else {
                        tb.resume_pending = true;
                    }
                    true
                } else {
                    false
                }
            }
            Action::CastMageSpell {
                unit,
                spell:
                    spell @ (Spell::SummonWolf
                    | Spell::SummonGiant
                    | Spell::CallWraith
                    | Spell::RaiseSeaColossus),
                target,
            } => {
                let summon_kind = match *spell {
                    Spell::SummonWolf => UnitKind::Wolf,
                    Spell::SummonGiant => UnitKind::Giant,
                    Spell::CallWraith => UnitKind::Wraith,
                    Spell::RaiseSeaColossus => UnitKind::SeaColossus,
                    _ => unreachable!(),
                };
                sim.units.retain(|u| u.summoner != Some(*unit));
                let tile = match target {
                    MageSpellTarget::Tile(t) => *t,
                    _ => TileId(0),
                };
                let id = UnitId(sim.next_piece_id);
                sim.next_piece_id += 1;
                let mut u = Unit::new(id, player, summon_kind, tile);
                u.summoner = Some(*unit);
                sim.units.push(u);
                true
            }
            Action::LayBlockade { unit } => {
                if let Some(u) = sim.units.iter_mut().find(|u| u.id == *unit) {
                    u.blockade = Some(Blockade::Holding);
                    true
                } else {
                    false
                }
            }
            Action::CancelRecurringTrade { id } => {
                let len_before = sim.recurring_trades.len();
                sim.recurring_trades.retain(|rt| rt.id != *id);
                sim.recurring_trades.len() != len_before
            }
            _ => false,
        };

        if !mutated {
            return ActionEconomyImpact {
                one_time_cost,
                net_before: before.net_income,
                net_after: before.net_income,
                ..Default::default()
            };
        }

        let after = sim.economy_projection(player);
        let production_delta = ResourceDelta::diff_resources(&after.production.total, &before.production.total);
        let upkeep_delta = ResourceDelta::diff_resources(&after.upkeep.total, &before.upkeep.total);
        let trade_sum = |proj: &EconomyProjection| {
            let mut d = ResourceDelta::ZERO;
            for rt in &proj.recurring_trades {
                if rt.expected_to_settle {
                    d.add_delta(&rt.delta);
                }
            }
            d
        };
        let mut trade_delta = trade_sum(&after);
        trade_delta.sub_delta(&trade_sum(&before));

        ActionEconomyImpact {
            one_time_cost,
            production_delta,
            upkeep_delta,
            trade_delta,
            net_before: before.net_income,
            net_after: after.net_income,
        }
    }

    /// Authoritative pre-attrition starvation warning for `player`, evaluated before
    /// any unit takes Food starvation damage. Never triggers solely because it is Winter
    /// when reserves and production cover all unit Food requirements.
    pub fn starvation_warning(&self, player: PlayerId) -> Option<StarvationWarning> {
        let eco = self.economy_projection(player);
        self.starvation_warning_from(player, &eco)
    }

    pub fn starvation_warning_from(&self, player: PlayerId, eco: &EconomyProjection) -> Option<StarvationWarning> {
        let unfunded_food_buildings = eco
            .upkeep
            .buildings
            .iter()
            .filter(|b| b.supported && !b.funded && b.cost.food > 0)
            .count() as u32;
        let cold_settlements = eco
            .upkeep
            .settlements
            .iter()
            .filter(|s| !s.funded && s.cost.food > 0)
            .count() as u32;
        if unfunded_food_buildings > 0 || cold_settlements > 0 {
            let mut available = eco.stockpile.food as i32 + eco.production.total.food as i32;
            for rt in &eco.recurring_trades {
                if rt.expected_to_settle {
                    available += rt.delta.food;
                }
            }
            let available = available.max(0) as u32;
            let food_shortfall = eco.upkeep.total.food.saturating_sub(available).max(1);
            return Some(StarvationWarning::Immediate {
                starving_units: unfunded_food_buildings + cold_settlements,
                food_shortfall,
            });
        }

        let food_buildings = eco
            .upkeep
            .buildings
            .iter()
            .filter(|b| b.supported && b.cost.food > 0)
            .count() as u32;
        let food_settlements = if self.season.current == Season::Winter {
            self.buildings
                .iter()
                .flatten()
                .filter(|b| b.owner == player && self.settlement_upkeep_for(player, b.kind).food > 0)
                .count() as u32
        } else {
            0
        };
        let food_obligations = food_buildings + food_settlements;
        if food_obligations == 0 && !(self.season.current == Season::Autumn && self.season.approaching && !self.is_undead(player)) {
            return None;
        }

        if food_obligations > 0 {
            let food_bd = self.resource_breakdown_from(player, eco, Resource::Food);
            if let Some(turns) = food_bd.turns_until_insufficient
                && turns <= 3
            {
                return Some(StarvationWarning::Approaching {
                    turns_until_shortage: turns,
                    at_risk_units: food_obligations,
                });
            }
        }

        if self.season.current == Season::Autumn && self.season.approaching && !self.is_undead(player) {
            let mut winter_sim = self.clone();
            winter_sim.set_season(Season::Winter, balance::SEASON_DEFAULT_DURATION);
            let winter_eco = winter_sim.economy_projection(player);
            let winter_unfunded = winter_eco
                .upkeep
                .buildings
                .iter()
                .filter(|b| b.supported && !b.funded && b.cost.food > 0)
                .count() as u32
                + winter_eco.projected_cold_settlements.len() as u32;
            let winter_settlement_count = self
                .buildings
                .iter()
                .flatten()
                .filter(|b| b.owner == player && b.kind.is_settlement())
                .count() as u32;
            if winter_unfunded > 0 || (winter_eco.net_income.food < 0 && (food_buildings + winter_settlement_count) > 0) {
                return Some(StarvationWarning::WinterRisk {
                    at_risk_units: if winter_unfunded > 0 {
                        winter_unfunded
                    } else {
                        food_buildings + winter_settlement_count
                    },
                    projected_winter_deficit: winter_eco.net_income.food,
                });
            }
        }

        None
    }
}
