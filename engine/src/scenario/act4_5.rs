//! Chapters 10–15 — Act IV (*Breaking the Leash*) & Act V (*The Rising Tide*),
//! playable **Undead (*The Salt-Bound*)** campaign:
//! - **Ch 10 (*The Salt-Grave* — Undead Guide)**: Wake up Undead free of Cassian's leash; learn Tollhouse,
//!   Rune-Vault Necromancers, tethered Skeletons, 5-unit stacking, Fallen Bones & Soul Toll vs. Captain Skegg.
//! - **Ch 11 (*The Bone-Caller's Shoal*)**: Free Maren, deploy Wraiths & Bone-Catapults vs. Cassian's Drowned Corsair.
//! - **Ch 12 (*Breaking the Anchor*)**: Shatter the Anchor-Warden's 3 Sea-Chain Bastions to seize Cassian's entire Undead army.
//! - **Ch 13 (*Ghosts on the Jetty*)**: Mistaken-identity battle — Undead You vs. Living Halvar in Winter fog before he recognizes you!
//! - **Ch 14 (*The Gilded Bastion*)**: Locked Summer (*Dried Mist* 1-tile tether) assault on Cassian's sunlit citadel.
//! - **Ch 15 (*King's Cove, Undying*)**: Grand 2v2 Finale — Your Undead Army + Living Halvar vs. Lord Cassian & Admiral Valen!

use crate::{
    BuildingKind, Event, Faction, Game, MageBranch, Phase, PlayerColor, PlayerId, Resource, Season, StructureKind,
    TeamId, TileBuildingKind, TileId, UnitKind, balance, board::Board, bot,
};

use super::{
    HUMAN_SEAT, RIVAL_SEAT, ScenarioBark, ScenarioGuidance, ScenarioHint, ScenarioHintTarget, ScenarioId,
    ScenarioObjective, ScenarioSpeaker, ScenarioState, ScenarioVictoryRule, base_state, helpers,
};

// ============================================================================
// Chapter 10: The Salt-Grave (Guided Undead Onboarding)
// ============================================================================

pub(super) fn build_episode_10(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let coords: Vec<(i32, i32)> = vec![
        (-2, -1), // T0: Food (shows Undead use Food via Tide-Offering!)
        (-1, -1), // T1: Rich Stone
        (-2, 0),  // T2: Rich Iron (feeds Necromancer Iron+Mana upkeep!)
        (-1, 0),  // T3: Wood (Player Barrow influence)
        (-2, 1),  // T4: Food
        (-1, 1),  // T5: Plains (ideal Rune-Vault / Tollhouse spot)
        (0, -1),  // T6: Ancient Shrine (+1 Mana/turn neutral)
        (0, 0),   // T7: Central Reef Stone
        (0, 1),   // T8: Central Shoal Iron
        (1, -1),  // T9: Skegg's North Wood
        (1, 0),   // T10: Skegg's Reef Food
        (1, 1),   // T11: Skegg's Iron
        (2, 0),   // T12: Skegg's Sunken Yard Stone
        (2, -1),  // T13: Skegg's East Pier Wood
    ];
    let mut board = Board::from_coords(coords);
    helpers::set_tile(&mut board, 0, Resource::Food, false, false, false);
    helpers::set_tile(&mut board, 1, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 2, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 3, Resource::Wood, false, false, false);
    helpers::set_tile(&mut board, 4, Resource::Food, false, false, false);
    helpers::set_tile(&mut board, 5, Resource::Wood, false, false, true);
    helpers::set_tile(&mut board, 6, Resource::Stone, false, true, false);
    helpers::set_tile(&mut board, 7, Resource::Stone, false, false, false);
    helpers::set_tile(&mut board, 8, Resource::Iron, false, false, false);
    helpers::set_tile(&mut board, 9, Resource::Wood, false, false, false);
    helpers::set_tile(&mut board, 10, Resource::Food, false, false, false);
    helpers::set_tile(&mut board, 11, Resource::Iron, false, false, false);
    helpers::set_tile(&mut board, 12, Resource::Stone, false, false, false);
    helpers::set_tile(&mut board, 13, Resource::Wood, false, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Undead),
            ("Captain Skegg", TeamId::from_index(1), PlayerColor::Purple, Faction::Undead),
        ],
    );
    // Lock Autumn (calm underworld mist — Drowned Ground regen + 2-tile Command Tether active!).
    game.lock_season(Season::Autumn);
    game.robbers_quiet_until = 999;

    helpers::place_structure(&mut game, TileId(6), StructureKind::Shrine, None);

    // Player starts with a Barrow (Town) + Cairn (Outpost) + Thrall + enough reserves to build
    // a Tollhouse AND a Rune-Vault right away!
    let p_barrow = helpers::vertex_shared_by(&game, &[1, 2, 3]);
    let p_cairn = helpers::vertex_shared_by(&game, &[3, 4, 5]);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_cairn, BuildingKind::Outpost);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_barrow, p_cairn);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Thrall, TileId(1));

    // Captain Skegg (territorial ghost-pirate) holds the east yard with a Barrow + Cairn + 1 Necromancer + 2 Skeletons.
    let s_cairn = helpers::vertex_shared_by(&game, &[7, 9, 10]);
    let s_barrow = helpers::vertex_shared_by(&game, &[10, 12, 13]);
    helpers::place_settlement(&mut game, RIVAL_SEAT, s_cairn, BuildingKind::Outpost);
    helpers::place_settlement(&mut game, RIVAL_SEAT, s_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, s_cairn, s_barrow);
    let skegg_necro = helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Necromancer, TileId(12));
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(10), skegg_necro);
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(10), skegg_necro);

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(8, 9, 6, 5, 2);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(4, 4, 3, 4, 2);

    let state = base_state(
        ScenarioId::Episode10,
        vec![TileId(3), TileId(5), TileId(6), TileId(12)],
        vec![p_barrow, s_cairn, s_barrow],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Friendly],
    );
    (game, state)
}

