//! Exploration subsystem: replenishing items, bandits, and capturable neutral structures.

use std::collections::VecDeque;

use crate::{
    balance,
    game::{Event, Game, Item, ItemKind, Robber, Spell, Structure, StructureKind, Unit, UnitKind},
    rng::Rng,
    types::{PlayerId, Resource, Resources, RobberId, TileId, UnitId},
};

const STRUCTURE_LAYOUTS: usize = 8;

impl Game {
    /// Spawns a hand-placed scenario item with an explicit expiry round and emits `ItemAppeared`.
    pub(crate) fn spawn_scripted_item(&mut self, tile: TileId, kind: ItemKind, last_round: u32) {
        if self.item_at(tile).is_some() {
            return;
        }
        self.items.push(Item { tile, kind: Some(kind), revealed: false, count: 1, last_round });
        self.log(Event::ItemAppeared { tile });
    }

    /// A non-summoned unit walked onto `tile`: takes any item there.
    pub(super) fn pick_up(&mut self, player: PlayerId, unit: UnitId, tile: TileId, rng: &mut Rng) {
        let Some(can_collect) = self.unit(unit).map(|u| u.kind.can_collect_items()) else { return };
        if !can_collect {
            return;
        }
        let Some(i) = self.items.iter().position(|it| it.tile == tile) else { return };
        let item = self.items.remove(i);
        let kind = item.kind.expect("the game itself knows every item");
        let p = player.index();
        let (mut gained, mut scroll) = (Resources::ZERO, None);
        let mut recruited_scout: Option<(UnitId, TileId)> = None;

        match kind {
            ItemKind::IronOre => gained = balance::IRON_ORE_FIND,
            ItemKind::Supplies => {
                let resource = rng.pick(&Resource::TRADEABLE).expect("tradeable resources");
                *gained.get_mut(resource) = balance::SUPPLIES_FIND;
            }
            ItemKind::Hoard => gained = balance::HOARD_FIND,
            ItemKind::ManaCrystal => {
                gained.mana = balance::MANA_CRYSTAL_FIND;
            }
            ItemKind::Scroll => {
                let pool = Spell::global_for(self.faction_of(player));
                let spell = rng.pick(pool).expect("global spells");
                self.players[p].scrolls.push(spell);
                scroll = Some(spell);
            }
            ItemKind::Recruit => {
                // Spawn a free Scout / Lantern-Shade (0 upkeep, 4 AP, cannot attack) on a free neighbor of finder,
                // else free tile adjacent to owned settlement, else Food supplies fallback.
                let spawn_tile = self
                    .board
                    .tile(tile)
                    .neighbors
                    .iter()
                    .copied()
                    .find(|&t| !self.occupied(t) && self.item_at(t).is_none())
                    .or_else(|| {
                        self.board
                            .vertices
                            .iter()
                            .filter(|v| self.building(v.id).is_some_and(|b| b.owner == player))
                            .flat_map(|v| v.tiles.iter().copied())
                            .find(|&t| !self.occupied(t) && self.item_at(t).is_none())
                    });
                if let Some(at) = spawn_tile {
                    let id = UnitId(self.next_id());
                    let scout_kind = UnitKind::scout_for(self.faction_of(player));
                    self.units.push(Unit::new(id, player, scout_kind, at));
                    recruited_scout = Some((id, at));
                } else {
                    gained = balance::res(0, 0, balance::SUPPLIES_FIND, 0);
                }
            }
            ItemKind::Trap => {}
        }

        self.players[p].resources.add(&gained);
        self.log(Event::ItemFound { player, tile, kind, count: item.count, gained, scroll });
        if let Some((recruited_id, at)) = recruited_scout
            && self.ward_hits_unit(player, recruited_id, at)
        {
            self.arrived(player, recruited_id, at);
        }

        match kind {
            ItemKind::Trap => {
                self.damage_unit(None, None, unit, balance::TRAP_DAMAGE);
            }
            ItemKind::Hoard => {
                if (self.robbers.len() as u32) < self.max_robber_cap() {
                    let near: Vec<TileId> = self
                        .board
                        .tile(tile)
                        .neighbors
                        .iter()
                        .copied()
                        .filter(|&t| self.robber_may_enter(t) && self.wards_over(t).next().is_none())
                        .collect();
                    if let Some(at) = rng.pick(&near) {
                        let robber = RobberId(self.next_id());
                        self.robbers.push(Robber { id: robber, tile: at, hp: balance::ROBBER_HP, frozen_through_round: 0 });
                        self.log(Event::RobberSpawned { robber, tile: at });
                        self.robber_landed(at);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn robber_landed(&mut self, tile: TileId) {
        let ward = self.wards_over(tile).next().map(|e| e.caster);
        if let Some(caster) = ward {
            if let Some(rid) = self.robber_at(tile).map(|r| r.id) {
                self.log(Event::WardStruck { caster, tile, victim: None, damage: balance::WARD_DAMAGE });
                self.damage_robber(caster, None, rid, balance::WARD_DAMAGE);
            }
            if self.robber_at(tile).is_none() {
                return;
            }
        }
        if let Some(i) = self.items.iter().position(|it| it.tile == tile) {
            self.items.remove(i);
            self.log(Event::ItemStolen { tile });
        }
        if let Some(robber) = self.robber_at(tile).map(|r| r.id)
            && let Some(st) = self.structures.iter_mut().find(|s| s.tile == tile)
        {
            let kind = st.kind;
            st.owner = None;
            st.capturing = None;
            self.log(Event::StructureSeized { robber, tile, kind });
        }
    }

    pub(super) fn arrived(&mut self, _player: PlayerId, _unit: UnitId, _tile: TileId) {
        // Structure capture completes after standing on the tile for 1 full turn
        // (see `begin_structure_captures` / `complete_structure_captures`).
    }

    pub(super) fn clear_abandoned_capture(&mut self, tile: TileId, player: PlayerId) {
        if !self.units_at(tile).any(|u| u.owner == player)
            && let Some(st) = self.structures.iter_mut().find(|s| s.tile == tile)
            && st.capturing == Some(player)
        {
            st.capturing = None;
        }
    }

    /// Marks structures where `player` ends their turn with a unit standing on the tile
    /// (unless already owned by `player` or an ally) so capture completes at `player`'s next turn start.
    pub(super) fn begin_structure_captures(&mut self, player: PlayerId) {
        for i in 0..self.structures.len() {
            let tile = self.structures[i].tile;
            let owner = self.structures[i].owner;
            let has_unit = self.units_at(tile).any(|u| u.owner == player);
            let ally_owned = owner.is_some_and(|o| self.are_allies(o, player));
            if has_unit && !ally_owned {
                self.structures[i].capturing = Some(player);
            } else if self.structures[i].capturing == Some(player) {
                self.structures[i].capturing = None;
            }
        }
    }

    /// Completes 1-turn structure captures for `player` at the start of `player`'s turn
    /// (before harvesting), awarding persistent ownership and emitting [`Event::StructureTaken`].
    pub(super) fn complete_structure_captures(&mut self, player: PlayerId) {
        let mut indices: Vec<usize> = (0..self.structures.len())
            .filter(|&i| self.structures[i].capturing == Some(player))
            .collect();
        indices.sort_by_key(|&i| self.structures[i].tile);
        for i in indices {
            let tile = self.structures[i].tile;
            let kind = self.structures[i].kind;
            let owner = self.structures[i].owner;
            self.structures[i].capturing = None;
            let ally_owned = owner.is_some_and(|o| self.are_allies(o, player));
            let unit = (!ally_owned)
                .then(|| self.units_at(tile).find(|u| u.owner == player).map(|u| u.id))
                .flatten();
            if let Some(unit) = unit {
                self.structures[i].owner = Some(player);
                self.log(Event::StructureTaken { player, unit, tile, kind });
            }
        }
    }

    /// True if `tile` is a productive resource tile currently harvested by at least one player building.
    pub fn is_harvested_resource_tile(&self, tile: TileId) -> bool {
        let info = self.board.tile(tile);
        info.is_productive()
            && self.structure_at(tile).is_none()
            && info.vertices.iter().any(|&v| self.building(v).is_some())
    }

    pub(super) fn advance_bandits(&mut self, rng: &mut Rng) {
        let round = self.round;
        let mods = self.seasonal_modifiers();
        let drawn = self.structure_draws();
        let ids: Vec<RobberId> = self.robbers.iter().map(|r| r.id).collect();
        for robber in ids {
            let Some(&Robber { tile: from, frozen_through_round, .. }) = self.robber(robber) else { continue };
            if !self.scripted_robber_path.is_empty() {
                let next = self.scripted_robber_path[0];
                if self.robber_may_enter(next) {
                    self.scripted_robber_path.remove(0);
                    self.robbers.iter_mut().find(|r| r.id == robber).expect("standing").tile = next;
                    self.log(Event::RobberWandered { robber, from, to: next });
                    self.robber_landed(next);
                }
                continue;
            }
            if frozen_through_round >= round || self.structure_at(from).is_some() {
                continue;
            }
            let to = match drawn.iter().find(|&&(r, _)| r == robber) {
                Some(&(_, structure)) => self.toward_tile(from, structure, balance::STRUCTURE_BANDIT_STEPS, rng),
                None if mods.bandits_winter_active => self.winter_bandit_step(from, rng),
                None => {
                    let free: Vec<TileId> =
                        self.board.tile(from).neighbors.iter().copied().filter(|&t| self.robber_may_enter(t)).collect();
                    rng.pick(&free)
                }
            };
            if let Some(to) = to {
                self.robbers.iter_mut().find(|r| r.id == robber).expect("standing").tile = to;
                self.log(Event::RobberWandered { robber, from, to });
                self.robber_landed(to);
            }
        }
        let count = self.robbers.len() as u32;
        let hard_cap = self.max_robber_cap();
        let cap = self.robber_capacity().min(hard_cap);
        let (num, den) = mods.robber_spawn_chance;
        let spawn = count < hard_cap
            && round >= self.robbers_quiet_until
            && (count < balance::MIN_ROBBERS || (count < cap && rng.chance(num, den)));
        if spawn {
            let robbers: Vec<TileId> = self.robbers.iter().map(|r| r.tile).collect();
            let distances = self.tile_distances(&robbers);
            let spots: Vec<(TileId, usize)> = self
                .board
                .tile_ids()
                .filter(|&t| self.robber_may_enter(t) && self.wards_over(t).next().is_none())
                .map(|t| {
                    let mut w = if robbers.is_empty() { 1 } else { distances[t.index()].pow(2) };
                    if mods.bandits_winter_active && self.is_harvested_resource_tile(t) {
                        w = w.saturating_mul(2).max(2);
                    }
                    (t, w)
                })
                .collect();
            if let Some(tile) = pick_weighted(&spots, rng) {
                let id = RobberId(self.next_id());
                self.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
                self.log(Event::RobberSpawned { robber: id, tile });
                self.robber_landed(tile);
            }
        }
    }

    /// Winter bandit movement: aggressively converges on player-harvested resource tiles
    /// (prioritizing Food tiles on ties) and stays to disrupt collection once on one.
    fn winter_bandit_step(&self, from: TileId, rng: &mut Rng) -> Option<TileId> {
        if self.is_harvested_resource_tile(from) {
            // Remain disrupting this harvested tile most of the time, or raid an adjacent harvested tile.
            let adj_harvested: Vec<TileId> = self
                .board
                .tile(from)
                .neighbors
                .iter()
                .copied()
                .filter(|&t| self.robber_may_enter(t) && self.is_harvested_resource_tile(t))
                .collect();
            if !adj_harvested.is_empty() && rng.chance(1, 3) {
                return rng.pick(&adj_harvested);
            }
            return None;
        }
        let distances = self.tile_distances(&[from]);
        let mut targets: Vec<(usize, u8, TileId)> = self
            .board
            .tile_ids()
            .filter(|&t| t != from && self.robber_may_enter(t) && self.is_harvested_resource_tile(t))
            .map(|t| {
                let food_rank = if self.board.tile(t).resource == Resource::Food { 0 } else { 1 };
                (distances[t.index()], food_rank, t)
            })
            .filter(|&(d, _, _)| d < usize::MAX)
            .collect();
        targets.sort();
        if let Some(&(_, _, target)) = targets.first() {
            return self.toward_tile(from, target, balance::WINTER_BANDIT_STEPS, rng);
        }
        let free: Vec<TileId> =
            self.board.tile(from).neighbors.iter().copied().filter(|&t| self.robber_may_enter(t)).collect();
        rng.pick(&free)
    }

    pub(super) fn expire_and_replenish_items(&mut self, rng: &mut Rng) {
        let round = self.round;
        let (gone, kept): (Vec<Item>, Vec<Item>) =
            std::mem::take(&mut self.items).into_iter().partition(|i| i.last_round <= round);
        self.items = kept;
        for item in gone {
            self.log(Event::ItemVanished { tile: item.tile });
        }
        if !self.fixed_items {
            self.top_up_items(1, rng);
        }
    }

    fn hidden_items(&self) -> u32 {
        self.items.iter().filter(|i| !i.revealed).count() as u32
    }

    pub(super) fn top_up_items(&mut self, at_least: u32, rng: &mut Rng) {
        let active_count = self.active_players().len().max(1) as u32;
        let target = balance::ITEMS_PER_PLAYER * active_count;
        let spawn = target.saturating_sub(self.hidden_items()).max(at_least);
        let weights = self.item_weights();
        for _ in 0..spawn {
            let spots: Vec<(TileId, usize)> = self
                .board
                .tile_ids()
                .filter(|&t| self.item_may_appear(t))
                .map(|t| (t, weights[t.index()]))
                .collect();
            let Some(tile) = pick_weighted(&spots, rng) else { break };
            let kind = draw_item(rng);
            let last_round = self.round + balance::ITEM_ROUNDS;
            self.items.push(Item { tile, kind: Some(kind), revealed: false, count: 1, last_round });
            self.log(Event::ItemAppeared { tile });
        }
    }

    fn item_weights(&self) -> Vec<usize> {
        if self.units.is_empty() {
            return vec![1; self.board.tiles.len()];
        }
        let units: Vec<TileId> = self.units.iter().map(|u| u.tile).collect();
        let cap = balance::ITEM_ROUNDS as usize;
        self.tile_distances(&units).into_iter().map(|d| d.min(cap)).collect()
    }

    pub(super) fn tile_distances(&self, sources: &[TileId]) -> Vec<usize> {
        let mut dist = vec![usize::MAX; self.board.tiles.len()];
        let mut queue = VecDeque::new();
        for &t in sources {
            if dist[t.index()] == usize::MAX {
                dist[t.index()] = 0;
                queue.push_back(t);
            }
        }
        while let Some(t) = queue.pop_front() {
            for &nb in &self.board.tile(t).neighbors {
                if dist[nb.index()] == usize::MAX {
                    dist[nb.index()] = dist[t.index()] + 1;
                    queue.push_back(nb);
                }
            }
        }
        dist
    }

    pub(super) fn raise_structures(&mut self, mut kinds: Vec<StructureKind>, rng: &mut Rng) {
        let count = kinds.len().min(self.board.tiles.len());
        if count == 0 {
            return;
        }
        let tiles: Vec<TileId> = self.board.tile_ids().collect();
        let mut best: Option<(usize, Vec<TileId>)> = None;
        for _ in 0..STRUCTURE_LAYOUTS {
            let mut layout = vec![rng.pick(&tiles).expect("an island has tiles")];
            let mut closest = usize::MAX;
            while layout.len() < count {
                let distances = self.tile_distances(&layout);
                let most = tiles.iter().map(|t| distances[t.index()]).max().unwrap_or(0);
                closest = most;
                let far: Vec<TileId> = tiles.iter().copied().filter(|t| distances[t.index()] == most).collect();
                layout.push(rng.pick(&far).expect("a farthest tile"));
            }
            if best.as_ref().is_none_or(|(spread, _)| closest > *spread) {
                best = Some((closest, layout));
            }
        }
        rng.shuffle(&mut kinds);
        let layout = best.expect("at least one layout").1;
        self.structures = layout.into_iter().zip(kinds).map(|(tile, kind)| Structure::new(kind, tile)).collect();
    }

    fn structure_draws(&self) -> Vec<(RobberId, TileId)> {
        let movable: Vec<&Robber> = self
            .robbers
            .iter()
            .filter(|r| r.frozen_through_round < self.round && self.structure_at(r.tile).is_none())
            .collect();
        if movable.is_empty() {
            return Vec::new();
        }
        let mut pairs: Vec<(usize, u8, TileId, RobberId)> = Vec::new();
        for s in self.structures.iter().filter(|s| !self.occupied(s.tile)) {
            let owned_rank = if s.owner.is_some() { 0 } else { 1 };
            let distances = self.tile_distances(&[s.tile]);
            pairs.extend(movable.iter().map(|r| (distances[r.tile.index()], owned_rank, s.tile, r.id)));
        }
        pairs.sort();
        let mut drawn: Vec<(RobberId, TileId)> = Vec::new();
        for (_, _, target, robber) in pairs {
            if !drawn.iter().any(|&(r, t)| r == robber || t == target) {
                drawn.push((robber, target));
            }
        }
        drawn
    }

    fn toward_tile(&self, from: TileId, target: TileId, steps: u32, rng: &mut Rng) -> Option<TileId> {
        let distances = self.tile_distances(&[target]);
        let mut at = from;
        for _ in 0..steps {
            if at == target {
                break;
            }
            let here = distances[at.index()];
            let free: Vec<TileId> = self
                .board
                .tile(at)
                .neighbors
                .iter()
                .copied()
                .filter(|&t| t != from && self.robber_may_enter(t))
                .collect();
            let nearer: Vec<TileId> = free.iter().copied().filter(|t| distances[t.index()] < here).collect();
            let aside: Vec<TileId> = free.iter().copied().filter(|t| distances[t.index()] == here).collect();
            match rng.pick(&nearer).or_else(|| (at == from).then(|| rng.pick(&aside)).flatten()) {
                Some(next) => {
                    at = next;
                    if self.wards_over(at).next().is_some() {
                        break;
                    }
                }
                None => break,
            }
        }
        (at != from).then_some(at)
    }
}

fn draw_item(rng: &mut Rng) -> ItemKind {
    let total: u32 = balance::ITEM_WEIGHTS.iter().map(|&(_, w)| w).sum();
    let mut roll = rng.below(total as usize) as u32;
    for &(kind, weight) in &balance::ITEM_WEIGHTS {
        if roll < weight {
            return kind;
        }
        roll -= weight;
    }
    unreachable!()
}

fn pick_weighted(items: &[(TileId, usize)], rng: &mut Rng) -> Option<TileId> {
    let total: usize = items.iter().map(|&(_, w)| w).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for &(tile, weight) in items {
        if roll < weight {
            return Some(tile);
        }
        roll -= weight;
    }
    unreachable!()
}
