//! Headless UI tests for contextual per-building unit recruitment capacity:
//! - Main HUD never displays capacity indicators.
//! - Selecting a recruitment building displays `occupied/max <Units>` contextually.
//! - Exhausted local capacity disables recruitment and surfaces `Capacity full`.
//! - Upgrading Town -> Castle expands capacity (`2/2` -> `2/4`) and re-enables recruitment.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Board, Building, BuildingKind, Game, Phase, PlayerId, RecruitOrigin, Resource, TileBuilding, TileBuildingKind,
    TileId, Unit, UnitId, UnitKind, VertexId,
    balance::{self, Settings},
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };
const S: f32 = 50.0;
const HALF_SQRT3: f32 = 0.866_025_4;

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn match_view(version: u64, seat: PlayerId, game: Game) -> MatchView {
    MatchView {
        code: "ABCD".into(),
        version,
        seat,
        players: vec!["Alice".into(), "Bob".into()],
        game: Some(game),
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
        tournament: None,
    }
}

fn start_game_ui(game: Game) -> Headless {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), "bottom".to_owned()),
        ("tips".to_owned(), "off".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), game)),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Alice (you)").unwrap();
    app.settle();
    app
}

fn make_clean_game() -> Game {
    let mut board = Board::hexagon(2);
    for t in &mut board.tiles {
        t.barren = false;
        t.rich = false;
        t.resource = Resource::Iron;
    }
    let mut g = Game::with_board(&["Alice".into(), "Bob".into()], board);
    g.phase = Phase::Playing;
    g.round = 2;
    g.current = PlayerId(0);
    // Use Summer + Heatwave so production, recruitment capacity, and military upkeep are all at exact baseline;
    // seasonal modifiers are verified directly in seasons.rs.
    g.set_season(kings_cove_engine::Season::Summer, 100);
    g.start_seasonal_event(kings_cove_engine::SeasonalEvent::Heatwave, 100);
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    g.players[0].resources = balance::res_mana(20, 20, 20, 20, 10);
    g
}

fn center_tile(g: &Game) -> TileId {
    g.board.tiles.iter().find(|t| t.q == 0 && t.r == 0).unwrap().id
}

fn lattice(x: i32, y: i32) -> (f32, f32) {
    (x as f32 * HALF_SQRT3 * S, y as f32 * 0.5 * S)
}

