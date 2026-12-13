//! Integration tests for lightweight contextual feedback (no mandatory turn
//! briefing modal), on-demand Economy Breakdown, conditional Mana disclosure,
//! production ring completion, item pickup & relic banking, spell flair,
//! combat, construction, and Market 2:1 trade animations.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Item, ItemKind, MageSpellTarget, Phase, PlayerId, Resource, Resources, Rng,
    Road, Spell, Target, TileBuilding, TileBuildingKind, Unit, UnitId, UnitKind,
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

fn building(owner: PlayerId, kind: BuildingKind) -> Building {
    Building::new(owner, kind)
}

fn base_playing_game() -> Game {
    let mut rng = Rng::new(11);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 5;
    game.current = PlayerId(0);
    game.players[0].resources = Resources { wood: 9, stone: 4, food: 3, iron: 4, mana: 0 };
    game
}

#[test]
fn no_mandatory_turn_briefing_and_economy_breakdown_opens_on_demand() {
    let mut game = base_playing_game();
    // Place an active Castle so Mana is disclosed and net income > 0.
    let tile = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().clone();
    game.buildings[tile.vertices[0].index()] = Some(building(PlayerId(0), BuildingKind::City));
    game.players[0].resources.mana = 4;

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), game)),
    )])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("End turn").unwrap();
    app.settle();

    // No blocking turn-briefing modal or dedicated economy screen appears on turn start.
    assert!(!has_text_containing(&app, "Turn Briefing"), "blocking turn briefing modal must be removed");
    assert!(!has_text_containing(&app, "Economy Breakdown"), "dedicated economy screen must not exist");
    assert!(!has_text_containing(&app, "Recurring consumption"), "resource breakdown stays closed until requested");

    // Tapping a resource card opens its lightweight contextual breakdown popover.
    app.press("res-wood").unwrap();
    app.wait_for("Wood").unwrap();
    assert!(has_text_containing(&app, "Reserves"), "reserves should be displayed");
    assert!(has_text_containing(&app, "Production"), "production section should be displayed");
    assert!(has_text_containing(&app, "Recurring consumption"), "consumption section should be displayed");
    assert!(has_text_containing(&app, "Net income"), "net income row should be displayed");

    // Tapping the Mana card switches directly to the Mana breakdown (passive +1 Mana/turn, cap 6 with 1 Castle).
    app.press("res-mana").unwrap();
    app.wait_for("Mana").unwrap();
    assert!(has_text_containing(&app, "Turn regen (cap 6)"), "Mana production source with cap should be shown");

    app.press("Close").unwrap();
    app.settle();
    assert!(!has_text_containing(&app, "Recurring consumption"), "popover should hide after Close");
    assert!(has_text_containing(&app, "End turn"), "End turn button should remain visible");
}

