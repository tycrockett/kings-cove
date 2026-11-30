//! Integration tests for the turn-start briefing overlay, ringed tile
//! completion animation, item pickup animations (rumble + magic arc + centered
//! reveals + Bandit's Hoard ambush), and mana refill overlay.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Item, ItemKind, Market, Phase, PlayerId, Resource, Resources, Rng, Spell,
    Target, Unit, UnitId, balance::Settings,
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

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
    game.dice = None;
    game.market = Some(Market { hot: Resource::Food, warm: Resource::Stone });
    game.players[0].mana_ready_round = 5;
    game.players[0].resources = Resources { wood: 3, stone: 4, food: 3, iron: 4 };
    game
}

#[test]
fn turn_briefing_shows_mana_and_market_and_dismisses_via_button_or_roll() {
    let before = base_playing_game();
    let mut after = before.clone();
    let mut rng = Rng::new(3);
    after.apply(PlayerId(0), Action::Roll, &mut rng).unwrap();

    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    // Case 1: Dismiss button hides the briefing while leaving Roll the dice active.
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json.clone())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), before.clone())),
    )])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Roll the dice").unwrap();
    app.wait_for("Round 5 · Turn Briefing").unwrap();
    assert!(has_text_containing(&app, "Mana refilled"), "expected mana refill headline");
    assert!(has_text_containing(&app, "2:1 Food"), "expected 2:1 Food market highlight");

    app.press("Dismiss").unwrap();
    app.settle();
    assert!(!has_text_containing(&app, "Round 5 · Turn Briefing"), "briefing should hide after Dismiss");
    assert!(has_text_containing(&app, "Roll the dice"), "Roll button should remain visible");

    // Case 2: Pressing Roll the dice also dismisses the briefing immediately.
    let mut cfg2 = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg2.viewport = WIDE;
    cfg2.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg2.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), "right".to_owned()),
    ]));
    cfg2.network = Some(std::sync::Arc::new(StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("POST http://127.0.0.1:8787/action".to_owned(), json_ok(&match_view(2, PlayerId(0), after))),
    ])));
    let mut app2 = Headless::start(cfg2).unwrap();
    app2.first_render().unwrap();
    app2.wait_for("Round 5 · Turn Briefing").unwrap();
    app2.press("Roll the dice").unwrap();
    app2.settle();
    assert!(!has_text_containing(&app2, "Round 5 · Turn Briefing"), "rolling should dismiss the briefing");
}

#[test]
fn ring_completion_hoard_ambush_and_mana_refill_render_cleanly() {
    // 1. Ring completion by upgrading a corner to a Castle, followed by a Bandit's Hoard pickup
    //    and a Mana Crystal pickup, stepping frames across every animation.
    let mut game = base_playing_game();
    game.dice = Some((3, 5));
    let ring_tile = game
        .board
        .tiles
        .iter()
        .find(|t| game.structure_at(t.id).is_none() && game.robber_at(t.id).is_none())
        .expect("a clear tile")
        .clone();
    // Ring the tile with roads on all 6 edges and buildings on all 6 corners (one Town ready to upgrade to Castle).
    for &e in &ring_tile.edges {
        game.roads[e.index()] = Some(PlayerId(0));
    }
    for (i, &v) in ring_tile.vertices.iter().enumerate() {
        let kind = if i == 0 { BuildingKind::Town } else { BuildingKind::Outpost };
        game.buildings[v.index()] = Some(Building { owner: PlayerId(0), kind });
    }
    game.players[0].resources = Resources { wood: 10, stone: 10, food: 10, iron: 10 };
    game.players[0].mana_ready_round = 8; // Recharging so Mana Crystal visibly refills it.

    // Put a knight next to two adjacent tiles holding a Bandit's Hoard and a Mana Crystal.
    let knight_tile = ring_tile.id;
    let mut neighbors = ring_tile.neighbors.iter().copied().filter(|&n| game.robber_at(n).is_none());
    let hoard_tile = neighbors.next().expect("neighbor for hoard");
    let mana_tile = neighbors.next().expect("neighbor for mana crystal");
    let u1 = UnitId(100);
    let u2 = UnitId(101);
    game.units.push(Unit { id: u1, owner: PlayerId(0), tile: knight_tile, ready: true, relics: 0, blockade: None });
    // Put a second knight adjacent to mana_tile on another neighbor.
    let u2_start = game
        .board
        .tile(mana_tile)
        .neighbors
        .iter()
        .copied()
        .find(|&t| t != knight_tile && t != hoard_tile && game.robber_at(t).is_none())
        .expect("start tile for u2");
    game.units.push(Unit { id: u2, owner: PlayerId(0), tile: u2_start, ready: true, relics: 0, blockade: None });
    game.items.clear();
    game.items.push(Item { tile: hoard_tile, kind: Some(ItemKind::Hoard), revealed: false, count: 1, last_round: 9 });
    game.items.push(Item {
        tile: mana_tile,
        kind: Some(ItemKind::ManaCrystal),
        revealed: false,
        count: 1,
        last_round: 9,
    });

    let before = game.clone();
    let mut after_ring = before.clone();
    let mut rng = Rng::new(42);
    after_ring.apply(PlayerId(0), Action::UpgradeCity(ring_tile.vertices[0]), &mut rng).unwrap();
    assert!(after_ring.ring_owner(ring_tile.id) == Some(PlayerId(0)) && after_ring.city_on(ring_tile.id));

    let mut after_hoard = after_ring.clone();
    after_hoard.apply(PlayerId(0), Action::MoveUnit { unit: u1, to: hoard_tile }, &mut rng).unwrap();

    let mut after_mana = after_hoard.clone();
    after_mana.apply(PlayerId(0), Action::MoveUnit { unit: u2, to: mana_tile }, &mut rng).unwrap();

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
    let mut p4 = json_ok(&match_view(4, PlayerId(0), after_mana));
    p4.delay = Duration::from_millis(6200);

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

    // Step across all animation phases (ring flash + sky beam, simultaneous tile rumble +
    // magic arcs + centered Hoard reveal + delayed bandit ambush, Mana Crystal reveal +
    // ManaRefill drop filling & flying to HUD Spells chip) in 100ms increments.
    for _ in 0..105 {
        clock.advance_to(clock.now() + Duration::from_millis(100));
        app.fast_forward(Duration::ZERO).unwrap();
    }
    assert!(has_text_containing(&app, "End turn"), "HUD should remain intact after all animations");
}

