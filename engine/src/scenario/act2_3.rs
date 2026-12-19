//! Chapters 4–9 — Act II (*Iron & Shrines*) & Act III (*The Cursed Shrine*), Human campaign:
//! - **Ch 4 (*The Merchant's Price*)**: 3-player FFA over iron-chained cliff-shrines; Maren joins.
//! - **Ch 5 (*Twin Tides*)**: 2v1 Allied battle (You + Halvar vs. Admiral Valen).
//! - **Ch 6 (*The Winter Blockade*)**: Locked Winter reveal — Valen + Cassian's experimental Undead force.
//! - **Ch 7 (*The Golden Toll*)**: Locked Summer fortress assault vs. Valen & a Shrine-bound Undead garrison.
//! - **Ch 8 (*Harbor of Smoke*)**: Allied Charter Vanguard + Bound Undead host ambush the middle strait.
//! - **Ch 9 (*The Last Pier*)**: Two-stage climax — hold out 5 rounds while Halvar evacuates, then shatter the weakened Cursed Shrine!

use crate::{
    BuildingKind, Event, Faction, Game, MageBranch, Phase, PlayerColor, PlayerId, Resource, Season, StructureKind,
    TeamId, TileBuildingKind, TileId, UnitKind, balance, board::Board, bot,
};

use super::{
    HUMAN_SEAT, ScenarioBark, ScenarioGuidance, ScenarioHint, ScenarioHintTarget, ScenarioId,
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
// Chapter 6: The Winter Blockade (Locked Winter — First Undead Reveal!)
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
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Human),
            ("Admiral Valen", TeamId(2), PlayerColor::Red, Faction::Human),
            ("Shrine Experiment", TeamId(2), PlayerColor::Purple, Faction::Undead),
        ],
    );
    game.lock_season(Season::Winter);

    helpers::place_structure(&mut game, TileId(6), StructureKind::LumberMill, Some(PlayerId(1)));
    helpers::place_structure(&mut game, TileId(12), StructureKind::Shrine, Some(PlayerId(2)));

    // Player starts with Castle + Town + Market + Armory + strong Winter reserves (west).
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

    // Admiral Valen holds the southeast supply pier with Castle + Town + Armory + Knights/Archer.
    let v_castle = helpers::safe_vertex_on(&game, 17, 4);
    let v_town = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(1), v_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(1), v_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(1), v_castle, v_town);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(17), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(9));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(17));

    // Cassian's experimental Undead detachment tethered to the northeast iron-chained Shrine!
    let exp_cairn = helpers::safe_vertex_on(&game, 11, 1);
    helpers::place_settlement(&mut game, PlayerId(2), exp_cairn, BuildingKind::Town);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(11), TileBuildingKind::RuneVault);
    let exp_necro = helpers::place_unit(&mut game, PlayerId(2), UnitKind::Necromancer, TileId(11));
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(12), exp_necro);
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(12), exp_necro);

    game.players[0].resources = balance::res_mana(10, 8, 12, 6, 4);
    game.players[1].resources = balance::res_mana(7, 6, 10, 5, 3);
    game.players[2].resources = balance::res_mana(4, 4, 3, 5, 4);

    let state = base_state(
        ScenarioId::Episode6,
        vec![TileId(12), TileId(6), TileId(17)],
        vec![p_castle, v_castle, exp_cairn],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced, bot::Style::Friendly],
    );
    (game, state)
}

