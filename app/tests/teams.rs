//! Comprehensive UI and layout tests for the redesigned medieval game-start lobby,
//! decoupled player colors vs numerical teams (1–4), inline bot management,
//! collapsible Island settings, and responsive mobile/desktop fit.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use kings_cove_engine::{
    PlayerColor, PlayerId, TeamId,
    balance::{Amount, MapShape, MapSize, Settings},
    bot::Style,
};
use kings_cove_protocol::{
    AddBotRequest, ConfigureRequest, MatchView, RemoveBotRequest, Session, SetBotStyleRequest, SetTeamRequest,
};
use nsh_core::prelude::*;
use nsh_engine::{Clock, EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse, StubRoute};

const COMPACT_PHONE: Size<Points> = Size { width: Points(375.0), height: Points(667.0) };
const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };
const DESKTOP: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn screen_texts(app: &Headless) -> Vec<String> {
    app.screen()
        .layout_nodes()
        .into_iter()
        .filter_map(|n| n.text.map(|t| t.text.text.to_string()))
        .collect()
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("missing test_id {id:?}"))
}

fn lobby_view(
    code: &str,
    version: u64,
    players: Vec<String>,
    teams: Vec<TeamId>,
    colors: Vec<PlayerColor>,
    bots: Vec<Option<Style>>,
) -> MatchView {
    MatchView {
        code: code.into(),
        version,
        seat: PlayerId(0),
        players,
        teams,
        colors,
        factions: Vec::new(),
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots,
        can_undo: false,
        tournament: None,
        activity: None,
    }
}

#[test]
fn lobby_team_dropdown_reassigns_teams_without_changing_colors_and_blocks_single_team_start() {
    let sess = Session { code: "TEAM1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let state = Arc::new(Mutex::new(lobby_view(
        "TEAM1",
        1,
        vec!["Alice".into(), "Bot 1".into()],
        vec![TeamId(1), TeamId(2)],
        vec![PlayerColor::Red, PlayerColor::Blue],
        vec![None, Some(Style::Balanced)],
    )));
    let recorded: Arc<Mutex<Vec<SetTeamRequest>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_team = Arc::clone(&state);
    let rec_team = Arc::clone(&recorded);
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=TEAM1&token=tok0&since=0".to_owned(),
            StubRoute::from(json_ok(&*state.lock().unwrap())),
        ),
        ("http://127.0.0.1:8787/poll?code=TEAM1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/set-team".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: SetTeamRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_team.lock().unwrap().push(body.clone());
                let mut mv = st_team.lock().unwrap();
                let idx = body.seat.unwrap_or(PlayerId(0)).index();
                mv.teams[idx] = body.team;
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Match lobby").unwrap();
    app.wait_for("TEAM1").unwrap();
    app.wait_for("Players (2/4)").unwrap();
    app.wait_for("Players with the same team number are allies").unwrap();
    app.wait_for("Start match").unwrap();

    // Old 4-color buttons and "Hosting as" section must be completely gone.
    let nodes = app.screen().layout_nodes();
    assert!(!nodes.iter().any(|n| n.test_id.as_deref().is_some_and(|id| id.starts_with("team-0-red"))));
    assert!(!screen_texts(&app).iter().any(|t| t.contains("Hosting as")));

    // Open Team dropdown for Bot 1 (seat 1) and move to Team 1 (same as Alice) -> start disabled message!
    app.press("id:team-select-1").unwrap();
    app.wait_for("Team 1").unwrap();
    app.press("id:team-option-1-1").unwrap();
    app.wait_for("Need at least 2 opposing teams to start").unwrap();
    assert_eq!(state.lock().unwrap().colors, vec![PlayerColor::Red, PlayerColor::Blue]);

    // Move Bot 1 to Team 4 -> 2 opposing teams again, disabled reason disappears!
    app.press("id:team-select-1").unwrap();
    app.wait_for("Team 4").unwrap();
    app.press("id:team-option-1-4").unwrap();
    app.wait_for_gone("Need at least 2 opposing teams to start", Duration::from_secs(2)).unwrap();
    assert_eq!(state.lock().unwrap().colors, vec![PlayerColor::Red, PlayerColor::Blue]);

    let sent = recorded.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].seat, Some(PlayerId(1)));
    assert_eq!(sent[0].team, TeamId(1));
    assert_eq!(sent[1].seat, Some(PlayerId(1)));
    assert_eq!(sent[1].team, TeamId(4));
}

