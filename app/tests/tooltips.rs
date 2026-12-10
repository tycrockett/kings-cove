//! Headless layout and behavioral regression tests for the tooltip (nudge)
//! system across Bottom, Right, and Left docks, Phone/Wide/Short viewports,
//! all four anchors (Trade, Knight, Spells, EndTurn), resizes, and modal
//! suppression.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Action, Building, BuildingKind, Game, Market, Phase, PlayerId, Resource, Resources, Rng, balance::Settings,
};
use kings_cove_protocol::{MatchView, Session};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const NARROW_PHONE: Size<Points> = Size { width: Points(360.0), height: Points(640.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };
const SHORT: Size<Points> = Size { width: Points(1280.0), height: Points(420.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn match_view(version: u64, seat: PlayerId, game: Game, can_undo: bool) -> MatchView {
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
        can_undo,
        tournament: None,
    }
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

fn rect_of(node: &LayoutNode) -> (f32, f32, f32, f32) {
    (node.bounds.origin.x.0, node.bounds.origin.y.0, node.bounds.size.width.0, node.bounds.size.height.0)
}

fn overlaps((ax, ay, aw, ah): (f32, f32, f32, f32), (bx, by, bw, bh): (f32, f32, f32, f32)) -> bool {
    ax < bx + bw - 0.5 && ax + aw > bx + 0.5 && ay < by + bh - 0.5 && ay + ah > by + 0.5
}

/// Finds a deterministic non-7 roll that leaves player 0 without unexpected gains.
fn roll_non_seven(before: &Game) -> Game {
    for seed in 1_u64..100 {
        let mut g = before.clone();
        let mut rng = Rng::new(seed);
        if g.apply(PlayerId(0), Action::Roll, &mut rng).is_ok()
            && let Some((a, b)) = g.dice
            && a + b != 7
        {
            return g;
        }
    }
    panic!("could not find non-7 roll");
}

fn base_playing_game() -> Game {
    let mut rng = Rng::new(11);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 5;
    game.current = PlayerId(0);
    game.dice = None;
    game.players[0].mana_ready_round = 9;
    game.players[0].resources = Resources::ZERO;
    game.players[0].cards.knights = 0;
    game.market = Some(Market { hot: Resource::Food, warm: Resource::Stone });
    game
}

/// Starts a headless app at `viewport` and `dock_side`, presses "Roll the dice",
/// advances past the dice-landing animation, and waits for `tip_text` to settle.
fn start_and_roll(
    before: Game,
    after: Game,
    viewport: Size<Points>,
    dock_side: &str,
    can_undo: bool,
    tip_text: &str,
) -> Headless {
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), dock_side.to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before, false)),
        ),
        (
            "POST http://127.0.0.1:8787/action".to_owned(),
            json_ok(&match_view(2, PlayerId(0), after, can_undo)),
        ),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Roll the dice").unwrap();
    app.settle();

    app.press("Roll the dice").unwrap();
    // Advance past dice flight animation so `dice_hidden` becomes false and the tip appears.
    app.clock().advance_to(app.clock().now() + Duration::from_millis(2500));
    app.settle();
    app.wait_for(tip_text).unwrap();
    app.settle();
    app
}

/// Finds the tooltip bubble node and its sibling connector segment(s) in the
/// tip layer container.
fn tip_geometry<'a>(nodes: &'a [LayoutNode], tip_text: &str) -> (&'a LayoutNode, Vec<&'a LayoutNode>) {
    let text_node = by_text(nodes, tip_text);
    let bubble = parent_of(nodes, text_node);
    let container = parent_of(nodes, bubble);
    let segments: Vec<&LayoutNode> = nodes
        .iter()
        .filter(|n| {
            n.parent == container.id
                && n.id != bubble.id
                && n.bounds.size.width.0 > 0.5
                && n.bounds.size.height.0 > 0.5
        })
        .collect();
    (bubble, segments)
}