// ============================================================================
// Chapter 7: The Golden Toll (Locked Summer — Valen + Bound Undead Garrison)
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
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Human),
            ("Admiral Valen", TeamId(2), PlayerColor::Red, Faction::Human),
            ("Bound Garrison", TeamId(2), PlayerColor::Purple, Faction::Undead),
        ],
    );
    game.lock_season(Season::Summer);
    helpers::place_structure(&mut game, TileId(9), StructureKind::Shrine, Some(PlayerId(2)));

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

    // Valen's southern wall of the Golden Toll (Human): Castle + Town + Armory + Archery Range.
    let v_c1 = helpers::safe_vertex_on(&game, 17, 4);
    let v_t1 = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(1), v_c1, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(1), v_t1, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(1), v_c1, v_t1);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(14));

    // Cassian's Bound Undead Garrison holding the northern Shrine wing (Bonekeep + Salt-Crypt + Wraith + Catapult!).
    let u_keep = helpers::safe_vertex_on(&game, 11, 1);
    let u_cairn = helpers::safe_vertex_on(&game, 15, 0);
    helpers::place_settlement(&mut game, PlayerId(2), u_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(2), u_cairn, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), u_keep, u_cairn);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(11), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(15), TileBuildingKind::SaltCrypt);
    let u_necro = helpers::place_unit(&mut game, PlayerId(2), UnitKind::Necromancer, TileId(11));
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(11), u_necro);
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Wraith, TileId(11), u_necro);
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::BoneCatapult, TileId(15));

    game.players[0].resources = balance::res_mana(10, 10, 10, 8, 6);
    game.players[1].resources = balance::res_mana(7, 7, 7, 5, 3);
    game.players[2].resources = balance::res_mana(6, 6, 4, 6, 5);

    let state = base_state(
        ScenarioId::Episode7,
        vec![TileId(9), TileId(11), TileId(17)],
        vec![p_castle, v_c1, u_keep],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 8: Harbor of Smoke (Allied Vanguard + Bound Undead Host Ambush!)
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
            ("Bound Undead", TeamId(2), PlayerColor::Purple, Faction::Undead),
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

    // Imperial Vanguard (north shore, Human, allied Team 2).
    let v_town = helpers::safe_vertex_on(&game, 1, 0);
    let v_out = helpers::safe_vertex_on(&game, 5, 1);
    helpers::place_settlement(&mut game, PlayerId(1), v_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(1), v_out, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(1), v_town, v_out);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(1), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(5));

    // Cassian's Bound Undead host (south shore, Undead, allied Team 2!).
    let u_barrow = helpers::safe_vertex_on(&game, 17, 4);
    let u_cairn = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(2), u_barrow, BuildingKind::Town);
    helpers::place_settlement(&mut game, PlayerId(2), u_cairn, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), u_barrow, u_cairn);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(17), TileBuildingKind::RuneVault);
    let u_necro = helpers::place_unit(&mut game, PlayerId(2), UnitKind::Necromancer, TileId(17));
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(14), u_necro);
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Wraith, TileId(14), u_necro);

    game.players[0].resources = balance::res_mana(9, 9, 9, 8, 5);
    game.players[1].resources = balance::res_mana(5, 5, 5, 4, 2);
    game.players[2].resources = balance::res_mana(5, 5, 4, 5, 4);

    let state = base_state(
        ScenarioId::Episode8,
        vec![TileId(9), TileId(1), TileId(17)],
        vec![p_castle, v_town, u_barrow],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 9: The Last Pier (Evacuate 5 Rounds, Then Shatter the Weakened Shrine!)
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
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Human),
            ("Lord Cassian", TeamId(2), PlayerColor::Red, Faction::Human),
            ("Cursed Shrine", TeamId(2), PlayerColor::Purple, Faction::Undead),
        ],
    );
    game.lock_season(Season::Winter);
    game.robbers_quiet_until = 999;

    // Master Shrine bolted right onto King's Cove's central harbor tile!
    helpers::place_structure(&mut game, TileId(9), StructureKind::Shrine, Some(PlayerId(2)));

    // Player's burning home harbor (west): King's Cove Castle + Evacuation Pier Outpost + Armory + Range + Maren.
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

    // Lord Cassian's living Golden Armada landing from the southeast!
    let c_c1 = helpers::safe_vertex_on(&game, 17, 4);
    let c_t1 = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(1), c_c1, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(1), c_t1, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(1), c_c1, c_t1);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(14));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::BatteringRam, TileId(17));

    // The Cursed Master Shrine bastion right on central TileId(9) — shielded while Halvar evacuates (Rounds 1–5),
    // then exposed at 1 HP on Round 6 so the player can land the climactic self-sacrifice final blow!
    let shrine_vertex = helpers::safe_vertex_on(&game, 9, 0);
    let shrine_anchor = helpers::safe_vertex_on(&game, 15, 0);
    helpers::place_settlement(&mut game, PlayerId(2), shrine_vertex, BuildingKind::City);
    if let Some(b) = game.buildings[shrine_vertex.index()].as_mut() {
        b.hp = 25;
    }
    helpers::place_settlement(&mut game, PlayerId(2), shrine_anchor, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, PlayerId(2), shrine_vertex, shrine_anchor);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(11), TileBuildingKind::RuneVault);
    let s_necro = helpers::place_unit(&mut game, PlayerId(2), UnitKind::Necromancer, TileId(11));
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(9), s_necro);
    helpers::place_tethered_minion(&mut game, PlayerId(2), UnitKind::Skeleton, TileId(9), s_necro);

    game.players[0].resources = balance::res_mana(10, 10, 12, 8, 6);
    game.players[1].resources = balance::res_mana(10, 10, 10, 8, 4);
    game.players[2].resources = balance::res_mana(6, 6, 4, 8, 6);

    let state = base_state(
        ScenarioId::Episode9,
        vec![TileId(9), TileId(4), TileId(17)],
        vec![p_castle, p_pier, shrine_vertex],
        ScenarioVictoryRule::EvacuateThenShatter { evac_round: 6, shrine_vertex },
        vec![bot::Style::Balanced, bot::Style::Ruthless, bot::Style::Balanced],
    );
    (game, state)
}