pub(super) fn episode_10_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let has_tollhouse = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Tollhouse);
    let used_offering = state.has_milestone("tide_offering");
    let has_vault = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::RuneVault);
    let has_necro = game.units.iter().any(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Necromancer);
    let has_minion = game.units.iter().any(|u| u.owner == HUMAN_SEAT && u.kind.is_tethered_minion());

    let objectives = vec![
        ScenarioObjective { id: "ch10_toll".into(), title: "Build a Tollhouse".into(), done: has_tollhouse },
        ScenarioObjective { id: "ch10_offer".into(), title: "Use Tide-Offering (3 Food → +1 Mana)".into(), done: used_offering },
        ScenarioObjective { id: "ch10_vault".into(), title: "Build a Rune-Vault (+2 Mana & Necromancer)".into(), done: has_vault },
        ScenarioObjective { id: "ch10_horde".into(), title: "Raise a Necromancer & Tethered Skeleton".into(), done: has_necro && has_minion },
        ScenarioObjective { id: "ch10_win".into(), title: "Seize Captain Skegg's Shipyard".into(), done: won },
    ];
    let total = objectives.len();

    if won {
        return ScenarioGuidance {
            step: total,
            total_steps: total,
            title: "The Salt-Grave Claimed!".into(),
            detail: "The Salt-Bound rally beneath your banner.".into(),
            guide_line: ScenarioId::Episode10.epilogue().into(),
            guide_speaker: ScenarioSpeaker::TorstenUndead,
            hint: None,
            objectives,
            completed: true,
        };
    }

    if !has_tollhouse {
        let spot = game
            .board
            .tile_ids()
            .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Tollhouse, t).is_ok());
        return ScenarioGuidance {
            step: 1,
            total_steps: total,
            title: "Build a Tollhouse".into(),
            detail: "Tollhouses give 2:1 bank trade AND convert 3 Food into +1 Mana once per turn.".into(),
            guide_line: "Good news, Commander: dead men don't eat wheat! Drop a Tollhouse on a tile near your Barrow so we can turn Food straight into Mana.".into(),
            guide_speaker: ScenarioSpeaker::TorstenUndead,
            hint: spot.map(|t| ScenarioHint {
                target: ScenarioHintTarget::Tile(t),
                tooltip: "Build a Tollhouse here to unlock 2:1 trade & Tide-Offering".into(),
                focus_tile: Some(t),
            }),
            objectives,
            completed: false,
        };
    }

    if !used_offering {
        let toll_tile = game.tile_buildings.iter().enumerate().find_map(|(i, slot)| {
            slot.as_ref()
                .filter(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Tollhouse)
                .map(|_| TileId(i as u16))
        });
        let have_food = game.players[HUMAN_SEAT.index()].resources.food;
        let hint = match toll_tile {
            Some(tt) if have_food >= balance::TIDE_OFFERING_FOOD_COST => {
                let res_name = game.board.tile(tt).resource.name();
                let unit_on_toll = game.units_at(tt).any(|u| u.owner == HUMAN_SEAT);
                Some(ScenarioHint {
                    target: ScenarioHintTarget::Tile(tt),
                    tooltip: if unit_on_toll {
                        format!("Tap this {res_name} Tollhouse tile (tap past your unit) to use Tide-Offering (3 Food → +1 Mana)")
                    } else {
                        format!("Tap this {res_name} Tollhouse tile to use Tide-Offering (3 Food → +1 Mana)")
                    },
                    focus_tile: Some(tt),
                })
            }
            Some(tt) => Some(ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End turn to harvest 3 Food for Tide-Offering at your Tollhouse".into(),
                focus_tile: Some(tt),
            }),
            None => None,
        };
        let res_note = toll_tile
            .map(|tt| {
                let r = game.board.tile(tt).resource.name();
                format!(" (and 2:1 trades specifically for {r}, the tile it sits on)")
            })
            .unwrap_or_default();
        return ScenarioGuidance {
            step: 2,
            total_steps: total,
            title: "Use Tide-Offering".into(),
            detail: "Tap your Tollhouse tile on the board and spend 3 Food for +1 Mana.".into(),
            guide_line: format!(
                "Tap your Tollhouse tile directly on the board and use Tide-Offering to burn 3 Food for +1 Mana{res_note}!"
            ),
            guide_speaker: ScenarioSpeaker::TorstenUndead,
            hint,
            objectives,
            completed: false,
        };
    }

    if !has_vault {
        let spot = game
            .board
            .tile_ids()
            .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::RuneVault, t).is_ok());
        return ScenarioGuidance {
            step: 3,
            total_steps: total,
            title: "Build a Rune-Vault".into(),
            detail: "Rune-Vaults generate +2 Mana/turn and raise solo Necromancers who auto-summon Skeletons.".into(),
            guide_line: "Unlike the living, we don't build barracks—we raise Necromancers from Rune-Vaults! Each Necromancer raises 1 Skeleton per turn and holds them on a 2-tile tether.".into(),
            guide_speaker: ScenarioSpeaker::TorstenUndead,
            hint: spot.map(|t| ScenarioHint {
                target: ScenarioHintTarget::Tile(t),
                tooltip: "Build a Rune-Vault here (+2 Mana/turn, spawns Necromancers)".into(),
                focus_tile: Some(t),
            }),
            objectives,
            completed: false,
        };
    }

    if !has_necro || !has_minion {
        return ScenarioGuidance {
            step: 4,
            total_steps: total,
            title: if has_necro { "Raise Your First Skeleton".into() } else { "Raise Your First Necromancer".into() },
            detail: if has_necro {
                "Your Necromancer spawns solo—end turn and he'll auto-raise a tethered Skeleton (stack up to 5 per tile!).".into()
            } else {
                "End your turn so your Rune-Vault raises a solo Necromancer (costs 1 Iron + 1 Mana/turn upkeep).".into()
            },
            guide_line: if has_necro {
                "There's your Necromancer! He starts solo, then raises 1 Skeleton every turn up to 4 retinue slots. Keep them within 2 tiles of him—if he dies, they decay!".into()
            } else {
                "End your turn and let the Rune-Vault wake our first Necromancer. We can stack up to 5 Salt-Bound units on a single hex!".into()
            },
            guide_speaker: ScenarioSpeaker::TorstenUndead,
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: if has_necro {
                    "End turn for your Necromancer to auto-raise a Skeleton".into()
                } else {
                    "End turn for your Rune-Vault to raise a Necromancer".into()
                },
                focus_tile: None,
            }),
            objectives,
            completed: false,
        };
    }

    let hint = helpers::first_enemy_building(game).map(|(v, t)| ScenarioHint {
        target: ScenarioHintTarget::Vertex(v),
        tooltip: "March your Necromancer & Skeleton stack onto Captain Skegg's yard".into(),
        focus_tile: Some(t),
    });
    ScenarioGuidance {
        step: 5,
        total_steps: total,
        title: "Seize Captain Skegg's Shipyard".into(),
        detail: "March your Necromancer with your Skeletons (kills grant Soul Toll Mana & drop Fallen Bones!).".into(),
        guide_line: "Keep your Necromancer right behind your Skeletons—frontline bones even shield him from melee cleave! Smash Skegg's Cairn and Barrow.".into(),
        guide_speaker: ScenarioSpeaker::TorstenUndead,
        hint,
        objectives,
        completed: false,
    }
}