/// Computes the board camera's fitted screen coordinates for a world point, matching `board::Camera::fit`.
fn world_to_screen(app: &Headless, g: &Game, world: (f32, f32)) -> Point<Points> {
    let nodes = app.screen().layout_nodes();
    let (mut top_h, mut bottom_top) = (0.0_f32, WIDE.height.0);
    for n in &nodes {
        if n.text.as_ref().is_some_and(|t| t.text.text == "Alice (you)") {
            top_h = top_h.max(n.bounds.origin.y.0 + n.bounds.size.height.0 + 18.0);
        }
        if n.text.as_ref().is_some_and(|t| t.text.text == "End turn") {
            // Walk above the dock/action strip conservatively using layout bounds of the resource bar.
            bottom_top = bottom_top.min(n.bounds.origin.y.0);
        }
        if n.test_id.as_deref() == Some("res-wood") {
            bottom_top = bottom_top.min(n.bounds.origin.y.0 - 44.0);
        }
    }
    let top = top_h + 8.0;
    let usable_h = (bottom_top - top - 8.0).max(80.0);
    let usable_w = WIDE.width.0;

    let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for v in &g.board.vertices {
        let (x, y) = lattice(v.x, v.y);
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    min_x -= S * 0.4;
    max_x += S * 0.4;
    min_y -= S * 0.4;
    max_y += S * 0.4;
    let scale = ((usable_w - 16.0).max(40.0) / (max_x - min_x)).min(usable_h / (max_y - min_y)).max(18.0 / S);
    let cx = usable_w / 2.0 - (min_x + max_x) / 2.0 * scale;
    let cy = top + usable_h / 2.0 - (min_y + max_y) / 2.0 * scale;
    Point { x: Points(world.0 * scale + cx), y: Points(world.1 * scale + cy) }
}

fn tile_screen_point(app: &Headless, g: &Game, t: TileId) -> Point<Points> {
    let (x, y) = g.board.tile_center(t);
    world_to_screen(app, g, lattice(x, y))
}

fn vertex_screen_point(app: &Headless, g: &Game, v: VertexId) -> Point<Points> {
    let vtx = g.board.vertex(v);
    world_to_screen(app, g, lattice(vtx.x, vtx.y))
}

fn has_text(app: &Headless, exact: &str) -> bool {
    app.screen().texts().iter().any(|t| *t == exact)
}

fn has_text_containing(app: &Headless, needle: &str) -> bool {
    app.screen().texts().iter().any(|t| t.contains(needle))
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> Option<&'a LayoutNode> {
    nodes.iter().find(|n| n.test_id.as_deref() == Some(id))
}

#[test]
fn main_hud_hides_capacity_and_selecting_armory_shows_capacity_and_disables_when_full() {
    let mut g = make_clean_game();
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_town = g.board.tile(center).vertices[0];
    g.buildings[v_town.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Armory));

    // Bind 2 Knights to the Armory on `center` -> 2/3 Knights (available).
    for i in 0..2 {
        let mut k = Unit::new(UnitId(10 + i), PlayerId(0), UnitKind::Knight, nbs[i as usize]);
        k.recruit_origin = Some(RecruitOrigin::TileBuilding(center));
        g.units.push(k);
    }

    let mut app = start_game_ui(g.clone());

    // 1. Main HUD must NOT display any capacity indicators while idle!
    for forbidden in ["2/3 Knights", "0/2 Villagers", "Capacity full", "/3 Knights", "/2 Villagers"] {
        assert!(
            !has_text_containing(&app, forbidden),
            "main HUD must not show capacity indicator {forbidden:?}, texts: {:?}",
            app.screen().texts()
        );
    }

    // 2. Selecting the Armory tile displays `2/3 Knights` contextually and keeps Recruit Knight enabled.
    let pt = tile_screen_point(&app, &g, center);
    app.press_at("board", pt).unwrap();
    app.wait_for("Recruit Knight").unwrap();
    app.settle();

    assert!(
        has_text(&app, "2/3 Knights"),
        "Recruit Knight card should display 2/3 Knights, texts: {:?}",
        app.screen().texts()
    );
    assert!(
        has_text_containing(&app, "2/3 Knights"),
        "inspect banner should show 2/3 Knights"
    );
    assert!(!has_text(&app, "Capacity full"));
    assert!(by_test_id(&app.screen().layout_nodes(), "recruit-specialist").is_some());

    // Pressing Recruit Knight enters recruit targeting mode (enabled!).
    app.press("recruit-specialist").unwrap();
    app.wait_for("Tap a glowing tile on the board").unwrap();

    // 3. With 3/3 Knights bound to the Armory, selecting it displays `3/3 Knights` + `Capacity full`
    //    and disables the Recruit Knight button!
    let mut k3 = Unit::new(UnitId(12), PlayerId(0), UnitKind::Knight, nbs[2]);
    k3.recruit_origin = Some(RecruitOrigin::TileBuilding(center));
    g.units.push(k3);

    let mut app_full = start_game_ui(g.clone());
    // Still NO capacity indicators in the main HUD!
    assert!(!has_text_containing(&app_full, "3/3 Knights"));
    assert!(!has_text_containing(&app_full, "Capacity full"));

    let pt_full = tile_screen_point(&app_full, &g, center);
    app_full.press_at("board", pt_full).unwrap();
    app_full.wait_for("Recruit Knight").unwrap();
    app_full.settle();

    assert!(
        has_text(&app_full, "3/3 Knights"),
        "full Armory should display 3/3 Knights, texts: {:?}",
        app_full.screen().texts()
    );
    assert!(
        has_text(&app_full, "Capacity full"),
        "full Armory should display Capacity full blocker, texts: {:?}",
        app_full.screen().texts()
    );
    assert!(
        app_full.press("recruit-specialist").is_err(),
        "Recruit Knight button must be disabled when Armory capacity is exhausted"
    );
}