#[test]
fn ring_completion_relic_banking_hoard_ambush_and_mana_generation_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    let ring_tile = game
        .board
        .tiles
        .iter()
        .find(|t| !t.barren && game.structure_at(t.id).is_none() && game.robber_at(t.id).is_none())
        .expect("a clear tile")
        .clone();
    // Place 5 of 6 roads so building the final road completes the production ring.
    for &e in &ring_tile.edges[..5] {
        game.roads[e.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    }
    for (i, &v) in ring_tile.vertices.iter().enumerate() {
        let kind = if i == 0 { BuildingKind::Town } else { BuildingKind::Outpost };
        game.buildings[v.index()] = Some(building(PlayerId(0), kind));
    }
    game.players[0].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10, mana: 0 };

    let knight_tile = ring_tile.id;
    let mut neighbors = ring_tile.neighbors.iter().copied().filter(|&n| game.robber_at(n).is_none());
    let hoard_tile = neighbors.next().expect("neighbor for hoard");
    let relic_tile = neighbors.next().expect("neighbor for relic");
    let u1 = UnitId(100);
    let u2 = UnitId(101);
    let mut k1 = Unit::new(u1, PlayerId(0), UnitKind::Knight, knight_tile);
    k1.ap = 1;
    let u2_start = game
        .board
        .tile(relic_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != knight_tile && t != hoard_tile && game.robber_at(t).is_none())
        .expect("start tile for u2");
    let mut k2 = Unit::new(u2, PlayerId(0), UnitKind::Villager, u2_start);
    k2.ap = 1;
    game.units.push(k1);
    game.units.push(k2);
    game.items.clear();
    game.items.push(Item { tile: hoard_tile, kind: Some(ItemKind::Hoard), revealed: false, count: 1, last_round: 9 });
    // Mana Crystal on a tile touching Alice's ring buildings grants Mana on pickup!
    game.items.push(Item { tile: relic_tile, kind: Some(ItemKind::ManaCrystal), revealed: true, count: 1, last_round: 9 });

    let before = game.clone();
    let mut after_ring = before.clone();
    let mut rng = Rng::new(42);
    after_ring.apply(PlayerId(0), Action::BuildRoad(ring_tile.edges[5]), &mut rng).unwrap();
    after_ring.apply(PlayerId(0), Action::UpgradeCity(ring_tile.vertices[0]), &mut rng).unwrap();

    let mut after_hoard = after_ring.clone();
    after_hoard.apply(PlayerId(0), Action::MoveUnit { unit: u1, to: hoard_tile }, &mut rng).unwrap();

    let mut after_crystal = after_hoard.clone();
    let mana_before = after_crystal.players[0].resources.mana;
    after_crystal.apply(PlayerId(0), Action::MoveUnit { unit: u2, to: relic_tile }, &mut rng).unwrap();
    assert_eq!(after_crystal.players[0].resources.mana, mana_before + kings_cove_engine::balance::MANA_CRYSTAL_FIND);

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
    let mut p4 = json_ok(&match_view(4, PlayerId(0), after_crystal));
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
fn spell_flair_combat_blockade_construction_and_market_trade_render_cleanly() {
    let mut game = base_playing_game();
    game.next_piece_id = 500;
    game.players[0].resources = Resources { wood: 12, stone: 12, food: 12, iron: 12, mana: 10 };
    game.players[0].scrolls.extend([Spell::Windfall, Spell::Lure]);
    let tile_a = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().id;
    let neighbor = game.board.tile(tile_a).neighbors[0];
    let tile_b = game.board.tile(tile_a).neighbors[1];
    let v0 = game.board.tile(tile_a).vertices[0];
    let e0 = game.board.tile(tile_a).edges[0];
    game.buildings[v0.index()] = Some(building(PlayerId(0), BuildingKind::City));
    game.roads[e0.index()] = Some(Road { owner: PlayerId(0), hp: balance::ROAD_HP });
    let next_edge = game.board.tile(tile_a).edges[1];
    let k1 = UnitId(201);
    let k2 = UnitId(202);
    let m1 = UnitId(203);
    let mut u1 = Unit::new(k1, PlayerId(0), UnitKind::Knight, tile_a);
    u1.ap = 1;
    u1.action_ready = true;
    let u2 = Unit::new(k2, PlayerId(1), UnitKind::Knight, neighbor);
    let mut mage = Unit::new(m1, PlayerId(0), UnitKind::Mage, tile_b);
    mage.ap = 2;
    mage.action_ready = true;
    game.units.extend([u1, u2, mage]);
    game.tile_buildings[tile_b.index()] = Some(TileBuilding {
        owner: PlayerId(0),
        kind: TileBuildingKind::Arcanum,
        hp: balance::TILE_BUILDING_HP,
        inactive: None,
        recruited_this_turn: false,
        unfunded_turns: 0,
    });
    // Active Market on tile_a (Wood/Food/etc.) for 2:1 exchange.
    let market_res = game.board.tile(tile_a).resource;
    game.tile_buildings[tile_a.index()] = Some(TileBuilding {
        owner: PlayerId(0),
        kind: TileBuildingKind::Market,
        hp: balance::TILE_BUILDING_HP,
        inactive: None,
        recruited_this_turn: false,
        unfunded_turns: 0,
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
    let get_res = if market_res == Resource::Wood { Resource::Stone } else { Resource::Wood };
    after.apply(PlayerId(0), Action::TradeAtMarket { tile: tile_a, get: get_res }, &mut rng).unwrap();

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
