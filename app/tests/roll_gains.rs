//! Integration tests for the "+x" roll gain badges on the player's resource cards.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Event, Game, Phase, PlayerId, Resource, Rng, balance::Settings,
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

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

fn has_exact_text(app: &Headless, needle: &str) -> bool {
    app.screen().texts().contains(&needle)
}

fn by_text<'a>(nodes: &'a [LayoutNode], needle: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == needle))
        .unwrap_or_else(|| panic!("missing text node {needle:?}"))
}

fn parent_of<'a>(nodes: &'a [LayoutNode], node: &LayoutNode) -> &'a LayoutNode {
    nodes.iter().find(|n| n.id == node.parent).unwrap_or_else(|| panic!("missing parent of {}", node.id))
}

/// Builds a `Phase::Playing` game where `roller` is about to roll, and returns
/// `(before_roll, after_roll, resource, gained)` where Alice (`PlayerId(0)`) is
/// guaranteed to receive at least 2 of `resource` from the roll.
fn make_roll_scenario(roller: PlayerId) -> (Game, Game, Resource, u32) {
    let mut rng = Rng::new(7);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    let tile = game
        .board
        .tiles
        .iter()
        .find(|t| t.number != 7 && game.structure_at(t.id).is_none() && game.robber_at(t.id).is_none())
        .expect("a producing tile")
        .clone();
    let vertex = tile.vertices[0];
    // Place Alice's castle (yields 2) on this tile and move straight into Playing.
    game.buildings[vertex.index()] = Some(Building { owner: PlayerId(0), kind: BuildingKind::City });
    game.phase = Phase::Playing;
    game.round = 1;
    game.current = roller;
    game.dice = None;
    let before = game.clone();

    // Find an RNG seed that rolls `tile.number`.
    let mut after = before.clone();
    for seed in 0..500u64 {
        let mut try_game = before.clone();
        let mut try_rng = Rng::new(seed);
        if try_game.apply(roller, Action::Roll, &mut try_rng).is_ok()
            && try_game.dice.is_some_and(|(a, b)| a + b == tile.number)
        {
            after = try_game;
            break;
        }
    }
    assert_eq!(
        after.dice.map(|(a, b)| a + b),
        Some(tile.number),
        "expected a roll matching tile number {}",
        tile.number
    );
    let gained: u32 = after
        .events
        .iter()
        .filter(|e| e.seq > before.event_seq)
        .filter_map(|e| match e.event {
            Event::Produced { player, resource, amount, .. } if player == PlayerId(0) && resource == tile.resource => {
                Some(amount)
            }
            _ => None,
        })
        .sum();
    assert!(gained >= 2, "Alice should gain at least 2 {:?}, got {gained}", tile.resource);
    (before, after, tile.resource, gained)
}

/// Steps the manual clock forward in `step` increments until `cond` becomes
/// true, returning the clock time when it did.
fn advance_until(app: &mut Headless, step: Duration, limit: Duration, cond: impl Fn(&Headless) -> bool) -> Duration {
    let start = app.clock().now();
    while !cond(app) {
        let elapsed = app.clock().now().saturating_duration_since(start);
        assert!(elapsed < limit, "condition not met within {limit:?} (texts: {:?})", app.screen().texts());
        app.clock().advance_to(app.clock().now() + step);
        app.fast_forward(Duration::ZERO).unwrap();
    }
    app.clock().now().saturating_duration_since(start)
}

