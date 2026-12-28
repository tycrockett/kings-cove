//! Shared topology, placement, camera-focus, and AI helpers for Story Mode scenarios.

use std::collections::VecDeque;

use crate::{
    Action, Building, BuildingKind, EdgeId, Faction, Game, Phase, PlayerColor, PlayerId, Resource, Rng, Road, Robber,
    RobberId, Structure, StructureKind, TeamId, TileBuilding, TileBuildingKind, TileId, Unit, UnitId, UnitKind,
    VertexId, balance, board::Board, bot,
};

use super::HUMAN_SEAT;

pub fn clean_player_name(player_name: &str) -> String {
    if player_name.trim().is_empty() { "Commander".to_owned() } else { player_name.trim().to_owned() }
}

pub fn set_tile(b: &mut Board, idx: usize, resource: Resource, rich: bool, barren: bool, plains: bool) {
    let t = &mut b.tiles[idx];
    t.resource = resource;
    t.rich = rich;
    t.barren = barren;
    t.plains = plains;
}

/// Paints a balanced cyclic resource palette across every tile of `board` so bespoke
/// islands only need to override key landmarks.
pub fn paint_default_resources(board: &mut Board) {
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
        t.plains = false;
    }
}

pub fn make_scenario_game(
    board: Board,
    seats: &[(&str, TeamId, PlayerColor, Faction)],
) -> Game {
    let names: Vec<String> = seats.iter().map(|(n, _, _, _)| (*n).to_owned()).collect();
    let teams: Vec<TeamId> = seats.iter().map(|(_, t, _, _)| *t).collect();
    let colors: Vec<PlayerColor> = seats.iter().map(|(_, _, c, _)| *c).collect();
    let factions: Vec<Faction> = seats.iter().map(|(_, _, _, f)| *f).collect();
    let mut game = Game::with_board_teams_colors_and_factions(&names, &teams, &colors, &factions, board);
    game.phase = Phase::Playing;
    game.current = HUMAN_SEAT;
    game.round = 1;
    game.robbers.clear();
    game.items.clear();
    game.structures.clear();
    game
}

/// Returns the first vertex shared by all tile indices in `tiles`.
pub fn vertex_shared_by(g: &Game, tiles: &[usize]) -> VertexId {
    g.board
        .vertices
        .iter()
        .find(|v| tiles.iter().all(|&t| v.tiles.contains(&TileId(t as u16))))
        .map(|v| v.id)
        .unwrap_or_else(|| panic!("no vertex shared by tiles {tiles:?}"))
}

fn other_vertex(g: &Game, e: EdgeId, v: VertexId) -> VertexId {
    let edge = g.board.edge(e);
    if edge.vertices[0] == v { edge.vertices[1] } else { edge.vertices[0] }
}

/// Returns a deterministic vertex on `tile_idx` that has no building within 1 edge
/// of existing buildings (or falls back to the tile's `preferred_corner`).
pub fn safe_vertex_on(g: &Game, tile_idx: usize, preferred_corner: usize) -> VertexId {
    let verts = g.board.tiles[tile_idx].vertices;
    for offset in 0..6 {
        let v = verts[(preferred_corner + offset) % 6];
        let clear = g.building(v).is_none()
            && g.board.vertex(v).edges.iter().all(|&e| {
                let other = other_vertex(g, e, v);
                g.building(other).is_none()
            });
        if clear {
            return v;
        }
    }
    verts[preferred_corner % 6]
}

/// Lays owned roads along the shortest vertex path from `start` to `goal`.
pub fn lay_road_path(g: &mut Game, owner: PlayerId, start: VertexId, goal: VertexId) {
    if start == goal {
        return;
    }
    let n = g.board.vertices.len();
    let mut prev: Vec<Option<(VertexId, EdgeId)>> = vec![None; n];
    let mut visited = vec![false; n];
    let mut q = VecDeque::new();
    visited[start.index()] = true;
    q.push_back(start);
    while let Some(cur) = q.pop_front() {
        if cur == goal {
            break;
        }
        for &e in &g.board.vertex(cur).edges {
            let nxt = other_vertex(g, e, cur);
            if !visited[nxt.index()] {
                visited[nxt.index()] = true;
                prev[nxt.index()] = Some((cur, e));
                q.push_back(nxt);
            }
        }
    }
    let mut cur = goal;
    while let Some((p, e)) = prev[cur.index()] {
        if g.roads[e.index()].is_none() {
            g.roads[e.index()] = Some(Road { owner, hp: balance::ROAD_HP });
        }
        cur = p;
    }
}

pub fn place_settlement(g: &mut Game, owner: PlayerId, v: VertexId, kind: BuildingKind) -> VertexId {
    g.buildings[v.index()] = Some(Building::new(owner, kind));
    v
}

