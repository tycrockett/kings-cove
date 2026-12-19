//! Chapters 4–9 — Act II (*The Gilded War*) & Act III (*The Breaking of the Cove*), Human campaign:
//! - **Ch 4 (*The Merchant's Price*)**: 3-player FFA over rich central quarries; Maren joins.
//! - **Ch 5 (*Twin Tides*)**: 2v1 Allied battle (You + Halvar vs. Admiral Valen).
//! - **Ch 6 (*The Winter Blockade*)**: Locked Winter siege against Valen's Knights & Frost Mages.
//! - **Ch 7 (*The Golden Toll*)**: Locked Summer fortress assault against Valen's toll-citadel.
//! - **Ch 8 (*Harbor of Smoke*)**: 3-player two-front rearguard race back to King's Cove.
//! - **Ch 9 (*The Last Pier*)**: Hold-out climax at King's Cove — survive through Round 6 while Halvar evacuates!

use crate::{
    BuildingKind, Event, Faction, Game, MageBranch, Phase, PlayerColor, PlayerId, Resource, Season, StructureKind,
    TeamId, TileBuildingKind, TileId, UnitKind, balance, board::Board, bot,
};

use super::{
    HUMAN_SEAT, RIVAL_SEAT, ScenarioBark, ScenarioGuidance, ScenarioHint, ScenarioHintTarget, ScenarioId,
    ScenarioObjective, ScenarioSpeaker, ScenarioState, ScenarioVictoryRule, base_state, helpers,
};

// ============================================================================
// Chapter 4: The Merchant's Price (3-Player FFA)
// ============================================================================

pub(super) fn build_episode_4(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2); // 19 tiles
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 9, Resource::Stone, true, false, false); // Rich central quarry
    helpers::set_tile(&mut board, 5, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 13, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Food, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Charter Factor", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
            ("Jarl Soren", TeamId::from_index(2), PlayerColor::Purple, Faction::Human),
        ],
    );
    game.season.current = Season::Spring;
    game.season.duration = Some(5);

    helpers::place_structure(&mut game, TileId(6), StructureKind::Mine, None);
    helpers::place_structure(&mut game, TileId(12), StructureKind::LumberMill, None);

    // Seat 0 (Player, west): Town + Outpost + Market + Maren's Mage + Knight + Villager.
    let p_town = helpers::safe_vertex_on(&game, 1, 0);
    let p_out = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_town, p_out);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(3), TileBuildingKind::Market);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(1));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));
    let maren = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Mage, TileId(5));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == maren) {
        u.level = 2;
        u.xp = balance::MAGE_LV2_XP;
        u.mage_branch = Some(MageBranch::Battlemage);
    }

    // Seat 1 (Charter Factor, northeast): Town + Outpost + Armory + Knight & Archer.
    let e1_town = helpers::safe_vertex_on(&game, 11, 1);
    let e1_out = helpers::safe_vertex_on(&game, 15, 0);
    helpers::place_settlement(&mut game, PlayerId(1), e1_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(1), e1_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(1), e1_town, e1_out);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(11), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(11));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(15));

    // Seat 2 (Jarl Soren, southeast): Town + Outpost + Armory + Knight.
    let e2_town = helpers::safe_vertex_on(&game, 17, 4);
    let e2_out = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(2), e2_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(2), e2_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), e2_town, e2_out);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(17), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Knight, TileId(14));

    game.players[0].resources = balance::res_mana(8, 8, 8, 6, 4);
    game.players[1].resources = balance::res_mana(5, 5, 5, 4, 1);
    game.players[2].resources = balance::res_mana(5, 5, 5, 4, 1);

    let state = base_state(
        ScenarioId::Episode4,
        vec![TileId(9), TileId(6), TileId(12)],
        vec![p_town, e1_town, e2_town],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced, bot::Style::Friendly],
    );
    (game, state)
}

// ============================================================================
// Chapter 5: Twin Tides (2v1 Allied Battle: You + Halvar vs. Admiral Valen)
// ============================================================================

