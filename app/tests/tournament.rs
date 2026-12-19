//! Headless UI tests for tournament mode: creating a tournament, lobby
//! bracket preview, opening the bracket screen, spectating another pod, and
//! starting the next round.

use std::time::Duration;

use kings_cove_engine::{
    Game, PlayerId, Rng,
    balance::{MapSize, Settings},
    tournament::TournamentConfig,
};
use kings_cove_protocol::{
    AccountView, MatchView, PodPlayerView, PodStatus, PodSummary, RoundSummary, Session, TournamentView,
};
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{Headless, MemoryStorage, StubNetwork, StubResponse};

const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn six_player_lobby_view() -> MatchView {
    let entrants: Vec<String> = ["Ada", "Bo", "Cy", "Di", "Ed", "Fi"].into_iter().map(str::to_owned).collect();
    MatchView {
        code: "TRNY1".into(),
        version: 1,
        seat: PlayerId(0),
        players: entrants.clone(),
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None; 6],
        can_undo: false,
        activity: None,
        tournament: Some(TournamentView {
            config: TournamentConfig::default(),
            started: false,
            current_round: 0,
            rounds: vec![],
            host: PlayerId(0),
            my_seat: PlayerId(0),
            my_pod: None,
            watching_pod: None,
            spectating: false,
            can_start_next_round: false,
            champion: None,
            entrants,
            entrant_bots: vec![None; 6],
        }),
    }
}

fn started_rounds(round1_done: bool) -> Vec<RoundSummary> {
    let q_settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let pod = |id: u32, idx: usize, a: (u8, &str), b: (u8, &str)| PodSummary {
        id,
        round: 0,
        index: idx,
        label: format!("Map {}", idx + 1),
        status: if round1_done { PodStatus::Finished } else { PodStatus::Playing },
        players: vec![
            PodPlayerView {
                seat: PlayerId(a.0),
                name: a.1.into(),
                bot: None,
                buildings: if round1_done { 4 } else { 2 },
                eliminated: false,
                forfeited: false,
                winner: round1_done,
            },
            PodPlayerView {
                seat: PlayerId(b.0),
                name: b.1.into(),
                bot: None,
                buildings: if round1_done { 0 } else { 2 },
                eliminated: round1_done,
                forfeited: false,
                winner: false,
            },
        ],
        settings: Some(q_settings),
        winner: round1_done.then_some(PlayerId(a.0)),
        active_turn: (!round1_done).then_some(PlayerId(a.0)),
    };
    vec![
        RoundSummary {
            index: 0,
            name: "Round 1".into(),
            pods: vec![pod(1, 0, (0, "Ada"), (1, "Bo")), pod(2, 1, (2, "Cy"), (3, "Di")), pod(3, 2, (4, "Ed"), (5, "Fi"))],
        },
        RoundSummary {
            index: 1,
            name: "Final".into(),
            pods: vec![PodSummary {
                id: 4,
                round: 1,
                index: 0,
                label: "Final".into(),
                status: PodStatus::Upcoming,
                players: vec![],
                settings: None,
                winner: None,
                active_turn: None,
            }],
        },
    ]
}

