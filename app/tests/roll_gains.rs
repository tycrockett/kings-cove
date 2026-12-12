//! Integration tests for the "+x" harvest gain badges on the player's resource cards.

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

/// Finds a floating harvest gain badge pill with exact text `needle` that sits
/// above its parent resource chip (distinct from the inline net-income label).
fn floating_badge<'a>(nodes: &'a [LayoutNode], needle: &str) -> Option<(&'a LayoutNode, &'a LayoutNode)> {
    for n in nodes {
        if n.text.as_ref().is_some_and(|t| t.text.text.as_str() == needle) {
            let Some(badge_box) = nodes.iter().find(|p| p.id == n.parent) else { continue };
            let Some(chip) = nodes.iter().find(|p| p.id == badge_box.parent) else { continue };
            if badge_box.bounds.origin.y.0 < chip.bounds.origin.y.0 {
                return Some((badge_box, chip));
            }
        }
    }
    None
}

fn has_floating_badge(app: &Headless, needle: &str) -> bool {
    floating_badge(&app.screen().layout_nodes(), needle).is_some()
}

/// Builds a transition where Bob ends round 1 and Alice starts round 2,
/// automatically harvesting from her castle on a rich tile (at least 2 gained).
fn make_turn_harvest_scenario() -> (Game, Game, Resource, u32) {
    let mut rng = Rng::new(7);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    for t in &mut game.board.tiles {
        t.resource = Resource::Wood;
        t.barren = false;
        t.rich = false;
    }
    game.robbers.clear();
    let tile = game.board.tiles[0].clone();
    let vertex = tile.vertices[0];
    game.buildings[vertex.index()] = Some(Building {
        owner: PlayerId(0),
        kind: BuildingKind::City,
        hp: BuildingKind::City.max_hp(),
        final_stand_granted: false,
        recruited_this_turn: false,
    });
    game.phase = Phase::Playing;
    game.round = 1;
    game.current = PlayerId(1);
    let before = game.clone();

    let mut after = before.clone();
    after.apply(PlayerId(1), Action::EndTurn, &mut rng).unwrap();
    let gained: u32 = after
        .events
        .iter()
        .filter(|e| e.seq > before.event_seq)
        .filter_map(|e| match e.event {
            Event::Produced { player, resource, amount, .. } if player == PlayerId(0) && resource == Resource::Wood => {
                Some(amount)
            }
            _ => None,
        })
        .sum();
    assert!(gained >= 2, "Alice should gain at least 2 Wood on round 2 start, got {gained}");
    (before, after, Resource::Wood, gained)
}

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
fn turn_harvest_gain_badge_appears_at_top_right_in_bottom_and_side_docks() {
    for (viewport, dock_side) in [(PHONE, "bottom"), (WIDE, "right")] {
        let (before, after, _res, gained) = make_turn_harvest_scenario();
        let badge_text = format!("+{gained}");
        let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
        let session_json = serde_json::to_string(&session).unwrap();

        let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
        cfg.viewport = viewport;
        cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        cfg.storage = Some(MemoryStorage::new([
            ("session".to_owned(), session_json),
            ("dock-side".to_owned(), dock_side.to_owned()),
        ]));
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
        assert!(!has_floating_badge(&app, &badge_text), "floating gain badge should not show before turn harvest");

        app.fast_forward(Duration::from_secs(1)).unwrap();
        advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(5), |a| {
            has_floating_badge(a, &badge_text)
        });

        let nodes = app.screen().layout_nodes();
        let (badge_box, chip) = floating_badge(&nodes, &badge_text).expect("floating harvest gain badge");
        assert!(badge_box.bounds.origin.y.0 < chip.bounds.origin.y.0);
        let badge_right = badge_box.bounds.origin.x.0 + badge_box.bounds.size.width.0;
        let chip_right = chip.bounds.origin.x.0 + chip.bounds.size.width.0;
        assert!((badge_right - chip_right).abs() <= 5.0);

        advance_until(&mut app, Duration::from_millis(50), Duration::from_secs(7), |a| {
            !has_floating_badge(a, &badge_text)
        });
    }
}
