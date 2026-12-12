//! Headless layout and behavioral regression tests for the tooltip (nudge)
//! system across Bottom, Right, and Left docks, Phone/Wide/Short viewports,
//! all three anchors (Trade, Spells, EndTurn), resizes, and modal suppression.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Building, BuildingKind, Game, Phase, PlayerId, Resource, Resources, Rng, Spell, TileBuilding, TileBuildingKind,
    balance::{self, Settings},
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

fn building(owner: PlayerId, kind: BuildingKind) -> Building {
    Building { owner, kind, hp: kind.max_hp(), final_stand_granted: false, recruited_this_turn: false }
}

/// Transitions from Bob's turn to Alice's turn so `follow_nudges` evaluates fresh turn-start tips.
fn start_alice_turn(after_template: &Game) -> (Game, Game) {
    let mut before = after_template.clone();
    before.current = PlayerId(1);
    before.round = after_template.round.saturating_sub(1).max(1);
    let after = after_template.clone();
    (before, after)
}

fn base_playing_game() -> Game {
    let mut rng = Rng::new(11);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 5;
    game.current = PlayerId(0);
    game.players[0].resources = Resources::ZERO;
    game
}

/// Gives Alice an active Castle + enough Mana so Spells are visible and castable.
fn enable_spells(game: &mut Game) {
    let tile = game.board.tiles.iter().find(|t| !t.barren && game.robber_at(t.id).is_none()).unwrap().clone();
    game.buildings[tile.vertices[0].index()] = Some(building(PlayerId(0), BuildingKind::City));
    game.players[0].resources.mana = 4;
}

/// Gives Alice an active Market on a Stone tile and 3 Stone so the 2:1 Market nudge fires.
fn enable_stone_market(game: &mut Game) {
    let stone_tile = game
        .board
        .tiles
        .iter()
        .find(|t| !t.barren && t.resource == Resource::Stone && game.robber_at(t.id).is_none())
        .unwrap()
        .clone();
    game.buildings[stone_tile.vertices[0].index()] = Some(building(PlayerId(0), BuildingKind::Town));
    game.tile_buildings[stone_tile.id.index()] = Some(TileBuilding {
        owner: PlayerId(0),
        kind: TileBuildingKind::Market,
        hp: balance::TILE_BUILDING_HP,
        inactive: None,
        recruited_this_turn: false,
    });
    game.players[0].resources = Resources { wood: 0, stone: 7, food: 0, iron: 0, mana: 0 };
}

fn start_and_trigger(
    after: Game,
    viewport: Size<Points>,
    dock_side: &str,
    can_undo: bool,
    tip_text: &str,
) -> Headless {
    start_and_trigger_with(after, viewport, dock_side, can_undo, tip_text, Duration::from_millis(300), |_| {})
}

fn start_and_trigger_with(
    after: Game,
    viewport: Size<Points>,
    dock_side: &str,
    can_undo: bool,
    tip_text: &str,
    poll_delay: Duration,
    before_turn: impl FnOnce(&mut Headless),
) -> Headless {
    let (before, after) = start_alice_turn(&after);
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), dock_side.to_owned()),
    ]));
    let mut poll2 = json_ok(&match_view(2, PlayerId(0), after, can_undo));
    poll2.delay = poll_delay;
    let network = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
            json_ok(&match_view(1, PlayerId(0), before, false)),
        ),
        ("http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=1".to_owned(), poll2),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(std::sync::Arc::new(network));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    before_turn(&mut app);
    app.fast_forward(poll_delay + Duration::from_millis(200)).unwrap();
    app.wait_for(tip_text).unwrap();
    app.settle();
    app
}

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

