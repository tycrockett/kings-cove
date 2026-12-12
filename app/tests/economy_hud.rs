//! Headless UI tests for the hybrid economy resource HUD, lightweight contextual
//! resource breakdown popover, action economic impact previews, and intentional
//! deficit allowance.

use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    Building, BuildingKind, Game, MageBranch, Phase, PlayerId, RecurringTrade, RecurringTradeId, Resource, Resources,
    Rng, Structure, StructureKind, TileBuilding, TileBuildingKind, Unit, UnitId, UnitKind,
    balance::{self, Settings},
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

fn start_game_ui(game: Game, viewport: Size<Points>, dock_side: &str) -> Headless {
    let wait_label = if game.current == PlayerId(0) { "Alice (you)" } else { "Bob" };
    let session = Session { code: "ABCD".into(), token: "tok".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = viewport;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), session_json),
        ("dock-side".to_owned(), dock_side.to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/poll?code=ABCD&token=tok&since=0".to_owned(),
        json_ok(&match_view(1, PlayerId(0), game)),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for(wait_label).unwrap();
    app.settle();
    app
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

fn texts_inside<'a>(nodes: &'a [LayoutNode], ancestor_id: u32) -> Vec<&'a LayoutNode> {
    fn is_descendant(nodes: &[LayoutNode], mut id: u32, ancestor: u32) -> bool {
        while id != 0 {
            if id == ancestor {
                return true;
            }
            let Some(n) = nodes.iter().find(|n| n.id == id) else { break };
            id = n.parent;
        }
        false
    }
    nodes
        .iter()
        .filter(|n| n.text.is_some() && is_descendant(nodes, n.id, ancestor_id))
        .collect()
}

fn make_clean_playing_game() -> Game {
    let mut rng = Rng::new(23);
    let mut game = Game::new(&["Alice".into(), "Bob".into()], &Settings::default(), &mut rng);
    game.phase = Phase::Playing;
    game.round = 3;
    game.current = PlayerId(0);
    game.robbers.clear();
    game.structures.clear();
    for t in &mut game.board.tiles {
        t.barren = false;
        t.plains = false;
        t.rich = false;
        t.resource = Resource::Stone;
    }
    game
}