/// Locates the three inventory action chips (`Trade`, `Knight`, `Spells`) from
/// the layout tree.
fn inventory_chips(nodes: &[LayoutNode]) -> (&LayoutNode, &LayoutNode, &LayoutNode) {
    // Knight chip carries "×0" or "×1" etc. (specifically the one inside the inventory row).
    let knight_text = nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.starts_with('×')))
        .expect("knight count text");
    let knight = parent_of(nodes, knight_text);
    let row = parent_of(nodes, knight);
    let row_children: Vec<&LayoutNode> = nodes.iter().filter(|n| n.parent == row.id).collect();
    // In horizontal bottom dock, row has [resource_block, trade, knight, spells] (4 children).
    // In vertical side dock, the action sub-row has [trade, knight, spells] (3 children).
    let k_idx = row_children.iter().position(|n| n.id == knight.id).expect("knight in row");
    assert!(k_idx >= 1 && k_idx + 1 < row_children.len(), "expected trade before and spells after knight");
    (row_children[k_idx - 1], knight, row_children[k_idx + 1])
}

fn end_turn_button(nodes: &[LayoutNode]) -> &LayoutNode {
    parent_of(nodes, by_text(nodes, "End turn"))
}

fn assert_in_viewport(rect: (f32, f32, f32, f32), vp: Size<Points>, label: &str) {
    let (x, y, w, h) = rect;
    assert!(
        x >= 6.0 && x + w <= vp.width.0 - 6.0 && y >= 6.0 && y + h <= vp.height.0 - 6.0,
        "{label}: bubble rect ({x:.1}, {y:.1}, {w:.1}x{h:.1}) out of viewport ({}x{})",
        vp.width.0,
        vp.height.0
    );
}