// ============================================================================
// Chapter 11: The Bone-Caller's Shoal (Salt-Crypt Wraiths & Bone-Catapults)
// ============================================================================

pub(super) fn build_episode_11(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 1, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 9, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Undead),
            ("Drowned Corsair", TeamId::from_index(1), PlayerColor::Purple, Faction::Undead),
        ],
    );
    game.lock_season(Season::Autumn);
    helpers::place_robber(&mut game, TileId(9), 10); // Prime target for Press-Gang!

    // Player starts with Bonekeep + Barrow + Rune-Vault + Salt-Crypt + Lv 2 Maren Necromancer + Skeletons!
    let p_keep = helpers::safe_vertex_on(&game, 1, 0);
    let p_barrow = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_keep, p_barrow);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::SaltCrypt);
    let maren = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Necromancer, TileId(1));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == maren) {
        u.level = 2;
        u.xp = balance::MAGE_LV2_XP;
        u.mage_branch = Some(MageBranch::BoneCaller);
    }
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(4), maren);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Wraith, TileId(4), maren);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Thrall, TileId(0));

    // Rival Drowned Corsair: Bonekeep + Barrow + Rune-Vault + Wreck-Yard.
    let e_keep = helpers::safe_vertex_on(&game, 17, 3);
    let e_barrow = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, e_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, e_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, e_keep, e_barrow);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(17), TileBuildingKind::RuneVault);
    let e_necro = helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Necromancer, TileId(17));
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(14), e_necro);
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(14), e_necro);

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 9, 6, 8, 6);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(6, 6, 4, 6, 4);

    let state = base_state(
        ScenarioId::Episode11,
        vec![TileId(1), TileId(4), TileId(9), TileId(17)],
        vec![p_keep, e_keep, e_barrow],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 12: Breaking the Anchor (3 Sea-Chain Bastions vs. The Anchor-Warden)
// ============================================================================

pub(super) fn build_episode_12(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 1, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 9, Resource::Stone, false, true, false); // Whirlpool Shrine

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Undead),
            ("Anchor-Warden", TeamId::from_index(1), PlayerColor::Purple, Faction::Undead),
        ],
    );
    game.lock_season(Season::Winter); // Abyssal cold — full Undead Winter Surge!
    helpers::place_structure(&mut game, TileId(9), StructureKind::Shrine, Some(RIVAL_SEAT));

    // Player's rebellion host (west): Bonekeep + Barrow + Rune-Vault + Salt-Crypt + Wreck-Yard.
    let p_keep = helpers::safe_vertex_on(&game, 1, 0);
    let p_barrow = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_keep, p_barrow);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::WreckYard);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(0), TileBuildingKind::SaltCrypt);
    let n1 = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Necromancer, TileId(1));
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(5), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(5), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Wraith, TileId(5), n1);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::BoneCatapult, TileId(4));

    // Anchor-Warden's 3 Sea-Chain Bastions (east & north-east & south-east)!
    let w_b1 = helpers::safe_vertex_on(&game, 11, 1);
    let w_b2 = helpers::safe_vertex_on(&game, 17, 2);
    let w_b3 = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, RIVAL_SEAT, w_b1, BuildingKind::Town);
    helpers::place_settlement(&mut game, RIVAL_SEAT, w_b2, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, w_b3, BuildingKind::Town);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, w_b1, w_b2);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, w_b2, w_b3);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(17), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(14), TileBuildingKind::WreckYard);
    let wn = helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Necromancer, TileId(17));
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(13), wn);
    helpers::place_tethered_minion(&mut game, RIVAL_SEAT, UnitKind::Skeleton, TileId(13), wn);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::BoneCatapult, TileId(14));

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 10, 6, 10, 7);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(8, 8, 4, 8, 6);

    let state = base_state(
        ScenarioId::Episode12,
        vec![TileId(9), TileId(11), TileId(17), TileId(14)],
        vec![p_keep, w_b1, w_b2, w_b3],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless],
    );
    (game, state)
}