pub(super) fn sync_episode_9(state: &mut ScenarioState, game: &mut Game) {
    let shrine_vertex = match state.victory_rule {
        ScenarioVictoryRule::EvacuateThenShatter { shrine_vertex, .. } => shrine_vertex,
        _ => return,
    };

    // During Rounds 1–5 (while townsfolk are still ashore), keep the Cursed Shrine bastion
    // shielded so it cannot be shattered prematurely before Halvar's barges clear the breakwater.
    if game.round < 6 {
        if let Some(b) = game.buildings[shrine_vertex.index()].as_mut() {
            b.hp = 25;
        }
    } else if !state.has_milestone("shrine_exposed") {
        // Round 6: Halvar's barges cleared the breakwater — expose & weaken the Cursed Shrine to 1 HP
        // so any unit can land the climactic final blow!
        state.mark_milestone("shrine_exposed");
        if let Some(b) = game.buildings[shrine_vertex.index()].as_mut() {
            b.hp = 1;
        }
    }

    // Scripted Imperial + Undead reinforcement waves on Rounds 3 & 5 to make the hold-out intense!
    if game.round >= 3 && !state.has_milestone("wave_1") {
        state.mark_milestone("wave_1");
        if game.units_at(TileId(17)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, PlayerId(1), UnitKind::Knight, TileId(17));
        }
        if game.units_at(TileId(15)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, PlayerId(1), UnitKind::BatteringRam, TileId(15));
        }
    }
    if game.round >= 5 && !state.has_milestone("wave_2") {
        state.mark_milestone("wave_2");
        if game.units_at(TileId(14)).count() < balance::MAX_UNITS_PER_TILE {
            helpers::place_unit(game, PlayerId(1), UnitKind::Knight, TileId(14));
        }
    }
}

// ============================================================================
// Shared Guidance & Reactive Story Barks for Acts II & III (Chapters 4–9)
// ============================================================================