#[test]
fn selecting_town_vs_castle_displays_contextual_villager_capacity_and_disabled_state() {
    let mut g = make_clean_game();
    let center = center_tile(&g);
    let nbs = g.board.tile(center).neighbors.clone();
    let v_town = g.board.tile(center).vertices[0];
    g.buildings[v_town.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));

    // Bind 2 Villagers to the Town -> 2/2 Villagers (exhausted).
    for i in 0..2 {
        let mut v = Unit::new(UnitId(20 + i), PlayerId(0), UnitKind::Villager, nbs[i as usize]);
        v.recruit_origin = Some(RecruitOrigin::Settlement(v_town));
        g.units.push(v);
    }

    let mut app_town = start_game_ui(g.clone());
    assert!(!has_text_containing(&app_town, "2/2 Villagers"), "main HUD must not show settlement capacity");

    let v_pt = vertex_screen_point(&app_town, &g, v_town);
    app_town.press_at("board", v_pt).unwrap();
    app_town.wait_for("Recruit Villager").unwrap();
    app_town.settle();

    assert!(
        has_text(&app_town, "2/2 Villagers"),
        "full Town should display 2/2 Villagers, texts: {:?}",
        app_town.screen().texts()
    );
    assert!(
        has_text(&app_town, "Capacity full"),
        "full Town should display Capacity full, texts: {:?}",
        app_town.screen().texts()
    );
    assert!(
        app_town.press("recruit-villager").is_err(),
        "Recruit Villager button must be disabled when Town capacity is exhausted"
    );

    // Upgrade Town -> Castle preserving the 2 Villagers: now displays `2/4 Villagers` and re-enables recruitment!
    g.buildings[v_town.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    let mut app_castle = start_game_ui(g.clone());
    let v_pt2 = vertex_screen_point(&app_castle, &g, v_town);
    app_castle.press_at("board", v_pt2).unwrap();
    app_castle.wait_for("Recruit Villager").unwrap();
    app_castle.settle();

    assert!(
        has_text(&app_castle, "2/4 Villagers"),
        "upgraded Castle should display 2/4 Villagers, texts: {:?}",
        app_castle.screen().texts()
    );
    assert!(!has_text(&app_castle, "Capacity full"));
    app_castle.press("recruit-villager").unwrap();
    app_castle.wait_for("Tap a glowing tile on the board").unwrap();
}

#[test]
fn recruit_origin_serde_round_trip_and_legacy_deserialization() {
    let mut g = make_clean_game();
    let center = center_tile(&g);
    let v0 = g.board.tile(center).vertices[0];
    let mut u_settlement = Unit::new(UnitId(1), PlayerId(0), UnitKind::Villager, center);
    u_settlement.recruit_origin = Some(RecruitOrigin::Settlement(v0));
    let mut u_building = Unit::new(UnitId(2), PlayerId(0), UnitKind::Knight, g.board.tile(center).neighbors[0]);
    u_building.recruit_origin = Some(RecruitOrigin::TileBuilding(center));
    let mut u_orphan = Unit::new(UnitId(3), PlayerId(0), UnitKind::Mage, g.board.tile(center).neighbors[1]);
    u_orphan.recruit_origin = Some(RecruitOrigin::Orphaned);
    let u_none = Unit::new(UnitId(4), PlayerId(0), UnitKind::Villager, g.board.tile(center).neighbors[2]);
    g.units.extend([u_settlement, u_building, u_orphan, u_none]);

    let json = serde_json::to_string(&g).unwrap();
    let decoded: Game = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded.unit(UnitId(1)).unwrap().recruit_origin, Some(RecruitOrigin::Settlement(v0)));
    assert_eq!(decoded.unit(UnitId(2)).unwrap().recruit_origin, Some(RecruitOrigin::TileBuilding(center)));
    assert_eq!(decoded.unit(UnitId(3)).unwrap().recruit_origin, Some(RecruitOrigin::Orphaned));
    assert_eq!(decoded.unit(UnitId(4)).unwrap().recruit_origin, None);

    let mut legacy_val = serde_json::to_value(g.unit(UnitId(1)).unwrap()).unwrap();
    legacy_val.as_object_mut().unwrap().remove("recruit_origin");
    let legacy_unit: Unit = serde_json::from_value(legacy_val).unwrap();
    assert_eq!(legacy_unit.recruit_origin, None);
}