#[test]
fn lobby_header_add_bot_inline_difficulty_dropdown_remove_bot_and_inline_name_edit() {
    let sess = Session { code: "BOTS1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let initial = lobby_view(
        "BOTS1",
        1,
        vec!["Alice".into()],
        vec![TeamId(1)],
        vec![PlayerColor::Red],
        vec![None],
    );
    let state = Arc::new(Mutex::new(initial));
    let style_reqs: Arc<Mutex<Vec<SetBotStyleRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let remove_reqs: Arc<Mutex<Vec<RemoveBotRequest>>> = Arc::new(Mutex::new(Vec::new()));
    let cfg_reqs: Arc<Mutex<Vec<ConfigureRequest>>> = Arc::new(Mutex::new(Vec::new()));

    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_add = Arc::clone(&state);
    let st_style = Arc::clone(&state);
    let rec_style = Arc::clone(&style_reqs);
    let st_rem = Arc::clone(&state);
    let rec_rem = Arc::clone(&remove_reqs);
    let st_cfg = Arc::clone(&state);
    let rec_cfg = Arc::clone(&cfg_reqs);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=0".to_owned(),
            StubRoute::from(json_ok(&*state.lock().unwrap())),
        ),
        ("http://127.0.0.1:8787/poll?code=BOTS1&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/add-bot".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: AddBotRequest = serde_json::from_slice(body_bytes).unwrap();
                let mut mv = st_add.lock().unwrap();
                let next_color = PlayerColor::ALL.into_iter().find(|c| !mv.colors.contains(c)).unwrap();
                let next_team = TeamId::ALL.into_iter().find(|t| !mv.teams.contains(t)).unwrap();
                mv.players.push("Bot 1".into());
                mv.teams.push(next_team);
                mv.colors.push(next_color);
                mv.bots.push(Some(body.style));
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
        (
            "POST http://127.0.0.1:8787/set-bot-style".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: SetBotStyleRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_style.lock().unwrap().push(body.clone());
                let mut mv = st_style.lock().unwrap();
                mv.bots[body.seat.index()] = Some(body.style);
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
        (
            "POST http://127.0.0.1:8787/remove-bot".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: RemoveBotRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_rem.lock().unwrap().push(body.clone());
                let mut mv = st_rem.lock().unwrap();
                let idx = body.seat.index();
                mv.players.remove(idx);
                mv.teams.remove(idx);
                mv.colors.remove(idx);
                mv.bots.remove(idx);
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
        (
            "POST http://127.0.0.1:8787/configure".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: ConfigureRequest = serde_json::from_slice(body_bytes).unwrap();
                rec_cfg.lock().unwrap().push(body.clone());
                let mut mv = st_cfg.lock().unwrap();
                if let Some(ref name) = body.host_name {
                    mv.players[0] = name.clone();
                }
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("BOTS1").unwrap();
    app.wait_for("Players (1/4)").unwrap();
    app.wait_for("Need 1 more player to start").unwrap();

    // 1. Inline host name edit directly inside the local player's row (input pre-filled with "Alice").
    app.press("id:edit-name-button").unwrap();
    app.type_text("id:inline-name-input", " II").unwrap();
    app.press("id:save-name-button").unwrap();
    app.wait_for("Alice II").unwrap();
    assert_eq!(cfg_reqs.lock().unwrap()[0].host_name.as_deref(), Some("Alice II"));

    // 2. Click compact "Add bot" in header -> seats Bot 1 with inline difficulty dropdown & remove action.
    app.press("id:add-bot-button").unwrap();
    app.wait_for("Players (2/4)").unwrap();
    app.wait_for("Bot 1").unwrap();
    app.wait_for("Balanced").unwrap();

    // Human row has no difficulty dropdown or remove button; Bot 1 has both inline.
    let nodes = app.screen().layout_nodes();
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("bot-style-select-0")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("remove-bot-0")));
    let _ = by_test_id(&nodes, "bot-style-select-1");
    let _ = by_test_id(&nodes, "remove-bot-1");

    // 3. Change Bot 1 difficulty via inline dropdown: Balanced -> Ruthless -> Friendly.
    app.press("id:bot-style-select-1").unwrap();
    app.wait_for("Ruthless").unwrap();
    app.press("id:bot-style-option-1-ruthless").unwrap();
    app.wait_for("Ruthless").unwrap();

    app.press("id:bot-style-select-1").unwrap();
    app.wait_for("Friendly").unwrap();
    app.press("id:bot-style-option-1-friendly").unwrap();
    app.wait_for("Friendly").unwrap();

    let sent = style_reqs.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].seat, PlayerId(1));
    assert_eq!(sent[0].style, Style::Ruthless);
    assert_eq!(sent[1].seat, PlayerId(1));
    assert_eq!(sent[1].style, Style::Friendly);

    // 4. Remove Bot 1 via compact remove action -> returns to 1/4 players.
    app.press("id:remove-bot-1").unwrap();
    app.wait_for("Players (1/4)").unwrap();
    app.wait_for("Need 1 more player to start").unwrap();
    assert_eq!(remove_reqs.lock().unwrap().len(), 1);
    assert_eq!(remove_reqs.lock().unwrap()[0].seat, PlayerId(1));
}