#[test]
fn spell_flair_combat_blockade_construction_and_bank_trade_render_cleanly() {
    let mut game = base_playing_game();
    game.dice = Some((4, 5));
    game.players[0].resources = Resources { wood: 12, stone: 12, food: 12, iron: 12 };
    game.players[0].scrolls.extend([Spell::Windfall, Spell::Swap, Spell::Frost, Spell::Lure]);
    let tile_a = game.board.tiles.iter().find(|t| t.number == 6).expect("a 6 tile").id;
    let tile_b = game.board.tiles.iter().find(|t| t.number == 8 && t.id != tile_a).expect("an 8 tile").id;
    // Place an outpost, road, castle, and two knights (one adjacent to a rival knight with a relic).
    let v0 = game.board.tile(tile_a).vertices[0];
    let e0 = game.board.tile(tile_a).edges[0];
    game.buildings[v0.index()] = Some(Building { owner: PlayerId(0), kind: BuildingKind::City });
    game.roads[e0.index()] = Some(PlayerId(0));
    let next_edge = game.board.tile(tile_a).edges[1];
    let k1 = UnitId(201);
    let k2 = UnitId(202);
    let k3 = UnitId(203);
    let neighbor = game.board.tile(tile_a).neighbors[0];
    let free_tile = game
        .board
        .tile_ids()
        .find(|&t| t != tile_a && t != neighbor && t != tile_b && game.robber_at(t).is_none())
        .expect("a free tile");
    game.units.push(Unit { id: k1, owner: PlayerId(0), tile: tile_a, ready: true, relics: 0, blockade: None });
    game.units.push(Unit { id: k2, owner: PlayerId(1), tile: neighbor, ready: true, relics: 1, blockade: None });
    game.units.push(Unit { id: k3, owner: PlayerId(0), tile: free_tile, ready: true, relics: 0, blockade: None });

    let before = game.clone();
    let mut rng = Rng::new(77);
    let mut after = before.clone();
    after.apply(PlayerId(0), Action::CastSpell { spell: Spell::Windfall, tiles: vec![] }, &mut rng).unwrap();
    after.apply(PlayerId(0), Action::CastSpell { spell: Spell::Swap, tiles: vec![tile_a, tile_b] }, &mut rng).unwrap();
    after.apply(PlayerId(0), Action::CastSpell { spell: Spell::Frost, tiles: vec![tile_b] }, &mut rng).unwrap();
    let robber_tile = after.robbers[0].tile;
    let lure_to = after
        .board
        .tile_ids()
        .find(|&t| !after.occupied(t) && t != robber_tile)
        .expect("lure target");
    after
        .apply(PlayerId(0), Action::CastSpell { spell: Spell::Lure, tiles: vec![robber_tile, lure_to] }, &mut rng)
        .unwrap();
    after.apply(PlayerId(0), Action::BuildRoad(next_edge), &mut rng).unwrap();
    after.apply(PlayerId(0), Action::LayBlockade { unit: k3 }, &mut rng).unwrap();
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