// ============================================================================
// Chapter 13: Ghosts on the Jetty (Mistaken-Identity Battle: Undead You vs. Living Halvar!)
// ============================================================================

pub(super) fn build_episode_13(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 1, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 3, Resource::Food, true, false, false);
    helpers::set_tile(&mut board, 14, Resource::Iron, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Undead),
            ("Halvar", TeamId(2), PlayerColor::Red, Faction::Human),
        ],
    );
    game.lock_season(Season::Winter); // Undead Winter Surge through the fog!

    // Player's Ghost-Fleet landing (west): Bonekeep + Barrow + Rune-Vault + Salt-Crypt + Necromancer + 3 minions!
    let p_keep = helpers::safe_vertex_on(&game, 1, 0);
    let p_barrow = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_keep, p_barrow);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(0), TileBuildingKind::SaltCrypt);
    let n1 = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Necromancer, TileId(1));
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(4), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(4), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Wraith, TileId(4), n1);

    // Living Halvar's rebel jetty (east): thinks you're Cassian's dead coming to wipe out the survivors!
    let h_c1 = helpers::safe_vertex_on(&game, 17, 3);
    let h_t1 = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, PlayerId(1), h_c1, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(1), h_t1, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(1), h_c1, h_t1);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(17));

    game.players[0].resources = balance::res_mana(10, 10, 6, 10, 7);
    game.players[1].resources = balance::res_mana(8, 8, 12, 8, 3);

    let state = base_state(
        ScenarioId::Episode13,
        vec![TileId(1), TileId(14), TileId(17)],
        vec![p_keep, h_c1, h_t1],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Balanced],
    );
    (game, state)
}