pub(super) fn build_episode_5(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 9, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 5, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 13, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Human),
            ("Halvar", TeamId(1), PlayerColor::White, Faction::Human),
            ("Admiral Valen", TeamId(2), PlayerColor::Red, Faction::Human),
        ],
    );
    game.season.current = Season::Summer;
    game.season.duration = Some(6);

    helpers::place_structure(&mut game, TileId(9), StructureKind::Mine, Some(PlayerId(2)));

    // Player (northwest): Town + Outpost + Armory + Archery Range.
    let p_town = helpers::safe_vertex_on(&game, 0, 0);
    let p_out = helpers::safe_vertex_on(&game, 4, 1);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_town, p_out);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Archer, TileId(1));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(0));

    // Allied Halvar (southwest, TeamId(1)!): Town + Outpost + Archery Range + Knights/Archers.
    let h_town = helpers::safe_vertex_on(&game, 3, 5);
    let h_out = helpers::safe_vertex_on(&game, 7, 4);
    helpers::place_settlement(&mut game, PlayerId(1), h_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(1), h_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(1), h_town, h_out);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(3), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(7));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(3));

    // Admiral Valen (east beachhead, TeamId(2)): Castle + Town + Armory + Archery Range + strong fleet guard.
    let v_castle = helpers::safe_vertex_on(&game, 17, 2);
    let v_town = helpers::safe_vertex_on(&game, 14, 1);
    let v_out = helpers::safe_vertex_on(&game, 13, 3);
    helpers::place_settlement(&mut game, PlayerId(2), v_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(2), v_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(2), v_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), v_castle, v_town);
    helpers::lay_road_path(&mut game, PlayerId(2), v_town, v_out);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Archer, TileId(17));

    game.players[0].resources = balance::res_mana(8, 8, 8, 6, 3);
    game.players[1].resources = balance::res_mana(7, 7, 7, 5, 2);
    game.players[2].resources = balance::res_mana(8, 8, 8, 6, 3);

    let state = base_state(
        ScenarioId::Episode5,
        vec![TileId(9), TileId(17)],
        vec![p_town, h_town, v_castle],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless, bot::Style::Ruthless],
    );
    (game, state)
}

// ============================================================================
// Chapter 6: The Winter Blockade (Locked Winter Siege vs. Valen)
// ============================================================================

pub(super) fn build_episode_6(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 1, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 9, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 14, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Admiral Valen", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    game.lock_season(Season::Winter);

    helpers::place_structure(&mut game, TileId(6), StructureKind::LumberMill, Some(RIVAL_SEAT));
    helpers::place_structure(&mut game, TileId(12), StructureKind::Mine, Some(RIVAL_SEAT));

    // Player starts with Castle + Town + Market + Armory + strong Winter reserves.
    let p_castle = helpers::safe_vertex_on(&game, 1, 0);
    let p_town = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_castle, p_town);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(0), TileBuildingKind::Market);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Archer, TileId(1));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(0));

    // Valen holds the east supply pier with a Castle, Town, Arcanum, Frost Mage & blockading Knights!
    let v_castle = helpers::safe_vertex_on(&game, 17, 3);
    let v_town = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, v_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, v_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, v_castle, v_town);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(17), TileBuildingKind::Arcanum);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(14), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(9));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Mage, TileId(14));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(17));

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 8, 12, 6, 4);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(8, 6, 10, 6, 4);

    let state = base_state(
        ScenarioId::Episode6,
        vec![TileId(6), TileId(12), TileId(17)],
        vec![p_castle, v_castle, v_town],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 7: The Golden Toll (Locked Summer Fortress Siege)
// ============================================================================

pub(super) fn build_episode_7(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 2, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 5, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 13, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 16, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Admiral Valen", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    game.lock_season(Season::Summer);
    helpers::place_structure(&mut game, TileId(9), StructureKind::Shrine, Some(RIVAL_SEAT));

    // Player expedition force: Castle + Town + Armory + Siegeworks + Lv 2 Mage + Ram + 2 Knights.
    let p_castle = helpers::safe_vertex_on(&game, 1, 0);
    let p_town = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_castle, p_town);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(2), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::Siegeworks);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(5));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(5));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::BatteringRam, TileId(4));
    let maren = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Mage, TileId(1));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == maren) {
        u.level = 2;
        u.xp = balance::MAGE_LV2_XP;
        u.mage_branch = Some(MageBranch::Battlemage);
    }

    // Valen's Golden Toll: Twin Castles + Armory + Archery Range + Arcanum + fortified garrison.
    let v_c1 = helpers::safe_vertex_on(&game, 17, 3);
    let v_c2 = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, v_c1, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, v_c2, BuildingKind::City);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, v_c1, v_c2);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(16), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(13), TileBuildingKind::Arcanum);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(14));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Mage, TileId(17));

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 10, 10, 8, 6);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(8, 8, 8, 6, 5);

    let state = base_state(
        ScenarioId::Episode7,
        vec![TileId(9), TileId(14), TileId(17)],
        vec![p_castle, v_c1, v_c2],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless],
    );
    (game, state)
}