#[test]
fn bottom_dock_tooltips_connect_accurately_for_all_anchors_and_viewports() {
    // 1. EndTurn ("Nothing left: end your turn") across PHONE, WIDE, SHORT, NARROW_PHONE + Undo.
    let before = base_playing_game();
    let after = roll_non_seven(&before);
    let mut app = start_and_roll(before, after, PHONE, "bottom", true, "Nothing left: end your turn");

    for (vp_name, vp) in [("phone", PHONE), ("wide", WIDE), ("short", SHORT), ("narrow", NARROW_PHONE)] {
        app.set_viewport(vp).unwrap();
        app.settle();
        let nodes = app.screen().layout_nodes();
        let (bubble, segs) = tip_geometry(&nodes, "Nothing left: end your turn");
        let anchor = end_turn_button(&nodes);
        let br = rect_of(bubble);
        let ar = rect_of(anchor);

        assert_in_viewport(br, vp, &format!("EndTurn/{vp_name}"));
        assert_eq!(segs.len(), 1, "EndTurn/{vp_name}: expected 1 vertical line segment");
        let sr = rect_of(segs[0]);
        let anchor_cx = ar.0 + ar.2 * 0.5;
        let line_cx = sr.0 + sr.2 * 0.5;
        assert!(
            (line_cx - anchor_cx).abs() <= 2.0,
            "EndTurn/{vp_name}: line_cx={line_cx:.1} missed anchor_cx={anchor_cx:.1}"
        );
        assert!(
            (sr.1 - (br.1 + br.3)).abs() <= 2.0,
            "EndTurn/{vp_name}: line top ({:.1}) should touch bubble bottom ({:.1})",
            sr.1,
            br.1 + br.3
        );
        assert!(
            ((sr.1 + sr.3) - (ar.1 - 3.0)).abs() <= 2.0,
            "EndTurn/{vp_name}: line bottom ({:.1}) should touch anchor ring top ({:.1})",
            sr.1 + sr.3,
            ar.1 - 3.0
        );
        // Must not overlap Undo button.
        let undo = parent_of(&nodes, by_text(&nodes, "Undo"));
        assert!(!overlaps(br, rect_of(undo)), "EndTurn/{vp_name}: bubble overlapped Undo");
    }

    // 2. Spells ("Magic is ready!") on PHONE and WIDE.
    let mut before = base_playing_game();
    before.players[0].mana_ready_round = 5;
    before.players[0].resources = Resources { wood: 3, stone: 3, food: 3, iron: 3 };
    let after = roll_non_seven(&before);
    let mut app = start_and_roll(before, after, PHONE, "bottom", false, "Magic is ready!");

    for (vp_name, vp) in [("phone", PHONE), ("wide", WIDE)] {
        app.set_viewport(vp).unwrap();
        app.settle();
        let nodes = app.screen().layout_nodes();
        let (bubble, segs) = tip_geometry(&nodes, "Magic is ready!");
        let (_, _, spells) = inventory_chips(&nodes);
        let br = rect_of(bubble);
        let ar = rect_of(spells);

        assert_in_viewport(br, vp, &format!("Spells/{vp_name}"));
        assert_eq!(segs.len(), 1, "Spells/{vp_name}: expected 1 vertical line segment");
        let sr = rect_of(segs[0]);
        let anchor_cx = ar.0 + ar.2 * 0.5;
        let line_cx = sr.0 + sr.2 * 0.5;
        assert!(
            (line_cx - anchor_cx).abs() <= 2.0,
            "Spells/{vp_name}: line_cx={line_cx:.1} missed anchor_cx={anchor_cx:.1} (bubble={br:?})"
        );
        assert!(
            ((sr.1 + sr.3) - (ar.1 - 3.0)).abs() <= 2.0,
            "Spells/{vp_name}: line bottom ({:.1}) missed ring top ({:.1})",
            sr.1 + sr.3,
            ar.1 - 3.0
        );
        // Bubble must sit cleanly above the inventory row.
        assert!(br.1 + br.3 < ar.1 - 20.0, "Spells/{vp_name}: bubble covered dock/strip");
    }

    // 3. Trade ("Market: 2 Food → 1 of anything") — long text on narrow phone!
    let mut before = base_playing_game();
    before.players[0].resources = Resources { wood: 0, stone: 0, food: 3, iron: 0 };
    let after = roll_non_seven(&before);
    let app = start_and_roll(before, after, NARROW_PHONE, "bottom", false, "Market: 2 Food → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Food → 1 of anything");
    let (trade, _, _) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let ar = rect_of(trade);
    assert_in_viewport(br, NARROW_PHONE, "Trade/narrow");
    assert_eq!(segs.len(), 1);
    let sr = rect_of(segs[0]);
    assert!(
        ((sr.0 + sr.2 * 0.5) - (ar.0 + ar.2 * 0.5)).abs() <= 2.0,
        "Trade/narrow: line stayed locked to Trade center even when bubble clamped"
    );
}