#[test]
fn recruit_knight_card_is_compact_and_previews_net_income_on_resource_bar() {
    let mut g = make_clean_game();
    let center = center_tile(&g);
    let v_town = g.board.tile(center).vertices[0];
    // Give Food and Iron production so Recruit Knight shows realistic net income transitions.
    let adj = g.board.vertex(v_town).tiles.clone();
    g.board.tiles[adj[0].index()].resource = kings_cove_engine::Resource::Food;
    g.board.tiles[adj[1].index()].resource = kings_cove_engine::Resource::Iron;
    g.buildings[v_town.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    g.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Armory));

    let mut app = start_game_ui(g.clone());
    let pt = tile_screen_point(&app, &g, center);
    app.press_at("board", pt).unwrap();
    app.wait_for("Recruit Knight").unwrap();
    app.settle();

    let nodes = app.screen().layout_nodes();
    let card = by_test_id(&nodes, "recruit-specialist").expect("Recruit Knight card");
    let texts_in = |ancestor_id: u32| -> Vec<&LayoutNode> {
        nodes
            .iter()
            .filter(|n| {
                if n.text.is_none() {
                    return false;
                }
                let mut id = n.id;
                while id != 0 {
                    if id == ancestor_id {
                        return true;
                    }
                    let Some(p) = nodes.iter().find(|x| x.id == id) else { break };
                    id = p.parent;
                }
                false
            })
            .collect()
    };
    let card_texts = texts_in(card.id);
    let find = |exact: &str| -> &LayoutNode {
        card_texts
            .iter()
            .copied()
            .find(|n| n.text.as_ref().unwrap().text.text == exact)
            .unwrap_or_else(|| panic!("missing {exact:?} inside Recruit Knight card"))
    };

    let title = find("Recruit Knight");
    let cap = find("0/3 Knights");
    let cost_lbl = find("Cost");
    let upkeep_lbl = find("Upkeep");

    // 1. Header stacks capacity directly under title, aligned on the same left edge.
    assert!(
        (title.bounds.origin.x.0 - cap.bounds.origin.x.0).abs() <= 1.0,
        "title and capacity should share left alignment: title={:?} cap={:?}",
        title.bounds,
        cap.bounds
    );
    assert!(
        cap.bounds.origin.y.0 >= title.bounds.origin.y.0 + title.bounds.size.height.0 - 0.5,
        "capacity should sit below title"
    );

    // 2. Cost row sits below the header, and the single-line Upkeep strip sits below Cost.
    assert!(
        cost_lbl.bounds.origin.y.0 > cap.bounds.origin.y.0 + cap.bounds.size.height.0,
        "Cost row must sit cleanly below header"
    );
    assert!(
        upkeep_lbl.bounds.origin.y.0 > cost_lbl.bounds.origin.y.0 + cost_lbl.bounds.size.height.0,
        "Upkeep strip must sit below Cost row"
    );

    // 3. Both upkeep deltas (-2 Food, -2 Iron) sit inline on the SAME horizontal row as Upkeep,
    //    keeping the card compact (<= 100pt tall).
    let deltas: Vec<&LayoutNode> = card_texts
        .iter()
        .copied()
        .filter(|n| n.text.as_ref().unwrap().text.text.as_str() == "-2")
        .collect();
    assert_eq!(deltas.len(), 2, "Recruit Knight should have 2 inline upkeep deltas (-2 Food, -2 Iron)");
    assert!(
        (deltas[0].bounds.origin.y.0 - deltas[1].bounds.origin.y.0).abs() <= 1.0,
        "inline upkeep deltas must share one horizontal row: {:?} vs {:?}",
        deltas[0].bounds,
        deltas[1].bounds
    );
    assert!(
        card.bounds.size.height.0 <= 100.0,
        "Recruit Knight card should stay compact (<= 100pt), got height {}",
        card.bounds.size.height.0
    );

    // 4. Selecting the Armory (single available action) live-previews before -> after net income
    //    directly on the affected Food and Iron resource bar chips!
    for (id, expected_before, expected_after) in [("res-food", "+1", "-1"), ("res-iron", "+3", "+1")] {
        let chip = by_test_id(&nodes, id).unwrap_or_else(|| panic!("missing {id}"));
        let chip_texts: Vec<&str> = texts_in(chip.id)
            .into_iter()
            .map(|n| n.text.as_ref().unwrap().text.text.as_str())
            .collect();
        assert!(
            chip_texts.contains(&expected_before)
                && chip_texts.contains(&"→")
                && chip_texts.contains(&expected_after),
            "{id} chip should preview {expected_before} → {expected_after}, texts: {chip_texts:?}"
        );
    }
}