#[test]
fn roll_gain_badge_appears_after_bubbles_at_top_right_and_lasts_five_seconds() {
    let (before, after, _res, gained) = make_roll_scenario(PlayerId(0));
    let badge_text = format!("+{gained}");
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("POST http://127.0.0.1:8787/action".to_owned(), json_ok(&match_view(2, PlayerId(0), after))),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Roll the dice").unwrap();
    assert!(!has_exact_text(&app, &badge_text), "badge should not show before rolling");

    let t_roll = app.clock().now();
    app.press("Roll the dice").unwrap();

    // `press` settles up to 2s on the manual clock while animations run; at ~2s
    // the dice have just landed and gain bubbles are still rising (end ~3.75s+).
    assert!(!has_exact_text(&app, &badge_text), "badge should not show while gain bubbles are still running");

    // Advance until the badge appears (it pops in at `gains_at` ~= 2.35s with the card
    // shake; `fast_forward`'s settle also runs frames while board animations finish).
    advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(4), |a| has_exact_text(a, &badge_text));

    // Verify the badge sits at the top-right corner of the resource card.
    let nodes = app.screen().layout_nodes();
    let badge_txt = by_text(&nodes, &badge_text);
    let badge_box = parent_of(&nodes, badge_txt);
    let chip = parent_of(&nodes, badge_box);
    assert!(
        badge_box.bounds.origin.y.0 < chip.bounds.origin.y.0,
        "badge top ({}) should sit above chip top ({})",
        badge_box.bounds.origin.y.0,
        chip.bounds.origin.y.0
    );
    let badge_right = badge_box.bounds.origin.x.0 + badge_box.bounds.size.width.0;
    let chip_right = chip.bounds.origin.x.0 + chip.bounds.size.width.0;
    assert!(
        (badge_right - chip_right).abs() <= 4.0,
        "badge right ({badge_right}) should align with chip top-right ({chip_right})"
    );

    // Badge appeared at `gains_at` (~2.35s after roll) and lasts 5.0s -> gone at ~7.35-7.7s.
    advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(6), |a| !has_exact_text(a, &badge_text));
    let gone_after = app.clock().now().saturating_duration_since(t_roll);
    assert!(
        gone_after >= Duration::from_millis(7300) && gone_after <= Duration::from_millis(7800),
        "badge should appear with card shake (~2.35s) and last 5s (gone ~7.35-7.7s), gone at {gone_after:?}"
    );
}

#[test]
fn roll_gain_badge_shows_when_another_player_rolls_and_in_side_dock() {
    let (before, after, _res, gained) = make_roll_scenario(PlayerId(1));
    let badge_text = format!("+{gained}");
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage =
        Some(MemoryStorage::new([("session".to_owned(), session_json), ("dock-side".to_owned(), "right".to_owned())]));
    // Delay the second poll by 1s on the manual clock so `since=0` settles cleanly first.
    let mut poll2 = json_ok(&match_view(2, PlayerId(0), after));
    poll2.delay = Duration::from_secs(1);
    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), poll2),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Bob").unwrap();
    assert!(!has_exact_text(&app, &badge_text), "badge should not show before Bob rolls");

    // Advance 1s so Bob's roll arrives (`fast_forward` also settles up to 2s of animation frames).
    let t_roll = app.clock().now() + Duration::from_secs(1);
    app.fast_forward(Duration::from_secs(1)).unwrap();
    assert!(!has_exact_text(&app, &badge_text), "badge should wait for Bob's roll bubbles to finish");

    // Appears in sync with the card shake (~2.35s after roll), in the top-right of Alice's resource card in the side dock.
    advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(3), |a| has_exact_text(a, &badge_text));

    let nodes = app.screen().layout_nodes();
    let badge_txt = by_text(&nodes, &badge_text);
    let badge_box = parent_of(&nodes, badge_txt);
    let chip = parent_of(&nodes, badge_box);
    assert!(badge_box.bounds.origin.y.0 < chip.bounds.origin.y.0);
    let badge_right = badge_box.bounds.origin.x.0 + badge_box.bounds.size.width.0;
    let chip_right = chip.bounds.origin.x.0 + chip.bounds.size.width.0;
    assert!((badge_right - chip_right).abs() <= 5.0);

    // Gone 5.0s after appearing with the card shake (~7.35-7.8s after Bob's roll).
    advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(6), |a| !has_exact_text(a, &badge_text));
    let gone_after = app.clock().now().saturating_duration_since(t_roll);
    assert!(
        gone_after >= Duration::from_millis(7300) && gone_after <= Duration::from_millis(7800),
        "badge should appear with card shake (~2.35s) and last 5s (gone ~7.35-7.8s), gone at {gone_after:?}"
    );
}