// ============================================================================
// Chapter 8: Harbor of Smoke (3-Player Rearguard Race)
// ============================================================================

pub(super) fn build_episode_8(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 9, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 8, Resource::Food, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Human),
            ("Charter Vanguard", TeamId(2), PlayerColor::Red, Faction::Human),
            ("Hired Corsairs", TeamId(3), PlayerColor::Purple, Faction::Human),
        ],
    );
    game.season.current = Season::Autumn;
    game.season.duration = Some(4);

    // Player caught in the middle strait with veteran expeditionary force.
    let p_castle = helpers::safe_vertex_on(&game, 9, 0);
    let p_out = helpers::safe_vertex_on(&game, 8, 3);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_castle, p_out);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(9), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(8), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(9));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(9));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Archer, TileId(8));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Mage, TileId(8));

    // Imperial Vanguard (north shore).
    let v_town = helpers::safe_vertex_on(&game, 1, 0);
    let v_out = helpers::safe_vertex_on(&game, 5, 1);
    helpers::place_settlement(&mut game, PlayerId(1), v_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(1), v_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(1), v_town, v_out);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(1), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(5));

    // Hired Corsairs (south shore).
    let c_town = helpers::safe_vertex_on(&game, 17, 4);
    let c_out = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(2), c_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(2), c_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), c_town, c_out);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(17), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Archer, TileId(14));

    game.players[0].resources = balance::res_mana(9, 9, 9, 8, 5);
    game.players[1].resources = balance::res_mana(5, 5, 5, 4, 2);
    game.players[2].resources = balance::res_mana(5, 5, 5, 4, 2);

    let state = base_state(
        ScenarioId::Episode8,
        vec![TileId(9), TileId(1), TileId(17)],
        vec![p_castle, v_town, c_town],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 9: The Last Pier (Hold-Out Climax — Survive through Round 6!)
// ============================================================================

pub(super) fn build_episode_9(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 0, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 1, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Lord Cassian", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    game.lock_season(Season::Winter);
    game.robbers_quiet_until = 999;

    // Player's burning home harbor: King's Cove Castle + Evacuation Pier Outpost + Armory + Archery Range + Mage.
    let p_castle = helpers::safe_vertex_on(&game, 0, 0);
    let p_pier = helpers::safe_vertex_on(&game, 3, 4);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_pier, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_castle, p_pier);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(3), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Archer, TileId(1));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(0));
    let maren = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Mage, TileId(3));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == maren) {
        u.level = 2;
        u.xp = balance::MAGE_LV2_XP;
        u.mage_branch = Some(MageBranch::Warden);
    }

    // Lord Cassian's overwhelming Golden Armada landing from the east!
    let c_c1 = helpers::safe_vertex_on(&game, 17, 2);
    let c_c2 = helpers::safe_vertex_on(&game, 15, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, c_c1, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, c_c2, BuildingKind::City);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, c_c1, c_c2);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(15), TileBuildingKind::Siegeworks);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(15));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::BatteringRam, TileId(17));

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 10, 12, 8, 6);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(14, 14, 14, 12, 6);

    let state = base_state(
        ScenarioId::Episode9,
        vec![TileId(0), TileId(4), TileId(17)],
        vec![p_castle, p_pier, c_c1],
        ScenarioVictoryRule::SurviveRounds { target_round: 6 },
        vec![bot::Style::Balanced, bot::Style::Ruthless],
    );
    (game, state)
}

