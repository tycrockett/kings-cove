//! Integration tests for the turn-start briefing overlay, ringed tile
//! completion animation, item pickup & relic banking animations, tower shots,
//! spell flair, combat, and mana refill overlay.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Item, ItemKind, MageSpellTarget, Market, Phase, PlayerId, Resource,
    Resources, Rng, Road, Spell, Target, TileBuilding, TileBuildingKind, Unit, UnitId, UnitKind,
    balance::{self, Settings},
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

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

fn has_text_containing(app: &Headless, needle: &str) -> bool {
    app.screen().texts().iter().any(|t| t.contains(needle))
}

fn base_playing_game() -> Game {
    let mut rng = Rng::new(11);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 5;
    game.current = PlayerId(0);
    game.market = Some(Market { hot: Resource::Food, warm: Resource::Stone });
    game.players[0].mana_ready_round = 5;
    game.players[0].resources = Resources { wood: 3, stone: 4, food: 3, iron: 4 };
    game
}

#[test]
fn turn_briefing_shows_mana_and_market_and_dismisses_via_button() {
    let before = base_playing_game();
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), before)),
    )])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    app.wait_for("Round 5 · Turn Briefing").unwrap();
    assert!(has_text_containing(&app, "Mana refilled"), "expected mana refill headline");
    assert!(has_text_containing(&app, "2:1 Food"), "expected 2:1 Food market highlight");

    app.press("Dismiss").unwrap();
    app.settle();
    assert!(!has_text_containing(&app, "Round 5 · Turn Briefing"), "briefing should hide after Dismiss");
    assert!(has_text_containing(&app, "End turn"), "End turn button should remain visible");
}

#[test]
fn ring_completion_relic_banking_hoard_ambush_and_mana_refill_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    let ring_tile = game
        .board
        .tiles
        .iter()
        .find(|t| game.structure_at(t.id).is_none() && game.robber_at(t.id).is_none())
        .expect("a clear tile")
        .clone();
    for &e in &ring_tile.edges {
        game.roads[e.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    }
    for (i, &v) in ring_tile.vertices.iter().enumerate() {
        let kind = if i == 0 { BuildingKind::Town } else { BuildingKind::Outpost };
        game.buildings[v.index()] = Some(Building { owner: PlayerId(0), kind, hp: kind.max_hp() });
    }
    game.players[0].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10 };
    game.players[0].mana_ready_round = 8;

    let knight_tile = ring_tile.id;
    let mut neighbors = ring_tile.neighbors.iter().copied().filter(|&n| game.robber_at(n).is_none());
    let hoard_tile = neighbors.next().expect("neighbor for hoard");
    let relic_tile = neighbors.next().expect("neighbor for relic");
    let u1 = UnitId(100);
    let u2 = UnitId(101);
    let mut k1 = Unit::new(u1, PlayerId(0), UnitKind::Knight, knight_tile, 5);
    k1.ap = 1;
    let u2_start = game
        .board
        .tile(relic_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != knight_tile && t != hoard_tile && game.robber_at(t).is_none())
        .expect("start tile for u2");
    let mut k2 = Unit::new(u2, PlayerId(0), UnitKind::Villager, u2_start, 5);
    k2.ap = 1;
    game.units.push(k1);
    game.units.push(k2);
    game.items.clear();
    game.items.push(Item { tile: hoard_tile, kind: Some(ItemKind::Hoard), revealed: false, count: 1, last_round: 9 });
    // Relic on a tile touching Alice's ring buildings banks immediately on pickup!
    game.items.push(Item { tile: relic_tile, kind: Some(ItemKind::Relic), revealed: true, count: 1, last_round: 9 });

    let before = game.clone();
    let mut after_ring = before.clone();
    let mut rng = Rng::new(42);
    after_ring.apply(PlayerId(0), Action::UpgradeCity(ring_tile.vertices[0]), &mut rng).unwrap();

    let mut after_hoard = after_ring.clone();
    after_hoard.apply(PlayerId(0), Action::MoveUnit { unit: u1, to: hoard_tile }, &mut rng).unwrap();

    let mut after_relic = after_hoard.clone();
    after_relic.apply(PlayerId(0), Action::MoveUnit { unit: u2, to: relic_tile }, &mut rng).unwrap();
    assert_eq!(after_relic.players[0].banked_relics, 1, "relic banked immediately next to ring");

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));

    let mut p2 = json_ok(&match_view(2, PlayerId(0), after_ring));
    p2.delay = Duration::from_millis(200);
    let mut p3 = json_ok(&match_view(3, PlayerId(0), after_hoard));
    p3.delay = Duration::from_millis(2400);
    let mut p4 = json_ok(&match_view(4, PlayerId(0), after_relic));
    p4.delay = Duration::from_millis(5800);

    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=2".to_owned(), p3),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=3".to_owned(), p4),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();

    for _ in 0..95 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "HUD should remain intact after all animations");
}