// ============================================================================
// Chapter 14: The Gilded Bastion (Locked Summer / Dried Mist vs. Cassian!)
// ============================================================================

pub(super) fn build_episode_14(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 1, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 4, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 14, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 17, Resource::Food, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId::from_index(0), PlayerColor::Blue, Faction::Undead),
            ("Lord Cassian", TeamId::from_index(1), PlayerColor::Red, Faction::Human),
        ],
    );
    // Locked High Summer: Dried Mist! Tether shrinks to 1 tile & Drowned Ground pauses regen!
    game.lock_season(Season::Summer);

    // Player beachhead: Bonekeep + Barrow + Rune-Vault + Salt-Crypt + Wreck-Yard + Lv 3 Hex-Weaver Maren!
    let p_keep = helpers::safe_vertex_on(&game, 1, 0);
    let p_barrow = helpers::safe_vertex_on(&game, 4, 2);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_keep, p_barrow);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(1), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(0), TileBuildingKind::SaltCrypt);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::WreckYard);
    let maren = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Necromancer, TileId(5));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == maren) {
        u.level = 3;
        u.xp = balance::MAGE_LV3_XP;
        u.mage_branch = Some(MageBranch::HexWeaver);
    }
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(5), maren);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Wraith, TileId(5), maren);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::BoneCatapult, TileId(4));

    // Lord Cassian's Golden Citadel: Twin Castles + Armory + Archery Range + Arcanum + Siegeworks!
    let c1 = helpers::safe_vertex_on(&game, 17, 3);
    let c2 = helpers::safe_vertex_on(&game, 14, 1);
    helpers::place_settlement(&mut game, RIVAL_SEAT, c1, BuildingKind::City);
    helpers::place_settlement(&mut game, RIVAL_SEAT, c2, BuildingKind::City);
    helpers::lay_road_path(&mut game, RIVAL_SEAT, c1, c2);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(14), TileBuildingKind::ArcheryRange);
    helpers::place_tile_building(&mut game, RIVAL_SEAT, TileId(15), TileBuildingKind::Arcanum);
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Knight, TileId(13));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Archer, TileId(14));
    helpers::place_unit(&mut game, RIVAL_SEAT, UnitKind::Mage, TileId(15));

    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(10, 10, 6, 10, 8);
    game.players[RIVAL_SEAT.index()].resources = balance::res_mana(10, 10, 10, 8, 6);

    let state = base_state(
        ScenarioId::Episode14,
        vec![TileId(5), TileId(14), TileId(17)],
        vec![p_keep, c1, c2],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless],
    );
    (game, state)
}