#[test]
fn resource_cards_show_stockpile_net_income_and_conditional_mana() {
    let mut game = make_clean_playing_game();
    // Town on a vertex touching 3 Wood tiles -> +6 Wood/turn; 0 Stone/Food/Iron; 1 Villager -> -1 Food/turn.
    let center = game.board.tiles[9].id;
    let v0 = game.board.tile(center).vertices[0];
    for t in game.board.vertex(v0).tiles.clone() {
        game.board.tiles[t.index()].resource = Resource::Wood;
    }
    game.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    game.units.push(Unit::new(UnitId(1), PlayerId(0), UnitKind::Villager, center));
    game.players[0].resources = Resources { wood: 5, stone: 3, food: 2, iron: 1, mana: 0 };

    // During Setup before Mana is active: Mana card is hidden.
    let mut setup_game = game.clone();
    setup_game.phase = Phase::Setup { step: 0, placing: kings_cove_engine::SetupPlacing::Building };
    let setup_app = start_game_ui(setup_game, PHONE, "bottom");
    assert!(
        by_test_id(&setup_app.screen().layout_nodes(), "res-mana").is_none(),
        "Mana card must be hidden during setup"
    );

    // During Playing with 0 Castles: Mana card appears with 0/3 capacity and +1/turn; Wood shows +6, Food -1.
    let app = start_game_ui(game.clone(), PHONE, "bottom");
    let nodes = app.screen().layout_nodes();
    let mana_card_base = by_test_id(&nodes, "res-mana").expect("Mana card must appear during active play");
    let mana_base_texts: Vec<&str> = texts_inside(&nodes, mana_card_base.id)
        .into_iter()
        .map(|n| n.text.as_ref().unwrap().text.text.as_str())
        .collect();
    assert!(
        mana_base_texts.contains(&"0/3") && mana_base_texts.contains(&"+1"),
        "Base Mana card texts: {mana_base_texts:?}"
    );

    let wood_card = by_test_id(&nodes, "res-wood").expect("Wood card");
    let wood_nodes = texts_inside(&nodes, wood_card.id);
    let wood_texts: Vec<&str> = wood_nodes.iter().map(|n| n.text.as_ref().unwrap().text.text.as_str()).collect();
    assert!(wood_texts.contains(&"5") && wood_texts.contains(&"+6"), "Wood card texts: {wood_texts:?}");
    let wood_stockpile = wood_nodes.iter().find(|n| n.text.as_ref().unwrap().text.text == "5").unwrap();
    let wood_delta = wood_nodes.iter().find(|n| n.text.as_ref().unwrap().text.text == "+6").unwrap();
    assert_eq!(wood_stockpile.parent, wood_delta.parent, "stockpile and delta must share a side-by-side row");
    let values_row = nodes.iter().find(|n| n.id == wood_stockpile.parent).expect("values row");
    let wood_icon = nodes
        .iter()
        .find(|n| n.parent == wood_card.id && n.id != values_row.id && n.bounds.size.width.0 > 0.0)
        .expect("icon above values row");
    assert!(
        wood_delta.bounds.origin.x.0 >= wood_stockpile.bounds.origin.x.0 + wood_stockpile.bounds.size.width.0 - 0.5,
        "delta must sit to the right of stockpile: stockpile={:?} delta={:?}",
        wood_stockpile.bounds,
        wood_delta.bounds
    );
    assert!(
        values_row.bounds.origin.y.0 >= wood_icon.bounds.origin.y.0 + wood_icon.bounds.size.height.0 - 0.5,
        "values row must sit below icon: icon={:?} values_row={:?}",
        wood_icon.bounds,
        values_row.bounds
    );

    let food_card = by_test_id(&nodes, "res-food").expect("Food card");
    let food_texts: Vec<&str> = texts_inside(&nodes, food_card.id)
        .into_iter()
        .map(|n| n.text.as_ref().unwrap().text.text.as_str())
        .collect();
    assert!(food_texts.contains(&"2") && food_texts.contains(&"-1"), "Food card texts: {food_texts:?}");

    let stone_card = by_test_id(&nodes, "res-stone").expect("Stone card");
    let stone_texts: Vec<&str> = texts_inside(&nodes, stone_card.id)
        .into_iter()
        .map(|n| n.text.as_ref().unwrap().text.text.as_str())
        .collect();
    assert!(stone_texts.contains(&"3") && stone_texts.contains(&"0"), "Stone card texts: {stone_texts:?}");
    assert!(
        (wood_card.bounds.size.width.0 - stone_card.bounds.size.width.0).abs() <= 1.0
            && (wood_card.bounds.size.width.0 - food_card.bounds.size.width.0).abs() <= 1.0,
        "resource items must be evenly distributed: wood={} stone={} food={}",
        wood_card.bounds.size.width.0,
        stone_card.bounds.size.width.0,
        food_card.bounds.size.width.0
    );

    // Once Castle expands Mana capacity (+3 -> 6): Mana card shows 0/6 and net +1.
    game.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    let app2 = start_game_ui(game, PHONE, "bottom");
    let nodes2 = app2.screen().layout_nodes();
    let mana_card = by_test_id(&nodes2, "res-mana").expect("Mana card must appear with expanded capacity");
    let mana_texts: Vec<&str> = texts_inside(&nodes2, mana_card.id)
        .into_iter()
        .map(|n| n.text.as_ref().unwrap().text.text.as_str())
        .collect();
    assert!(mana_texts.contains(&"0/6") && mana_texts.contains(&"+1"), "Mana card texts: {mana_texts:?}");
}