pub(super) fn sync_episode_9(state: &mut ScenarioState, game: &mut Game) {
    // Scripted Imperial reinforcement waves on Rounds 3 & 5 to make the last stand intense!
    if game.round >= 3 && !state.has_milestone("wave_1") {
        state.mark_milestone("wave_1");
        if game.units_at(TileId(17)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, RIVAL_SEAT, UnitKind::Knight, TileId(17));
        }
        if game.units_at(TileId(15)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, RIVAL_SEAT, UnitKind::BatteringRam, TileId(15));
        }
    }
    if game.round >= 5 && !state.has_milestone("wave_2") {
        state.mark_milestone("wave_2");
        if game.units_at(TileId(14)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, RIVAL_SEAT, UnitKind::Knight, TileId(14));
        }
    }
}

// ============================================================================
// Shared Guidance & Reactive Story Barks for Acts II & III (Chapters 4–9)
// ============================================================================

pub(super) fn act2_3_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let speaker = state.id.guide_speaker();

    if let ScenarioVictoryRule::SurviveRounds { target_round } = state.victory_rule {
        let rounds_done = game.round.saturating_sub(1).min(target_round - 1);
        let needed = target_round - 1;
        let objectives = vec![
            ScenarioObjective {
                id: "ch9_hold".into(),
                title: format!("Hold the Evacuation Pier ({rounds_done}/{needed} rounds)"),
                done: won,
            },
            ScenarioObjective {
                id: "ch9_keep".into(),
                title: "Keep King's Cove Standing".into(),
                done: won || !game.players[HUMAN_SEAT.index()].eliminated,
            },
        ];
        return ScenarioGuidance {
            step: if won { 2 } else { 1 },
            total_steps: 2,
            title: if won { "The Boats Escaped!".into() } else { format!("Hold Out — Round {}/{target_round}", game.round) },
            detail: if won {
                "Halvar cleared the breakwater as King's Cove slipped into the tide.".into()
            } else {
                format!("Survive until Round {target_round} while Cassian's Golden Armada closes in.")
            },
            guide_line: if won {
                ScenarioId::Episode9.epilogue().into()
            } else if game.round >= 4 {
                "Almost there, Commander! Last boats are loading—repair the walls and hold the line!".into()
            } else {
                "Cassian brought the whole fleet. Keep your Castle standing until Halvar clears the breakwater!".into()
            },
            guide_speaker: speaker,
            hint: None,
            objectives,
            completed: won,
        };
    }

    let enemies_left = helpers::living_enemy_count(game);
    let buildings_left = helpers::enemy_building_count(game);
    let sole_rival = helpers::sole_living_enemy_name(game).unwrap_or_else(|| state.id.rival_name());
    let objectives = vec![ScenarioObjective {
        id: format!("{}_conquest", state.id.slug()),
        title: if enemies_left > 1 {
            format!("Defeat All Rivals ({enemies_left} remaining)")
        } else {
            format!("Shatter {} Settlements ({buildings_left} left)", helpers::possessive(sole_rival))
        },
        done: won,
    }];

    let hint = if won {
        None
    } else {
        helpers::first_enemy_building(game).map(|(v, t)| {
            let owner = helpers::building_owner_name(game, v).unwrap_or(sole_rival);
            ScenarioHint {
                target: ScenarioHintTarget::Vertex(v),
                tooltip: format!("Strike {} holdings", helpers::possessive(owner)),
                focus_tile: Some(t),
            }
        })
    };

    ScenarioGuidance {
        step: 1,
        total_steps: 1,
        title: if won { format!("{} Complete!", state.id.title()) } else { state.id.title().into() },
        detail: if won {
            state.id.epilogue().into()
        } else {
            state.id.subtitle().into()
        },
        guide_line: if won { state.id.epilogue().into() } else { state.id.briefing().into() },
        guide_speaker: speaker,
        hint,
        objectives,
        completed: won,
    }
}

