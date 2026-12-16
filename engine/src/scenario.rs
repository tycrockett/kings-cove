//! Reusable scenario / campaign episode engine for guided solo play.
//!
//! Currently ships with [`ScenarioId::Episode1`] ("Saltwind Cove"), surfaced as the
//! standalone **Tutorial** map on the free tier while structured so additional
//! Story Mode episodes can plug directly into the same [`ScenarioState`] runner.

use serde::{Deserialize, Serialize};

use crate::{
    Action, Building, BuildingKind, EdgeId, Event, Game, ItemKind, Phase, PlayerColor, PlayerId, Resource, Rng,
    Road, Robber, RobberId, Season, Target, TeamId, TileBuildingKind, TileId, Unit, UnitId,
    UnitKind, VertexId, balance, board::Board,
};

/// Identifier for a playable solo scenario / campaign episode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioId {
    /// Episode 1 ("Saltwind Cove"): teaches the core loop of King's Cove.
    Episode1,
}

impl ScenarioId {
    /// Display label used in the client UI (intentionally omits "story"/"episode"
    /// framing until the full campaign launches).
    pub const fn ui_title(self) -> &'static str {
        match self {
            ScenarioId::Episode1 => "Tutorial",
        }
    }

    /// Geographic name of the island.
    pub const fn map_name(self) -> &'static str {
        match self {
            ScenarioId::Episode1 => "King's Cove",
        }
    }

    /// Display name of the scenario's rival.
    pub const fn rival_name(self) -> &'static str {
        match self {
            ScenarioId::Episode1 => "Halvar",
        }
    }
}

/// Speaker for in-world guide notes and reactive rival barks.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioSpeaker {
    /// Old Torsten, the dry, practical Norse harbor quartermaster.
    Torsten,
    /// Halvar, the boastful low-stakes cove raider camping on the east jetty.
    Halvar,
}

impl ScenarioSpeaker {
    pub const fn name(self) -> &'static str {
        match self {
            ScenarioSpeaker::Torsten => "Old Torsten",
            ScenarioSpeaker::Halvar => "Halvar",
        }
    }

    pub const fn role(self) -> &'static str {
        match self {
            ScenarioSpeaker::Torsten => "Harbor Quartermaster",
            ScenarioSpeaker::Halvar => "Cove Raider",
        }
    }
}

/// A short reactive line triggered by a live game event (each fires at most once).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioBark {
    pub id: &'static str,
    pub speaker: ScenarioSpeaker,
    pub line: &'static str,
}

/// Which board feature or HUD control a non-intrusive tutorial hint points at.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScenarioHintTarget {
    /// Highlight a hex tile on the board (with an optional floating tooltip).
    Tile(TileId),
    /// Highlight a tile edge on the board (for building a road).
    Edge(EdgeId),
    /// Highlight a tile corner on the board (for building or attacking a settlement).
    Vertex(VertexId),
    /// Highlight the End Turn button in the dock.
    EndTurn,
    /// Highlight the Trade button in the dock.
    Trade,
    /// Highlight the Spells button in the dock.
    Spells,
}

/// A non-intrusive visual hint (glowing ring + concise tooltip) for the active objective.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioHint {
    pub target: ScenarioHintTarget,
    pub tooltip: String,
    /// Optional tile to pan/focus on when the player taps the objective pill.
    pub focus_tile: Option<TileId>,
}

/// One trackable checklist item inside a scenario's live objective list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioObjective {
    pub id: String,
    pub title: String,
    pub done: bool,
}

/// Live guidance rendered by the client for the current scenario objective.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioGuidance {
    /// 1-based index of the current objective.
    pub step: usize,
    /// Total number of objectives in this scenario.
    pub total_steps: usize,
    /// Concise imperative title (e.g. `"Build an Armory"`).
    pub title: String,
    /// Short 1-line explanation of why or how.
    pub detail: String,
    /// Old Torsten's flavor note for this objective.
    pub guide_line: String,
    /// Non-intrusive board or HUD highlight + tooltip for the suggested next tap.
    pub hint: Option<ScenarioHint>,
    /// Full ordered checklist of objectives for this scenario with live completion status.
    pub objectives: Vec<ScenarioObjective>,
    /// True once all objectives have been completed (victory).
    pub completed: bool,
}

/// Named landmarks on Episode 1 ("Saltwind Cove") so objectives, hints, and rival
/// AI reference exact topology without magic indices.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoveLandmarks {
    pub mill_tile: TileId,
    pub rich_wood_tile: TileId,
    pub iron_tile: TileId,
    pub plains_armory_tile: TileId,
    pub south_food_tile: TileId,
    pub rich_stone_tile: TileId,
    pub bridge_bandit_tile: TileId,
    pub chest_tile: TileId,
    pub east_guard_tile: TileId,
    pub player_town: VertexId,
    pub expand_road: EdgeId,
    pub expand_outpost: VertexId,
    pub halvar_watch: VertexId,
    pub halvar_camp: VertexId,
}

/// Persistent runtime progress for an active solo scenario.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioState {
    pub id: ScenarioId,
    pub landmarks: CoveLandmarks,
    /// True once the player has repaired their starting damaged Outpost.
    pub repaired_outpost: bool,
    /// True once the player has ended at least one turn and received a turn-start harvest.
    pub saw_harvest_turn: bool,
    /// True once the player has completed a Bank or Market trade.
    pub completed_trade: bool,
    /// True once the player has defeated at least one bandit.
    pub cleared_bandit: bool,
    /// True once the isthmus Mana Crystal chest has been spawned for the mid-game push.
    pub isthmus_chest_spawned: bool,
    /// True once the player has collected the isthmus Mana Crystal chest.
    pub found_chest: bool,
    /// True once the player has cast any global spell.
    pub cast_spell: bool,
    /// IDs of reactive character barks already delivered so each fires once.
    pub seen_barks: Vec<String>,
    /// Most recent reactive bark (cleared or replaced as new beats fire).
    pub latest_bark: Option<(ScenarioSpeaker, String)>,
}

/// Player seat indices inside solo scenarios.
pub const HUMAN_SEAT: PlayerId = PlayerId(0);
pub const RIVAL_SEAT: PlayerId = PlayerId(1);

impl ScenarioState {
    /// Builds a fresh playable [`Game`] and matching [`ScenarioState`] for `id`.
    pub fn start(id: ScenarioId, player_name: &str) -> (Game, ScenarioState) {
        match id {
            ScenarioId::Episode1 => build_episode_1(player_name),
        }
    }