pub fn place_tile_building(g: &mut Game, owner: PlayerId, tile: TileId, kind: TileBuildingKind) {
    g.tile_buildings[tile.index()] = Some(TileBuilding::new(owner, kind));
}

pub fn place_unit(g: &mut Game, owner: PlayerId, kind: UnitKind, tile: TileId) -> UnitId {
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut u = Unit::new(id, owner, kind, tile);
    u.ap = g.unit_max_ap_for(&u);
    u.action_ready = true;
    g.units.push(u);
    id
}

pub fn place_tethered_minion(
    g: &mut Game,
    owner: PlayerId,
    kind: UnitKind,
    tile: TileId,
    necro_id: UnitId,
) -> UnitId {
    let id = place_unit(g, owner, kind, tile);
    if let Some(u) = g.units.iter_mut().find(|u| u.id == id) {
        u.recruit_origin = Some(crate::RecruitOrigin::Necromancer(necro_id));
    }
    id
}

pub fn place_structure(g: &mut Game, tile: TileId, kind: StructureKind, owner: Option<PlayerId>) {
    g.board.tiles[tile.index()].barren = true;
    g.board.tiles[tile.index()].rich = false;
    g.board.tiles[tile.index()].plains = false;
    g.structures.push(Structure { tile, kind, owner, capturing: None });
}

pub fn place_robber(g: &mut Game, tile: TileId, frozen_through_round: u32) -> RobberId {
    let id = RobberId(g.next_piece_id);
    g.next_piece_id += 1;
    g.robbers.push(Robber {
        id,
        kind: crate::RobberKind::Bandit,
        tile,
        hp: balance::ROBBER_HP,
        frozen_through_round,
        ability_ready_round: 0,
    });
    id
}

/// Runs the engine AI for one full turn of `seat`, resolving any trade offers cleanly
/// and guaranteeing the turn ends even in edge cases.
pub fn play_bot_seat(game: &mut Game, seat: PlayerId, style: bot::Style, rng: &mut Rng) {
    if !matches!(game.phase, Phase::Playing) || game.current != seat {
        return;
    }
    for _ in 0..8 {
        if !matches!(game.phase, Phase::Playing) || game.current != seat {
            return;
        }
        match bot::play_turn(game, seat, style, rng) {
            Ok(bot::Turn::Over) => return,
            Ok(bot::Turn::Waiting) => {
                for i in 0..game.players.len() {
                    let pid = PlayerId(i as u8);
                    if pid != seat {
                        bot::answer_trade(game, pid, style, rng);
                    }
                }
            }
            Err(_) => break,
        }
    }
    if matches!(game.phase, Phase::Playing) && game.current == seat {
        let _ = game.apply(seat, Action::EndTurn, rng);
    }
}

/// Finds the first enemy corner settlement vertex (if any) for guidance focus.
pub fn first_enemy_building(game: &Game) -> Option<(VertexId, TileId)> {
    game.buildings
        .iter()
        .enumerate()
        .find_map(|(vi, slot)| {
            let b = slot.as_ref()?;
            if !game.are_allies(b.owner, HUMAN_SEAT) {
                let v = VertexId(vi as u16);
                let tile = game.board.vertex(v).tiles.first().copied()?;
                Some((v, tile))
            } else {
                None
            }
        })
}

/// Counts living enemy corner buildings remaining on the board.
pub fn enemy_building_count(game: &Game) -> usize {
    game.buildings
        .iter()
        .flatten()
        .filter(|b| !game.are_allies(b.owner, HUMAN_SEAT))
        .count()
}

/// Counts enemy players who still have at least one corner building.
pub fn living_enemy_count(game: &Game) -> usize {
    (0..game.players.len())
        .map(|i| PlayerId(i as u8))
        .filter(|&p| !game.are_allies(p, HUMAN_SEAT) && !game.players[p.index()].eliminated)
        .count()
}

/// Display name of the sole remaining enemy player, if exactly one enemy survives.
pub fn sole_living_enemy_name(game: &Game) -> Option<&str> {
    let mut living = (0..game.players.len())
        .map(|i| PlayerId(i as u8))
        .filter(|&p| !game.are_allies(p, HUMAN_SEAT) && !game.players[p.index()].eliminated);
    let first = living.next()?;
    if living.next().is_some() {
        return None;
    }
    Some(game.players[first.index()].name.as_str())
}

/// Display name of the player who owns the corner building at `v`, if any.
pub fn building_owner_name(game: &Game, v: VertexId) -> Option<&str> {
    let owner = game.building(v)?.owner;
    game.players.get(owner.index()).map(|p| p.name.as_str())
}

/// Formats a clean possessive (`"Halvar's"`, `"Hired Corsairs'"`).
pub fn possessive(name: &str) -> String {
    if name.ends_with('s') { format!("{name}'") } else { format!("{name}'s") }
}