// ============================================================================
// Chapter 15: King's Cove, Undying (Grand 2v2 Finale: Undead You + Living Halvar vs. Cassian & Valen!)
// ============================================================================

pub(super) fn build_episode_15(player_name: &str) -> (Game, ScenarioState) {
    let clean = helpers::clean_player_name(player_name);
    let mut board = Board::hexagon(2);
    helpers::paint_default_resources(&mut board);
    helpers::set_tile(&mut board, 9, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 8, Resource::Stone, true, false, false);
    helpers::set_tile(&mut board, 10, Resource::Wood, true, false, false);
    helpers::set_tile(&mut board, 1, Resource::Iron, true, false, false);
    helpers::set_tile(&mut board, 17, Resource::Food, true, false, false);

    let mut game = helpers::make_scenario_game(
        board,
        &[
            (&clean, TeamId(1), PlayerColor::Blue, Faction::Undead),
            ("Halvar", TeamId(1), PlayerColor::White, Faction::Human),
            ("Lord Cassian", TeamId(2), PlayerColor::Red, Faction::Human),
            ("Admiral Valen", TeamId(2), PlayerColor::Purple, Faction::Human),
        ],
    );
    game.season.current = Season::Winter;
    game.season.duration = Some(5);

    // Player's full Undead Army (southwest beachhead, Team 1): Bonekeep + Barrow + full 4-building Undead kit!
    let p_keep = helpers::safe_vertex_on(&game, 3, 5);
    let p_barrow = helpers::safe_vertex_on(&game, 7, 4);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, HUMAN_SEAT, p_barrow, BuildingKind::Town);
    helpers::lay_road_path(&mut game, HUMAN_SEAT, p_keep, p_barrow);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(3), TileBuildingKind::RuneVault);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(7), TileBuildingKind::SaltCrypt);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(4), TileBuildingKind::WreckYard);
    helpers::place_tile_building(&mut game, HUMAN_SEAT, TileId(8), TileBuildingKind::Tollhouse);
    let n1 = helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::Necromancer, TileId(7));
    if let Some(u) = game.units.iter_mut().find(|u| u.id == n1) {
        u.level = 3;
        u.xp = balance::MAGE_LV3_XP;
        u.mage_branch = Some(MageBranch::BoneCaller);
    }
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(8), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Skeleton, TileId(8), n1);
    helpers::place_tethered_minion(&mut game, HUMAN_SEAT, UnitKind::Wraith, TileId(8), n1);
    helpers::place_unit(&mut game, HUMAN_SEAT, UnitKind::BoneCatapult, TileId(4));

    // Allied Living Halvar (northwest flank, Team 1): Castle + Town + Armory + Archery Range + Free Coves fleet!
    let h_keep = helpers::safe_vertex_on(&game, 0, 0);
    let h_town = helpers::safe_vertex_on(&game, 5, 1);
    helpers::place_settlement(&mut game, PlayerId(1), h_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(1), h_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(1), h_keep, h_town);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(1), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(1), TileId(0), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(5));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Knight, TileId(5));
    helpers::place_unit(&mut game, PlayerId(1), UnitKind::Archer, TileId(1));

    // Lord Cassian's Golden Armada Flagship (southeast shore, Team 2, Human).
    let c_keep = helpers::safe_vertex_on(&game, 17, 4);
    let c_town = helpers::safe_vertex_on(&game, 14, 5);
    helpers::place_settlement(&mut game, PlayerId(2), c_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(2), c_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(2), c_keep, c_town);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(17), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(2), TileId(14), TileBuildingKind::Siegeworks);
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::Knight, TileId(14));
    helpers::place_unit(&mut game, PlayerId(2), UnitKind::BatteringRam, TileId(17));

    // Admiral Valen's Imperial Squadron (northeast shore, Team 2, Human).
    let v_keep = helpers::safe_vertex_on(&game, 11, 1);
    let v_town = helpers::safe_vertex_on(&game, 15, 0);
    helpers::place_settlement(&mut game, PlayerId(3), v_keep, BuildingKind::City);
    helpers::place_settlement(&mut game, PlayerId(3), v_town, BuildingKind::Town);
    helpers::lay_road_path(&mut game, PlayerId(3), v_keep, v_town);
    helpers::place_tile_building(&mut game, PlayerId(3), TileId(11), TileBuildingKind::Armory);
    helpers::place_tile_building(&mut game, PlayerId(3), TileId(15), TileBuildingKind::ArcheryRange);
    helpers::place_unit(&mut game, PlayerId(3), UnitKind::Knight, TileId(11));
    helpers::place_unit(&mut game, PlayerId(3), UnitKind::Archer, TileId(15));
    helpers::place_unit(&mut game, PlayerId(3), UnitKind::Mage, TileId(11));

    game.players[0].resources = balance::res_mana(12, 12, 8, 12, 9);
    game.players[1].resources = balance::res_mana(10, 10, 12, 9, 4);
    game.players[2].resources = balance::res_mana(10, 10, 12, 10, 5);
    game.players[3].resources = balance::res_mana(9, 9, 12, 8, 5);

    let state = base_state(
        ScenarioId::Episode15,
        vec![TileId(9), TileId(17), TileId(11)],
        vec![p_keep, h_keep, c_keep, v_keep],
        ScenarioVictoryRule::Conquest,
        vec![bot::Style::Balanced, bot::Style::Ruthless, bot::Style::Ruthless, bot::Style::Ruthless],
    );
    (game, state)
}