    /// Observes freshly emitted engine `events` after any action (player or rival)
    /// to update milestone flags and return any newly triggered character bark.
    pub fn observe_events(&mut self, events: &[Event]) -> Option<ScenarioBark> {
        let mut new_bark: Option<ScenarioBark> = None;
        for ev in events {
            match ev {
                Event::Repaired { player, .. } if *player == HUMAN_SEAT => {
                    self.repaired_outpost = true;
                    if let Some(b) = self.trigger_bark(
                        "torsten_repair",
                        ScenarioSpeaker::Torsten,
                        "Good as new—Villagers can repair damaged buildings and roads for free.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::Built { player, kind: BuildingKind::Outpost, .. } if *player == HUMAN_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_outpost",
                        ScenarioSpeaker::Torsten,
                        "Outposts harvest every tile they touch.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::Upgraded { player, to: BuildingKind::Town, .. } if *player == HUMAN_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_town",
                        ScenarioSpeaker::Torsten,
                        "Towns double your harvest and let you build on adjacent tiles.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::TurnStarted { player, round } if *player == HUMAN_SEAT && *round >= 2 => {
                    self.saw_harvest_turn = true;
                    if *round == 2
                        && let Some(b) = self.trigger_bark(
                            "torsten_harvest",
                            ScenarioSpeaker::Torsten,
                            "Your settlements harvest their adjacent tiles automatically every turn.",
                        )
                    {
                        new_bark = Some(b);
                    }
                }
                Event::BankTraded { player, .. } if *player == HUMAN_SEAT => {
                    self.completed_trade = true;
                }
                Event::TileBuildingBuilt { player, kind: TileBuildingKind::Armory, .. } if *player == HUMAN_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "halvar_armory",
                        ScenarioSpeaker::Halvar,
                        "Forging steel? Bit dramatic for a mooring dispute!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::RobberKilled { by, .. } if *by == HUMAN_SEAT => {
                    self.cleared_bandit = true;
                    if let Some(b) = self.trigger_bark(
                        "halvar_bandit",
                        ScenarioSpeaker::Halvar,
                        "Oi! That was my best bridge guard!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::ItemFound { player, .. } if *player == HUMAN_SEAT => {
                    self.found_chest = true;
                }
                Event::SpellCast { player, .. } if *player == HUMAN_SEAT => {
                    self.cast_spell = true;
                }
                Event::UnitPromoted { player, level, .. } if *player == HUMAN_SEAT && *level >= 2 => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_veteran",
                        ScenarioSpeaker::Torsten,
                        "A veteran star! That blade hits harder now—and heals on every clean kill.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::FinalStandActivated { owner, .. } if *owner == RIVAL_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "halvar_final_stand",
                        ScenarioSpeaker::Halvar,
                        "I'm nailing the shutters! You're not coming in!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::PlayerEliminated { player, .. } if *player == RIVAL_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "halvar_defeated",
                        ScenarioSpeaker::Halvar,
                        "Keep your soggy rocks! See you at the next fjord!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                _ => {}
            }
        }
        if let Some(ref bark) = new_bark {
            self.latest_bark = Some((bark.speaker, bark.line.to_owned()));
        }
        new_bark
    }

    fn trigger_bark(&mut self, id: &'static str, speaker: ScenarioSpeaker, line: &'static str) -> Option<ScenarioBark> {
        if self.seen_barks.iter().any(|seen| seen == id) {
            return None;
        }
        self.seen_barks.push(id.to_owned());
        Some(ScenarioBark { id, speaker, line })
    }

    /// Computes the current active semi-guided objective and context-aware hint
    /// from the live [`Game`] state. Already-completed steps automatically skip
    /// ahead so freeplay never gets stuck.
    pub fn guidance(&self, game: &Game) -> ScenarioGuidance {
        match self.id {
            ScenarioId::Episode1 => episode_1_guidance(self, game),
        }
    }

    /// Spawns the isthmus Mana Crystal chest with a real expiry countdown once the
    /// player reaches Round 3 or clears the bridge bandit (so no chest ever shows `999`).
    pub fn sync_scripted_items(&mut self, game: &mut Game) {
        if self.id != ScenarioId::Episode1 || self.isthmus_chest_spawned {
            return;
        }
        if game.round >= 3 || self.cleared_bandit {
            let expiry = game.round + 4;
            game.spawn_scripted_item(self.landmarks.chest_tile, ItemKind::ManaCrystal, expiry);
            self.isthmus_chest_spawned = true;
        }
    }

    /// Plays Halvar's gentle, low-stakes tutorial turn so the player gets a fun
    /// taste of real combat (including Kill-Healing and Final Stand) without
    /// ever getting rushed or soft-locked while learning.
    pub fn take_rival_turn(&self, game: &mut Game, rng: &mut Rng) {
        if !matches!(game.phase, Phase::Playing) || game.current != RIVAL_SEAT {
            return;
        }
        match self.id {
            ScenarioId::Episode1 => halvar_turn(self, game, rng),
        }
    }
}

/// Constructs Episode 1 ("Saltwind Cove"): a 13-tile Norse harbor split by a
/// narrow two-tile isthmus, tuned so every tutorial objective flows cleanly
/// under genuine, unmodified King's Cove rules.
fn build_episode_1(player_name: &str) -> (Game, ScenarioState) {
    let clean_name = if player_name.trim().is_empty() { "Commander".to_owned() } else { player_name.trim().to_owned() };

    // 13-tile crescent cove:
    //   Row r=-1 (north shore):  T0(-2,-1) LumberMill | T1(-1,-1) Rich Wood | T8(0,-1) Stone | [Bay] | T10(2,-1) Wood | T11(3,-1) Iron
    //   Row r= 0 (cove bridge):  T2(-2, 0) Iron | T3(-1, 0) Plains | T6(0, 0) Food(Bandit) | T7(1, 0) Wood(Chest) | T9(2, 0) Plains(Archer)
    //   Row r=+1 (south shore):  T4(-2, 1) Rich Stone | T5(-1, 1) Food | [Open Sea] | T12(2, 1) Food
    let coords: Vec<(i32, i32)> = vec![
        (-2, -1), // T0: Lumber Mill (barren neutral structure, +1 Wood/turn)
        (-1, -1), // T1: Rich Wood (2× for Town = +4 Wood/turn)
        (-2, 0),  // T2: Iron (+2 Iron/turn from Town -> reliably funds Armory upkeep)
        (-1, 0),  // T3: Open Plains (inside Town influence -> Armory spot)
        (-2, 1),  // T4: Rich Stone (target for expansion Outpost)
        (-1, 1),  // T5: Farmland (Food, target for expansion Outpost -> funds Armory upkeep)
        (0, 0),   // T6: Isthmus Farmland (Bandit bridge guard starts here)
        (1, 0),   // T7: Isthmus Forest (Hidden Chest: Mana Crystal)
        (0, -1),  // T8: North Cape Quarry (Stone)
        (2, 0),   // T9: East Jetty Plains (Halvar's Archer guard)
        (2, -1),  // T10: East Jetty Forest
        (3, -1),  // T11: East Jetty Iron
        (2, 1),   // T12: East Jetty Farmland
    ];

    let mut board = Board::from_coords(coords);

    let set_tile = |b: &mut Board, idx: usize, resource: Resource, rich: bool, barren: bool, plains: bool| {
        let t = &mut b.tiles[idx];
        t.resource = resource;
        t.rich = rich;
        t.barren = barren;
        t.plains = plains;
    };

    set_tile(&mut board, 0, Resource::Stone, false, false, false); // T0: Stone Quarry (no neutral structure)
    set_tile(&mut board, 1, Resource::Wood, true, false, false); // T1: Rich Wood (2×)
    set_tile(&mut board, 2, Resource::Iron, false, false, false); // T2: Iron (Expiring starter chest spawns here)
    set_tile(&mut board, 3, Resource::Stone, false, false, false); // T3: Stone (proves Armories build on resource tiles too!)
    set_tile(&mut board, 4, Resource::Food, true, false, false); // T4: Rich Food (2× wheat target for south Outpost!)
    set_tile(&mut board, 5, Resource::Stone, true, false, false); // T5: Rich Stone (2×)
    set_tile(&mut board, 6, Resource::Food, false, false, false); // T6: Food (Bandit marches onto this wheat by Round 3)
    set_tile(&mut board, 7, Resource::Wood, false, false, false); // T7: Wood (Smuggler's chest spawns Round 3)
    set_tile(&mut board, 8, Resource::Stone, false, false, false); // T8: Stone
    set_tile(&mut board, 9, Resource::Wood, false, false, true); // T9: Open Plains (Halvar guard overlook)
    set_tile(&mut board, 10, Resource::Wood, false, false, false); // T10: Wood (Bandit starts here -> T7 -> T6)
    set_tile(&mut board, 11, Resource::Iron, false, false, false); // T11: Iron
    set_tile(&mut board, 12, Resource::Food, false, false, false); // T12: Food (Halvar Archer starts here -> T9)

    let names = vec![clean_name, ScenarioId::Episode1.rival_name().to_owned()];
    let teams = [TeamId::from_index(0), TeamId::from_index(1)];
    let colors = [PlayerColor::Blue, PlayerColor::Red];
    let mut game = Game::with_board_teams_and_colors(&names, &teams, &colors, board);

    // Calm, locked Summer weather: exact base construction costs, brisk +1 MP across the cove,
    // and manageable 1 Food + 2 Iron Armory upkeep with zero surprise Winter or storm events.
    game.lock_season(Season::Summer);
    game.phase = Phase::Playing;
    game.current = HUMAN_SEAT;
    game.round = 1;
    // Keep random bandits and random items from spawning mid-tutorial;
    // our bridge guard and isthmus smuggler's chest are hand-placed.
    game.robbers_quiet_until = 999;
    game.fixed_items = true;

    // Resolve exact landmark vertices and edges by lattice coordinates.
    let vertex_at = |g: &Game, x: i32, y: i32| -> VertexId {
        g.board
            .vertices
            .iter()
            .find(|v| v.x == x && v.y == y)
            .map(|v| v.id)
            .unwrap_or_else(|| panic!("missing tutorial vertex ({x}, {y})"))
    };
    let edge_between = |g: &Game, a: VertexId, b: VertexId| -> EdgeId {
        g.board
            .edges
            .iter()
            .find(|e| (e.vertices[0] == a && e.vertices[1] == b) || (e.vertices[0] == b && e.vertices[1] == a))
            .map(|e| e.id)
            .unwrap_or_else(|| panic!("missing tutorial edge between {a:?} and {b:?}"))
    };

    let player_town = vertex_at(&game, -3, -1); // Shared by T1 (Rich Wood), T2 (Iron), T3 (Plains)
    let expand_outpost = vertex_at(&game, -3, 1); // Shared by T2 (Iron), T3 (Plains), T4 (Food)
    let expand_road = edge_between(&game, player_town, expand_outpost);

    let halvar_watch = vertex_at(&game, 3, -1); // Shared by T7 (Wood), T9 (Plains), T10 (Wood)
    let halvar_camp = vertex_at(&game, 5, 1); // Shared by T9 (Plains), T12 (Food)
    let halvar_road_mid = vertex_at(&game, 4, -2);
    let halvar_road_1 = edge_between(&game, halvar_watch, halvar_road_mid);
    let halvar_road_2 = edge_between(&game, halvar_road_mid, vertex_at(&game, 5, -1));
    let halvar_road_3 = edge_between(&game, vertex_at(&game, 5, -1), halvar_camp);

    // Player starts with 1 damaged Outpost (2/3 HP — Halvar just raided!) and 0 roads,
    // so the very first action teaches Villager repair before expanding onto the 2× wheat.
    let mut start_outpost = Building::new(HUMAN_SEAT, BuildingKind::Outpost);
    start_outpost.hp = balance::OUTPOST_HP.saturating_sub(1);
    game.buildings[player_town.index()] = Some(start_outpost);

    // Halvar's watch outpost starts weathered (2 HP) so one Knight strike shatters it and triggers Final Stand!
    let mut watch = Building::new(RIVAL_SEAT, BuildingKind::Outpost);
    watch.hp = 2;
    game.buildings[halvar_watch.index()] = Some(watch);
    game.buildings[halvar_camp.index()] = Some(Building::new(RIVAL_SEAT, BuildingKind::Outpost));
    game.roads[halvar_road_1.index()] = Some(Road { owner: RIVAL_SEAT, hp: balance::ROAD_HP });
    game.roads[halvar_road_2.index()] = Some(Road { owner: RIVAL_SEAT, hp: balance::ROAD_HP });
    game.roads[halvar_road_3.index()] = Some(Road { owner: RIVAL_SEAT, hp: balance::ROAD_HP });

    // Player's starting Villager on T1 (adjacent to the expiring starter chest on T2).
    let villager_id = UnitId(game.next_piece_id);
    game.next_piece_id += 1;
    let mut villager = Unit::new(villager_id, HUMAN_SEAT, UnitKind::Villager, TileId(1));
    villager.recruit_origin = Some(crate::RecruitOrigin::Settlement(player_town));
    villager.ap = game.unit_max_ap(UnitKind::Villager);
    villager.action_ready = true;
    game.units.push(villager);

    // Halvar's lone guard Archer starts on T12 and patrols onto T9 on Turn 1 so the
    // player visibly sees Halvar move units on his turn (2 HP -> 1-shot by a Knight!).
    let guard_id = UnitId(game.next_piece_id);
    game.next_piece_id += 1;
    let guard = Unit::new(guard_id, RIVAL_SEAT, UnitKind::Archer, TileId(12));
    game.units.push(guard);

    // Halvar's harbor Villager patrols his east jetty (T11 <-> T10 <-> T12) so his camp feels alive.
    let halvar_villager_id = UnitId(game.next_piece_id);
    game.next_piece_id += 1;
    let halvar_villager = Unit::new(halvar_villager_id, RIVAL_SEAT, UnitKind::Villager, TileId(11));
    game.units.push(halvar_villager);

    // Roaming Bandit starts two tiles east (T10) and steps 1 tile west per round:
    //   End of Round 1: T10 -> T7
    //   End of Round 2: T7 -> T6 (arrives right on the wheat bridge as your Knight spawns!)
    // Teaches organically that bandits move each round, then holds the bridge until cleared.
    let robber_id = RobberId(game.next_piece_id);
    game.next_piece_id += 1;
    game.robbers.push(Robber {
        id: robber_id,
        tile: TileId(10),
        hp: balance::ROBBER_HP,
        frozen_through_round: 999,
    });
    game.scripted_robber_path = vec![TileId(7), TileId(6)];

    // Starting reserves tuned for a crisp core-economy tutorial cadence:
    //   Turn 1: 8W, 8S, 5F, 2I -> Repair Outpost (free) + Build Road (2W,2S) + Outpost by 2× wheat (3W,2S,2F)
    //           -> 3W, 4S, 3F, 2I -> End Turn
    //   Turn 2 harvest (2 Outposts: +1W, +2S, +1F, +2I, +1M): 4W, 6S, 4F, 4I, 1M
    //   Turn 2: Upgrade Outpost -> Town (2W,3S,3F,2I) -> 2W, 3S, 1F, 2I
    //           + Build Armory on T3 Stone (2W,3S,2I) immediately! -> 0W, 0S, 1F, 0I -> End Turn
    //   Turn 3 harvest (Town activates 2× Rich bonus! +4W/+1W, +3S, +1F/+4F, +3I, +1M minus Armory upkeep 1F,2I):
    //           4W, 3S, 1F, 1I, 2M (or 1W, 3S, 4F, 1I, 2M if south Outpost upgraded)
    //           -> Clear Bandit + Bank Trade + Open Hidden Chest on T7 (+3M) & Cast Spell!
    game.players[HUMAN_SEAT.index()].resources = balance::res_mana(8, 8, 5, 2, 0);
    // Give Halvar enough Wood & Stone so he visibly lays a coastal road on Turn 1.
    game.players[RIVAL_SEAT.index()].resources = balance::res(3, 3, 2, 1);

    let landmarks = CoveLandmarks {
        mill_tile: TileId(0),
        rich_wood_tile: TileId(1),
        iron_tile: TileId(2),
        plains_armory_tile: TileId(3),
        south_food_tile: TileId(4),
        rich_stone_tile: TileId(5),
        bridge_bandit_tile: TileId(6),
        chest_tile: TileId(7),
        east_guard_tile: TileId(9),
        player_town,
        expand_road,
        expand_outpost,
        halvar_watch,
        halvar_camp,
    };

    let state = ScenarioState {
        id: ScenarioId::Episode1,
        landmarks,
        repaired_outpost: false,
        saw_harvest_turn: false,
        completed_trade: false,
        cleared_bandit: false,
        isthmus_chest_spawned: false,
        found_chest: false,
        cast_spell: false,
        seen_barks: Vec::new(),
        latest_bark: None,
    };

    (game, state)
}

fn hex_distance(g: &Game, a: TileId, b: TileId) -> i32 {
    let ta = &g.board.tiles[a.index()];
    let tb = &g.board.tiles[b.index()];
    let dq = ta.q - tb.q;
    let dr = ta.r - tb.r;
    (dq.abs() + dr.abs() + (dq + dr).abs()) / 2
}

/// Picks the player's best acting unit to center the camera on when an objective
/// asks the player to move or attack with a unit toward `target`.
fn focus_acting_unit(g: &Game, target: TileId, prefer_military: bool) -> Option<TileId> {
    g.units
        .iter()
        .filter(|u| u.owner == HUMAN_SEAT)
        .min_by_key(|u| {
            let role_rank = match (prefer_military, u.kind.is_military()) {
                (true, true) | (false, false) => 0u8,
                _ => 1,
            };
            let is_ready = if prefer_military { u.action_ready } else { u.ready() };
            let ready_rank = if is_ready { 0u8 } else { 2 };
            (role_rank + ready_rank, hex_distance(g, u.tile, target))
        })
        .map(|u| u.tile)
}

/// Picks the player's closest ready unit (any kind) to center on when any unit
/// can step onto `target` (such as grabbing a chest).
fn focus_closest_unit(g: &Game, target: TileId) -> Option<TileId> {
    g.units
        .iter()
        .filter(|u| u.owner == HUMAN_SEAT)
        .min_by_key(|u| (if u.ready() { 0u8 } else { 1 }, hex_distance(g, u.tile, target)))
        .map(|u| u.tile)
}

fn episode_1_guidance(state: &ScenarioState, game: &Game) -> ScenarioGuidance {
    const TOTAL_STEPS: usize = 10;
    let lm = state.landmarks;

    let won = matches!(game.phase, Phase::Finished { winner, .. } if winner == HUMAN_SEAT);
    let me = &game.players[HUMAN_SEAT.index()];
    let outpost_repaired = state.repaired_outpost
        || game
            .building(lm.player_town)
            .is_none_or(|b| b.owner != HUMAN_SEAT || b.hp >= game.building_max_hp(lm.player_town));
    let player_outposts = game.buildings.iter().flatten().filter(|b| b.owner == HUMAN_SEAT).count();
    let player_roads = game.roads.iter().flatten().filter(|r| r.owner == HUMAN_SEAT).count();
    let has_expanded = player_outposts >= 2;
    let has_road = has_expanded || player_roads >= 1 || game.road(lm.expand_road).is_some_and(|r| r.owner == HUMAN_SEAT);
    let has_town = game
        .buildings
        .iter()
        .flatten()
        .any(|b| b.owner == HUMAN_SEAT && matches!(b.kind, BuildingKind::Town | BuildingKind::City));
    let has_armory = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && matches!(tb.kind, TileBuildingKind::Armory | TileBuildingKind::ArcheryRange));