#[test]
fn selecting_resource_card_shows_contextual_breakdown_trades_runway_and_consequences() {
    let mut game = make_clean_playing_game();
    let center = game.board.tiles[9].id;
    let v0 = game.board.tile(center).vertices[0];
    for t in game.board.vertex(v0).tiles.clone() {
        game.board.tiles[t.index()].resource = Resource::Wood;
    }
    let mill_tile = game
        .board
        .tiles
        .iter()
        .find(|t| !game.board.vertex(v0).tiles.contains(&t.id))
        .unwrap()
        .id;
    game.board.tiles[mill_tile.index()].barren = true;
    game.structures.push(Structure { kind: StructureKind::LumberMill, tile: mill_tile });

    game.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::City));
    game.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Market));
    let armory_tile = *game.board.vertex(v0).tiles.iter().find(|&&t| t != center).expect("distinct influenced tile");
    game.tile_buildings[armory_tile.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Armory));

    // Units: Villager holding LumberMill (1 Food) + Knight (1 Food, 1 Iron) => Food upkeep 2, Iron upkeep 2 (Armory + Knight).
    game.units.push(Unit::new(UnitId(1), PlayerId(0), UnitKind::Villager, mill_tile));
    game.units.push(Unit::new(UnitId(2), PlayerId(0), UnitKind::Knight, center));

    // Recurring trade: Alice gives 1 Wood -> gets 1 Food from Bob.
    // Food: 0 prod + 1 incoming trade - 2 upkeep (Villager 1 + Knight 1) = -1 net.
    // With 1 Food reserve -> Turn 1 pays 2 (0 left), trade adds +1 -> Turn 2 short -> insufficient in 2 turns!
    // Iron: 0 prod - 2 upkeep (Armory 1 + Knight 1) = -2 net. With 0 Iron reserve -> insufficient next turn (1 turn)!
    game.recurring_trades.push(RecurringTrade {
        id: RecurringTradeId(1),
        party_a: PlayerId(0),
        party_b: PlayerId(1),
        a_gives: Resources { wood: 1, ..Resources::ZERO },
        b_gives: Resources { food: 1, ..Resources::ZERO },
        created_round: 2,
    });
    game.players[0].resources = Resources { wood: 4, stone: 2, food: 1, iron: 0, mana: 0 };
    game.players[1].resources = Resources { wood: 0, stone: 0, food: 5, iron: 0, mana: 0 };

    let mut app = start_game_ui(game.clone(), PHONE, "bottom");

    // 1. Select Food card: shows Reserves, Production, Consumption, Incoming trade, Net income,
    //    2-turn deficit runway, and Starvation consequence!
    app.press("res-food").unwrap();
    app.wait_for("Food").unwrap();
    app.settle();
    assert!(has_text(&app, "Reserves"));
    assert!(has_text(&app, "Production"));
    assert!(has_text(&app, "Recurring consumption"));
    assert!(has_text(&app, "Recurring trades"));
    assert!(has_text(&app, "Net income"));
    assert!(has_text(&app, "Deficit consequences"));
    assert!(has_text_containing(&app, "Incoming from Bob"), "should display incoming recurring trade");
    assert!(has_text_containing(&app, "Villager"), "should list Villager consumption source");
    assert!(has_text_containing(&app, "Knight"), "should list Knight consumption source");
    assert!(
        has_text_containing(&app, "insufficient reserves in 2 turns"),
        "Food deficit runway should be 2 turns, texts: {:?}",
        app.screen().texts()
    );
    assert!(has_text_containing(&app, "Starvation"), "Food deficit consequence should list Starvation");

    // 2. Switch directly to Iron card: immediate next-turn deficit (1 turn), Armory Inactive + Equipment Degraded.
    app.press("res-iron").unwrap();
    app.wait_for("Iron").unwrap();
    app.settle();
    assert!(
        has_text_containing(&app, "insufficient reserves next turn (1 turn)"),
        "Iron deficit runway should be 1 turn, texts: {:?}",
        app.screen().texts()
    );
    assert!(has_text_containing(&app, "Armory"), "Iron should list Armory consumption source");
    assert!(has_text_containing(&app, "Inactive"), "Iron should list Armory Inactive consequence");
    assert!(has_text_containing(&app, "Equipment degraded"), "Iron should list Equipment Degraded consequence");

    // 3. Switch directly to Wood card (surplus): outgoing trade + LumberMill shown, NO deficit runway!
    app.press("res-wood").unwrap();
    app.wait_for("Wood").unwrap();
    app.settle();
    assert!(has_text_containing(&app, "Lumber mill"), "Wood should show Lumber mill production source");
    assert!(has_text_containing(&app, "Outgoing to Bob"), "Wood should show outgoing recurring trade");
    assert!(
        !has_text_containing(&app, "insufficient reserves"),
        "surplus resource must not show a deficit runway"
    );

    // 4. Re-pressing the selected Wood card toggles the popover closed.
    app.press("res-wood").unwrap();
    app.wait_for_gone("Recurring consumption", Duration::from_secs(2)).unwrap();

    // 5. Side-dock mode renders the contextual popover outside the right sidebar cleanly.
    let mut app_side = start_game_ui(game, WIDE, "right");
    app_side.press("res-food").unwrap();
    app_side.wait_for("Recurring consumption").unwrap();
    app_side.settle();
    let nodes = app_side.screen().layout_nodes();
    let title = nodes.iter().find(|n| n.text.as_ref().is_some_and(|t| t.text.text == "Food")).expect("Food title");
    assert!(
        title.bounds.origin.x.0 + title.bounds.size.width.0 <= WIDE.width.0 - 240.0,
        "side-dock resource breakdown popover must sit outside the right sidebar"
    );
}