#[test]
fn side_dock_tooltips_stay_outside_sidebar_and_never_cover_sibling_chips() {
    // Test Spells (inner on Right, edge-adjacent on Left) and Trade (edge-adjacent on Right, inner on Left).
    // 1. Right dock + Spells ("Magic is ready!"): uses gutter elbow and stays strictly left of sidebar.
    let mut before = base_playing_game();
    before.players[0].mana_ready_round = 5;
    before.players[0].resources = Resources { wood: 3, stone: 3, food: 3, iron: 3 };
    let after = roll_non_seven(&before);
    let app = start_and_roll(before.clone(), after.clone(), WIDE, "right", false, "Magic is ready!");

    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Magic is ready!");
    let (trade, knight, spells) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let sr_spells = rect_of(spells);
    let sidebar_left = WIDE.width.0 - 240.0;

    assert_in_viewport(br, WIDE, "Right/Spells");
    assert!(
        br.0 + br.2 <= sidebar_left - 8.0,
        "Right/Spells: bubble right ({:.1}) must sit outside right sidebar ({sidebar_left:.1})",
        br.0 + br.2
    );
    assert!(!overlaps(br, rect_of(trade)), "Right/Spells: bubble must not overlap Trade");
    assert!(!overlaps(br, rect_of(knight)), "Right/Spells: bubble must not overlap Knight");
    assert!(!overlaps(br, sr_spells), "Right/Spells: bubble must not overlap Spells");
    assert_eq!(segs.len(), 2, "Right/Spells: expected 2-segment gutter elbow connector");
    let horiz = segs.iter().find(|s| s.bounds.size.width.0 > s.bounds.size.height.0).expect("horizontal segment");
    let stub = segs.iter().find(|s| s.bounds.size.height.0 >= s.bounds.size.width.0).expect("vertical stub");
    let hr = rect_of(horiz);
    let vr = rect_of(stub);
    assert!(hr.1 >= sr_spells.1 + sr_spells.3 + 2.5, "Right/Spells: horizontal line should run in gutter below chips");
    assert!(
        ((vr.0 + vr.2 * 0.5) - (sr_spells.0 + sr_spells.2 * 0.5)).abs() <= 2.0,
        "Right/Spells: vertical stub must align with Spells center"
    );

    // 2. Left dock + Spells ("Magic is ready!"): edge-adjacent -> straight horizontal line outside left sidebar.
    let app = start_and_roll(before, after, WIDE, "left", false, "Magic is ready!");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Magic is ready!");
    let (trade, knight, spells) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let ar = rect_of(spells);
    let sidebar_right = 240.0;

    assert_in_viewport(br, WIDE, "Left/Spells");
    assert!(
        br.0 >= sidebar_right + 8.0,
        "Left/Spells: bubble left ({:.1}) must sit outside left sidebar ({sidebar_right:.1})",
        br.0
    );
    assert!(!overlaps(br, rect_of(trade)));
    assert!(!overlaps(br, rect_of(knight)));
    assert_eq!(segs.len(), 1, "Left/Spells: expected single horizontal connector");
    let sr = rect_of(segs[0]);
    assert!((sr.0 - (ar.0 + ar.2 + 3.0)).abs() <= 2.0, "Left/Spells: line should start at Spells right ring edge");
    assert!(((sr.0 + sr.2) - br.0).abs() <= 2.0, "Left/Spells: line should end at bubble left edge");

    // 3. Left dock + Trade ("Market: 2 Food → 1 of anything"): inner -> gutter elbow outside left sidebar!
    let mut before = base_playing_game();
    before.players[0].resources = Resources { wood: 0, stone: 0, food: 3, iron: 0 };
    let after = roll_non_seven(&before);
    let app = start_and_roll(before, after, WIDE, "left", false, "Market: 2 Food → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Food → 1 of anything");
    let (trade, knight, spells) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let tr = rect_of(trade);
    assert_in_viewport(br, WIDE, "Left/Trade");
    assert!(br.0 >= sidebar_right + 8.0, "Left/Trade: bubble must sit outside left sidebar");
    assert!(!overlaps(br, rect_of(knight)));
    assert!(!overlaps(br, rect_of(spells)));
    assert_eq!(segs.len(), 2, "Left/Trade: expected 2-segment gutter elbow");
    let stub = segs.iter().find(|s| s.bounds.size.height.0 >= s.bounds.size.width.0).expect("vertical stub");
    let vr = rect_of(stub);
    assert!(
        ((vr.0 + vr.2 * 0.5) - (tr.0 + tr.2 * 0.5)).abs() <= 2.0,
        "Left/Trade: vertical stub must align with Trade center"
    );

    // 4. Right dock + Trade ("Market: 2 Food → 1 of anything"): edge-adjacent -> straight horizontal line.
    let mut before = base_playing_game();
    before.players[0].resources = Resources { wood: 0, stone: 0, food: 3, iron: 0 };
    let after = roll_non_seven(&before);
    let app = start_and_roll(before, after, WIDE, "right", false, "Market: 2 Food → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Food → 1 of anything");
    let (trade, knight, spells) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let tr = rect_of(trade);
    assert_in_viewport(br, WIDE, "Right/Trade");
    assert!(br.0 + br.2 <= sidebar_left - 8.0, "Right/Trade: bubble must sit left of sidebar");
    assert!(!overlaps(br, rect_of(knight)));
    assert!(!overlaps(br, rect_of(spells)));
    assert_eq!(segs.len(), 1, "Right/Trade: expected straight horizontal connector");
    let sr = rect_of(segs[0]);
    assert!(((sr.0 + sr.2) - (tr.0 - 3.0)).abs() <= 2.0, "Right/Trade: line must meet Trade left ring edge");
    assert!((sr.0 - (br.0 + br.2)).abs() <= 2.0, "Right/Trade: line must meet bubble right edge");

    // 5. Right & Left dock + Knight ("Deploy Knight"): middle chip -> gutter elbow on BOTH sides.
    let mut before = base_playing_game();
    let town_vertex = before
        .board
        .tiles
        .iter()
        .find(|t| before.structure_at(t.id).is_none() && before.robber_at(t.id).is_none())
        .unwrap()
        .vertices[0];
    before.buildings[town_vertex.index()] = Some(Building { owner: PlayerId(0), kind: BuildingKind::Town });
    before.players[0].cards.knights = 1;
    let after = roll_non_seven(&before);
    for (side, check_left) in [("right", true), ("left", false)] {
        let app = start_and_roll(before.clone(), after.clone(), WIDE, side, false, "Deploy Knight");
        let nodes = app.screen().layout_nodes();
        let (bubble, segs) = tip_geometry(&nodes, "Deploy Knight");
        let (trade, knight, spells) = inventory_chips(&nodes);
        let br = rect_of(bubble);
        let kr = rect_of(knight);
        assert_in_viewport(br, WIDE, &format!("{side}/Knight"));
        if check_left {
            assert!(br.0 + br.2 <= sidebar_left - 8.0, "{side}/Knight: bubble must sit left of sidebar");
        } else {
            assert!(br.0 >= sidebar_right + 8.0, "{side}/Knight: bubble must sit right of sidebar");
        }
        assert!(!overlaps(br, rect_of(trade)));
        assert!(!overlaps(br, rect_of(spells)));
        assert_eq!(segs.len(), 2, "{side}/Knight: expected 2-segment gutter elbow");
        let stub = segs.iter().find(|s| s.bounds.size.height.0 >= s.bounds.size.width.0).expect("vertical stub");
        let vr = rect_of(stub);
        assert!(((vr.0 + vr.2 * 0.5) - (kr.0 + kr.2 * 0.5)).abs() <= 2.0);
    }

    // 6. Right & Left dock + EndTurn ("Nothing left: end your turn") on SHORT viewport.
    let before = base_playing_game();
    let after = roll_non_seven(&before);
    for (side, check_left) in [("right", true), ("left", false)] {
        let app = start_and_roll(before.clone(), after.clone(), SHORT, side, true, "Nothing left: end your turn");
        let nodes = app.screen().layout_nodes();
        let (bubble, segs) = tip_geometry(&nodes, "Nothing left: end your turn");
        let end_turn = end_turn_button(&nodes);
        let br = rect_of(bubble);
        let er = rect_of(end_turn);
        assert_in_viewport(br, SHORT, &format!("{side}/EndTurn/short"));
        if check_left {
            assert!(br.0 + br.2 <= sidebar_left - 8.0, "{side}/EndTurn/short: bubble must sit left of sidebar");
        } else {
            assert!(br.0 >= sidebar_right + 8.0, "{side}/EndTurn/short: bubble must sit right of sidebar");
        }
        assert_eq!(segs.len(), 1, "{side}/EndTurn/short: expected straight horizontal line");
        let sr = rect_of(segs[0]);
        assert!(
            ((sr.1 + sr.3 * 0.5) - (er.1 + er.3 * 0.5)).abs() <= 2.0,
            "{side}/EndTurn/short: line must align with EndTurn vertical center"
        );
    }
}