    let has_combat_unit = game.units.iter().any(|u| u.owner == HUMAN_SEAT && u.kind.is_military());
    let has_attack_ready_fighter =
        game.units.iter().any(|u| u.owner == HUMAN_SEAT && u.kind.is_military() && u.action_ready);
    let rival_guard = game.units.iter().find(|u| u.owner == RIVAL_SEAT && u.kind.is_military());
    let archer_defeated = rival_guard.is_none();
    let bandit_obj_title = if !state.cleared_bandit && !has_combat_unit {
        "End Turn to Train a Knight"
    } else {
        "Clear the Bridge Bandit"
    };
    let archer_obj_title = if !archer_defeated && state.cast_spell && !has_attack_ready_fighter {
        "End Turn to Ready Knights"
    } else {
        "Defeat Halvar's Archer"
    };
    let conquer_obj_title = if !won && archer_defeated && state.cast_spell && !has_attack_ready_fighter {
        "End Turn to Ready Knights"
    } else {
        "Take Halvar's Outposts"
    };

    let objectives = vec![
        ScenarioObjective { id: "repair".into(), title: "Repair the Outpost".into(), done: outpost_repaired },
        ScenarioObjective { id: "expand".into(), title: "Build a Road & Outpost".into(), done: has_expanded },
        ScenarioObjective { id: "harvest".into(), title: "End Turn to Harvest".into(), done: state.saw_harvest_turn },
        ScenarioObjective { id: "town".into(), title: "Upgrade to a Town".into(), done: has_town },
        ScenarioObjective { id: "armory".into(), title: "Build an Armory".into(), done: has_armory },
        ScenarioObjective { id: "bandit".into(), title: bandit_obj_title.into(), done: state.cleared_bandit },
        ScenarioObjective { id: "trade".into(), title: "Trade at the Dock".into(), done: state.completed_trade },
        ScenarioObjective { id: "spell".into(), title: "Open the Chest & Cast a Spell".into(), done: state.cast_spell },
        ScenarioObjective { id: "archer".into(), title: archer_obj_title.into(), done: archer_defeated },
        ScenarioObjective { id: "conquer".into(), title: conquer_obj_title.into(), done: won },
    ];