pub(super) fn observe_act2_3_events(state: &mut ScenarioState, events: &[Event]) -> Option<ScenarioBark> {
    let mut bark = None;
    for ev in events {
        match ev {
            Event::TurnStarted { player, round } if *player == HUMAN_SEAT => {
                if state.id == ScenarioId::Episode5 && *round == 2 {
                    bark = state.trigger_bark(
                        "ch5_halvar_ally",
                        ScenarioSpeaker::Halvar,
                        "Never thought I'd say it, Commander—good to have your sails on my flank! Let's sink Valen!",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode9 && *round == 3 {
                    bark = state.trigger_bark(
                        "ch9_cassian_wave",
                        ScenarioSpeaker::Cassian,
                        "Your outer walls are cracking, Commander. Drop your banners—no barge is making it past my rams!",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode9 && *round == 5 {
                    bark = state.trigger_bark(
                        "ch9_halvar_boats",
                        ScenarioSpeaker::Halvar,
                        "One more round, Commander! Nearly everyone's aboard—don't you dare go down yet!",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode9 && *round >= 6 {
                    bark = state.trigger_bark(
                        "ch9_fall_into_tide",
                        ScenarioSpeaker::Halvar,
                        "The last barge just cleared the breakwater! We made it—now get off that pier, Commander!",
                    ).or(bark);
                }
            }
            Event::PlayerEliminated { player, .. } if *player != HUMAN_SEAT => {
                bark = match state.id {
                    ScenarioId::Episode4 => {
                        if *player == PlayerId(1) {
                            state.mark_milestone("ch4_factor_down");
                        } else if *player == PlayerId(2) {
                            state.mark_milestone("ch4_soren_down");
                        }
                        if state.has_milestone("ch4_factor_down") && state.has_milestone("ch4_soren_down") {
                            state.trigger_bark(
                                "ch4_maren_win",
                                ScenarioSpeaker::Maren,
                                "Both banners are broken and the quarry is ours! Keep your wards sharp—Admiral Valen's sails won't be far behind.",
                            )
                        } else if *player == PlayerId(1) {
                            state.trigger_bark(
                                "ch4_factor_out",
                                ScenarioSpeaker::Maren,
                                "The Charter Factor's coffers are empty! Now push Jarl Soren off the southern cliffs.",
                            )
                        } else {
                            state.trigger_bark(
                                "ch4_soren_out",
                                ScenarioSpeaker::Maren,
                                "Jarl Soren's out of the fight! Only the Charter Factor stands between us and the quarry.",
                            )
                        }
                    }
                    ScenarioId::Episode5 => {
                        if *player == PlayerId(2) {
                            state.trigger_bark(
                                "ch5_valen_retreat",
                                ScenarioSpeaker::Valen,
                                "Impressive for harbor rats. Let's see how bravely you sail when Winter locks the straits.",
                            )
                        } else {
                            state.trigger_bark(
                                "ch5_halvar_down",
                                ScenarioSpeaker::Halvar,
                                "My planks are splintered—pulling my skiffs clear to patch up! Finish Valen for both of us, Commander!",
                            )
                        }
                    }
                    ScenarioId::Episode6 => state.trigger_bark(
                        "ch6_torsten_thaw",
                        ScenarioSpeaker::Torsten,
                        "Supply piers are ash! We beat Valen's Winter blockade—now it's our turn to sail south.",
                    ),
                    ScenarioId::Episode7 => state.trigger_bark(
                        "ch7_smoke_north",
                        ScenarioSpeaker::Maren,
                        "The Golden Toll is ours… wait—look to the northern horizon! Black smoke over King's Cove!",
                    ),
                    ScenarioId::Episode8 => {
                        if *player == PlayerId(1) {
                            state.mark_milestone("ch8_vanguard_down");
                        } else if *player == PlayerId(2) {
                            state.mark_milestone("ch8_corsairs_down");
                        }
                        if state.has_milestone("ch8_vanguard_down") && state.has_milestone("ch8_corsairs_down") {
                            state.trigger_bark(
                                "ch8_home_bound",
                                ScenarioSpeaker::Maren,
                                "Both shores are clear, but Cassian's armada is already at our piers. Full sail for King's Cove!",
                            )
                        } else if *player == PlayerId(1) {
                            state.trigger_bark(
                                "ch8_vanguard_out",
                                ScenarioSpeaker::Maren,
                                "The Charter Vanguard's line snapped! Sweep those hired corsairs off the southern shore!",
                            )
                        } else {
                            state.trigger_bark(
                                "ch8_corsairs_out",
                                ScenarioSpeaker::Maren,
                                "The hired corsairs scattered! Smash through the Charter Vanguard to open the strait!",
                            )
                        }
                    }
                    _ => None,
                }.or(bark);
            }
            _ => {}
        }
    }
    bark
}