#[test]
fn actions_show_economic_impact_and_allow_intentional_deficit() {
    let mut game = make_clean_playing_game();
    let center = game.board.tiles[9].id;
    let v0 = game.board.tile(center).vertices[0];
    // Town + Market on Wood tiles, 0 Mana production, 0 Iron production.
    for t in game.board.vertex(v0).tiles.clone() {
        game.board.tiles[t.index()].resource = Resource::Wood;
    }
    game.buildings[v0.index()] = Some(Building::new(PlayerId(0), BuildingKind::Town));
    game.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(0), TileBuildingKind::Market));

    // Ready Lv 3 Summoner Mage with 3 Mana reserves (0 Mana/turn production).
    // Casting Summon Wolf (2 Mana cost, 1 Mana upkeep) introduces a 0 -> -1 Mana deficit,
    // and Summon Giant (3 Mana cost, 2 Mana upkeep) introduces a 0 -> -2 Mana deficit —
    // BOTH must display cost, upkeep change, net before -> after, and remain ENABLED!
    let mut mage = Unit::new(UnitId(10), PlayerId(0), UnitKind::Mage, center);
    mage.ap = 2;
    mage.mage_level = 3;
    mage.mage_branch = Some(MageBranch::Summoner);
    game.units.push(mage);
    game.players[0].resources = balance::res_mana(5, 5, 5, 5, 3);

    let mut app = start_game_ui(game, PHONE, "bottom");

    // Open the Units tray drawer and select the Mage chip.
    app.press("Units").unwrap();
    app.wait_for("Mage").unwrap();
    app.press("Mage").unwrap();
    app.wait_for("Summon Wolf").unwrap();
    app.settle();

    // Summon Wolf & Summon Giant show compact recurring upkeep strips on the cards!
    assert!(has_text(&app, "Upkeep"), "Summon cards should display Upkeep strip");
    assert!(has_text(&app, "-1"), "Summon Wolf should show -1 Mana upkeep");
    assert!(has_text(&app, "-2"), "Summon Giant should show -2 Mana upkeep");

    // Pressing Summon Wolf enters targeting mode (proving the action is NOT disabled by negative income!)
    // and live-previews the projected 0 -> -1 Mana net income directly on the resource bar.
    app.press("Summon Wolf").unwrap();
    app.wait_for("Tap target").unwrap();
    app.settle();
    let nodes = app.screen().layout_nodes();
    let mana_card = by_test_id(&nodes, "res-mana").expect("Mana card");
    let mana_texts: Vec<&str> = texts_inside(&nodes, mana_card.id)
        .into_iter()
        .map(|n| n.text.as_ref().unwrap().text.text.as_str())
        .collect();
    assert!(
        mana_texts.contains(&"0") && mana_texts.contains(&"→") && mana_texts.contains(&"-1"),
        "Mana resource chip should preview 0 → -1 while targeting Summon Wolf, texts: {mana_texts:?}"
    );

    // Return to idle and verify preview clears cleanly.
    app.press("Back").unwrap();
    app.wait_for("End turn").unwrap();
    app.settle();
    assert!(!has_text(&app, "→"), "resource bar preview should clear after exiting targeting mode");
}

#[test]
fn incoming_recurring_trade_proposal_shows_projected_net_income_and_allows_deficit() {
    let mut game = make_clean_playing_game();
    // Bob proposes a recurring trade: Bob gives 1 Wood -> Alice gives 1 Iron (per round).
    // Alice has 0 Iron production and 2 Iron reserves -> accepting puts Alice at 0 -> -1 Iron/turn!
    let center = game.board.tiles[9].id;
    let v0 = game.board.tile(center).vertices[0];
    game.buildings[v0.index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
    game.tile_buildings[center.index()] = Some(TileBuilding::new(PlayerId(1), TileBuildingKind::Market));
    game.current = PlayerId(1);
    game.players[0].resources = Resources { wood: 2, stone: 2, food: 2, iron: 2, mana: 0 };
    game.players[1].resources = Resources { wood: 3, stone: 2, food: 2, iron: 2, mana: 0 };
    let mut rng = Rng::new(7);
    game.apply(
        PlayerId(1),
        kings_cove_engine::Action::ProposeRecurringTrade {
            to: PlayerId(0),
            give: Resources { wood: 1, ..Resources::ZERO },
            want: Resources { iron: 1, ..Resources::ZERO },
        },
        &mut rng,
    )
    .unwrap();

    let app = start_game_ui(game, PHONE, "bottom");
    assert!(has_text_containing(&app, "Bob proposes a recurring trade"));
    assert!(
        has_text(&app, "Projected net income (if accepted)"),
        "incoming recurring trade should show projected net income section"
    );
    assert!(has_text(&app, "Trade"), "should show Trade column header");
    assert!(has_text(&app, "Net / turn"), "should show Net / turn column header");
    assert!(has_text(&app, "+1"), "should show +1 Wood trade delta");
    assert!(has_text(&app, "-1"), "should show -1 Iron trade delta and projected net income");
    assert!(has_text(&app, "→"), "should show before → after arrow");
    assert!(has_text(&app, "Accept recurring"), "Accept recurring button must remain enabled despite deficit");
}