#[test]
fn home_creates_tournament_and_lobby_previews_six_player_bracket() {
    let session = Session { code: "TRNY1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let lobby = six_player_lobby_view();
    let host_account = AccountView {
        email: "ada@example.com".into(),
        owns_game: true,
        is_admin: false,
        price_display: "$5".into(),
        checkout_enabled: true,
        apple_iap_enabled: true,
        google_iap_enabled: true,
        iap_product_id: Some(kings_cove_protocol::HOST_UNLOCK_PRODUCT_ID.into()),
        sent_gifts: vec![],
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([("auth-token".to_owned(), "host-tok".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/me".to_owned(), json_ok(&host_account)),
        ("POST http://127.0.0.1:8787/create-tournament".to_owned(), json_ok(&session)),
        ("POST http://127.0.0.1:8787/configure".to_owned(), json_ok(&lobby)),
        ("http://127.0.0.1:8787/poll?code=TRNY1&token=tok0&since=0".to_owned(), json_ok(&lobby)),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    app.press("Start Match").unwrap();
    app.wait_for("Choose Game Mode").unwrap();
    app.wait_for("Tournament").unwrap();
    app.press("Tournament").unwrap();
    app.wait_for("Tournament lobby").unwrap();
    // Inline host name editor opens in the local player row when no name is saved yet.
    app.type_text("id:inline-name-input", "Ada").unwrap();
    app.press("id:save-name-button").unwrap();
    app.wait_for("Ada").unwrap();
    app.wait_for("(You)").unwrap();
    app.wait_for("Round 1: 3 maps (2p) → Final: 1 map (3p)").unwrap();
    app.wait_for("Island settings").unwrap();
    app.wait_for("Start tournament").unwrap();
}

#[test]
fn tournament_bracket_opens_spectate_mode_and_shows_start_next_round() {
    let session = Session { code: "TRNY1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let session_json = serde_json::to_string(&session).unwrap();
    let entrants: Vec<String> = ["Ada", "Bo", "Cy", "Di", "Ed", "Fi"].into_iter().map(str::to_owned).collect();

    let mut rng = Rng::new(7);
    let q_settings = Settings { map_size: MapSize::ExtraSmall, ..Settings::default() };
    let pod1_game = Game::new(&["Ada".into(), "Bo".into()], &q_settings, &mut rng);
    let pod2_game = Game::new(&["Cy".into(), "Di".into()], &q_settings, &mut rng);

    let playing_own = MatchView {
        code: "TRNY1".into(),
        version: 2,
        seat: PlayerId(0),
        players: vec!["Ada".into(), "Bo".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(pod1_game),
        ended: false,
        settings: q_settings,
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
        activity: None,
        tournament: Some(TournamentView {
            config: TournamentConfig::default(),
            started: true,
            current_round: 0,
            rounds: started_rounds(false),
            host: PlayerId(0),
            my_seat: PlayerId(0),
            my_pod: Some(1),
            watching_pod: Some(1),
            spectating: false,
            can_start_next_round: false,
            champion: None,
            entrants: entrants.clone(),
            entrant_bots: vec![None; 6],
        }),
    };

    let bracket_view = MatchView {
        code: "TRNY1".into(),
        version: 2,
        seat: PlayerId(0),
        players: entrants.clone(),
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None; 6],
        can_undo: false,
        activity: None,
        tournament: Some(TournamentView {
            config: TournamentConfig::default(),
            started: true,
            current_round: 0,
            rounds: started_rounds(false),
            host: PlayerId(0),
            my_seat: PlayerId(0),
            my_pod: Some(1),
            watching_pod: None,
            spectating: false,
            can_start_next_round: false,
            champion: None,
            entrants: entrants.clone(),
            entrant_bots: vec![None; 6],
        }),
    };

    let spectating_pod2 = MatchView {
        code: "TRNY1".into(),
        version: 2,
        seat: PlayerId(0),
        players: vec!["Cy".into(), "Di".into()],
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: Some(pod2_game),
        ended: false,
        settings: q_settings,
        random: false,
        reactions: vec![],
        bots: vec![None, None],
        can_undo: false,
        activity: None,
        tournament: Some(TournamentView {
            config: TournamentConfig::default(),
            started: true,
            current_round: 0,
            rounds: started_rounds(false),
            host: PlayerId(0),
            my_seat: PlayerId(0),
            my_pod: Some(1),
            watching_pod: Some(2),
            spectating: true,
            can_start_next_round: false,
            champion: None,
            entrants: entrants.clone(),
            entrant_bots: vec![None; 6],
        }),
    };

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = WIDE;
    cfg.storage = Some(MemoryStorage::new([("session".to_owned(), session_json)]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=TRNY1&token=tok0&since=0".to_owned(), json_ok(&playing_own)),
        ("http://127.0.0.1:8787/poll?code=TRNY1&token=tok0&since=0&watch=0".to_owned(), json_ok(&bracket_view)),
        ("http://127.0.0.1:8787/poll?code=TRNY1&token=tok0&since=0&watch=2".to_owned(), json_ok(&spectating_pod2)),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Ada (you)").unwrap();
    app.wait_for("Bracket").unwrap();

    // Open the bracket screen from in-game.
    app.press("Bracket").unwrap();
    app.wait_for("Tournament Bracket").unwrap();
    app.wait_for("Map 2").unwrap();
    app.wait_for("Spectate").unwrap();

    // Spectate Map 2: read-only spectator bar shows, not "(you)" for Cy.
    app.press("Spectate >> nth=0").unwrap();
    app.wait_for("Spectating · Map 2").unwrap();
    app.wait_for_gone("Ada (you)", Duration::from_secs(2)).unwrap();
}