pub(super) fn act2_3_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let speaker = state.id.guide_speaker();

    if let ScenarioVictoryRule::EvacuateThenShatter { evac_round, shrine_vertex } = state.victory_rule {
        let evac_done = won || game.round >= evac_round;
        let needed = evac_round - 1;
        let rounds_done = game.round.saturating_sub(1).min(needed);
        let objectives = vec![
            ScenarioObjective {
                id: "ch9_hold".into(),
                title: format!("Hold for Halvar's Evacuation ({rounds_done}/{needed} rounds)"),
                done: evac_done,
            },
            ScenarioObjective {
                id: "ch9_shatter".into(),
                title: "Shatter the Weakened Cursed Shrine".into(),
                done: won,
            },
        ];
        let hint = if !won && evac_done && game.building(shrine_vertex).is_some() {
            Some(ScenarioHint {
                target: ScenarioHintTarget::Vertex(shrine_vertex),
                tooltip: "Strike the weakened Cursed Shrine (1 HP) to break Cassian's ritual!".into(),
                focus_tile: Some(TileId(9)),
            })
        } else {
            None
        };
        return ScenarioGuidance {
            step: if evac_done { 2 } else { 1 },
            total_steps: 2,
            title: if won {
                "The Cursed Shrine Shattered!".into()
            } else if evac_done {
                "Shatter the Cursed Shrine!".into()
            } else {
                format!("Hold the Pier — Round {}/{needed}", game.round.min(needed))
            },
            detail: if won {
                "Halvar's barges escaped as the Shrine's backlash swallowed the harbor.".into()
            } else if evac_done {
                "The refugees are clear! Land the final blow on the weakened Cursed Shrine (1 HP).".into()
            } else {
                format!("Survive {needed} rounds while Halvar evacuates the townsfolk—do NOT shatter the Shrine yet!")
            },
            guide_line: if won {
                ScenarioId::Episode9.epilogue().into()
            } else if evac_done {
                "Halvar's boats cleared the breakwater! The Cursed Shrine's ward just cracked—strike it down and break Cassian's ritual!".into()
            } else if game.round >= 4 {
                "Almost there, Commander! Last boats are loading—repair the walls and hold the line!".into()
            } else {
                "Cassian's fleet and dead are everywhere. Keep King's Cove standing while Halvar gets everyone past the breakwater!".into()
            },
            guide_speaker: speaker,
            hint,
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
                        "ch9_shrine_weakened",
                        ScenarioSpeaker::Halvar,
                        "The last barge just cleared the breakwater! Everyone's safe—now shatter that Cursed Shrine, Commander!",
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
                                "Both banners are broken and the quarry is ours! Whatever Cassian bound into those shrines is waking—and Valen's sails are on the horizon.",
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
                                "Impressive for harbor rats. Follow me into the Winter strait if you're so eager to see what your iron built.",
                            )
                        } else {
                            state.trigger_bark(
                                "ch5_halvar_down",
                                ScenarioSpeaker::Halvar,
                                "My planks are splintered—pulling my skiffs clear to patch up! Finish Valen for both of us, Commander!",
                            )
                        }
                    }
                    ScenarioId::Episode6 => {
                        if *player == PlayerId(1) {
                            state.mark_milestone("ch6_valen_down");
                        } else if *player == PlayerId(2) {
                            state.mark_milestone("ch6_exp_down");
                        }
                        if state.has_milestone("ch6_valen_down") && state.has_milestone("ch6_exp_down") {
                            state.trigger_bark(
                                "ch6_torsten_thaw",
                                ScenarioSpeaker::Torsten,
                                "Valen's blockade and that bone-experiment are both ash! Now we know what Cassian's doing with our iron—he's raising the dead!",
                            )
                        } else if *player == PlayerId(2) {
                            state.trigger_bark(
                                "ch6_exp_out",
                                ScenarioSpeaker::Maren,
                                "The Shrine experiment collapsed! Now crush Admiral Valen's supply piers before he escapes!",
                            )
                        } else {
                            state.trigger_bark(
                                "ch6_valen_out",
                                ScenarioSpeaker::Torsten,
                                "Valen's fleeing south—now smash that cursed bone-shrine before it raises any more dead!",
                            )
                        }
                    }
                    ScenarioId::Episode7 => {
                        if *player == PlayerId(1) {
                            state.mark_milestone("ch7_valen_down");
                        } else if *player == PlayerId(2) {
                            state.mark_milestone("ch7_undead_down");
                        }
                        if state.has_milestone("ch7_valen_down") && state.has_milestone("ch7_undead_down") {
                            state.trigger_bark(
                                "ch7_smoke_north",
                                ScenarioSpeaker::Maren,
                                "The Golden Toll is ours… wait—look to the northern horizon! Black smoke and green fire over King's Cove!",
                            )
                        } else if *player == PlayerId(1) {
                            state.trigger_bark(
                                "ch7_valen_out",
                                ScenarioSpeaker::Maren,
                                "Valen's living line broke! Clear out Cassian's bound Undead garrison from the Shrine wing!",
                            )
                        } else {
                            state.trigger_bark(
                                "ch7_undead_out",
                                ScenarioSpeaker::Maren,
                                "The bound Undead garrison is shattered! Finish Admiral Valen's Golden Toll!",
                            )
                        }
                    }
                    ScenarioId::Episode8 => {
                        if *player == PlayerId(1) {
                            state.mark_milestone("ch8_vanguard_down");
                        } else if *player == PlayerId(2) {
                            state.mark_milestone("ch8_undead_down");
                        }
                        if state.has_milestone("ch8_vanguard_down") && state.has_milestone("ch8_undead_down") {
                            state.trigger_bark(
                                "ch8_home_bound",
                                ScenarioSpeaker::Maren,
                                "Both shores are clear, but Cassian's Master Shrine is already anchored at our piers. Full sail for King's Cove!",
                            )
                        } else if *player == PlayerId(1) {
                            state.trigger_bark(
                                "ch8_vanguard_out",
                                ScenarioSpeaker::Maren,
                                "Cassian's living Vanguard broke! Now shatter his bound Undead host on the southern shore!",
                            )
                        } else {
                            state.trigger_bark(
                                "ch8_undead_out",
                                ScenarioSpeaker::Maren,
                                "The bound Undead host collapsed! Smash through the Charter Vanguard to open the strait!",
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
