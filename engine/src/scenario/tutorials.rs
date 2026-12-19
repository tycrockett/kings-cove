//! Chapters 2 & 3 — Tutorial Trilogy II & III:
//! - **Chapter 2 (*Smuggler's Strait*)**: Neutral Structures (Mill & Shrine), Archery Ranges
//!   (2-tile range), Markets (2:1 trade), Stacked-Tile Tap Cycling, Knight Blockading, and Exploration items.
//! - **Chapter 3 (*Frostfall Keep*)**: Seasons & Winter survival, Castles (6-tile influence),
//!   Arcanum & Mages, Siegeworks & Battering Rams, and Spawner Pausing.

use crate::{
    BuildingKind, Event, Faction, Game, ItemKind, Phase, PlayerColor, Resource, Rng, Season, StructureKind,
    TeamId, TileBuildingKind, TileId, UnitKind, balance, board::Board, bot,
};

use super::{
    HUMAN_SEAT, RIVAL_SEAT, ScenarioBark, ScenarioGuidance, ScenarioHint, ScenarioHintTarget, ScenarioId,
    ScenarioObjective, ScenarioSpeaker, ScenarioState, ScenarioVictoryRule, base_state, helpers,
};

// ============================================================================
// Chapter 2: Smuggler's Strait (Tutorial II)
// ============================================================================

pub(super) fn build_episode_2(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    // 16-tile strait map with a narrow middle channel (Mill north, Shrine south)
    // and Halvar's smuggling cove on the eastern cliffs.
    let coords: Vec<(i32, i32)> = vec![
        (-2, -1), // T0: West Cape Lumber Mill (neutral structure)
        (-1, -1), // T1: Rich Wood
        (-2, 0),  // T2: Iron
        (-1, 0),  // T3: Stone (Player Town influence)
        (-2, 1),  // T4: Rich Food
        (-1, 1),  // T5: Plains (ideal Archery Range / Market spot)
        (0, -1),  // T6: North Strait Wood (Exploration Recruit Scout item)
        (0, 0),   // T7: Strait Crossing Food (Chokepoint)
        (0, 1),   // T8: South Strait Ancient Shrine (+1 Mana/turn neutral structure)
        (1, -1),  // T9: East Narrows Stone
        (1, 0),   // T10: East Narrows Iron (Halvar's iron vein — prime blockade target!)
        (1, 1),   // T11: East Narrows Wood
        (2, -1),  // T12: Halvar's North Shore Food
        (2, 0),   // T13: Halvar's Plains
        (2, 1),   // T14: Halvar's South Shore Stone
        (3, 0),   // T15: Halvar's East Jetty Rich Iron
    ];
    let mut board = Board::from_coords(coords);
    helpers::set_tile(&mut board, 0, Resource::Wood, false, true, false);
    helpers::set_tile(&mut board, 1, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 2, Resource::Iron, false, false, false);
    helpers::set_tile(&mut board, 3, Resource::Stone, false, false, false);
    helpers::set_tile(&mut board, 4, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 5, Resource::Wood, false, false, true);
    helpers::set_tile(&mut board, 6, Resource::Wood, false, false, false);
    helpers::set_tile(&mut board, 7, Resource::Food, false, false, false);
    helpers::set_tile(&mut board, 8, Resource::Stone, false, true, false);
    helpers::set_tile(&mut board, 9, Resource::Stone, false, false, false);
    helpers::set_tile(&mut board, 10, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 11, Resource::Wood, false, false, false);
    helpers::set_tile(&mut board, 12, Resource::Food, false, false, false);
    helpers::set_tile(&mut board, 13, Resource::Wood, false, false, true);
    helpers::set_tile(&mut board, 14, Resource::Stone, false, false, false);
    helpers::set_tile(&mut board, 15, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Halvar", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    game.lock_season(Season::Summer);
    game.robbers_quiet_until = 999;
    game.fixed_items = true;

    // Neutral structures: Lumber Mill on T0, Ancient Shrine on T8.
    helpers::place_structure(&mut game, TileId(0), StructureKind::LumberMill, None);
    helpers::place_structure(&mut game, TileId(8), StructureKind::Shrine, None);

    // Exploration chest on T6 (Recruit Scout so the player sees fast 0-upkeep Scouts!).
    game.spawn_scripted_item(TileId(6), ItemKind::Recruit, 12);

    // Player's western harbor: Town + Outpost connected by road + Armory on T2.
    let p_town = helpers::vertex_shared_by(&game, &[1, 2, 3]);
    let p_outpost = helpers::vertex_shared_by(&game, &[3, 4, 5]);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_outpost, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_town, p_outpost);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(2), TileBuildingKind::Armory);

    // Starting units: Villager near the Lumber Mill + a mixed stack (Knight + Archer) on T3
    // so the player can practice stacked-tile tap cycling right away!
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(1));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(3));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Archer, TileId(3));

    // Halvar's eastern smuggler cove: Town + Outpost + Armory + defending Knights/Archers.
    let h_watch = helpers::vertex_shared_by(&game, &[9, 10, 12]);
    let h_town = helpers::safe_vertex_on(&game, 15, 0);
    helpers::place_settlement(&mut game, RIVAL_SEAT, h_watch, BuildingKind::Outpost);
    helpers::place_settlement(&mut game, RIVAL_SEAT, h_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, h_watch, h_town);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(13), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(10));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Villager, TileId(12));

    // Tuned starting reserves: enough to immediately build an Archery Range AND a Market!
    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(9, 7, 6, 4, 2);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(4, 4, 4, 3, 0);

    let state = base_state(
        ScenarioId::Episode2,
        vec![TileId(0), TileId(5), TileId(3), TileId(8), TileId(10), TileId(6)],
        vec![p_town, h_watch, h_town],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Friendly],
    );
    (game, state)
}

