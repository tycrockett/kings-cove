//! Practice matches, for trying the client alone during development: the
//! player against a rival the server plays (it simply passes), dealt into the
//! middle of a game so every kind of piece is on the board from the first turn.

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Phase, PlayerId, RecruitOrigin, Rng, RuleError, TileBuilding,
    TileBuildingKind, TileId, Unit, UnitId, UnitKind, VertexId, balance,
    balance::{Amount, Settings},
};

/// The rival's name.
pub const RIVAL: &str = "Rival";

const PLAYER_STOCK: u32 = 4;
const PLAYER_MANA: u32 = 4;

/// Settings used for practice matches (shared by [`game`] and `Store::practice`).
pub fn settings() -> Settings {
    Settings { shrines: Amount::Few, mines: Amount::Few, mills: Amount::Few, ..Settings::default() }
}

/// A game of `name` against [`RIVAL`], setup done, on the player's first
/// turn: the player's first town is a castle with a Market and Armory nearby,
/// the player has a knight, a villager and a mage (plus XP and Mana), the rival
/// has a knight adjacent to fight, and a full stock of resources.
pub fn game(name: &str, rng: &mut Rng) -> Game {
    let me = PlayerId(0);
    let rival = PlayerId(1);
    let names = [name.to_owned(), RIVAL.to_owned()];
    let mut g = Game::new(&names, &settings(), rng);
    while matches!(g.phase, Phase::Setup { .. }) {
        let p = g.current;
        let corners = g.setup_vertices(p);
        let inland: Vec<VertexId> = corners.iter().copied().filter(|&v| g.board.vertex(v).tiles.len() == 3).collect();
        let v = rng.pick(if inland.is_empty() { &corners } else { &inland }).expect("a free corner");
        g.apply(p, Action::SetupBuilding(v), rng).expect("a legal corner");
        let e = rng.pick(&g.setup_edges(p)).expect("a free side");
        g.apply(p, Action::SetupRoad(e), rng).expect("a legal side");
    }

    let castle_v = g
        .buildings
        .iter()
        .position(|b| b.is_some_and(|b| b.owner == me && b.kind == BuildingKind::Town))
        .map(|i| VertexId(i as u16));
    if let Some(v) = castle_v {
        g.buildings[v.index()] = Some(Building::new(me, BuildingKind::City));
    }

    g.players[me.index()].resources =
        balance::res_mana(PLAYER_STOCK, PLAYER_STOCK, PLAYER_STOCK, PLAYER_STOCK, PLAYER_MANA);
    g.players[rival.index()].resources = balance::res(PLAYER_STOCK, PLAYER_STOCK, PLAYER_STOCK, PLAYER_STOCK);

    // Place a Market and Armory within the Castle's influence zone when spots exist.
    let mut armory_tile = None;
    if let Some(v) = castle_v {
        let spots: Vec<TileId> = g
            .board
            .castle_influence_tiles(v)
            .into_iter()
            .filter(|&t| g.board.tile(t).is_productive() && g.structure_at(t).is_none() && g.robber_at(t).is_none())
            .collect();
        if let Some(&t) = spots.first() {
            g.tile_buildings[t.index()] = Some(TileBuilding::new(me, TileBuildingKind::Market));
        }
        if let Some(&t) = spots.get(1) {
            g.tile_buildings[t.index()] = Some(TileBuilding::new(me, TileBuildingKind::Armory));
            armory_tile = Some(t);
        }
    }

    let tiles = home_tiles(&g, me);
    let knight_tiles: Vec<TileId> = tiles
        .iter()
        .copied()
        .filter(|&t| {
            g.board
                .tile(t)
                .neighbors
                .iter()
                .any(|&nb| g.can_stack_unit_on(rival, None, nb) && g.item_at(nb).is_none())
        })
        .collect();
    deploy(
        &mut g,
        me,
        UnitKind::Knight,
        armory_tile.map(RecruitOrigin::TileBuilding),
        if knight_tiles.is_empty() { &tiles } else { &knight_tiles },
        rng,
    );
    let my_knight_tile = g.units.iter().find(|u| u.owner == me && u.kind == UnitKind::Knight).map(|u| u.tile);
    let facing = my_knight_tile
        .map(|t| {
            let nbs = &g.board.tile(t).neighbors;
            let open = free_tiles(&g, nbs);
            if !open.is_empty() {
                open
            } else {
                nbs.iter()
                    .copied()
                    .filter(|&nb| g.can_stack_unit_on(rival, None, nb) && g.item_at(nb).is_none())
                    .collect()
            }
        })
        .unwrap_or_default();
    let tiles = if !facing.is_empty() { facing } else { home_tiles(&g, rival) };
    deploy(&mut g, rival, UnitKind::Knight, None, &tiles, rng);
    let tiles = home_tiles(&g, me);
    deploy(&mut g, me, UnitKind::Mage, None, &tiles, rng);
    if let Some(mage) = g.units.iter_mut().find(|u| u.owner == me && u.kind == UnitKind::Mage) {
        mage.xp = balance::MAGE_LV2_XP;
    }
    g
}

fn free_tiles(g: &Game, tiles: &[TileId]) -> Vec<TileId> {
    tiles.iter().copied().filter(|&t| !g.occupied(t) && g.item_at(t).is_none()).collect()
}

fn home_tiles(g: &Game, owner: PlayerId) -> Vec<TileId> {
    let by_settlements: Vec<TileId> = g
        .board
        .vertices
        .iter()
        .filter(|v| g.building(v.id).is_some_and(|b| b.owner == owner && b.kind.is_settlement()))
        .flat_map(|v| v.tiles.iter().copied())
        .collect();
    let near = free_tiles(g, &by_settlements);
    if !near.is_empty() {
        return near;
    }
    let by_buildings: Vec<TileId> = g
        .board
        .vertices
        .iter()
        .filter(|v| g.building(v.id).is_some_and(|b| b.owner == owner))
        .flat_map(|v| v.tiles.iter().copied())
        .collect();
    let near = free_tiles(g, &by_buildings);
    if near.is_empty() { free_tiles(g, &g.board.tile_ids().collect::<Vec<_>>()) } else { near }
}

fn deploy(
    g: &mut Game,
    owner: PlayerId,
    kind: UnitKind,
    recruit_origin: Option<RecruitOrigin>,
    tiles: &[TileId],
    rng: &mut Rng,
) {
    let Some(tile) = rng.pick(tiles) else { return };
    let id = UnitId(g.next_piece_id);
    g.next_piece_id += 1;
    let mut unit = Unit::new(id, owner, kind, tile);
    unit.recruit_origin = recruit_origin;
    if g.current == owner {
        unit.ap = g.unit_max_ap(kind);
        unit.action_ready = true;
    }
    g.units.push(unit);
}

/// The rival's turn: it passes straight back.
pub fn pass_turn(g: &mut Game, rival: PlayerId, rng: &mut Rng) -> Result<(), RuleError> {
    g.apply(rival, Action::EndTurn, rng)
}