#[test]
fn lobby_island_settings_collapsed_by_default_updates_summary_and_hides_controls_when_random() {
    let sess = Session { code: "MAP01".into(), token: "tok0".into(), seat: PlayerId(0) };
    let state = Arc::new(Mutex::new(lobby_view(
        "MAP01",
        1,
        vec!["Alice".into(), "Bob".into()],
        vec![TeamId(1), TeamId(2)],
        vec![PlayerColor::Red, PlayerColor::Blue],
        vec![None, None],
    )));
    let mut hold_poll = json_ok(&*state.lock().unwrap());
    hold_poll.delay = Duration::from_secs(30);

    let st_cfg = Arc::clone(&state);
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Alice".to_owned()),
    ]));
    let net = StubNetwork::new([
        (
            "http://127.0.0.1:8787/poll?code=MAP01&token=tok0&since=0".to_owned(),
            StubRoute::from(json_ok(&*state.lock().unwrap())),
        ),
        ("http://127.0.0.1:8787/poll?code=MAP01&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        (
            "POST http://127.0.0.1:8787/configure".to_owned(),
            StubRoute::Handler(Arc::new(move |req, reply| {
                let nsh_core::platform::HttpBody::Bytes(body_bytes) = &req.body else {
                    panic!("expected JSON bytes body");
                };
                let body: ConfigureRequest = serde_json::from_slice(body_bytes).unwrap();
                let mut mv = st_cfg.lock().unwrap();
                if let Some(sz) = body.map_size {
                    mv.settings.map_size = sz;
                }
                if let Some(sh) = body.map_shape {
                    mv.settings.map_shape = sh;
                }
                if let Some(a) = body.shrines {
                    mv.settings.shrines = a;
                }
                if let Some(a) = body.mines {
                    mv.settings.mines = a;
                }
                if let Some(a) = body.mills {
                    mv.settings.mills = a;
                }
                if let Some(wc) = body.win_condition {
                    mv.settings.win_condition = wc;
                }
                mv.settings = mv.settings.sanitized();
                if let Some(r) = body.random {
                    mv.random = r;
                }
                mv.version += 1;
                reply.send(json_ok(&*mv));
            })),
        ),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Island settings").unwrap();
    app.wait_for("Medium · Wild · No special sites").unwrap();

    // Win condition section is visible outside collapsible Island settings and sits ABOVE Players!
    let nodes = app.screen().layout_nodes();
    let win_box = by_test_id(&nodes, "win-condition-section").bounds;
    let players_box = by_test_id(&nodes, "players-section").bounds;
    let settings_box = by_test_id(&nodes, "island-settings-section").bounds;
    assert!(
        win_box.origin.y.0 + win_box.size.height.0 <= players_box.origin.y.0 + 2.0,
        "Win condition section must sit above Players section"
    );
    assert!(
        players_box.origin.y.0 + players_box.size.height.0 <= settings_box.origin.y.0 + 2.0,
        "Players section must be above Island settings"
    );

    // Collapsed by default: individual island setting rows are NOT visible.
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-size")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-mode")));

    // Select Dominion & pick from +10 / +15 / +20 / +25 / +30 directly without expanding Island settings!
    app.press("id:setting-win-condition-dominion").unwrap();
    app.wait_for("+10").unwrap();
    app.wait_for("+30").unwrap();
    app.press("id:setting-dominion-lead-+25").unwrap();
    app.wait_for("Outpost 1 · Town 2 · Castle 3 pts — win by leading every rival by +25 (Conquest also wins).").unwrap();
    app.press("id:setting-dominion-lead-+30").unwrap();
    app.wait_for("Outpost 1 · Town 2 · Castle 3 pts — win by leading every rival by +30 (Conquest also wins).").unwrap();

    // Switching to King of the Hill auto-enables Shrines even when Island settings are collapsed!
    app.press("id:setting-win-condition-king-of-hill").unwrap();
    app.wait_for("Medium · Wild · Few shrines").unwrap();
    assert_eq!(state.lock().unwrap().settings.shrines, Amount::Few);

    // Switch back to Conquest before testing Island settings expand/collapse.
    app.press("id:setting-win-condition-conquest").unwrap();
    app.press("id:island-settings-toggle").unwrap();
    app.wait_for("Lumber mills").unwrap();
    app.press("id:setting-shrines-off").unwrap();
    app.wait_for("Medium · Wild · No special sites").unwrap();

    let nodes = app.screen().layout_nodes();
    for row_id in ["setting-mode", "setting-size", "setting-shape", "setting-shrines", "setting-mines", "setting-mills"] {
        let _ = by_test_id(&nodes, row_id);
    }

    // Update Size -> L, Shape -> Isles -> Hex, Shrines -> Few -> summary updates dynamically!
    app.press("id:setting-size-l").unwrap();
    app.wait_for("Large · Wild · No special sites").unwrap();
    app.press("id:setting-shape-isles").unwrap();
    app.wait_for("Large · Isles · No special sites").unwrap();
    assert_eq!(state.lock().unwrap().settings.map_shape, MapShape::Isles);
    app.press("id:setting-shape-hex").unwrap();
    app.wait_for("Large · Hex · No special sites").unwrap();
    app.press("id:setting-shrines-few").unwrap();
    app.wait_for("Large · Hex · Few shrines").unwrap();
    assert_eq!(state.lock().unwrap().settings.map_size, MapSize::Large);
    assert_eq!(state.lock().unwrap().settings.map_shape, MapShape::Hex);
    assert_eq!(state.lock().unwrap().settings.shrines, Amount::Few);

    // Under King of the Hill, Shrines cannot be set to Off.
    app.press("id:setting-win-condition-king-of-hill").unwrap();
    let koth_nodes = app.screen().layout_nodes();
    assert!(!koth_nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-shrines-off")));

    // Toggle Random -> hides individual island configuration rows while keeping Victory & Custom/Random visible!
    app.press("id:setting-mode-random").unwrap();
    app.wait_for("Random · Revealed at match start").unwrap();
    let nodes = app.screen().layout_nodes();
    assert!(nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-win-condition")));
    assert!(nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-mode")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-size")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-shape")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("setting-shrines")));
}

#[test]
fn lobby_fits_mobile_without_scrolling_aligns_columns_and_constrains_desktop_width() {
    for (label, vp) in [("compact_phone", COMPACT_PHONE), ("phone", PHONE), ("desktop", DESKTOP)] {
        let sess = Session { code: "FIT4P".into(), token: "tok0".into(), seat: PlayerId(0) };
        let mv = lobby_view(
            "FIT4P",
            1,
            vec!["LongPlayerNameOne".into(), "Bob".into(), "Bot 1".into(), "Ruthless Bot 2".into()],
            vec![TeamId(1), TeamId(2), TeamId(1), TeamId(3)],
            vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White, PlayerColor::Purple],
            vec![None, None, Some(Style::Balanced), Some(Style::Ruthless)],
        );
        let mut hold_poll = json_ok(&mv);
        hold_poll.delay = Duration::from_secs(30);

        let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
        cfg.viewport = vp;
        cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        cfg.storage = Some(MemoryStorage::new([
            ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
            ("name".to_owned(), "LongPlayerNameOne".to_owned()),
        ]));
        let net = StubNetwork::new([
            ("http://127.0.0.1:8787/poll?code=FIT4P&token=tok0&since=0".to_owned(), StubRoute::from(json_ok(&mv))),
            ("http://127.0.0.1:8787/poll?code=FIT4P&token=tok0&since=*".to_owned(), StubRoute::from(hold_poll)),
        ])
        .with_clock(cfg.clock.clone());
        cfg.network = Some(Arc::new(net));

        let mut app = Headless::start(cfg).unwrap();
        app.first_render().unwrap();
        app.wait_for("FIT4P").unwrap();
        app.wait_for("Players (4/4)").unwrap();

        let nodes = app.screen().layout_nodes();
        let card = by_test_id(&nodes, "lobby-card").bounds;
        let start = by_test_id(&nodes, "start-match-button").bounds;
        let cancel = by_test_id(&nodes, "cancel-match-button").bounds;

        // 1. Entire lobby (with 4 players, settings collapsed) fits cleanly inside viewport without scrolling.
        assert!(
            card.origin.y.0 >= 0.0 && card.origin.y.0 + card.size.height.0 <= vp.height.0,
            "{label}: lobby card ({:?}) exceeds viewport height {}",
            card,
            vp.height.0
        );
        assert!(
            start.origin.y.0 + start.size.height.0 <= vp.height.0
                && cancel.origin.y.0 + cancel.size.height.0 <= vp.height.0,
            "{label}: match actions exceed viewport height {}",
            vp.height.0
        );

        // 2. Desktop width is constrained nicely.
        if vp == DESKTOP {
            assert!(
                card.size.width.0 <= 460.0,
                "desktop lobby card width {} should stay constrained",
                card.size.width.0
            );
        }

        // 3. Player rows are inline & column-aligned across all 4 players.
        let team_xs: Vec<f32> = (0..4).map(|i| by_test_id(&nodes, &format!("team-select-{i}")).bounds.origin.x.0).collect();
        for x in &team_xs {
            assert!((x - team_xs[0]).abs() <= 1.0, "{label}: team column misaligned: {team_xs:?}");
        }
        let color_xs: Vec<f32> = (0..4).map(|i| by_test_id(&nodes, &format!("player-color-{i}")).bounds.origin.x.0).collect();
        for x in &color_xs {
            assert!((x - color_xs[0]).abs() <= 1.0, "{label}: color column misaligned: {color_xs:?}");
        }
        let diff_2 = by_test_id(&nodes, "bot-style-select-2").bounds.origin.x.0;
        let diff_3 = by_test_id(&nodes, "bot-style-select-3").bounds.origin.x.0;
        assert!((diff_2 - diff_3).abs() <= 1.0, "{label}: difficulty column misaligned ({diff_2} vs {diff_3})");

        // Every player row remains compact and inline (single row height, no wrapping into multi-row cards).
        for i in 0..4 {
            let row = by_test_id(&nodes, &format!("player-row-{i}")).bounds;
            assert!(row.size.height.0 <= 48.0, "{label}: player row {i} too tall ({}px)", row.size.height.0);
        }

        // 4. Even after expanding Island settings on compact phone, Start match & Cancel match stay accessible!
        app.press("id:island-settings-toggle").unwrap();
        app.wait_for("Lumber mills").unwrap();
        let expanded_nodes = app.screen().layout_nodes();
        let start_exp = by_test_id(&expanded_nodes, "start-match-button").bounds;
        let cancel_exp = by_test_id(&expanded_nodes, "cancel-match-button").bounds;
        assert!(
            start_exp.origin.y.0 + start_exp.size.height.0 <= vp.height.0
                && cancel_exp.origin.y.0 + cancel_exp.size.height.0 <= vp.height.0,
            "{label}: match actions must remain accessible when Island settings are expanded"
        );
    }
}

