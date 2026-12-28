//! Exploration subsystem: replenishing items, bandits, and capturable neutral structures.

use std::collections::VecDeque;

use crate::{
    balance,
    game::{
        EarthCrack, Event, Game, Item, ItemKind, Robber, RobberKind, Season, Spell, SpiderWeb, Structure,
        StructureKind, Unit, UnitKind,
    },
    rng::Rng,
    types::{EdgeId, PlayerId, Resource, Resources, RobberId, TileId, UnitId, VertexId},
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
                let bandit_count = self.robbers.iter().filter(|r| r.kind == RobberKind::Bandit).count() as u32;
                if bandit_count < self.max_robber_cap() {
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
                        self.robbers.push(Robber::bandit(robber, at));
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
        let Some((robber, raids)) = self.robber_at(tile).map(|r| (r.id, r.kind.raids_tiles())) else {
            return;
        };
        if !raids {
            return;
        }
        if let Some(i) = self.items.iter().position(|it| it.tile == tile) {
            self.items.remove(i);
            self.log(Event::ItemStolen { tile });
        }
        if let Some(st) = self.structures.iter_mut().find(|s| s.tile == tile) {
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

    /// Marks structures where `player` ends their turn with a non-webbed unit standing on the tile
    /// (unless already owned by `player` or an ally) so capture completes at `player`'s next turn start.
    pub(super) fn begin_structure_captures(&mut self, player: PlayerId) {
        for i in 0..self.structures.len() {
            let tile = self.structures[i].tile;
            let owner = self.structures[i].owner;
            let has_unit = self.units_at(tile).any(|u| u.owner == player && !u.is_webbed());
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
                .then(|| self.units_at(tile).find(|u| u.owner == player && !u.is_webbed()).map(|u| u.id))
                .flatten();
            if let Some(unit) = unit {
                self.structures[i].owner = Some(player);
                self.log(Event::StructureTaken { player, unit, tile, kind });
            }
        }
    }

    /// Snares `units` entering a spider web on `tile`, consuming the ambient web into
    /// a 2-turn stasis cocoon on each trapped unit.
    pub(super) fn snare_units_in_web(&mut self, player: PlayerId, units: &[UnitId], tile: TileId) {
        self.spider_webs.retain(|w| w.tile != tile);
        for &uid in units {
            if let Some(u) = self.units.iter_mut().find(|u| u.id == uid) {
                u.webbed_turns = balance::SPIDER_WEB_STUCK_TURNS;
                u.ap = 0;
                u.action_ready = false;
                u.move_anchor = None;
            }
            self.log(Event::UnitWebbed {
                player,
                unit: uid,
                tile,
                turns: balance::SPIDER_WEB_STUCK_TURNS,
            });
        }
    }

    /// Applies `damage` to an unoccupied spider web on `tile`, destroying it at 0 HP.
    pub(super) fn damage_spider_web(&mut self, by: PlayerId, tile: TileId, damage: u32) {
        let Some(i) = self.spider_webs.iter().position(|w| w.tile == tile) else { return };
        let hp_left = self.spider_webs[i].hp.saturating_sub(damage);
        self.spider_webs[i].hp = hp_left;
        if let Some(pl) = self.players.get_mut(by.index()) {
            pl.stats.damage_dealt += damage;
        }
        self.log(Event::SpiderWebDamaged { tile, damage, hp_left });
        if hp_left == 0 {
            self.spider_webs.remove(i);
            self.log(Event::SpiderWebDestroyed { by: Some(by), tile });
        }
    }

    /// Expires old spider webs and gradually shrinks/seals Stone Giant seismic cracks at end of round.
    pub(super) fn expire_webs_and_cracks(&mut self, round: u32) {
        let mut faded_webs = Vec::new();
        self.spider_webs.retain(|w| {
            if w.last_round <= round {
                faded_webs.push(w.tile);
                false
            } else {
                true
            }
        });
        for tile in faded_webs {
            self.log(Event::SpiderWebFaded { tile });
        }

        let mut sealed = Vec::new();
        let mut shrunk = Vec::new();
        self.earth_cracks.retain_mut(|crack| {
            crack.rounds_remaining = crack.rounds_remaining.saturating_sub(1);
            if crack.rounds_remaining == 0 {
                sealed.push((crack.id, crack.edges.clone()));
                false
            } else {
                shrunk.push((crack.id, crack.edges.clone(), crack.rounds_remaining, crack.total_rounds));
                true
            }
        });
        for (crack_id, edges, rounds_remaining, total_rounds) in shrunk {
            self.log(Event::EarthCrackShrunk { crack_id, edges, rounds_remaining, total_rounds });
        }
        for (crack_id, edges) in sealed {
            self.log(Event::EarthCrackSealed { crack_id, edges });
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
            let Some(&Robber { kind, tile: from, frozen_through_round, ability_ready_round, .. }) =
                self.robber(robber)
            else {
                continue;
            };
            if kind == RobberKind::Bandit && !self.scripted_robber_path.is_empty() {
                let next = self.scripted_robber_path[0];
                if self.robber_may_enter(next) {
                    self.scripted_robber_path.remove(0);
                    self.robbers.iter_mut().find(|r| r.id == robber).expect("standing").tile = next;
                    self.log(Event::RobberWandered { robber, from, to: next });
                    self.robber_landed(next);
                }
                continue;
            }
            if frozen_through_round >= round {
                continue;
            }
            match kind {
                RobberKind::Bandit => {
                    if self.structure_at(from).is_some() {
                        continue;
                    }
                    let to = match drawn.iter().find(|&&(r, _)| r == robber) {
                        Some(&(_, structure)) => {
                            self.toward_tile(from, structure, balance::STRUCTURE_BANDIT_STEPS, false, rng)
                        }
                        None if mods.bandits_winter_active => self.winter_bandit_step(from, rng),
                        None => {
                            let free: Vec<TileId> = self
                                .board
                                .tile(from)
                                .neighbors
                                .iter()
                                .copied()
                                .filter(|&t| {
                                    self.robber_may_enter(t) && !self.are_tiles_separated_by_crack(from, t)
                                })
                                .collect();
                            rng.pick(&free)
                        }
                    };
                    if let Some(to) = to {
                        self.robbers.iter_mut().find(|r| r.id == robber).expect("standing").tile = to;
                        self.log(Event::RobberWandered { robber, from, to });
                        self.robber_landed(to);
                    }
                }
                RobberKind::Spider => {
                    self.advance_spider(robber, from, ability_ready_round, rng);
                }
                RobberKind::StoneGiant => {
                    self.advance_stone_giant(robber, from, ability_ready_round, rng);
                }
            }
        }

        // 1. Classic Bandit spawning (all seasons, boosted in Winter).
        let bandit_count = self.robbers.iter().filter(|r| r.kind == RobberKind::Bandit).count() as u32;
        let hard_cap = self.max_robber_cap();
        let cap = self.robber_capacity().min(hard_cap);
        let (num, den) = mods.robber_spawn_chance;
        let spawn = bandit_count < hard_cap
            && round >= self.robbers_quiet_until
            && (bandit_count < balance::MIN_ROBBERS || (bandit_count < cap && rng.chance(num, den)));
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
                self.robbers.push(Robber::bandit(id, tile));
                self.log(Event::RobberSpawned { robber: id, tile });
                self.robber_landed(tile);
            }
        }

        // 2. Giant Spider spawning (Autumn only; existing Spiders linger off-season).
        if self.season.current == Season::Autumn
            && round >= self.robbers_quiet_until
            && round >= self.spiders_quiet_until
        {
            let spider_count = self.robbers.iter().filter(|r| r.kind == RobberKind::Spider).count() as u32;
            let spider_cap = self.max_spider_cap();
            let (s_num, s_den) = if spider_count == 0 {
                balance::SPIDER_SPAWN_CHANCE
            } else {
                balance::SPIDER_EXTRA_SPAWN_CHANCE
            };
            if spider_count < spider_cap && rng.chance(s_num, s_den) {
                if let Some(tile) = self.pick_seasonal_creature_spawn(rng) {
                    let id = RobberId(self.next_id());
                    let ready = round + balance::SPIDER_ROAM_ROUNDS;
                    self.robbers.push(Robber::new(id, RobberKind::Spider, tile, ready));
                    self.log(Event::RobberSpawned { robber: id, tile });
                    self.robber_landed(tile);
                }
            }
        }

        // 3. Stone Giant spawning (Summer only; existing Stone Giants linger off-season).
        if self.season.current == Season::Summer
            && round >= self.robbers_quiet_until
            && round >= self.stone_giants_quiet_until
        {
            let giant_count = self.robbers.iter().filter(|r| r.kind == RobberKind::StoneGiant).count() as u32;
            let giant_cap = self.max_stone_giant_cap();
            let (g_num, g_den) = if giant_count == 0 {
                balance::STONE_GIANT_SPAWN_CHANCE
            } else {
                balance::STONE_GIANT_EXTRA_SPAWN_CHANCE
            };
            if giant_count < giant_cap && rng.chance(g_num, g_den) {
                if let Some(tile) = self.pick_seasonal_creature_spawn(rng) {
                    let id = RobberId(self.next_id());
                    let ready = round + balance::STONE_GIANT_ROAM_ROUNDS;
                    self.robbers.push(Robber::new(id, RobberKind::StoneGiant, tile, ready));
                    self.log(Event::RobberSpawned { robber: id, tile });
                    self.robber_landed(tile);
                }
            }
        }
    }

    fn pick_seasonal_creature_spawn(&self, rng: &mut Rng) -> Option<TileId> {
        let scores = self.midfield_tile_scores();
        let robbers: Vec<TileId> = self.robbers.iter().map(|r| r.tile).collect();
        let distances = self.tile_distances(&robbers);
        let spots: Vec<(TileId, usize)> = self
            .board
            .tile_ids()
            .filter(|&t| {
                self.robber_may_enter(t)
                    && self.wards_over(t).next().is_none()
                    && self.structure_at(t).is_none()
                    && self.tile_building(t).is_none()
            })
            .map(|t| {
                let spread = if robbers.is_empty() { 2 } else { distances[t.index()].min(4).max(1) };
                let midfield_bonus = 16usize.saturating_sub(scores[t.index()].min(15));
                (t, spread * midfield_bonus.max(1))
            })
            .collect();
        pick_weighted(&spots, rng)
    }

    /// Scores every tile on the island for how strongly it sits *between* rival players
    /// (lower score = more central between rival territories).
    pub(super) fn midfield_tile_scores(&self) -> Vec<usize> {
        let mut active_anchors: Vec<(PlayerId, Vec<TileId>)> = Vec::new();
        for p in self.active_players() {
            let mut anchors: Vec<TileId> = self
                .board
                .vertices
                .iter()
                .filter(|v| self.building(v.id).is_some_and(|b| b.owner == p))
                .flat_map(|v| v.tiles.iter().copied())
                .collect();
            if anchors.is_empty() {
                anchors.extend(self.units.iter().filter(|u| u.owner == p).map(|u| u.tile));
            }
            anchors.sort();
            anchors.dedup();
            if !anchors.is_empty() {
                active_anchors.push((p, anchors));
            }
        }
        let n = self.board.tiles.len();
        if active_anchors.len() < 2 {
            // Fallback: prefer inland center tiles.
            return (0..n)
                .map(|i| {
                    let t = &self.board.tiles[i];
                    let dist0 = ((t.q.abs() + t.r.abs() + (t.q + t.r).abs()) / 2) as usize;
                    let coast = if t.neighbors.len() < 3 { 4 } else { 0 };
                    dist0 * 2 + coast
                })
                .collect();
        }
        let dists: Vec<(PlayerId, Vec<usize>)> =
            active_anchors.iter().map(|(p, a)| (*p, self.tile_distances(a))).collect();
        (0..n)
            .map(|i| {
                let mut best_pair = usize::MAX;
                for a in 0..dists.len() {
                    for b in (a + 1)..dists.len() {
                        let (pa, da_vec) = &dists[a];
                        let (pb, db_vec) = &dists[b];
                        let same_team = self.are_allies(*pa, *pb);
                        let da = da_vec[i];
                        let db = db_vec[i];
                        if da == usize::MAX || db == usize::MAX {
                            continue;
                        }
                        let diff = da.abs_diff(db);
                        let sum = da + db;
                        let edge_touch_pen = if da == 0 || db == 0 { 5 } else { 0 };
                        let team_pen = if same_team { 10 } else { 0 };
                        let score = diff * 3 + sum * 2 + edge_touch_pen + team_pen;
                        if score < best_pair {
                            best_pair = score;
                        }
                    }
                }
                let coast_pen = if self.board.tiles[i].neighbors.len() < 3 { 4 } else { 0 };
                best_pair.saturating_add(coast_pen)
            })
            .collect()
    }

    fn spider_web_eligible(&self, tile: TileId) -> bool {
        self.spider_web_at(tile).is_none()
            && self.units_at(tile).next().is_none()
            && self.structure_at(tile).is_none()
            && self.tile_building(tile).is_none()
            && self.item_at(tile).is_none()
    }

    fn advance_spider(&mut self, robber: RobberId, from: TileId, ability_ready_round: u32, rng: &mut Rng) {
        let round = self.round;
        let scores = self.midfield_tile_scores();

        // Candidate midfield tiles where a web can be spun.
        let mut candidates: Vec<(usize, TileId)> = self
            .board
            .tile_ids()
            .filter(|&t| {
                (t == from || self.robber_may_enter(t))
                    && self.spider_web_eligible(t)
                    && self.wards_over(t).next().is_none()
            })
            .map(|t| (scores[t.index()], t))
            .collect();
        candidates.sort();

        let best_score = candidates.first().map(|&(s, _)| s).unwrap_or(usize::MAX);

        // If ready to spin and currently standing on a good midfield tile (within 2 pts of best),
        // spin the web here and skitter onto a free adjacent tile.
        if round >= ability_ready_round
            && self.spider_web_eligible(from)
            && scores[from.index()] <= best_score.saturating_add(3)
        {
            let free_escape: Vec<TileId> = self
                .board
                .tile(from)
                .neighbors
                .iter()
                .copied()
                .filter(|&t| self.robber_may_enter(t) && !self.are_tiles_separated_by_crack(from, t))
                .collect();
            if let Some(escape) = rng.pick(&free_escape) {
                let last_round = round + balance::SPIDER_WEB_DURATION_ROUNDS;
                self.spider_webs.push(SpiderWeb {
                    tile: from,
                    hp: balance::SPIDER_WEB_HP,
                    last_round,
                });
                let cooldown = if self.season.current == Season::Autumn {
                    balance::SPIDER_WEB_COOLDOWN_AUTUMN
                } else {
                    balance::SPIDER_WEB_COOLDOWN_OFFSEASON
                };
                if let Some(r) = self.robbers.iter_mut().find(|r| r.id == robber) {
                    r.tile = escape;
                    r.ability_ready_round = round + cooldown;
                }
                self.log(Event::SpiderWebSpun { robber, tile: from, last_round });
                self.log(Event::RobberWandered { robber, from, to: escape });
                self.robber_landed(escape);
                return;
            }
        }

        // Otherwise roam toward the midfield target (or wander while still in initial roam phase).
        let to = if round >= ability_ready_round {
            let near_best: Vec<TileId> = candidates
                .iter()
                .filter(|&&(s, t)| t != from && s <= best_score.saturating_add(2))
                .map(|&(_, t)| t)
                .collect();
            if let Some(target) = rng.pick(&near_best) {
                self.toward_tile(from, target, 1, false, rng)
            } else {
                None
            }
        } else {
            // Roaming phase: loosely drift toward midfield or random neighbor.
            let near_best: Vec<TileId> = candidates
                .iter()
                .filter(|&&(s, t)| t != from && s <= best_score.saturating_add(4))
                .map(|&(_, t)| t)
                .collect();
            if !near_best.is_empty() && rng.chance(2, 3) {
                rng.pick(&near_best).and_then(|target| self.toward_tile(from, target, 1, false, rng))
            } else {
                None
            }
        }
        .or_else(|| {
            let free: Vec<TileId> = self
                .board
                .tile(from)
                .neighbors
                .iter()
                .copied()
                .filter(|&t| self.robber_may_enter(t) && !self.are_tiles_separated_by_crack(from, t))
                .collect();
            rng.pick(&free)
        });

        if let Some(to) = to {
            if let Some(r) = self.robbers.iter_mut().find(|r| r.id == robber) {
                r.tile = to;
            }
            self.log(Event::RobberWandered { robber, from, to });
            self.robber_landed(to);
        }
    }

    fn crack_edge_eligible(&self, edge: EdgeId) -> bool {
        let info = self.board.edge(edge);
        info.tiles.len() == 2
            && !self.is_edge_cracked(edge)
            && self.road(edge).is_none()
            && info.vertices.iter().all(|&v| self.building(v).is_none())
    }

    /// Verifies that all tiles on the board remain in a single connected component if `extra_cracked`
    /// edges are treated as impassable alongside existing `self.earth_cracks`.
    pub(super) fn board_connected_with_cracks(&self, extra_cracked: &[EdgeId]) -> bool {
        let n = self.board.tiles.len();
        if n <= 1 {
            return true;
        }
        let mut seen = vec![false; n];
        let mut queue = VecDeque::new();
        seen[0] = true;
        queue.push_back(TileId(0));
        let mut visited = 1usize;
        while let Some(cur) = queue.pop_front() {
            for &nb in &self.board.tile(cur).neighbors {
                if seen[nb.index()] {
                    continue;
                }
                let blocked = self.shared_edge(cur, nb).is_some_and(|e| {
                    self.is_edge_cracked(e) || extra_cracked.contains(&e)
                });
                if !blocked {
                    seen[nb.index()] = true;
                    visited += 1;
                    queue.push_back(nb);
                }
            }
        }
        visited == n
    }

    /// Builds a contiguous 3–4 edge crack line starting from an eligible edge touching `origin`,
    /// preferring edges between players, zigzagging forward instead of curling around one tile,
    /// and never disconnecting the island.
    fn plan_stone_giant_crack(&self, origin: TileId, scores: &[usize], rng: &mut Rng) -> Option<Vec<EdgeId>> {
        let mut start_edges: Vec<(usize, EdgeId)> = self
            .board
            .tile(origin)
            .edges
            .iter()
            .copied()
            .filter(|&e| self.crack_edge_eligible(e))
            .map(|e| {
                let ts = &self.board.edge(e).tiles;
                let s = (scores[ts[0].index()] + scores[ts[1].index()]) / 2;
                (s, e)
            })
            .collect();
        start_edges.sort();
        if start_edges.is_empty() {
            return None;
        }
        let best_s = start_edges[0].0;
        let top_starts: Vec<EdgeId> = start_edges
            .into_iter()
            .filter(|&(s, _)| s <= best_s.saturating_add(2))
            .map(|(_, e)| e)
            .collect();
        let first = rng.pick(&top_starts)?;

        let desired_len = if rng.chance(1, 2) {
            balance::EARTH_CRACK_MAX_EDGES
        } else {
            balance::EARTH_CRACK_MIN_EDGES
        };

        let mut chain = vec![first];
        while chain.len() < desired_len {
            // Find current open tip vertices so we can score how straight/outward each extension is.
            let mut open_tips: Vec<VertexId> = Vec::new();
            for &ce in &chain {
                for &v in &self.board.edge(ce).vertices {
                    let deg = chain.iter().filter(|&&e| self.board.edge(e).vertices.contains(&v)).count();
                    if deg == 1 && !open_tips.contains(&v) {
                        open_tips.push(v);
                    }
                }
            }

            // Extend from either open end of the chain, preferring straight-ish zigzag lines
            // (avoiding wrapping 3 edges around a single hex) between rival players.
            let mut next_candidates: Vec<(usize, EdgeId)> = Vec::new();
            for &v in &open_tips {
                let far_tip = open_tips.iter().copied().find(|&o| o != v).unwrap_or(v);
                let fv = self.board.vertex(far_tip);
                for &cand in &self.board.vertex(v).edges {
                    if chain.contains(&cand) || !self.crack_edge_eligible(cand) {
                        continue;
                    }
                    // Avoid closing a loop (both endpoints already in chain).
                    let [ca, cb] = self.board.edge(cand).vertices;
                    let other_v = if ca == v { cb } else { ca };
                    if chain.iter().any(|&ce| self.board.edge(ce).vertices.contains(&other_v)) {
                        continue;
                    }
                    let mut trial = chain.clone();
                    trial.push(cand);
                    if !self.board_connected_with_cracks(&trial) {
                        continue;
                    }
                    let ts = &self.board.edge(cand).tiles;
                    let midfield_s = (scores[ts[0].index()] + scores[ts[1].index()]) / 2;
                    // Penalize curling around the same hex tile (prefer zigzagging forward).
                    let max_tile_wraps = ts
                        .iter()
                        .map(|&t| chain.iter().filter(|&&ce| self.board.edge(ce).tiles.contains(&t)).count())
                        .max()
                        .unwrap_or(0);
                    let wrap_pen = if max_tile_wraps >= 2 { 14 } else if max_tile_wraps == 1 { 3 } else { 0 };
                    // Reward extending farther from the opposite tip of the crack (straighter line!).
                    // In our hex lattice (x = sqrt(3)/2, y = 1/2), isotropic 4*dist^2 = 3*dx^2 + dy^2.
                    let ov = self.board.vertex(other_v);
                    let dx = ov.x - fv.x;
                    let dy = ov.y - fv.y;
                    let d2 = (3 * dx * dx + dy * dy) as usize;
                    let straight_pen = 64usize.saturating_sub(d2.min(64)) / 3;
                    next_candidates.push((midfield_s + wrap_pen + straight_pen, cand));
                }
            }
            next_candidates.sort();
            next_candidates.dedup_by_key(|&mut (_, e)| e);
            let Some(&(best_ns, _)) = next_candidates.first() else {
                break;
            };
            let pool: Vec<EdgeId> = next_candidates
                .into_iter()
                .filter(|&(s, _)| s <= best_ns.saturating_add(2))
                .map(|(_, e)| e)
                .collect();
            let Some(chosen) = rng.pick(&pool) else { break };
            // Keep chain in contiguous vertex order.
            let [ca, cb] = self.board.edge(chosen).vertices;
            let last_vs = self.board.edge(*chain.last().unwrap()).vertices;
            if last_vs.contains(&ca) || last_vs.contains(&cb) {
                chain.push(chosen);
            } else {
                chain.insert(0, chosen);
            }
        }

        if chain.len() >= balance::EARTH_CRACK_MIN_EDGES && self.board_connected_with_cracks(&chain) {
            Some(chain)
        } else {
            None
        }
    }

    fn advance_stone_giant(&mut self, robber: RobberId, from: TileId, ability_ready_round: u32, rng: &mut Rng) {
        let round = self.round;
        let scores = self.midfield_tile_scores();

        // Find tiles adjacent to at least one clean crackable edge, preferring midfield tiles.
        let mut candidates: Vec<(usize, TileId)> = self
            .board
            .tile_ids()
            .filter(|&t| {
                (t == from || self.robber_may_enter(t))
                    && self.wards_over(t).next().is_none()
                    && self.board.tile(t).edges.iter().any(|&e| self.crack_edge_eligible(e))
            })
            .map(|t| (scores[t.index()], t))
            .collect();
        candidates.sort();
        let best_score = candidates.first().map(|&(s, _)| s).unwrap_or(usize::MAX);

        // Move 1 step toward midfield (Stone Giants can step over cracks).
        let to = {
            let near_best: Vec<TileId> = candidates
                .iter()
                .filter(|&&(s, t)| t != from && s <= best_score.saturating_add(3))
                .map(|&(_, t)| t)
                .collect();
            let step = if !near_best.is_empty() && (round >= ability_ready_round || rng.chance(2, 3)) {
                rng.pick(&near_best).and_then(|target| self.toward_tile(from, target, 1, true, rng))
            } else {
                None
            };
            step.or_else(|| {
                let free: Vec<TileId> =
                    self.board.tile(from).neighbors.iter().copied().filter(|&t| self.robber_may_enter(t)).collect();
                rng.pick(&free)
            })
        };

        let mut at = from;
        if let Some(dest) = to {
            if let Some(r) = self.robbers.iter_mut().find(|r| r.id == robber) {
                r.tile = dest;
            }
            self.log(Event::RobberWandered { robber, from, to: dest });
            self.robber_landed(dest);
            if self.robber(robber).is_none() {
                return;
            }
            at = dest;
        }

        // If stomp is ready and giant is near midfield, try to crack 2–3 edges!
        if round >= ability_ready_round && scores[at.index()] <= best_score.saturating_add(4) {
            if let Some(edges) = self.plan_stone_giant_crack(at, &scores, rng) {
                let crack_id = self.next_id();
                let total = balance::EARTH_CRACK_DURATION_ROUNDS;
                self.earth_cracks.push(EarthCrack {
                    id: crack_id,
                    edges: edges.clone(),
                    created_round: round,
                    total_rounds: total,
                    rounds_remaining: total,
                });
                let cooldown = if self.season.current == Season::Summer {
                    balance::STONE_GIANT_STOMP_COOLDOWN_SUMMER
                } else {
                    balance::STONE_GIANT_STOMP_COOLDOWN_OFFSEASON
                };
                if let Some(r) = self.robbers.iter_mut().find(|r| r.id == robber) {
                    r.ability_ready_round = round + cooldown;
                }
                self.log(Event::StoneGiantStomped { robber, tile: at, crack_id, edges });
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
                .filter(|&t| {
                    self.robber_may_enter(t)
                        && !self.are_tiles_separated_by_crack(from, t)
                        && self.is_harvested_resource_tile(t)
                })
                .collect();
            if !adj_harvested.is_empty() && rng.chance(1, 3) {
                return rng.pick(&adj_harvested);
            }
            return None;
        }
        let distances = self.tile_distances_respecting_cracks(&[from]);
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
            return self.toward_tile(from, target, balance::WINTER_BANDIT_STEPS, false, rng);
        }
        let free: Vec<TileId> = self
            .board
            .tile(from)
            .neighbors
            .iter()
            .copied()
            .filter(|&t| self.robber_may_enter(t) && !self.are_tiles_separated_by_crack(from, t))
            .collect();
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

    pub(super) fn tile_distances_respecting_cracks(&self, sources: &[TileId]) -> Vec<usize> {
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
                if dist[nb.index()] == usize::MAX && !self.are_tiles_separated_by_crack(t, nb) {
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
            .filter(|r| {
                r.kind.raids_tiles() && r.frozen_through_round < self.round && self.structure_at(r.tile).is_none()
            })
            .collect();
        if movable.is_empty() {
            return Vec::new();
        }
        let mut pairs: Vec<(usize, u8, TileId, RobberId)> = Vec::new();
        for s in self.structures.iter().filter(|s| !self.occupied(s.tile)) {
            let owned_rank = if s.owner.is_some() { 0 } else { 1 };
            let distances = self.tile_distances_respecting_cracks(&[s.tile]);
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

    fn toward_tile(
        &self,
        from: TileId,
        target: TileId,
        steps: u32,
        ignore_cracks: bool,
        rng: &mut Rng,
    ) -> Option<TileId> {
        let distances = if ignore_cracks {
            self.tile_distances(&[target])
        } else {
            self.tile_distances_respecting_cracks(&[target])
        };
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
                .filter(|&t| {
                    t != from
                        && self.robber_may_enter(t)
                        && (ignore_cracks || !self.are_tiles_separated_by_crack(at, t))
                })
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