    if won {
        return ScenarioGuidance {
            step: TOTAL_STEPS,
            total_steps: TOTAL_STEPS,
            title: "King's Cove Secured!".to_owned(),
            detail: "Every rival outpost has fallen—the cove is yours.".to_owned(),
            guide_line: "Clean work, commander. Ledger's balanced, piers are ours, and Halvar's rowing for his life."
                .to_owned(),
            hint: None,
            objectives,
            completed: true,
        };
    }

    // Objective 1 (Turn 1, Action 1): Repair the damaged starting Outpost with your Villager!
    if !outpost_repaired {
        let villager_can_repair = game.units.iter().any(|u| {
            u.owner == HUMAN_SEAT
                && u.kind.can_repair()
                && game.can_repair(HUMAN_SEAT, u.id, crate::RepairTarget::Building(lm.player_town)).is_ok()
        });
        let hint = if villager_can_repair {
            ScenarioHint {
                target: ScenarioHintTarget::Vertex(lm.player_town),
                tooltip: "Tap your Villager, then tap this Outpost to repair it".to_owned(),
                focus_tile: focus_acting_unit(game, lm.rich_wood_tile, false).or(Some(lm.rich_wood_tile)),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to refresh your Villager's repair action".to_owned(),
                focus_tile: Some(lm.rich_wood_tile),
            }
        };
        return ScenarioGuidance {
            step: 1,
            total_steps: TOTAL_STEPS,
            title: "Repair the Outpost".to_owned(),
            detail: "Select your Villager and tap the damaged Outpost to repair it.".to_owned(),
            guide_line: "Halvar attacked! Use your Villager to repair the Outpost.".to_owned(),
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 2 (Turn 1, Action 2-3): Build a Road south & Raise an Outpost.
    if !has_expanded {
        let hint = if !has_road {
            if game.can_build_road(HUMAN_SEAT, lm.expand_road).is_ok() {
                ScenarioHint {
                    target: ScenarioHintTarget::Edge(lm.expand_road),
                    tooltip: "Tap this glowing edge to build a Road".to_owned(),
                    focus_tile: Some(lm.plains_armory_tile),
                }
            } else {
                ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: "End your turn to harvest Wood & Stone for a Road".to_owned(),
                    focus_tile: None,
                }
            }
        } else if game.can_build_outpost(HUMAN_SEAT, lm.expand_outpost).is_ok() {
            ScenarioHint {
                target: ScenarioHintTarget::Vertex(lm.expand_outpost),
                tooltip: "Tap this glowing corner to build an Outpost".to_owned(),
                focus_tile: Some(lm.plains_armory_tile),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to harvest resources for an Outpost".to_owned(),
                focus_tile: None,
            }
        };
        let (title, detail, guide_line) = if !has_road {
            (
                "Lay a Road South".to_owned(),
                "Build a road south toward the wheat.".to_owned(),
                "Let's get some food to build an army—lay a road south.".to_owned(),
            )
        } else {
            (
                "Raise an Outpost".to_owned(),
                "Build an Outpost by the wheat.".to_owned(),
                "Now raise an Outpost to gather that wheat.".to_owned(),
            )
        };
        return ScenarioGuidance {
            step: 2,
            total_steps: TOTAL_STEPS,
            title,
            detail,
            guide_line,
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 3 (Turn 1 End): End Turn to Harvest.
    if !state.saw_harvest_turn {
        return ScenarioGuidance {
            step: 3,
            total_steps: TOTAL_STEPS,
            title: "End Turn to Harvest".to_owned(),
            detail: "Settlements harvest adjacent tiles automatically every turn.".to_owned(),
            guide_line: "End your turn to haul in your harvest.".to_owned(),
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "Tap End Turn to collect your harvest".to_owned(),
                focus_tile: None,
            }),
            objectives,
            completed: false,
        };
    }

    // Objective 3 (Turn 2, Action 1): Upgrade Outpost to Town.
    if !has_town {
        let upgrade_vertex = [lm.player_town, lm.expand_outpost]
            .into_iter()
            .find(|&v| game.can_upgrade(HUMAN_SEAT, v, BuildingKind::Town).is_ok())
            .or_else(|| {
                game.board
                    .vertices
                    .iter()
                    .find(|v| game.can_upgrade(HUMAN_SEAT, v.id, BuildingKind::Town).is_ok())
                    .map(|v| v.id)
            });
        let hint = if let Some(v) = upgrade_vertex {
            ScenarioHint {
                target: ScenarioHintTarget::Vertex(v),
                tooltip: "Tap this Outpost to upgrade it to a Town".to_owned(),
                focus_tile: Some(lm.plains_armory_tile),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to harvest resources for a Town upgrade".to_owned(),
                focus_tile: Some(lm.plains_armory_tile),
            }
        };
        return ScenarioGuidance {
            step: 4,
            total_steps: TOTAL_STEPS,
            title: "Upgrade to a Town".to_owned(),
            detail: "Upgrade an Outpost into a Town.".to_owned(),
            guide_line: "We need more output—upgrade an Outpost to a Town.".to_owned(),
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 5 (Turn 2, Action 2): Immediately Build an Armory on an adjacent tile!
    if !has_armory {
        let armory_tile = if game
            .can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Armory, lm.plains_armory_tile)
            .is_ok()
        {
            Some(lm.plains_armory_tile)
        } else {
            game.board
                .tile_ids()
                .find(|&t| game.can_build_tile_building(HUMAN_SEAT, TileBuildingKind::Armory, t).is_ok())
        };
        let armory_cost = game.tile_building_cost(TileBuildingKind::Armory);
        let can_afford = me.resources.covers(&armory_cost);
        let hint = if let Some(tile) = armory_tile {
            ScenarioHint {
                target: ScenarioHintTarget::Tile(tile),
                tooltip: "Tap this tile to build an Armory".to_owned(),
                focus_tile: Some(tile),
            }
        } else if !can_afford {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to harvest resources for an Armory".to_owned(),
                focus_tile: Some(lm.plains_armory_tile),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::Tile(lm.plains_armory_tile),
                tooltip: "Tap an empty tile near your Town to build an Armory".to_owned(),
                focus_tile: Some(lm.plains_armory_tile),
            }
        };
        return ScenarioGuidance {
            step: 5,
            total_steps: TOTAL_STEPS,
            title: "Build an Armory".to_owned(),
            detail: "Build an Armory on any tile inside your Town's influence.".to_owned(),
            guide_line: "Now we need defense—build an Armory on a tile next to your Town.".to_owned(),
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 6 (Turn 2 end -> Turn 3, Action 1): Train first Knight -> Clear Bridge Bandit.
    let active_robber_tile = game.robbers.first().map(|r| r.tile);
    if !state.cleared_bandit && let Some(bandit_tile) = active_robber_tile {
        if !has_combat_unit {
            return ScenarioGuidance {
                step: 6,
                total_steps: TOTAL_STEPS,
                title: "End Turn to Train a Knight".to_owned(),
                detail: "End your turn so your Armory spawns a Knight.".to_owned(),
                guide_line: "Armories auto-train Knights each round. End your turn to forge your first.".to_owned(),
                hint: Some(ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: "End your turn to train your first Knight".to_owned(),
                    focus_tile: Some(lm.plains_armory_tile),
                }),
                objectives,
                completed: false,
            };
        }
        let ready_fighter = game.units.iter().any(|u| u.owner == HUMAN_SEAT && u.kind.is_military() && u.ready());
        let hint = if ready_fighter {
            ScenarioHint {
                target: ScenarioHintTarget::Tile(bandit_tile),
                tooltip: "Tap your Knight, move adjacent, and attack the Bandit".to_owned(),
                focus_tile: focus_acting_unit(game, bandit_tile, true).or(Some(bandit_tile)),
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to refresh your Knight's movement".to_owned(),
                focus_tile: None,
            }
        };
        return ScenarioGuidance {
            step: 6,
            total_steps: TOTAL_STEPS,
            title: "Clear the Bridge Bandit".to_owned(),
            detail: "Move your Knight adjacent and defeat the Bandit.".to_owned(),
            guide_line: "A bandit wandered onto the wheat! Send your Knight to clear the crossing.".to_owned(),
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 7 (Turn 3, Action 2): Trade surplus at Bank.
    let has_market = game
        .tile_buildings
        .iter()
        .flatten()
        .any(|tb| tb.owner == HUMAN_SEAT && tb.kind == TileBuildingKind::Market);
    if !state.completed_trade && !state.cast_spell {
        let bank_pair = Resource::TRADEABLE
            .into_iter()
            .filter(|&give| {
                Resource::TRADEABLE
                    .into_iter()
                    .any(|get| get != give && game.can_trade_with_bank(HUMAN_SEAT, give, get).is_ok())
            })
            .max_by_key(|&r| me.resources.get(r))
            .and_then(|give| {
                let need = Resource::TRADEABLE
                    .into_iter()
                    .filter(|&get| get != give && game.can_trade_with_bank(HUMAN_SEAT, give, get).is_ok())
                    .min_by_key(|&r| (me.resources.get(r), r != Resource::Iron))?;
                Some((give, need))
            });
        let can_trade_now = bank_pair.is_some()
            || (has_market
                && Resource::TRADEABLE.into_iter().any(|r| {
                    game.market_tile_for(HUMAN_SEAT, r).is_some_and(|tile| {
                        Resource::TRADEABLE
                            .into_iter()
                            .any(|get| get != r && game.can_trade_at_market(HUMAN_SEAT, tile, get).is_ok())
                    })
                }));
        let (hint, detail, guide_line) = if let Some((give, need)) = bank_pair {
            let (gn, nn) = (give.name(), need.name());
            (
                ScenarioHint {
                    target: ScenarioHintTarget::Trade,
                    tooltip: format!("Tap Trade to swap 4 {gn} for 1 {nn} at the Bank"),
                    focus_tile: None,
                },
                format!("Trade 4 {gn} for 1 {nn} at the Bank."),
                format!("We're low on {nn} for upkeep—trade 4 {gn} for 1 {nn} at the Bank."),
            )
        } else if can_trade_now {
            (
                ScenarioHint {
                    target: ScenarioHintTarget::Trade,
                    tooltip: "Tap Trade to swap surplus resources at the Market".to_owned(),
                    focus_tile: None,
                },
                "Swap surplus resources at your Market for 1 you need.".to_owned(),
                "We're low on Iron for upkeep—open Trade to barter at the Market.".to_owned(),
            )
        } else {
            (
                ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: "End your turn to gather enough resources for a Bank trade".to_owned(),
                    focus_tile: None,
                },
                "Gather 4 of a resource to trade at the Bank.".to_owned(),
                "We need more Iron—end your turn so we have enough to trade at the Bank.".to_owned(),
            )
        };
        return ScenarioGuidance {
            step: 7,
            total_steps: TOTAL_STEPS,
            title: "Trade at the Dock".to_owned(),
            detail,
            guide_line,
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 8 (Turn 3, Actions 2-3): Open Hidden Chest -> Cast a Global Spell.
    let chest_still_there = game.item_at(lm.chest_tile).is_some();
    let can_cast_global_now = game.global_spell_options(HUMAN_SEAT).iter().any(|o| o.available);
    if !state.cast_spell {
        let waiting_for_chest = chest_still_there && (!can_cast_global_now || !state.found_chest);
        let hint = if waiting_for_chest {
            ScenarioHint {
                target: ScenarioHintTarget::Tile(lm.chest_tile),
                tooltip: "Move a unit onto this hidden chest".to_owned(),
                focus_tile: focus_closest_unit(game, lm.chest_tile).or(Some(lm.chest_tile)),
            }
        } else if can_cast_global_now {
            ScenarioHint {
                target: ScenarioHintTarget::Spells,
                tooltip: "Tap Spells to cast Luck or Windfall".to_owned(),
                focus_tile: None,
            }
        } else {
            ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to gather Mana (+1/turn)".to_owned(),
                focus_tile: None,
            }
        };
        let (title, detail, guide_line) = if waiting_for_chest {
            (
                "Open the Hidden Chest".to_owned(),
                "Move a unit onto the chest on the rocks.".to_owned(),
                "A smuggler's chest washed up on the rocks—send a unit to see what's inside.".to_owned(),
            )
        } else if can_cast_global_now {
            (
                "Cast a Global Spell".to_owned(),
                "Open Spells and cast Luck or Windfall.".to_owned(),
                "A Mana Crystal! Spend that Mana in Spells to boost your harvest.".to_owned(),
            )
        } else {
            (
                "Cast a Global Spell".to_owned(),
                "Gather enough Mana to cast a spell.".to_owned(),
                "Almost enough Mana for a spell—end your turn to gather more.".to_owned(),
            )
        };
        return ScenarioGuidance {
            step: 8,
            total_steps: TOTAL_STEPS,
            title,
            detail,
            guide_line,
            hint: Some(hint),
            objectives,
            completed: false,
        };
    }

    // Objective 9: Wait for Knight's attack action to refresh after fighting,
    // then defeat Halvar's Archer guarding the east jetty BEFORE taking his Outposts!
    if let Some(guard) = rival_guard {
        if !has_attack_ready_fighter {
            return ScenarioGuidance {
                step: 9,
                total_steps: TOTAL_STEPS,
                title: "End Turn to Ready Knights".to_owned(),
                detail: "Units attack once per turn—end your turn to refresh them.".to_owned(),
                guide_line: "Units can only attack once per turn. End your turn to ready your Knights.".to_owned(),
                hint: Some(ScenarioHint {
                    target: ScenarioHintTarget::EndTurn,
                    tooltip: "End your turn to ready your Knights".to_owned(),
                    focus_tile: None,
                }),
                objectives,
                completed: false,
            };
        }
        let wounded_knight = game
            .units
            .iter()
            .any(|u| u.owner == HUMAN_SEAT && u.kind.is_military() && u.hp < u.max_hp());
        let guide_line = if wounded_knight {
            "Halvar's Archer wounded your Knight! Strike back and take the Archer out.".to_owned()
        } else {
            "Halvar's Archer is blocking the east jetty—send your Knight to take the Archer out!".to_owned()
        };
        return ScenarioGuidance {
            step: 9,
            total_steps: TOTAL_STEPS,
            title: "Defeat Halvar's Archer".to_owned(),
            detail: "Send your Knight to defeat Halvar's Archer.".to_owned(),
            guide_line,
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::Tile(guard.tile),
                tooltip: "Attack Halvar's Archer".to_owned(),
                focus_tile: focus_acting_unit(game, guard.tile, true).or(Some(guard.tile)),
            }),
            objectives,
            completed: false,
        };
    }

    // Objective 10 (Finale): Take Halvar's first Outpost, then teach tile multi-select
    // when both Knights stack together to march onto the east jetty and take Halvar's final Outpost!
    let rival_buildings: Vec<VertexId> = [lm.halvar_watch, lm.halvar_camp]
        .into_iter()
        .filter(|&v| game.building(v).is_some_and(|b| b.owner == RIVAL_SEAT))
        .chain(game.board.vertices.iter().map(|v| v.id).filter(|&v| {
            v != lm.halvar_watch
                && v != lm.halvar_camp
                && game.building(v).is_some_and(|b| b.owner == RIVAL_SEAT)
        }))
        .collect();
    let target_vertex = rival_buildings.first().copied();
    let is_last_outpost = rival_buildings.len() == 1;

    if !has_attack_ready_fighter {
        return ScenarioGuidance {
            step: 10,
            total_steps: TOTAL_STEPS,
            title: "End Turn to Ready Knights".to_owned(),
            detail: "Units attack once per turn—end your turn to refresh them.".to_owned(),
            guide_line: "Units can only attack once per turn. End your turn to ready your Knights.".to_owned(),
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::EndTurn,
                tooltip: "End your turn to ready your Knights".to_owned(),
                focus_tile: None,
            }),
            objectives,
            completed: false,
        };
    }