/// Locates the `Trade` and optional `Spells` action chips from the inventory row.
/// `spells_label` is the mana or scroll count text inside the Spells chip (e.g. "4" or "×1").
fn trade_and_spells_chips<'a>(nodes: &'a [LayoutNode], spells_label: &str) -> (&'a LayoutNode, &'a LayoutNode) {
    // Pick the text node whose parent is the Spells chip (which has sibling Trade chip immediately before it).
    let spells_text = nodes
        .iter()
        .rev()
        .find(|n| {
            if !n.text.as_ref().is_some_and(|t| t.text.text.as_str() == spells_label) {
                return false;
            }
            let chip = parent_of(nodes, n);
            let row = parent_of(nodes, chip);
            let siblings: Vec<_> = nodes.iter().filter(|c| c.parent == row.id).collect();
            siblings.iter().position(|c| c.id == chip.id).is_some_and(|i| i >= 1)
                && chip.bounds.size.height.0 >= 28.0
                && chip.bounds.size.height.0 <= 50.0
        })
        .unwrap_or_else(|| panic!("missing spells chip with text {spells_label:?}"));
    let spells = parent_of(nodes, spells_text);
    let row = parent_of(nodes, spells);
    let row_children: Vec<&LayoutNode> = nodes.iter().filter(|n| n.parent == row.id).collect();
    let s_idx = row_children.iter().position(|n| n.id == spells.id).expect("spells in row");
    assert!(s_idx >= 1, "expected trade immediately before spells");
    (row_children[s_idx - 1], spells)
}

/// Locates the Trade chip when Spells is hidden (Trade is the visible sibling right of the resource bar).
fn trade_chip_only<'a>(nodes: &'a [LayoutNode], resource_text: &str) -> &'a LayoutNode {
    // Walk up from the dock resource chip (`y > 100`, not the top bar card count)
    // until we reach the inventory row whose visible sibling sits right of the resource bar.
    let mut cur = nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == resource_text) && n.bounds.origin.y.0 > 100.0)
        .unwrap_or_else(|| panic!("missing dock resource text node {resource_text:?}"));
    let res_y = cur.bounds.origin.y.0;
    for _ in 0..8 {
        let Some(p) = nodes.iter().find(|n| n.id == cur.parent) else { break };
        let cur_right = cur.bounds.origin.x.0 + cur.bounds.size.width.0;
        if cur.bounds.size.width.0 > 120.0
            && let Some(trade) = nodes.iter().find(|n| {
                n.parent == p.id
                    && n.id != cur.id
                    && n.bounds.origin.x.0 >= cur_right - 1.0
                    && n.bounds.size.width.0 >= 24.0
                    && n.bounds.size.width.0 <= 64.0
                    && (n.bounds.origin.y.0 - res_y).abs() <= 24.0
            })
        {
            return trade;
        }
        cur = p;
    }
    panic!("trade chip sibling right of resource bar for {resource_text:?}");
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
    let after = base_playing_game();
    let mut app = start_and_trigger(after, PHONE, "bottom", true, "Nothing left: end your turn");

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
        let undo = parent_of(&nodes, by_text(&nodes, "Undo"));
        assert!(!overlaps(br, rect_of(undo)), "EndTurn/{vp_name}: bubble overlapped Undo");
    }

    // 2. Spells ("Spells ready!") on PHONE and WIDE.
    let mut after = base_playing_game();
    enable_spells(&mut after);
    let mut app = start_and_trigger(after, PHONE, "bottom", false, "Spells ready!");

    for (vp_name, vp) in [("phone", PHONE), ("wide", WIDE)] {
        app.set_viewport(vp).unwrap();
        app.settle();
        let nodes = app.screen().layout_nodes();
        let (bubble, segs) = tip_geometry(&nodes, "Spells ready!");
        let (_, spells) = trade_and_spells_chips(&nodes, "4");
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
        assert!(br.1 + br.3 < ar.1 - 20.0, "Spells/{vp_name}: bubble covered dock/strip");
    }

    // 3. Trade ("Market: 2 Stone → 1 of anything") — long text on narrow phone!
    let mut after = base_playing_game();
    enable_stone_market(&mut after);
    let app = start_and_trigger(after, NARROW_PHONE, "bottom", false, "Market: 2 Stone → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Stone → 1 of anything");
    let trade = trade_chip_only(&nodes, "7");
    let br = rect_of(bubble);
    let ar = rect_of(trade);
    assert_in_viewport(br, NARROW_PHONE, "Trade/narrow");
    assert_eq!(segs.len(), 1);
    let sr = rect_of(segs[0]);
    assert!(
        ((sr.0 + sr.2 * 0.5) - (ar.0 + ar.2 * 0.5)).abs() <= 2.0,
        "Trade/narrow: line stayed locked to Trade center even when bubble clamped: sr={sr:?}, ar={ar:?}, br={br:?}"
    );
}