#[test]
fn lobby_respects_guest_permissions_and_hides_host_only_controls() {
    let sess = Session { code: "GUST1".into(), token: "tok1".into(), seat: PlayerId(1) };
    let mut mv = lobby_view(
        "GUST1",
        1,
        vec!["Alice".into(), "Bob".into(), "Bot 1".into()],
        vec![TeamId(1), TeamId(2), TeamId(3)],
        vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White],
        vec![None, None, Some(Style::Ruthless)],
    );
    mv.seat = PlayerId(1);
    let mut hold_poll = json_ok(&mv);
    hold_poll.delay = Duration::from_secs(30);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.clock = Clock::manual(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000));
    cfg.storage = Some(MemoryStorage::new([
        ("session".to_owned(), serde_json::to_string(&sess).unwrap()),
        ("name".to_owned(), "Bob".to_owned()),
    ]));
    let net = StubNetwork::new([
        ("http://127.0.0.1:8787/poll?code=GUST1&token=tok1&since=0".to_owned(), StubRoute::from(json_ok(&mv))),
        ("http://127.0.0.1:8787/poll?code=GUST1&token=tok1&since=*".to_owned(), StubRoute::from(hold_poll)),
    ])
    .with_clock(cfg.clock.clone());
    cfg.network = Some(Arc::new(net));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("GUST1").unwrap();
    app.wait_for("Players (3/4)").unwrap();
    app.wait_for("Waiting for the host to start…").unwrap();
    app.wait_for("Leave match").unwrap();
    app.wait_for("(You)").unwrap();

    let nodes = app.screen().layout_nodes();
    // Guest cannot add/remove bots, edit host name, change bot difficulty, or change other seats' teams.
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("add-bot-button")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("remove-bot-2")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("bot-style-select-2")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("team-select-0")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("team-select-2")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("start-match-button")));
    assert!(!nodes.iter().any(|n| n.test_id.as_deref() == Some("cancel-match-button")));
    // Guest CAN pick their own team via compact dropdown.
    let _ = by_test_id(&nodes, "team-select-1");
    let _ = by_test_id(&nodes, "team-value-0");
    let _ = by_test_id(&nodes, "bot-style-value-2");
}