pub(super) fn episode_2_rival_turn(state: &ScenarioState, game: &mut Game, rng: &mut Rng) {
    // Halvar defends the eastern strait briskly without steamrolling a learner.
    helpers::play_bot_seat(game, RIVAL_SEAT, state.ai_styles[RIVAL_SEAT.index()], rng);
}

pub(super) fn episode_2_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let mill_tile = state.chapter_tiles[0];
    let build_tile = state.chapter_tiles[1];
    let stack_tile = state.chapter_tiles[2];
    let shrine_tile = state.chapter_tiles[3];
    let iron_tile = state.chapter_tiles[4];

    let captured_structure = state.has_milestone("captured_structure")
        || game.structures.iter().any(|s| s.owner == Some(HUMAN_SEAT));
    let has_range = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::ArcheryRange);
    let has_market = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Market);
    let traded_market = state.completed_trade;
    let moved_from_stack = state.has_milestone("moved_unit")
        || !game.units_at(stack_tile).any(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Archer);
    let blockaded_or_fought = state.has_milestone("blockaded") || state.has_milestone("attacked_enemy");

    let objectives = vec![
        ScenarioObjective { id: "ch2_mill".into(), title: "Claim a Neutral Structure".into(), done: captured_structure },
        ScenarioObjective { id: "ch2_range".into(), title: "Build an Archery Range".into(), done: has_range },
        ScenarioObjective { id: "ch2_market".into(), title: "Build a Market & Trade 2:1".into(), done: has_market && traded_market },
        ScenarioObjective { id: "ch2_stack".into(), title: "Cycle & Advance Your Mixed Stack".into(), done: moved_from_stack },
        ScenarioObjective { id: "ch2_press".into(), title: "Strike or Blockade the East Narrows".into(), done: blockaded_or_fought },
        ScenarioObjective { id: "ch2_win".into(), title: "Take Halvar's Smuggler Coves".into(), done: won },
    ];
    let total = objectives.len();

    if won {
        return ScenarioGuidance {
            step: total,
            total_steps: total,
            title: "Smuggler's Strait Cleared!".into(),
            detail: "Halvar's manifest reveals he was hauling iron to ancient shrines for Lord Cassian.".into(),
            guide_line: ScenarioId::Episode2.epilogue().into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: None,
            objectives,
            completed: true,
        };
    }

    if !captured_structure {
        let on_mill = game.units_at(mill_tile).any(|u| u.owner == HUMAN_SEAT);
        let hint = if on_mill {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "Hold the Lumber Mill for 1 turn to claim it (+1 Wood/turn)".into(),
                focus_tile: Some(mill_tile),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::Tile(mill_tile),
                tooltip: "Move your Villager onto the Lumber Mill to claim it".into(),
                focus_tile: Some(mill_tile),
            }
        };
        return ScenarioGuidance {
            step: 1,
            total_steps: total,
            title: "Claim the Lumber Mill".into(),
            detail: "Stand any unit on a neutral structure for 1 turn to capture its passive income.".into(),
            guide_line: "Neutral Mills and Shrines pay income every turn even after you walk away—send your Villager onto that Lumber Mill.".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    if !has_range {
        let spot = if game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::ArcheryRange, build_tile).is_ok() {
            Some(build_tile)
        } else {
            game.board
                .tile_ids()
                .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::ArcheryRange, t).is_ok())
        };
        let hint = spot.map(|t| ScenarioHint {
            target: ScenarioHintTarget::Tile(t),
            tooltip: "Tap this tile to build an Archery Range (trains range-2 Archers)".into(),
            focus_tile: Some(t),
        });
        return ScenarioGuidance {
            step: 2,
            total_steps: total,
            title: "Build an Archery Range".into(),
            detail: "Archery Ranges auto-spawn Archers that fire up to 2 tiles away.".into(),
            guide_line: "Halvar's watching the strait with bows. Raise an Archery Range inside your Town's influence to match his reach.".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint,
            objectives,
            completed: false,
        };
    }

    if !has_market || !traded_market {
        let market_tile = game.tile_buildings.iter().enumerate().find_map(|(i, slot)| {
            slot.as_ref()
                .filter(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Market)
                .map(|_| TileId(i as u16))
        });
        if let Some(mt) = market_tile {
            let res_kind = game.board.tile(mt).resource;
            let res_name = res_kind.name();
            let have_res = game.players[HUMAN_SEAT.index()].resources.get(res_kind);
            let rate = game
                .market_exchange_rate(
                    HUMAN_SEAT,
                    res_kind,
                    if res_kind == Resource::Wood { Resource::Stone } else { Resource::Wood },
                )
                .unwrap_or(2);
            let unit_on_market = game.units_at(mt).any(|u| u.owner == HUMAN_SEAT);
            let hint = if have_res >= rate {
                ScenarioHint {
                    target: ScenarioHintTarget::Tile(mt),
                    tooltip: if unit_on_market {
                        format!(
                            "Tap this {res_name} Market tile (tap again past your unit) to sell {rate} {res_name} for 1 resource"
                        )
                    } else {
                        format!("Tap this {res_name} Market tile to sell {rate} {res_name} for 1 of any resource")
                    },
                    focus_tile: Some(mt),
                }
            } else {
                ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: format!("End your turn to harvest {rate} {res_name} to trade at your Market"),
                    focus_tile: Some(mt),
                }
            };
            return ScenarioGuidance {
                step: 3,
                total_steps: total,
                title: format!("Trade {res_name} at Your Market"),
                detail: format!(
                    "Tap your {res_name} Market tile directly to sell {rate} {res_name} for 1 of any resource (instead of 4:1)."
                ),
                guide_line: format!(
                    "Your Market sits on {res_name}, so it gives a {rate}:1 rate specifically for selling {res_name}! Tap that Market tile on the board to swap {rate} {res_name} for 1 of anything you need."
                ),
                guide_speaker: ScenarioSpeaker::Torsten,
                hint: Some(hint),
                objectives,
                completed: false,
            };
        }
        let spot = game
            .board
            .tile_ids()
            .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Market, t).is_ok());
        let spot_hint = spot.map(|t| {
            let res_name = game.board.tile(t).resource.name();
            ScenarioHint {
                target: ScenarioHintTarget::Tile(t),
                tooltip: format!("Build a Market on this {res_name} tile for 2:1 {res_name} trades"),
                focus_tile: Some(t),
            }
        });
        return ScenarioGuidance {
            step: 3,
            total_steps: total,
            title: "Build a Market".into(),
            detail: "A Market gives you a 2:1 sell rate specifically for the resource tile it is built on.".into(),
            guide_line: "Drop a Market on a resource tile (like Wood, Stone, or Food) near your Town—whichever resource it sits on can be traded 2:1 right from that Market tile!".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: spot_hint,
            objectives,
            completed: false,
        };
    }

    if !moved_from_stack {
        return ScenarioGuidance {
            step: 4,
            total_steps: total,
            title: "Tap-Cycle Your Mixed Stack".into(),
            detail: "Tap a stacked tile once to select ALL, tap again to pick only Archers or Knights!".into(),
            guide_line: "Tip from an old hand: tap a stacked tile once to move everyone together, then tap it again to split off just your Archers or Knights.".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::Tile(stack_tile),
                tooltip: "Tap once for All, tap again to cycle Archers vs. Knights".into(),
                focus_tile: Some(stack_tile),
            }),
            objectives,
            completed: false,
        };
    }

    if !blockaded_or_fought {
        return ScenarioGuidance {
            step: 5,
            total_steps: total,
            title: "Press the East Narrows".into(),
            detail: "Use Archer range-2 fire, or park a Knight on Halvar's Rich Iron and tap Blockade!".into(),
            guide_line: "Knights can Blockade enemy tiles to shut off their harvest, while Archers pick off guards from 2 tiles back. Grab that Ancient Shrine too if you want extra Mana!".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::Tile(iron_tile),
                tooltip: "Shoot across the narrows or Blockade Halvar's Rich Iron".into(),
                focus_tile: Some(shrine_tile),
            }),
            objectives,
            completed: false,
        };
    }

    let hint = helpers::first_enemy_building(game).map(|(v, t)| ScenarioHint {
        target: ScenarioHintTarget::Vertex(v),
        tooltip: "Destroy Halvar's remaining settlements on the east shore".into(),
        focus_tile: Some(t),
    });
    ScenarioGuidance {
        step: 6,
        total_steps: total,
        title: "Take Halvar's Smuggler Coves".into(),
        detail: "Destroy Halvar's Town and Outpost to seize Smuggler's Strait.".into(),
        guide_line: "Break his smuggler cove and let's see why Halvar was hoarding all that iron.".into(),
        guide_speaker: ScenarioSpeaker::Torsten,
        hint,
        objectives,
        completed: false,
    }
}