#[test]
fn side_dock_tooltips_stay_outside_sidebar_and_never_cover_sibling_chips() {
    let sidebar_left = WIDE.width.0 - 240.0;
    let sidebar_right = 240.0;

    // 1. Right dock + Spells ("Spells ready!"): uses gutter elbow and stays strictly left of sidebar.
    let mut after = base_playing_game();
    enable_spells(&mut after);
    let app = start_and_trigger(after.clone(), WIDE, "right", false, "Spells ready!");

    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Spells ready!");
    let (trade, spells) = trade_and_spells_chips(&nodes, "4");
    let br = rect_of(bubble);
    let sr_spells = rect_of(spells);

    assert_in_viewport(br, WIDE, "Right/Spells");
    assert!(
        br.0 + br.2 <= sidebar_left - 8.0,
        "Right/Spells: bubble right ({:.1}) must sit outside right sidebar ({sidebar_left:.1})",
        br.0 + br.2
    );
    assert!(!overlaps(br, rect_of(trade)), "Right/Spells: bubble must not overlap Trade");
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

    // 2. Left dock + Spells ("Spells ready!"): edge-adjacent -> straight horizontal line outside left sidebar.
    let app = start_and_trigger(after, WIDE, "left", false, "Spells ready!");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Spells ready!");
    let (trade, spells) = trade_and_spells_chips(&nodes, "4");
    let br = rect_of(bubble);
    let ar = rect_of(spells);

    assert_in_viewport(br, WIDE, "Left/Spells");
    assert!(
        br.0 >= sidebar_right + 8.0,
        "Left/Spells: bubble left ({:.1}) must sit outside left sidebar ({sidebar_right:.1})",
        br.0
    );
    assert!(!overlaps(br, rect_of(trade)));
    assert_eq!(segs.len(), 1, "Left/Spells: expected single horizontal connector");
    let sr = rect_of(segs[0]);
    assert!((sr.0 - (ar.0 + ar.2 + 3.0)).abs() <= 2.0, "Left/Spells: line should start at Spells right ring edge");
    assert!(((sr.0 + sr.2) - br.0).abs() <= 2.0, "Left/Spells: line should end at bubble left edge");

    // 3. Left dock + Trade ("Market: 2 Stone → 1 of anything"): with Spells also visible, Trade is inner -> gutter elbow!
    let mut after = base_playing_game();
    enable_stone_market(&mut after);
    // Keep Spells chip mounted (Castle present) with 0 Mana so MarketDeal is the active nudge.
    let castle_tile = game_castle_tile(&after);
    after.buildings[castle_tile.index()] = Some(building(PlayerId(0), BuildingKind::City));
    let app = start_and_trigger(after.clone(), WIDE, "left", false, "Market: 2 Stone → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Stone → 1 of anything");
    let (trade, spells) = trade_and_spells_chips(&nodes, "0");
    let br = rect_of(bubble);
    let tr = rect_of(trade);
    assert_in_viewport(br, WIDE, "Left/Trade");
    assert!(br.0 >= sidebar_right + 8.0, "Left/Trade: bubble must sit outside left sidebar");
    assert!(!overlaps(br, rect_of(spells)));
    assert_eq!(segs.len(), 2, "Left/Trade: expected 2-segment gutter elbow");
    let stub = segs.iter().find(|s| s.bounds.size.height.0 >= s.bounds.size.width.0).expect("vertical stub");
    let vr = rect_of(stub);
    assert!(
        ((vr.0 + vr.2 * 0.5) - (tr.0 + tr.2 * 0.5)).abs() <= 2.0,
        "Left/Trade: vertical stub must align with Trade center"
    );

    // 4. Right dock + Trade ("Market: 2 Stone → 1 of anything"): edge-adjacent -> straight horizontal line.
    let app = start_and_trigger(after, WIDE, "right", false, "Market: 2 Stone → 1 of anything");
    let nodes = app.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Market: 2 Stone → 1 of anything");
    let (trade, spells) = trade_and_spells_chips(&nodes, "0");
    let br = rect_of(bubble);
    let tr = rect_of(trade);
    assert_in_viewport(br, WIDE, "Right/Trade");
    assert!(br.0 + br.2 <= sidebar_left - 8.0, "Right/Trade: bubble must sit left of sidebar");
    assert!(!overlaps(br, rect_of(spells)));
    assert_eq!(segs.len(), 1, "Right/Trade: expected straight horizontal connector");
    let sr = rect_of(segs[0]);
    assert!(((sr.0 + sr.2) - (tr.0 - 3.0)).abs() <= 2.0, "Right/Trade: line must meet Trade left ring edge");
    assert!((sr.0 - (br.0 + br.2)).abs() <= 2.0, "Right/Trade: line must meet bubble right edge");

    // 5. Right & Left dock + EndTurn ("Nothing left: end your turn") on SHORT viewport.
    let after = base_playing_game();
    for (side, check_left) in [("right", true), ("left", false)] {
        let app = start_and_trigger(after.clone(), SHORT, side, true, "Nothing left: end your turn");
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

fn game_castle_tile(game: &Game) -> kings_cove_engine::VertexId {
    game.board
        .tiles
        .iter()
        .find(|t| !t.barren && game.tile_buildings[t.id.index()].is_none())
        .unwrap()
        .vertices[0]
}

#[test]
fn tooltips_hide_under_modals_and_targeting_modes_and_resume_cleanly() {
    // Queue BOTH FreeSpell(Windfall) AND MagicReady at once so the first press advances to MagicReady.
    let mut after = base_playing_game();
    enable_spells(&mut after);
    after.players[0].scrolls.push(Spell::Windfall);
    after.players[0].resources = Resources { wood: 9, stone: 3, food: 3, iron: 3, mana: 4 };

    let mut app = start_and_trigger(after.clone(), WIDE, "bottom", false, "Free spell: Windfall");

    // Opening Economy Breakdown hides tooltips (even while MagicReady is queued next).
    app.press("9").unwrap();
    app.wait_for("Economy Breakdown").unwrap();
    app.settle();
    assert!(
        !app.screen().texts().iter().any(|t| *t == "Spells ready!" || *t == "Free spell: Windfall"),
        "tooltips must stay hidden while Economy Breakdown sheet is open"
    );

    // Closing Economy Breakdown reveals the queued MagicReady tooltip cleanly.
    app.press("Close").unwrap();
    app.wait_for_gone("Economy Breakdown", Duration::from_secs(2)).unwrap();
    app.wait_for("Spells ready!").unwrap();
    app.settle();

    // Entering Road targeting mode hides tooltips.
    app.press("Road").unwrap();
    app.settle();
    assert!(
        !app.screen().texts().contains(&"Spells ready!"),
        "tooltips must hide while in a board targeting mode"
    );

    // Switching dock sides via Menu hides while open, then re-anchors cleanly on the new side.
    let mut app2 = start_and_trigger(after, WIDE, "right", false, "Free spell: Windfall");
    app2.press("Menu").unwrap();
    app2.wait_for("Resume").unwrap();
    app2.settle();
    assert!(
        !app2.screen().texts().iter().any(|t| *t == "Spells ready!" || *t == "Free spell: Windfall"),
        "tooltips must stay hidden while Menu sheet is open"
    );

    app2.press("Left").unwrap();
    app2.press("Resume").unwrap();
    app2.wait_for_gone("Resume", Duration::from_secs(2)).unwrap();
    app2.wait_for("Spells ready!").unwrap();
    app2.settle();

    let nodes = app2.screen().layout_nodes();
    let (bubble, segs) = tip_geometry(&nodes, "Spells ready!");
    let (_, spells) = trade_and_spells_chips(&nodes, "×1");
    let br = rect_of(bubble);
    let sp = rect_of(spells);
    assert_in_viewport(br, WIDE, "SpellsReady/after-dock-switch");
    assert!(br.0 >= 240.0 + 8.0, "bubble must sit outside Left sidebar after switch");
    assert_eq!(segs.len(), 1, "Left/Spells must use straight horizontal connector after switching from Right");
    let sr = rect_of(segs[0]);
    assert!((sr.0 - (sp.0 + sp.2 + 3.0)).abs() <= 2.0, "line must meet Spells right ring edge");
    assert!(((sr.0 + sr.2) - br.0).abs() <= 2.0, "line must meet bubble left edge");
}