    if !is_last_outpost {
        let hint = target_vertex.map(|v| ScenarioHint {
            target: ScenarioHintTarget::Vertex(v),
            tooltip: "Take out this Outpost".to_owned(),
            focus_tile: focus_acting_unit(game, lm.chest_tile, true).or(Some(lm.east_guard_tile)),
        });
        return ScenarioGuidance {
            step: 10,
            total_steps: TOTAL_STEPS,
            title: "Take Halvar's First Outpost".to_owned(),
            detail: "Send your Knight over to destroy Halvar's first Outpost.".to_owned(),
            guide_line: "Path's clear—take out Halvar's first Outpost!".to_owned(),
            hint,
            objectives,
            completed: false,
        };
    }

    // Only Halvar's final Outpost remains! If 2+ ready Knights are stacked together
    // behind the east jetty (e.g. on T7 after smashing Halvar's Watch), teach tile multi-select!
    let camp_tiles = target_vertex.map(|v| game.board.vertex(v).tiles.clone()).unwrap_or_default();
    let stacked_behind = game.board.tile_ids().find(|&t| {
        !camp_tiles.contains(&t)
            && game
                .units_at(t)
                .filter(|u| u.owner == HUMAN_SEAT && u.kind.is_military() && u.ap > 0)
                .count()
                >= 2
    });
    if let Some(stack_tile) = stacked_behind {
        return ScenarioGuidance {
            step: 10,
            total_steps: TOTAL_STEPS,
            title: "Move Both Knights Together".to_owned(),
            detail: "Tap a tile with multiple units to multi-select and move them together.".to_owned(),
            guide_line: "Both Knights are on the same tile! Tap their tile to select them together and move onto the east jetty.".to_owned(),
            hint: Some(ScenarioHint {
                target: ScenarioHintTarget::Tile(lm.east_guard_tile),
                tooltip: "Tap here to move both Knights together".to_owned(),
                focus_tile: Some(stack_tile),
            }),
            objectives,
            completed: false,
        };
    }