// ============================================================================
// Chapter 3: Frostfall Keep (Tutorial III)
// ============================================================================

pub(super) fn build_episode_3(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2); // 19 tiles
    helpers::paint_default_resources(&mut board);
    // Highlight rich resources near both coasts and plains for spawners.
    helpers::set_tile(&mut board, 0, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 1, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 3, Resource::Wood, false, false, true);
    helpers::set_tile(&mut board, 4, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 9, Resource::Stone, false, true, false); // Center Shrine
    helpers::set_tile(&mut board, 14, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 17, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Human),
            ("Bailiff Orm", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    // Start in late Autumn so Winter hits on Round 3 — teaching Winter survival organically!
    game.season.current = Season::Autumn;
    game.season.rounds_elapsed = 0;
    game.season.duration = Some(2);
    game.season.locked = false;
    game.robbers_quiet_until = 5;

    helpers::place_structure(&mut game, TileId(9), StructureKind::Shrine, None);

    // Player's western fjord: Town + Outpost + Armory + Knight & Villager.
    let p_town = helpers::safe_vertex_on(&game, 1, 0);
    let p_outpost = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_town, BuildingKind::Town);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_outpost, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_town, p_outpost);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(3), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Villager, TileId(0));
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Knight, TileId(4));

    // Bailiff Orm's Frostfall Keep on the eastern cliff: Castle + Outpost + Armory + Archery Range.
    let e_castle = helpers::safe_vertex_on(&game, 17, 3);
    let e_outpost = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, e_castle, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, e_outpost, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, e_castle, e_outpost);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(15), TileBuildingKind::Armory);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(17));

    // Generous reserves so the player can upgrade to a Castle on Turn 1 and raise an Arcanum/Siegeworks!
    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 10, 10, 8, 3);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(5, 5, 5, 4, 1);

    let state = base_state(
        ScenarioId::Episode3,
        vec![TileId(1), TileId(9), TileId(17)],
        vec![p_town, e_castle, e_outpost],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

pub(super) fn sync_episode_3(state: &mut ScenarioState, game: &mut Game) {
    if game.season.current == Season::Winter {
        state.mark_milestone("saw_winter");
    }
}

pub(super) fn episode_3_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let p_town = state.chapter_vertices[0];
    let has_castle = game
        .buildings
        .iter()
        .flatten()
        .any(|b| b.owner == HUMAN_SEAT && b.kind == BuildingKind::City);
    let has_arcanum = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Arcanum);
    let has_siegeworks = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Siegeworks);
    let cast_mage_spell = state.has_milestone("cast_mage_spell");
    let weathered_winter = state.has_milestone("saw_winter") || game.season.current == Season::Winter;

    let objectives = vec![
        ScenarioObjective { id: "ch3_castle".into(), title: "Upgrade a Town to a Castle".into(), done: has_castle },
        ScenarioObjective { id: "ch3_arcanum".into(), title: "Build an Arcanum (Mages & Mana)".into(), done: has_arcanum },
        ScenarioObjective { id: "ch3_siege".into(), title: "Build a Siegeworks (Battering Rams)".into(), done: has_siegeworks },
        ScenarioObjective { id: "ch3_mage".into(), title: "Cast a Mage Spell (Hex Ward or Bounty)".into(), done: cast_mage_spell },
        ScenarioObjective { id: "ch3_winter".into(), title: "Weather the First Winter".into(), done: weathered_winter },
        ScenarioObjective { id: "ch3_win".into(), title: "Breach Frostfall Keep".into(), done: won },
    ];
    let total = objectives.len();

    if won {
        return ScenarioGuidance {
            step: total,
            total_steps: total,
            title: "Frostfall Keep Liberated!".into(),
            detail: "Act I complete — open war with the Gilded Charter begins.".into(),
            guide_line: ScenarioId::Episode3.epilogue().into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: None,
            objectives,
            completed: true,
        };
    }

    if !has_castle {
        let hint = if game.can_upgrade(HUMAN_SEAT, p_town, BuildingKind::City).is_ok() {
            Some(ScenarioHint {
                target: ScenarioHintTarget::Vertex(p_town),
                tooltip: "Tap your Town to upgrade it into a Castle".into(),
                focus_tile: Some(state.chapter_tiles[0]),
            })
        } else {
            Some(ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "Harvest resources to upgrade your Town into a Castle".into(),
                focus_tile: Some(state.chapter_tiles[0]),
            })
        };
        return ScenarioGuidance {
            step: 1,
            total_steps: total,
            title: "Upgrade to a Castle".into(),
            detail: "Castles project 6-tile influence, raise your Mana cap (+3), and unlock Arcanums & Siegeworks.".into(),
            guide_line: "Bailiff Orm sits behind stone walls. Upgrade your Town into a Castle—we'll need Mages and Rams to crack it.".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint,
            objectives,
            completed: false,
        };
    }

    if !has_arcanum {
        let spot = game
            .board
            .tile_ids()
            .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Arcanum, t).is_ok());
        return ScenarioGuidance {
            step: 2,
            total_steps: total,
            title: "Build an Arcanum".into(),
            detail: "Arcanums generate +1 Mana/turn and auto-train Mages with Hex Ward, Bounty, and Lv 2 branches.".into(),
            guide_line: "Raise an Arcanum inside your Castle's 6-tile ring. A Mage's Hex Ward guards a chokepoint for 2 dmg and Bounty doubles your wheat before Winter!".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: spot.map(|t| ScenarioHint {
                target: ScenarioHintTarget::Tile(t),
                tooltip: "Build an Arcanum here for +1 Mana/turn and Mages".into(),
                focus_tile: Some(t),
            }),
            objectives,
            completed: false,
        };
    }

    if !has_siegeworks {
        let spot = game
            .board
            .tile_ids()
            .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Siegeworks, t).is_ok());
        return ScenarioGuidance {
            step: 3,
            total_steps: total,
            title: "Build a Siegeworks".into(),
            detail: "Siegeworks auto-train Battering Rams (3 dmg vs Towns & Castles, heals on raze).".into(),
            guide_line: "Knights chip at stone, but Battering Rams smash Castles right open. Build a Siegeworks near your Castle.".into(),
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: spot.map(|t| ScenarioHint {
                target: ScenarioHintTarget::Tile(t),
                tooltip: "Build a Siegeworks here to train Battering Rams".into(),
                focus_tile: Some(t),
            }),
            objectives,
            completed: false,
        };
    }

    if !cast_mage_spell {
        let mage_tile = game
            .units
            .iter()
            .find(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Mage)
            .map(|u| u.tile);
        return ScenarioGuidance {
            step: 4,
            total_steps: total,
            title: "Cast a Mage Spell".into(),
            detail: "Tap your Mage and cast Hex Ward (single-tile 2 dmg ward) or Bounty (2× harvest for 2 rounds).".into(),
            guide_line: if mage_tile.is_some() {
                "Your Mage is ready! Cast Bounty on a Food tile for Winter, or drop a Hex Ward to zap Orm's troops—casting earns Mage XP for Lv 2 branches!".into()
            } else {
                "End your turn so your Arcanum finishes training your first Mage.".into()
            },
            guide_speaker: ScenarioSpeaker::Torsten,
            hint: match mage_tile {
                Some(t) => Some(ScenarioHint {
                    target: ScenarioHintTarget::Tile(t),
                    tooltip: "Tap your Mage and cast Hex Ward or Bounty".into(),
                    focus_tile: Some(t),
                }),
                None => Some(ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: "End turn to finish training your Mage".into(),
                    focus_tile: None,
                }),
            },
            objectives,
            completed: false,
        };
    }

    let enemy_hint = helpers::first_enemy_building(game).map(|(v, t)| ScenarioHint {
        target: ScenarioHintTarget::Vertex(v),
        tooltip: "Breach Bailiff Orm's Castle with your Rams and Knights".into(),
        focus_tile: Some(t),
    });
    ScenarioGuidance {
        step: if weathered_winter { 6 } else { 5 },
        total_steps: total,
        title: "Breach Frostfall Keep".into(),
        detail: "Watch your Winter Food upkeep (you can Pause spawners!) and shatter Bailiff Orm's keep.".into(),
        guide_line: if game.season.current == Season::Winter {
            "Winter's here! Settlements need Food & Wood for heating—pause a spawner if Food gets tight, and push your Ram onto Orm's Castle.".into()
        } else {
            "Winter's nearly on us. Keep your wheat stocked and march your Rams and Mages on Frostfall Keep!".into()
        },
        guide_speaker: ScenarioSpeaker::Torsten,
        hint: enemy_hint,
        objectives,
        completed: false,
    }
}