// ============================================================================
// Shared Guidance & Reactive Story Barks for Acts IV & V (Chapters 10–15)
// ============================================================================

pub(super) fn act4_5_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let speaker = state.id.guide_speaker();
    let enemies_left = helpers::living_enemy_count(game);
    let buildings_left = helpers::enemy_building_count(game);
    let sole_rival = helpers::sole_living_enemy_name(game).unwrap_or_else(|| state.id.rival_name());

    let title_obj = match state.id {
        ScenarioId::Episode12 => format!("Shatter the Anchor-Warden's Sea-Chain Bastions ({buildings_left} left)"),
        ScenarioId::Episode15 if enemies_left > 1 => {
            format!("Destroy Cassian & Valen's Golden Armada ({enemies_left} fleets left)")
        }
        _ => format!("Destroy {} Holdings ({buildings_left} left)", helpers::possessive(sole_rival)),
    };

    let objectives = vec![ScenarioObjective {
        id: format!("{}_goal", state.id.slug()),
        title: title_obj,
        done: won,
    }];

    let hint = if won {
        None
    } else {
        helpers::first_enemy_building(game).map(|(v, t)| {
            let owner = helpers::building_owner_name(game, v).unwrap_or(sole_rival);
            ScenarioHint {
                target: ScenarioHintTarget::Vertex(v),
                tooltip: format!("Assault {} settlements", helpers::possessive(owner)),
                focus_tile: Some(t),
            }
        })
    };

    ScenarioGuidance {
        step: 1,
        total_steps: 1,
        title: if won { format!("{} Complete!", state.id.title()) } else { state.id.title().into() },
        detail: if won { state.id.epilogue().into() } else { state.id.subtitle().into() },
        guide_line: if won { state.id.epilogue().into() } else { state.id.briefing().into() },
        guide_speaker: speaker,
        hint,
        objectives,
        completed: won,
    }
}