    let stacked_at_camp = camp_tiles.iter().any(|&t| {
        game.units_at(t)
            .filter(|u| u.owner == HUMAN_SEAT && u.kind.is_military() && u.action_ready)
            .count()
            >= 2
    });
    let guide_line = if stacked_at_camp {
        "Both Knights are in range! Tap their tile and attack Halvar's last Outpost together to win King's Cove!"
            .to_owned()
    } else {
        "Path's clear—smash Halvar's Outposts to win King's Cove!".to_owned()
    };

    let hint = target_vertex.map(|v| ScenarioHint {
        target: ScenarioHintTarget::Vertex(v),
        tooltip: "Destroy Halvar's Outpost to win".to_owned(),
        focus_tile: focus_acting_unit(game, lm.east_guard_tile, true).or(Some(lm.east_guard_tile)),
    });

    ScenarioGuidance {
        step: 10,
        total_steps: TOTAL_STEPS,
        title: "Take Halvar's Outposts".to_owned(),
        detail: "Destroy Halvar's corner buildings to win by conquest.".to_owned(),
        guide_line,
        hint,
        objectives,
        completed: false,
    }
}

/// Active, lively, low-stakes rival AI for Halvar on Saltwind Cove:
/// - Visibly patrols his Archer and Villager along the east jetty and lays coastal
///   roads on his shore so his turns feel alive from Round 1.
/// - Never invades the west harbor or steals the player's Lumber Mill / chest.
/// - When a player unit crosses onto the isthmus / east jetty, his Archer fires a
///   cheeky shot (scratching a Knight to prime Kill-Heal!).
fn halvar_turn(state: &ScenarioState, game: &mut Game, rng: &mut Rng) {
    let lm = state.landmarks;
    let east_zone = [lm.bridge_bandit_tile, lm.chest_tile, lm.east_guard_tile, TileId(10), TileId(11), TileId(12)];

    // 1. Guard Archer: advance to the east jetty overlook (T9) on Turn 1, and shoot
    //    any player unit approaching the crossing!
    let guard_id = game.units.iter().find(|u| u.owner == RIVAL_SEAT && u.kind.is_military()).map(|u| u.id);
    if let Some(uid) = guard_id {
        let on_tile = game.unit(uid).map(|u| u.tile);
        if on_tile == Some(TileId(12)) && game.can_move(RIVAL_SEAT, uid, lm.east_guard_tile).is_ok() {
            let _ = game.apply(RIVAL_SEAT, Action::MoveUnit { unit: uid, to: lm.east_guard_tile }, rng);
        }
        let target_unit = game
            .units
            .iter()
            .filter(|u| u.owner == HUMAN_SEAT && east_zone.contains(&u.tile))
            // Prefer scratching a healthy Knight (leaves 3/5 HP -> primes Kill-Heal!) over picking off a 2 HP Villager.
            .max_by_key(|u| (u.kind == UnitKind::Knight, u.hp))
            .map(|u| u.id);
        if let Some(target_id) = target_unit
            && game.can_attack(RIVAL_SEAT, uid, Target::Unit(target_id)).is_ok()
        {
            let _ = game.apply(RIVAL_SEAT, Action::Attack { unit: uid, target: Target::Unit(target_id) }, rng);
        }
    }

    // 2. Harbor Villager: visibly patrols between T11 and T12 along Halvar's east shore.
    let villager_id = game.units.iter().find(|u| u.owner == RIVAL_SEAT && u.kind == UnitKind::Villager).map(|u| u.id);
    if let Some(vid) = villager_id {
        let cur = game.unit(vid).map(|u| u.tile);
        let next_patrol = match cur {
            Some(TileId(11)) => Some(TileId(12)),
            Some(TileId(12)) => Some(TileId(10)),
            Some(TileId(10)) => Some(TileId(11)),
            _ => None,
        };
        if let Some(dest) = next_patrol {
            // Move 1 step toward dest (T11 <-> T12 pass through T9 if needed; keep it a single legal hop).
            let step = if game.can_move(RIVAL_SEAT, vid, dest).is_ok() {
                Some(dest)
            } else {
                [TileId(10), TileId(11), TileId(12), lm.east_guard_tile]
                    .into_iter()
                    .find(|&t| cur != Some(t) && game.can_move(RIVAL_SEAT, vid, t).is_ok())
            };
            if let Some(to) = step {
                let _ = game.apply(RIVAL_SEAT, Action::MoveUnit { unit: vid, to }, rng);
            }
        }
    }

    // 3. Build up to 2 decorative coastal roads on the east jetty (never expanding west).
    let halvar_roads = game.roads.iter().flatten().filter(|r| r.owner == RIVAL_SEAT).count();
    if halvar_roads < 5 {
        let east_tiles = [lm.east_guard_tile, TileId(10), TileId(11), TileId(12)];
        let candidate_edge = game
            .board
            .edges
            .iter()
            .find(|e| {
                e.tiles.iter().all(|t| east_tiles.contains(t))
                    && game.can_build_road(RIVAL_SEAT, e.id).is_ok()
            })
            .map(|e| e.id);
        if let Some(edge) = candidate_edge {
            let _ = game.apply(RIVAL_SEAT, Action::BuildRoad(edge), rng);
        }
    }

    if matches!(game.phase, Phase::Playing) && game.current == RIVAL_SEAT {
        let _ = game.apply(RIVAL_SEAT, Action::EndTurn, rng);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VictoryReason;

    #[test]
    fn episode_1_full_playthrough_hits_every_objective_and_wins() {
        let (mut game, mut scen) = ScenarioState::start(ScenarioId::Episode1, "Astrid");
        let mut rng = Rng::new(42);
        let lm = scen.landmarks;

        let apply_and_observe = |g: &mut Game, s: &mut ScenarioState, p: PlayerId, a: Action, r: &mut Rng| {
            let before_seq = g.event_seq;
            g.apply(p, a, r).expect("legal tutorial action");
            let fresh: Vec<Event> = g.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            let bark = s.observe_events(&fresh);
            s.sync_scripted_items(g);
            bark
        };
        let end_and_rival = |g: &mut Game, s: &mut ScenarioState, r: &mut Rng| {
            let before_seq = g.event_seq;
            g.apply(HUMAN_SEAT, Action::EndTurn, r).expect("end human turn");
            s.take_rival_turn(g, r);
            let fresh: Vec<Event> = g.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            let bark = s.observe_events(&fresh);
            s.sync_scripted_items(g);
            bark
        };

        // Turn 1: Start with 1 damaged Outpost (2/3 HP), 0 roads, 0 neutral structures.
        // Step 1: Repair the damaged Outpost with Villager, Step 2: Build Road + Outpost, Step 3: End Turn!
        assert_eq!(game.roads.iter().flatten().filter(|r| r.owner == HUMAN_SEAT).count(), 0);
        assert!(game.structures.is_empty(), "tutorial should teach core settlement economy without neutral structures");
        assert_eq!(game.building(lm.player_town).unwrap().kind, BuildingKind::Outpost);
        assert_eq!(game.building(lm.player_town).unwrap().hp, balance::OUTPOST_HP - 1);
        assert!(game.board.tile(lm.south_food_tile).rich, "south expansion target should be a 2× Rich tile");
        assert!(game.items.is_empty(), "no starter west chest — single smuggler's chest spawns Round 3");
        assert_eq!(scen.guidance(&game).step, 1);
        assert_eq!(scen.guidance(&game).title, "Repair the Outpost");
        let villager = game.units.iter().find(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Villager).unwrap().id;
        let repair_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Repair { unit: villager, target: crate::RepairTarget::Building(lm.player_town) },
            &mut rng,
        );
        assert_eq!(repair_bark.map(|b| b.id), Some("torsten_repair"));
        assert_eq!(game.building(lm.player_town).unwrap().hp, balance::OUTPOST_HP);

        assert_eq!(scen.guidance(&game).step, 2);
        apply_and_observe(&mut game, &mut scen, HUMAN_SEAT, Action::BuildRoad(lm.expand_road), &mut rng);
        apply_and_observe(&mut game, &mut scen, HUMAN_SEAT, Action::BuildOutpost(lm.expand_outpost), &mut rng);

        // Step 3: End Turn -> Both Outposts harvest, Halvar acts, Bandit marches T10->T7!
        assert_eq!(scen.guidance(&game).step, 3);
        let halvar_roads_before = game.roads.iter().flatten().filter(|r| r.owner == RIVAL_SEAT).count();
        end_and_rival(&mut game, &mut scen, &mut rng);
        assert_eq!(game.players[HUMAN_SEAT.index()].resources, balance::res_mana(4, 6, 4, 4, 1));
        assert_eq!(game.robbers[0].tile, lm.chest_tile, "Bandit should march 1 tile west (T10 -> T7) at End of Round 1");
        assert_eq!(
            game.units.iter().find(|u| u.owner == RIVAL_SEAT && u.kind == UnitKind::Archer).unwrap().tile,
            lm.east_guard_tile,
            "Halvar's Archer should patrol onto T9 on Turn 1"
        );
        let halvar_roads_after = game.roads.iter().flatten().filter(|r| r.owner == RIVAL_SEAT).count();
        assert!(halvar_roads_after > halvar_roads_before, "Halvar should visibly build a coastal road on Turn 1");

        // Turn 2: Step 4 Upgrade Outpost -> Town, Step 5 Immediately Build Armory on an adjacent tile!
        assert_eq!(scen.guidance(&game).step, 4);
        assert_eq!(scen.guidance(&game).title, "Upgrade to a Town");
        apply_and_observe(&mut game, &mut scen, HUMAN_SEAT, Action::UpgradeTown(lm.player_town), &mut rng);
        assert_eq!(game.building(lm.player_town).unwrap().kind, BuildingKind::Town);

        assert_eq!(scen.guidance(&game).step, 5);
        assert_eq!(scen.guidance(&game).title, "Build an Armory");
        let armory_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::BuildTileBuilding { kind: TileBuildingKind::Armory, tile: lm.plains_armory_tile },
            &mut rng,
        );
        assert_eq!(armory_bark.map(|b| b.id), Some("halvar_armory"));

        // Turn 2 End -> Turn 3: Knight spawns, Bandit arrives on wheat, smuggler's chest spawns on T7!
        let g6_wait = scen.guidance(&game);
        assert_eq!(g6_wait.step, 6);
        assert_eq!(g6_wait.title, "End Turn to Train a Knight");
        assert!(!g6_wait.guide_line.contains("Send your Knight"));
        end_and_rival(&mut game, &mut scen, &mut rng);
        let g6_ready = scen.guidance(&game);
        assert_eq!(g6_ready.step, 6);
        assert_eq!(g6_ready.title, "Clear the Bridge Bandit");
        assert!(g6_ready.guide_line.contains("Send your Knight"));
        assert!(game.item_at(lm.chest_tile).is_some(), "isthmus chest should appear on Round 3");
        assert!(game.item_at(lm.chest_tile).unwrap().last_round <= 10, "isthmus chest must use a real short timer");
        let knight_1 = game.units.iter().find(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Knight).unwrap().id;
        let bandit_id = game.robbers[0].id;
        let bandit_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Attack { unit: knight_1, target: Target::Robber(bandit_id) },
            &mut rng,
        );
        assert_eq!(bandit_bark.map(|b| b.id), Some("halvar_bandit"));
        assert!(game.robbers.is_empty());

        // Step 7: Trade surplus Wood for Iron at the Bank!
        assert_eq!(scen.guidance(&game).step, 7);
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron },
            &mut rng,
        );

        // Step 8: Open the hidden chest (unrevealed — must NOT spoil Mana Crystal before stepping on it!).
        let g8_chest = scen.guidance(&game);
        assert_eq!(g8_chest.step, 8);
        assert!(!g8_chest.guide_line.contains("Mana Crystal"), "should not spoil chest contents before opening");
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::MoveUnit { unit: knight_1, to: lm.bridge_bandit_tile },
            &mut rng,
        );
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::MoveUnit { unit: knight_1, to: lm.chest_tile },
            &mut rng,
        );
        assert!(scen.found_chest);
        assert!(game.players[HUMAN_SEAT.index()].resources.mana >= 3);
        let g8_spell = scen.guidance(&game);
        assert_eq!(g8_spell.title, "Cast a Global Spell");
        assert!(g8_spell.guide_line.contains("Mana Crystal"));
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::CastSpell { spell: crate::Spell::Luck, tiles: vec![lm.rich_wood_tile] },
            &mut rng,
        );

        // Step 9: Knight 1 already attacked the Bandit this turn (action_ready == false), so Torsten
        // asks to End Turn first—NOT attack Halvar on the same turn, and NEVER promises another Armory spawn!
        let g9_wait = scen.guidance(&game);
        assert_eq!(g9_wait.step, 9);
        assert_eq!(g9_wait.title, "End Turn to Ready Knights");
        assert!(!g9_wait.guide_line.to_ascii_lowercase().contains("reinforcement"));
        assert!(!g9_wait.guide_line.to_ascii_lowercase().contains("armory"));
        assert_eq!(g9_wait.hint.as_ref().map(|h| h.target), Some(ScenarioHintTarget::EndTurn));
        end_and_rival(&mut game, &mut scen, &mut rng);
        let g9_ready = scen.guidance(&game);
        assert_eq!(g9_ready.step, 9);
        assert_eq!(g9_ready.title, "Defeat Halvar's Archer");
        assert_eq!(game.unit(knight_1).unwrap().hp, 3, "Halvar's Archer should scratch Knight 1 to prime Kill-Heal");

        // Knight 1 kills Halvar's Archer -> heals back to 5/5 HP AND promotes to Lv 2 -> Step 10 Take Halvar's Outposts!
        let guard_id = game.units.iter().find(|u| u.owner == RIVAL_SEAT && u.kind == UnitKind::Archer).unwrap().id;
        let promo_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Attack { unit: knight_1, target: Target::Unit(guard_id) },
            &mut rng,
        );
        assert_eq!(promo_bark.map(|b| b.id), Some("torsten_veteran"));
        assert_eq!(game.unit(knight_1).unwrap().hp, 5);
        assert_eq!(game.unit(knight_1).unwrap().level, 2);
        let g10_first = scen.guidance(&game);
        assert_eq!(g10_first.step, 10);
        assert_eq!(g10_first.title, "Take Halvar's First Outpost");
        assert!(!g10_first.guide_line.to_ascii_lowercase().contains("win"), "first outpost must not say to win yet");

        // Knight 2 marches onto T7 (stacking with Knight 1!) and smashes Halvar's Watch Outpost (2 HP -> Final Stand!).
        let knight_2 = game
            .units
            .iter()
            .find(|u| u.owner == HUMAN_SEAT && u.kind == UnitKind::Knight && u.id != knight_1)
            .unwrap()
            .id;
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::MoveUnit { unit: knight_2, to: lm.bridge_bandit_tile },
            &mut rng,
        );
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::MoveUnit { unit: knight_2, to: lm.chest_tile },
            &mut rng,
        );
        let fs_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Attack { unit: knight_2, target: Target::Building(lm.halvar_watch) },
            &mut rng,
        );
        assert_eq!(fs_bark.map(|b| b.id), Some("halvar_final_stand"));
        assert_eq!(game.building(lm.halvar_camp).unwrap().hp, balance::OUTPOST_HP + balance::FINAL_SETTLEMENT_BONUS_HP);

        // Next turn: BOTH Knights are stacked on T7! Guidance teaches tile multi-select to move both together onto T9!
        end_and_rival(&mut game, &mut scen, &mut rng);
        let g10_stack = scen.guidance(&game);
        assert_eq!(g10_stack.step, 10);
        assert_eq!(g10_stack.title, "Move Both Knights Together");
        assert_eq!(g10_stack.hint.as_ref().and_then(|h| h.focus_tile), Some(lm.chest_tile));
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::MoveUnits { units: vec![knight_1, knight_2], to: lm.east_guard_tile },
            &mut rng,
        );

        // Now both Knights are on T9 adjacent to Halvar's Camp (5 HP) -> Lv 2 Knight 1 (3 dmg) + Knight 2 (2 dmg) = 5 HP Victory!
        let g10_final = scen.guidance(&game);
        assert_eq!(g10_final.step, 10);
        assert_eq!(g10_final.title, "Take Halvar's Outposts");
        apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Attack { unit: knight_1, target: Target::Building(lm.halvar_camp) },
            &mut rng,
        );
        assert_eq!(game.building(lm.halvar_camp).unwrap().hp, 2);
        let win_bark = apply_and_observe(
            &mut game,
            &mut scen,
            HUMAN_SEAT,
            Action::Attack { unit: knight_2, target: Target::Building(lm.halvar_camp) },
            &mut rng,
        );
        assert_eq!(win_bark.map(|b| b.id), Some("halvar_defeated"));
        assert_eq!(game.phase, Phase::Finished { winner: HUMAN_SEAT, reason: VictoryReason::LastSurvivor });
        assert!(scen.guidance(&game).completed);
    }

    #[test]
    fn freeplay_skips_completed_objectives_cleanly() {
        let (mut game, mut scen) = ScenarioState::start(ScenarioId::Episode1, "Freya");
        let mut rng = Rng::new(7);
        let lm = scen.landmarks;

        // Player skips straight to ending Turn 1 without moving the Villager first.
        let before = game.event_seq;
        game.apply(HUMAN_SEAT, Action::EndTurn, &mut rng).unwrap();
        scen.take_rival_turn(&mut game, &mut rng);
        let fresh: Vec<Event> = game.events.iter().filter(|e| e.seq > before).map(|e| e.event.clone()).collect();
        scen.observe_events(&fresh);

        // Guidance stays cleanly on Step 1 (Build a Road & Outpost) after ending Turn 1 early,
        // and the Bandit visibly marched 1 tile west (T10 -> T7) toward the wheat bridge!
        assert_eq!(scen.guidance(&game).step, 1);
        assert!(game.season.locked);
        assert_eq!(game.season.current, Season::Summer);
        assert_eq!(game.robbers.len(), 1);
        assert_eq!(game.robbers[0].tile, lm.chest_tile);

        // Ending Turn 2 marches the Bandit 1 more tile west onto the wheat bridge (T7 -> T6).
        game.apply(HUMAN_SEAT, Action::EndTurn, &mut rng).unwrap();
        scen.take_rival_turn(&mut game, &mut rng);
        assert_eq!(game.robbers[0].tile, lm.bridge_bandit_tile);
    }
}