pub(super) fn observe_tutorial_events(state: &mut ScenarioState, events: &[Event]) -> Option<ScenarioBark> {
    let mut bark = None;
    for ev in events {
        match ev {
            Event::StructureTaken { player, .. } if *player == HUMAN_SEAT => {
                state.mark_milestone("captured_structure");
                if state.id == ScenarioId::Episode2 {
                    bark = state.trigger_bark(
                        "ch2_structure",
                        ScenarioSpeaker::Torsten,
                        "That structure pays us every round now—even if you march the unit off!",
                    ).or(bark);
                }
            }
            Event::BankTraded { player, .. } if *player == HUMAN_SEAT => {
                state.completed_trade = true;
            }
            Event::UnitMoved { player, .. } if *player == HUMAN_SEAT => {
                state.mark_milestone("moved_unit");
            }
            Event::BlockadeLaid { player, .. } if *player == HUMAN_SEAT => {
                state.mark_milestone("blockaded");
                if state.id == ScenarioId::Episode2 {
                    bark = state.trigger_bark(
                        "ch2_blockade",
                        ScenarioSpeaker::Halvar,
                        "Hey! Get your boots off my best iron seam!",
                    ).or(bark);
                }
            }
            Event::UnitAttacked { attacker, .. } if *attacker == HUMAN_SEAT => {
                state.mark_milestone("attacked_enemy");
            }
            Event::SpellCast { player, spell, .. } if *player == HUMAN_SEAT => {
                state.cast_spell = true;
                if !crate::Spell::GLOBAL.contains(spell) {
                    state.mark_milestone("cast_mage_spell");
                    if state.id == ScenarioId::Episode3 {
                        bark = state.trigger_bark(
                            "ch3_mage_spell",
                            ScenarioSpeaker::Torsten,
                            "Every spell gives your Mage XP—at Lv 2 you pick Warden, Battlemage, or Summoner!",
                        ).or(bark);
                    }
                }
            }
            Event::TileBuildingBuilt { player, kind: TileBuildingKind::Siegeworks, .. }
                if *player == HUMAN_SEAT && state.id == ScenarioId::Episode3 =>
            {
                bark = state.trigger_bark(
                    "ch3_orm_siege",
                    ScenarioSpeaker::BailiffOrm,
                    "A battering ram? That's willful damage to Chartered masonry—I'm doubling King's Cove's tariff!",
                ).or(bark);
            }
            Event::SeasonChanged { to: Season::Winter, .. } if state.id == ScenarioId::Episode3 => {
                state.mark_milestone("saw_winter");
                bark = state.trigger_bark(
                    "ch3_winter",
                    ScenarioSpeaker::Torsten,
                    "Winter's landed! Food yields drop and settlements burn wood & food for heat—pause a spawner if you run short!",
                ).or(bark);
            }
            Event::PlayerEliminated { player, .. } if *player == RIVAL_SEAT => {
                bark = match state.id {
                    ScenarioId::Episode2 => state.trigger_bark(
                        "ch2_halvar_truth",
                        ScenarioSpeaker::Halvar,
                        "Alright, alright—truce! Read my manifest! I wasn't hoarding that iron—Lord Cassian's Charter paid me to haul it to the northern shrines!",
                    ),
                    ScenarioId::Episode3 => state.trigger_bark(
                        "ch3_orm_defeated",
                        ScenarioSpeaker::BailiffOrm,
                        "You burned a Chartered depot?! Swim back south I shall—and when Admiral Valen's squadron hears of this, King's Cove will pay in steel!",
                    ),
                    _ => None,
                }.or(bark);
            }
            _ => {}
        }
    }
    bark
}