#[test]
fn tooltips_hide_under_modals_and_targeting_modes_and_resume_cleanly() {
    // Queue BOTH DeployKnight AND MagicReady at once.
    let mut before = base_playing_game();
    let town_vertex = before
        .board
        .tiles
        .iter()
        .find(|t| before.structure_at(t.id).is_none() && before.robber_at(t.id).is_none())
        .unwrap()
        .vertices[0];
    before.buildings[town_vertex.index()] = Some(Building { owner: PlayerId(0), kind: BuildingKind::Town });
    before.players[0].cards.knights = 1;
    before.players[0].mana_ready_round = 5;
    before.players[0].resources = Resources { wood: 3, stone: 3, food: 3, iron: 3 };
    let after = roll_non_seven(&before);

    let mut app = start_and_roll(before.clone(), after.clone(), WIDE, "bottom", false, "Deploy Knight");

    // Verify Deploy Knight is properly anchored to Knight chip.
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Deploy Knight");
    let (_, knight, _) = inventory_chips(&nodes);
    assert_in_viewport(rect_of(bubble), WIDE, "DeployKnight");
    assert_eq!(segs.len(), 1);
    let sr = rect_of(segs[0]);
    let kr = rect_of(knight);
    assert!(((sr.0 + sr.2 * 0.5) - (kr.0 + kr.2 * 0.5)).abs() <= 2.0);

    // Tapping "Road" dismisses Deploy Knight (promoting MagicReady from pending_nudges)
    // AND opens the Road item card sheet — MagicReady MUST NOT float over the open sheet!
    app.press("Road").unwrap();
    app.wait_for("Close").unwrap();
    app.settle();
    assert!(
        !app.screen().texts().iter().any(|t| *t == "Magic is ready!" || *t == "Deploy Knight"),
        "tooltips must stay hidden while item card sheet is open"
    );

    // Closing the sheet lets MagicReady appear cleanly anchored to Spells.
    app.press("Close").unwrap();
    app.wait_for_gone("Close", Duration::from_secs(2)).unwrap();
    app.wait_for("Magic is ready!").unwrap();
    app.settle();

    // Tapping the Knight chip enters Mode::Deploy: tooltip hides while targeting.
    app.press("×1").unwrap();
    app.settle();
    assert!(
        !app.screen().texts().contains(&"Magic is ready!"),
        "tooltips must hide while in a board targeting mode"
    );

    // Now test switching dock side via Menu on Right dock -> Left dock while a tip is queued.
    let mut app2 = start_and_roll(before, after, WIDE, "right", false, "Deploy Knight");
    app2.press("Menu").unwrap();
    app2.wait_for("Resume").unwrap();
    app2.settle();
    assert!(
        !app2.screen().texts().iter().any(|t| *t == "Magic is ready!" || *t == "Deploy Knight"),
        "tooltips must stay hidden while Menu sheet is open"
    );

    app2.press("Left").unwrap();
    app2.press("Resume").unwrap();
    app2.wait_for_gone("Resume", Duration::from_secs(2)).unwrap();
    app2.wait_for("Magic is ready!").unwrap();
    app2.settle();

    let nodes = app2.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Magic is ready!");
    let (_, _, spells) = inventory_chips(&nodes);
    let br = rect_of(bubble);
    let sp = rect_of(spells);
    assert_in_viewport(br, WIDE, "MagicReady/after-dock-switch");
    assert!(br.0 >= 240.0 + 8.0, "bubble must sit outside Left sidebar after switch");
    assert_eq!(segs.len(), 1, "Left/Spells must use straight horizontal connector after switching from Right");
    let sr = rect_of(segs[0]);
    assert!((sr.0 - (sp.0 + sp.2 + 3.0)).abs() <= 2.0, "line must meet Spells right ring edge");
    assert!(((sr.0 + sr.2) - br.0).abs() <= 2.0, "line must meet bubble left edge");
}