#[test]
fn spell_flair_combat_blockade_construction_and_bank_trade_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    game.players[0].resources = Resources { wood: 12, stone: 12, food: 12, iron: 12 };
    game.players[0].scrolls.extend([Spell::Windfall, Spell::Lure]);
    let tile_a = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().id;
    let neighbor = game.board.tile(tile_a).neighbors[0];
    let tile_b = game.board.tile(tile_a).neighbors[1];
    let v0 = game.board.tile(tile_a).vertices[0];
    let e0 = game.board.tile(tile_a).edges[0];
    game.buildings[v0.index()] =
        Some(Building { owner: PlayerId(0), kind: BuildingKind::City, hp: BuildingKind::City.max_hp() });
    game.roads[e0.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    let next_edge = game.board.tile(tile_a).edges[1];
    let k1 = UnitId(201);
    let k2 = UnitId(202);
    let m1 = UnitId(203);
    let mut u1 = Unit::new(k1, PlayerId(0), UnitKind::Knight, tile_a, 5);
    u1.ap = 1;
    let u2 = Unit::new(k2, PlayerId(1), UnitKind::Knight, neighbor, 5);
    let mut mage = Unit::new(m1, PlayerId(0), UnitKind::Mage, tile_b, 5);
    mage.ap = 2;
    game.units.extend([u1, u2, mage]);
    game.tile_buildings[tile_b.index()] = Some(TileBuilding {
        owner: PlayerId(0),
        kind: TileBuildingKind::Arcanum,
        hp: balance::TILE_BUILDING_HP,
        garrisoned: false,
    });

    let before = game.clone();
    let mut rng = Rng::new(77);
    let mut after = before.clone();
    after.apply(PlayerId(0), Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    after
        .apply(
            PlayerId(0),
            Action::CastMageSpell { unit: m1, spell: Spell::Frost, target: MageSpellTarget::Tile(tile_b) },
            &mut rng,
        )
        .unwrap();
    let robber_tile = after.robbers[0].tile;
    let lure_to = after.board.tile_ids().find(|&t| !after.occupied(t) && t != robber_tile).expect("lure target");
    after
        .apply(PlayerId(0), Action::CastSpell { spell: Spell::Lure, tiles: vec![robber_tile, lure_to] }, &mut rng)
        .unwrap();
    after.apply(PlayerId(0), Action::BuildRoad(next_edge), &mut rng).unwrap();
    after.apply(PlayerId(0), Action::Attack { unit: k1, target: Target::Unit(k2) }, &mut rng).unwrap();
    after.apply(PlayerId(0), Action::TradeWithBank { give: Resource::Food, get: Resource::Wood }, &mut rng).unwrap();

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.clock = clock.clone();
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    let mut p2 = json_ok(&match_view(2, PlayerId(0), after));
    p2.delay = Duration::from_millis(200);
    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), p2),
    ])
    .with_clock(clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    for _ in 0..35 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "HUD should remain intact after spell/combat/build animations");
}