pub(super) fn observe_act4_5_events(state: &mut ScenarioState, events: &[Event]) -> Option<ScenarioBark> {
    let mut bark = None;
    for ev in events {
        match ev {
            Event::TideOfferingPaid { player, .. } if *player == HUMAN_SEAT => {
                state.mark_milestone("tide_offering");
                if state.id == ScenarioId::Episode10 {
                    bark = state.trigger_bark(
                        "ch10_offering",
                        ScenarioSpeaker::TorstenUndead,
                        "Clean trade—three bushels of drowned wheat straight into cold sea-mana!",
                    ).or(bark);
                }
            }
            Event::SoulTollHarvested { player, .. } if *player == HUMAN_SEAT => {
                if state.id == ScenarioId::Episode10 {
                    bark = state.trigger_bark(
                        "ch10_soul_toll",
                        ScenarioSpeaker::TorstenUndead,
                        "Feel that? Every kill feeds Soul Toll right back into our Mana reserves!",
                    ).or(bark);
                }
            }
            Event::BonePileRaised { player, .. } if *player == HUMAN_SEAT => {
                bark = state.trigger_bark(
                    "undead_fallen_bones",
                    ScenarioSpeaker::TorstenUndead,
                    "Waste not, want not—our Necromancer just raised those Fallen Bones into a fresh deckhand!",
                ).or(bark);
            }
            Event::TurnStarted { player, round } if *player == HUMAN_SEAT => {
                if state.id == ScenarioId::Episode12 && *round == 2 {
                    bark = state.trigger_bark(
                        "ch12_warden_speaks",
                        ScenarioSpeaker::AnchorWarden,
                        "Your bones strain against iron forged to bind an army. No unbound dead has ever snapped my three chains.",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode13 && *round == 2 {
                    bark = state.trigger_bark(
                        "ch13_halvar_mistake",
                        ScenarioSpeaker::Halvar,
                        "Stay back, bone-ships! You took the Commander and King's Cove—I won't let Cassian starve out my jetty too!",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode14 && *round == 2 {
                    bark = state.trigger_bark(
                        "ch14_dried_mist",
                        ScenarioSpeaker::MarenUndead,
                        "Feel that southern glare? Keep your Wraiths and Skeletons tight beside our Necromancers—stray two tiles out in this heat and the tether snaps!",
                    ).or(bark);
                }
                if state.id == ScenarioId::Episode15 && *round == 2 {
                    bark = state.trigger_bark(
                        "ch15_finale_clash",
                        ScenarioSpeaker::Cassian,
                        "First you shatter my Master Shrine, then you steal my own Undead army?! Sink them—living and dead alike!",
                    ).or(bark);
                }
            }
            Event::PlayerEliminated { player, .. } if *player != HUMAN_SEAT => {
                bark = match state.id {
                    ScenarioId::Episode10 => state.trigger_bark(
                        "ch10_skegg_falls",
                        ScenarioSpeaker::TorstenUndead,
                        "Skegg's yard is ours, and his crew answers to us! Now let's haul anchor and find Maren deeper in the reef.",
                    ),
                    ScenarioId::Episode11 => state.trigger_bark(
                        "ch11_maren_ready",
                        ScenarioSpeaker::MarenUndead,
                        "Cassian's Corsair is broken. Ahead lies the Whirlpool Gate—and the Anchor-Warden holding Cassian's three master chains.",
                    ),
                    ScenarioId::Episode12 => state.trigger_bark(
                        "ch12_chains_broken",
                        ScenarioSpeaker::AnchorWarden,
                        "Impossible… the master chains snap! The Lord-Governor's leash is broken—the entire legion answers to you now!",
                    ),
                    ScenarioId::Episode13 => state.trigger_bark(
                        "ch13_halvar_recognizes",
                        ScenarioSpeaker::Halvar,
                        "Wait—hold your blades! Is that a SKELETON waving Torsten's wet harbor ledger?! Commander?! Maren?! You survived—and these bone-ships answer to YOU?!",
                    ),
                    ScenarioId::Episode14 => state.trigger_bark(
                        "ch14_cassian_flees",
                        ScenarioSpeaker::Cassian,
                        "My Gilded Bastion… broken by my own summoned dead! Pull the Golden Armada back to King's Cove—Valen, hold the harbor!",
                    ),
                    ScenarioId::Episode15 => {
                        if *player == PlayerId(1) {
                            state.trigger_bark(
                                "ch15_halvar_down",
                                ScenarioSpeaker::Halvar,
                                "My flagship's taking water—hauling off to patch the hull! Finish Cassian for King's Cove, Commander!",
                            )
                        } else if *player == PlayerId(2) {
                            state.trigger_bark(
                                "ch15_cassian_down",
                                ScenarioSpeaker::Cassian,
                                "No—my flagship is going down! Hold the line, Golden Armada!",
                            )
                        } else {
                            state.trigger_bark(
                                "ch15_valen_down",
                                ScenarioSpeaker::Valen,
                                "My squadron is lost… Lord Cassian's dark pact has doomed us all!",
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
