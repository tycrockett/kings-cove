//! Integration and layout tests for the King's Cove opening screen:
//! discoverable Start Match for all players, purchase-to-host continuation,
//! local name persistence, profile/settings menus, and mobile-first fit.

use std::time::Duration;

use kings_cove_engine::{PlayerId, balance::Settings};
use kings_cove_protocol::{AccountView, AuthSessionView, CheckoutResponse, MatchView, OkResponse, Session};
use nsh_core::prelude::*;
use nsh_engine::{EngineConfig, Root};
use nsh_testing::{Headless, LayoutNode, MemoryStorage, StubNetwork, StubResponse};

const COMPACT_PHONE: Size<Points> = Size { width: Points(375.0), height: Points(667.0) };
const PHONE: Size<Points> = Size { width: Points(400.0), height: Points(820.0) };

fn json_ok(val: &impl serde::Serialize) -> StubResponse {
    let mut r = StubResponse::default();
    r.status = 200;
    r.body = serde_json::to_vec(val).unwrap();
    r
}

fn account(email: &str, owns_game: bool) -> AccountView {
    AccountView {
        email: email.into(),
        owns_game,
        is_admin: false,
        price_display: "$5".into(),
        checkout_enabled: true,
        apple_iap_enabled: true,
        google_iap_enabled: true,
        iap_product_id: Some(kings_cove_protocol::HOST_UNLOCK_PRODUCT_ID.into()),
        sent_gifts: vec![],
    }
}

fn lobby_view(code: &str, players: &[&str]) -> MatchView {
    MatchView {
        code: code.into(),
        version: 1,
        seat: PlayerId(0),
        players: players.iter().map(|s| (*s).to_owned()).collect(),
        teams: Vec::new(),
        colors: Vec::new(),
        factions: Vec::new(),
        game: None,
        ended: false,
        settings: Settings::default(),
        random: false,
        reactions: vec![],
        bots: vec![None; players.len()],
        can_undo: false,
        tournament: None,
        activity: None,
    }
}

fn screen_texts(app: &Headless) -> Vec<String> {
    app.screen()
        .layout_nodes()
        .into_iter()
        .filter_map(|n| n.text.map(|t| t.text.text.to_string()))
        .collect()
}

fn by_text<'a>(nodes: &'a [LayoutNode], needle: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.text.as_ref().is_some_and(|t| t.text.text.as_str() == needle))
        .unwrap_or_else(|| panic!("missing text node {needle:?}"))
}

fn by_test_id<'a>(nodes: &'a [LayoutNode], id: &str) -> &'a LayoutNode {
    nodes
        .iter()
        .find(|n| n.test_id.as_deref() == Some(id))
        .unwrap_or_else(|| panic!("missing test_id {id:?}"))
}

fn parent_of<'a>(nodes: &'a [LayoutNode], node: &LayoutNode) -> &'a LayoutNode {
    nodes.iter().find(|n| n.id == node.parent).unwrap_or_else(|| panic!("missing parent of {}", node.id))
}

#[test]
fn opening_screen_is_identical_for_all_players_and_fits_mobile_without_scrolling() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = COMPACT_PHONE;
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("King's Cove").unwrap();

    let texts = screen_texts(&app);
    assert!(texts.contains(&"King's Cove".to_owned()));
    assert!(texts.contains(&"Build, trade and defend an island".to_owned()));
    assert!(texts.contains(&"Start Match".to_owned()));
    assert!(texts.contains(&"Story Mode".to_owned()));
    assert!(texts.contains(&"Play Tutorial".to_owned()));
    assert!(texts.contains(&"Join Game".to_owned()));
    assert!(texts.contains(&"Resume Game".to_owned()));
    assert!(texts.contains(&"How to Play".to_owned()));

    // Clean main menu: no pricing, badges, locks, inputs, or version clutter.
    for forbidden in [
        "$5",
        "Host unlocked",
        "Free account",
        "Unlock",
        "Your name",
        "Join with a room code",
        "Switch from another device",
        "Read the rules",
    ] {
        assert!(
            !texts.iter().any(|t| t.contains(forbidden)),
            "unexpected text containing {forbidden:?} on opening screen: {texts:?}"
        );
    }
    assert!(
        !texts.iter().any(|t| t.starts_with("v0.")),
        "version/commit should be inside settings, not on opening screen: {texts:?}"
    );

    // Layout check: icons upper-right, title -> subtitle -> Start Match -> Play Tutorial -> Join Game -> Resume Game -> How to Play,
    // matching button widths, and all fitting within compact mobile height without scrolling.
    let nodes = app.screen().layout_nodes();
    let profile = by_test_id(&nodes, "profile-button");
    let settings = by_test_id(&nodes, "settings-button");
    let title = by_text(&nodes, "King's Cove");
    let subtitle = by_text(&nodes, "Build, trade and defend an island");
    let start_btn = parent_of(&nodes, by_text(&nodes, "Start Match"));
    let tutorial_btn = by_test_id(&nodes, "play-tutorial-button");
    let join_btn = parent_of(&nodes, by_text(&nodes, "Join Game"));
    let resume = by_text(&nodes, "Resume Game");
    let how_to_play = by_text(&nodes, "How to Play");

    assert!(profile.bounds.origin.x.0 > COMPACT_PHONE.width.0 * 0.5);
    assert!(settings.bounds.origin.x.0 > profile.bounds.origin.x.0);
    assert!(profile.bounds.origin.y.0 < 80.0 && settings.bounds.origin.y.0 < 80.0);
    assert!(title.bounds.origin.y.0 < subtitle.bounds.origin.y.0);
    assert!(subtitle.bounds.origin.y.0 < start_btn.bounds.origin.y.0);
    assert!(start_btn.bounds.origin.y.0 < tutorial_btn.bounds.origin.y.0);
    assert!(tutorial_btn.bounds.origin.y.0 < join_btn.bounds.origin.y.0);
    assert!((start_btn.bounds.size.width.0 - tutorial_btn.bounds.size.width.0).abs() <= 1.0);
    assert!((start_btn.bounds.size.width.0 - join_btn.bounds.size.width.0).abs() <= 1.0);
    assert!(join_btn.bounds.origin.y.0 < resume.bounds.origin.y.0);
    assert!(resume.bounds.origin.y.0 < how_to_play.bounds.origin.y.0);
    assert!(
        how_to_play.bounds.origin.y.0 + how_to_play.bounds.size.height.0 <= COMPACT_PHONE.height.0,
        "main menu should fit within compact mobile viewport without scrolling"
    );
}

#[test]
fn host_start_match_goes_straight_to_match_or_tournament_and_reuses_saved_name() {
    let session = Session { code: "ROOM1".into(), token: "tok0".into(), seat: PlayerId(0) };
    let lobby = lobby_view("ROOM1", &["Ada"]);

    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = COMPACT_PHONE;
    cfg.storage = Some(MemoryStorage::new([
        ("auth-token".to_owned(), "host-tok".to_owned()),
        ("name".to_owned(), "Ada".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/me".to_owned(), json_ok(&account("ada@example.com", true))),
        ("POST http://127.0.0.1:8787/create".to_owned(), json_ok(&session)),
        ("http://127.0.0.1:8787/poll?code=ROOM1&token=tok0&since=0".to_owned(), json_ok(&lobby)),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    let texts = screen_texts(&app);
    assert!(!texts.contains(&"Host unlocked".to_owned()));
    assert!(!texts.contains(&"ada@example.com".to_owned()));

    app.press("Start Match").unwrap();
    app.wait_for("Choose Game Mode").unwrap();
    app.wait_for("How will you play?").unwrap();
    app.wait_for("Match").unwrap();
    app.wait_for("Tournament").unwrap();
    let mode_texts = screen_texts(&app);
    assert!(mode_texts.contains(&"2–4 players · Single island".to_owned()));
    assert!(mode_texts.contains(&"5–16 players · Multi-round bracket".to_owned()));
    assert!(!mode_texts.contains(&"Your name".to_owned()));
    assert!(!mode_texts.iter().any(|t| t.contains("Hosting as")));
    assert!(!mode_texts.contains(&"Cancel".to_owned()));
    assert!(!mode_texts.iter().any(|t| t.contains('—')));

    // Upper-right close icon dismisses cleanly back to the main menu.
    app.press("id:close-host-button").unwrap();
    app.wait_for_gone("Choose Game Mode", Duration::from_secs(2)).unwrap();

    // Selecting Match creates the room and integrates host identity editing into the local player row.
    app.press("Start Match").unwrap();
    app.wait_for("Choose Game Mode").unwrap();
    app.press("Match").unwrap();
    app.wait_for("ROOM1").unwrap();
    app.wait_for("Match lobby").unwrap();
    app.wait_for("Ada").unwrap();
    app.wait_for("(You)").unwrap();
    assert!(!screen_texts(&app).iter().any(|t| t.contains("Hosting as")));
}

#[test]
fn choose_game_mode_dialog_layout_has_equal_weight_cards_and_no_overlap() {
    const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

    for (label, vp) in [("compact_phone", COMPACT_PHONE), ("phone", PHONE), ("wide", WIDE)] {
        let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
        cfg.viewport = vp;
        cfg.storage = Some(MemoryStorage::new([("auth-token".to_owned(), "host-tok".to_owned())]));
        cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
            "http://127.0.0.1:8787/me".to_owned(),
            json_ok(&account("ada@example.com", true)),
        )])));
        let mut app = Headless::start(cfg).unwrap();
        app.first_render().unwrap();
        app.wait_for("Start Match").unwrap();
        app.settle();

        app.press("Start Match").unwrap();
        app.wait_for("Choose Game Mode").unwrap();
        app.settle();

        let nodes = app.screen().layout_nodes();
        let close = by_test_id(&nodes, "close-host-button");
        let title = by_text(&nodes, "Choose Game Mode");
        let subtitle = by_text(&nodes, "How will you play?");
        let match_card = by_test_id(&nodes, "mode-card-match");
        let tourney_card = by_test_id(&nodes, "mode-card-tournament");

        // Compact centered card width matching Become a Host (<= 384pt).
        let expected_card_w = (vp.width.0 - 48.0).min(384.0);
        let expected_inner_w = expected_card_w - 40.0;
        assert!(
            (match_card.bounds.size.width.0 - expected_inner_w).abs() <= 4.0,
            "[{label}] Match card should span dialog inner width (~{expected_inner_w}), got {:?}",
            match_card.bounds
        );

        // Both mode cards carry equal visual weight (same width and height).
        assert!(
            (match_card.bounds.size.width.0 - tourney_card.bounds.size.width.0).abs() <= 1.0,
            "[{label}] mode cards must have matching widths: match={:?} tourney={:?}",
            match_card.bounds,
            tourney_card.bounds
        );
        assert!(
            (match_card.bounds.size.height.0 - tourney_card.bounds.size.height.0).abs() <= 1.0,
            "[{label}] mode cards must have matching heights: match={:?} tourney={:?}",
            match_card.bounds,
            tourney_card.bounds
        );

        // Close icon sits in the upper-right corner without overlapping the title.
        let card_right = (vp.width.0 + expected_card_w) / 2.0;
        assert!(
            close.bounds.origin.x.0 + close.bounds.size.width.0 <= card_right + 1.0
                && close.bounds.origin.x.0 > vp.width.0 * 0.5,
            "[{label}] close icon should be in upper-right of card: {:?}",
            close.bounds
        );
        assert!(
            title.bounds.origin.x.0 + title.bounds.size.width.0 <= close.bounds.origin.x.0
                || close.bounds.origin.y.0 + close.bounds.size.height.0 <= title.bounds.origin.y.0,
            "[{label}] close icon must not overlap title: close={:?}, title={:?}",
            close.bounds,
            title.bounds
        );

        // Vertical ordering and mobile fit.
        assert!(title.bounds.origin.y.0 < subtitle.bounds.origin.y.0);
        assert!(subtitle.bounds.origin.y.0 < match_card.bounds.origin.y.0);
        assert!(match_card.bounds.origin.y.0 < tourney_card.bounds.origin.y.0);
        assert!(
            tourney_card.bounds.origin.y.0 + tourney_card.bounds.size.height.0 <= vp.height.0 - 16.0,
            "[{label}] dialog should fit comfortably inside viewport: {:?}",
            tourney_card.bounds
        );
    }
}

#[test]
fn unpaid_start_match_opens_purchase_flow_continues_after_unlock_and_returns_home_on_cancel() {
    let unlocked = account("guest@example.com", true);
    let free = account("guest@example.com", false);
    let checkout_resp = CheckoutResponse { url: None, account: Some(unlocked.clone()) };

    // 1. Signed-out player: tapping Start Match opens the "Become a Host" purchase screen;
    //    close icon dismisses back to main menu; Unlock Hosting initiates auth then auto-checkouts.
    let mut cfg_out = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg_out.viewport = PHONE;
    cfg_out.storage = Some(MemoryStorage::new([("name".to_owned(), "Guest".to_owned())]));
    cfg_out.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/auth/start".to_owned(), json_ok(&OkResponse { ok: true })),
        (
            "POST http://127.0.0.1:8787/auth/verify".to_owned(),
            json_ok(&AuthSessionView { token: "new-tok".into(), account: free.clone(), gift_claimed: false }),
        ),
        ("POST http://127.0.0.1:8787/checkout/self".to_owned(), json_ok(&checkout_resp)),
    ])));
    let mut app_out = Headless::start(cfg_out).unwrap();
    app_out.first_render().unwrap();
    app_out.press("Start Match").unwrap();
    app_out.wait_for("Become a Host").unwrap();

    let texts = screen_texts(&app_out);
    for expected in [
        "Become a Host",
        "Bring your friends to King's Cove.",
        "$5",
        "One-time purchase. Yours forever.",
        "Host unlimited matches",
        "Play against bots",
        "Create tournaments",
        "Friends always join for free",
        "Unlock Hosting · $5",
        "Already purchased? Sign in",
        "Redeem a gift",
    ] {
        assert!(texts.contains(&expected.to_owned()), "missing {expected:?} in Become a Host dialog: {texts:?}");
    }
    assert!(!texts.contains(&"Cancel".to_owned()), "Cancel button should be replaced by upper-right close icon");
    assert!(!texts.iter().any(|t| t.contains('—')), "no em dashes allowed in UI: {texts:?}");

    // Upper-right close icon returns cleanly to main menu.
    app_out.press("id:close-paywall-button").unwrap();
    app_out.wait_for_gone("Become a Host", Duration::from_secs(2)).unwrap();
    app_out.wait_for("Start Match").unwrap();

    // Selecting Unlock Hosting while signed out initiates auth first, then continues automatically into checkout and hosting.
    app_out.press("Start Match").unwrap();
    app_out.wait_for("Unlock Hosting · $5").unwrap();
    app_out.press("Unlock Hosting · $5").unwrap();
    app_out.wait_for("Step 1 of 2 · Sign in").unwrap();
    app_out.wait_for("Sign in to continue").unwrap();
    app_out.type_text("you@example.com", "guest@example.com").unwrap();
    app_out.press("Send 6-digit code").unwrap();
    app_out.wait_for("Verify & continue to checkout").unwrap();
    app_out.type_text("123456", "123456").unwrap();
    app_out.press("Verify & continue to checkout").unwrap();

    // Automatically runs checkout and enters Match / Tournament hosting flow.
    app_out.wait_for("Match").unwrap();
    app_out.wait_for("Tournament").unwrap();

    // 2. Signed-in free player: tapping Start Match opens Become a Host; Unlock Hosting proceeds straight to checkout.
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([
        ("auth-token".to_owned(), "free-tok".to_owned()),
        ("name".to_owned(), "Guest".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/me".to_owned(), json_ok(&free)),
        ("POST http://127.0.0.1:8787/checkout/self".to_owned(), json_ok(&checkout_resp)),
    ])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    app.press("Start Match").unwrap();
    app.wait_for("Become a Host").unwrap();
    app.press("Unlock Hosting · $5").unwrap();

    // Automatically continues into the hosting flow after purchase succeeds.
    app.wait_for("Match").unwrap();
    app.wait_for("Tournament").unwrap();

    // 3. Already purchased? Sign in restores hosting and continues straight into Match / Tournament.
    let mut cfg_restore = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg_restore.viewport = PHONE;
    cfg_restore.storage = Some(MemoryStorage::new([("name".to_owned(), "Owner".to_owned())]));
    cfg_restore.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/auth/start".to_owned(), json_ok(&OkResponse { ok: true })),
        (
            "POST http://127.0.0.1:8787/auth/verify".to_owned(),
            json_ok(&AuthSessionView { token: "owner-tok".into(), account: unlocked.clone(), gift_claimed: false }),
        ),
    ])));
    let mut app_restore = Headless::start(cfg_restore).unwrap();
    app_restore.first_render().unwrap();
    app_restore.press("Start Match").unwrap();
    app_restore.wait_for("Already purchased? Sign in").unwrap();
    app_restore.press("Already purchased? Sign in").unwrap();
    app_restore.wait_for("Sign in").unwrap();
    assert!(!screen_texts(&app_restore).iter().any(|t| t.contains('—')));
    app_restore.type_text("you@example.com", "guest@example.com").unwrap();
    app_restore.press("Send 6-digit code").unwrap();
    app_restore.wait_for("Verify & sign in").unwrap();
    app_restore.type_text("123456", "123456").unwrap();
    app_restore.press("Verify & sign in").unwrap();
    app_restore.wait_for("Match").unwrap();
    app_restore.wait_for("Tournament").unwrap();

    // 4. Redeem a gift from Become a Host unlocks and continues into hosting.
    let mut cfg_gift = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg_gift.viewport = PHONE;
    cfg_gift.storage = Some(MemoryStorage::new([("name".to_owned(), "Guest".to_owned())]));
    cfg_gift.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/auth/start".to_owned(), json_ok(&OkResponse { ok: true })),
        (
            "POST http://127.0.0.1:8787/auth/verify".to_owned(),
            json_ok(&AuthSessionView { token: "gift-tok".into(), account: unlocked, gift_claimed: true }),
        ),
    ])));
    let mut app_gift = Headless::start(cfg_gift).unwrap();
    app_gift.first_render().unwrap();
    app_gift.press("Start Match").unwrap();
    app_gift.wait_for("Redeem a gift").unwrap();
    app_gift.press("Redeem a gift").unwrap();
    app_gift.type_text("you@example.com", "guest@example.com").unwrap();
    app_gift.press("Send 6-digit code").unwrap();
    app_gift.type_text("123456", "654321").unwrap();
    app_gift.press("Verify & sign in").unwrap();
    app_gift.wait_for("Match").unwrap();
    app_gift.wait_for("Tournament").unwrap();
}

#[test]
fn become_a_host_dialog_layout_is_compact_centered_and_mobile_first() {
    const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

    for (label, vp) in [("compact_phone", COMPACT_PHONE), ("phone", PHONE), ("wide", WIDE)] {
        let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
        cfg.viewport = vp;
        let mut app = Headless::start(cfg).unwrap();
        app.first_render().unwrap();
        app.press("Start Match").unwrap();
        app.wait_for("Become a Host").unwrap();
        app.settle();

        let nodes = app.screen().layout_nodes();
        let close = by_test_id(&nodes, "close-paywall-button");
        let title = by_text(&nodes, "Become a Host");
        let subtitle = by_text(&nodes, "Bring your friends to King's Cove.");
        let price = by_text(&nodes, "$5");
        let cadence = by_text(&nodes, "One-time purchase. Yours forever.");
        let benefit1 = by_text(&nodes, "Host unlimited matches");
        let benefit4 = by_text(&nodes, "Friends always join for free");
        let cta_text = by_text(&nodes, "Unlock Hosting · $5");
        let cta_btn = parent_of(&nodes, cta_text);
        let secondary = by_text(&nodes, "Already purchased? Sign in");
        let tertiary = by_text(&nodes, "Redeem a gift");

        // Card should be centered horizontally and compact (<= 384pt wide).
        let expected_card_w = (vp.width.0 - 48.0).min(384.0);
        let expected_btn_w = expected_card_w - 40.0;
        assert!(
            (cta_btn.bounds.size.width.0 - expected_btn_w).abs() <= 4.0,
            "[{label}] primary CTA should span card inner width (~{expected_btn_w}), got {:?}",
            cta_btn.bounds
        );

        // Close icon sits in the upper-right corner of the dialog card, above/right of the title.
        let card_right = (vp.width.0 + expected_card_w) / 2.0;
        assert!(
            close.bounds.origin.x.0 + close.bounds.size.width.0 <= card_right + 1.0
                && close.bounds.origin.x.0 > vp.width.0 * 0.5,
            "[{label}] close icon should be in upper-right of card (card_right={card_right}): {:?}",
            close.bounds
        );
        assert!(
            close.bounds.origin.y.0 < title.bounds.origin.y.0,
            "[{label}] close icon should sit near top of card above title: close={:?}, title={:?}",
            close.bounds,
            title.bounds
        );

        // Vertical hierarchy: title -> subtitle -> price -> cadence -> benefits -> CTA -> secondary -> tertiary.
        assert!(title.bounds.origin.y.0 < subtitle.bounds.origin.y.0);
        assert!(subtitle.bounds.origin.y.0 < price.bounds.origin.y.0);
        assert!(price.bounds.origin.y.0 < cadence.bounds.origin.y.0);
        assert!(cadence.bounds.origin.y.0 < benefit1.bounds.origin.y.0);
        assert!(benefit1.bounds.origin.y.0 < benefit4.bounds.origin.y.0);
        assert!(benefit4.bounds.origin.y.0 < cta_btn.bounds.origin.y.0);
        assert!(cta_btn.bounds.origin.y.0 < secondary.bounds.origin.y.0);
        assert!(secondary.bounds.origin.y.0 < tertiary.bounds.origin.y.0);

        // Entire dialog fits comfortably inside mobile viewport without scrolling.
        assert!(
            tertiary.bounds.origin.y.0 + tertiary.bounds.size.height.0 <= vp.height.0 - 16.0,
            "[{label}] dialog should fit comfortably inside viewport height {}: tertiary={:?}",
            vp.height.0,
            tertiary.bounds
        );

        // Horizontal centering of key elements.
        let cx = vp.width.0 / 2.0;
        for (name, node) in [
            ("title", title),
            ("price", price),
            ("cta_btn", cta_btn),
            ("secondary", secondary),
            ("tertiary", tertiary),
        ] {
            let node_cx = node.bounds.origin.x.0 + node.bounds.size.width.0 / 2.0;
            assert!(
                (node_cx - cx).abs() <= 4.0,
                "[{label}] {name} should be centered around {cx}, got {node_cx} ({:?})",
                node.bounds
            );
        }
    }
}

#[test]
fn stripe_checkout_return_continues_into_hosting_and_cancel_returns_home() {
    // 1. Returning from Stripe with ?checkout=self after clicking Start Match opens hosting flow.
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([
        ("auth-token".to_owned(), "tok".to_owned()),
        ("pending-host".to_owned(), "1".to_owned()),
        ("name".to_owned(), "Ada".to_owned()),
    ]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/me".to_owned(),
        json_ok(&account("ada@example.com", true)),
    )])));
    let mut app = Headless::start_at_page(cfg, "https://kingscove.app/?checkout=self").unwrap();
    app.first_render().unwrap();
    app.wait_for("Match").unwrap();
    app.wait_for("Tournament").unwrap();

    // 2. Returning with ?checkout=cancel stays on main menu without opening hosting flow.
    let mut cfg2 = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg2.viewport = PHONE;
    cfg2.storage = Some(MemoryStorage::new([
        ("auth-token".to_owned(), "tok".to_owned()),
        ("pending-host".to_owned(), "1".to_owned()),
    ]));
    cfg2.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/me".to_owned(),
        json_ok(&account("ada@example.com", false)),
    )])));
    let mut app2 = Headless::start_at_page(cfg2, "https://kingscove.app/?checkout=cancel").unwrap();
    app2.first_render().unwrap();
    app2.wait_for("Start Match").unwrap();
    app2.wait_for("Checkout canceled").unwrap();
    assert!(!screen_texts(&app2).contains(&"Tournament".to_owned()));
}

#[test]
fn profile_menu_shows_account_status_and_gifts() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([("auth-token".to_owned(), "free-tok".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/me".to_owned(),
        json_ok(&account("guest@example.com", false)),
    )])));

    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    assert!(!screen_texts(&app).contains(&"guest@example.com".to_owned()));

    app.press("id:profile-button").unwrap();
    app.wait_for("Profile").unwrap();
    app.wait_for("guest@example.com").unwrap();
    app.wait_for("Free account").unwrap();
    app.wait_for("Gift King's Cove to a friend").unwrap();
}

#[test]
fn join_reveals_code_and_only_asks_name_when_missing() {
    let session = Session { code: "JOIN1".into(), token: "tok1".into(), seat: PlayerId(1) };
    let lobby = lobby_view("JOIN1", &["Host", "Bob"]);

    // Case 1: no saved name -> asks for both room code and name.
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/join".to_owned(), json_ok(&session)),
        ("http://127.0.0.1:8787/poll?code=JOIN1&token=tok1&since=0".to_owned(), json_ok(&lobby)),
    ])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.press("Join Game").unwrap();
    app.wait_for("Room code").unwrap();
    app.wait_for("Your name").unwrap();
    app.type_text("CODE", "JOIN1").unwrap();
    app.type_text("Name", "Bob").unwrap();
    app.press("Join").unwrap();
    app.wait_for("JOIN1").unwrap();

    // Case 2: saved name + room link -> auto-opens Join without asking for name.
    let mut cfg2 = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg2.viewport = PHONE;
    cfg2.storage = Some(MemoryStorage::new([("name".to_owned(), "Bob".to_owned())]));
    cfg2.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("POST http://127.0.0.1:8787/join".to_owned(), json_ok(&session)),
        ("http://127.0.0.1:8787/poll?code=JOIN1&token=tok1&since=0".to_owned(), json_ok(&lobby)),
    ])));
    let mut app2 = Headless::start_at_page(cfg2, "https://kingscove.app/?room=JOIN1").unwrap();
    app2.first_render().unwrap();
    app2.wait_for("Room code").unwrap();
    assert!(!screen_texts(&app2).contains(&"Your name".to_owned()));
    app2.press("Join").unwrap();
    app2.wait_for("JOIN1").unwrap();
}

#[test]
fn settings_gear_holds_preferences_server_and_version_info() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("King's Cove").unwrap();

    app.press("id:settings-button").unwrap();
    app.wait_for("Settings").unwrap();
    app.wait_for("Player name").unwrap();
    app.wait_for("Sound effects").unwrap();
    app.wait_for("Music").unwrap();
    app.wait_for("Tips").unwrap();
    app.wait_for("Server").unwrap();

    let texts = screen_texts(&app);
    assert!(
        texts.iter().any(|t| t.starts_with(&format!("v{}", env!("CARGO_PKG_VERSION")))),
        "settings sheet should display version and commit info: {texts:?}"
    );
}

#[test]
fn modals_clamp_and_scroll_when_content_exceeds_viewport() {
    let short_phone = Size { width: Points(400.0), height: Points(420.0) };
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = short_phone;
    cfg.storage = Some(MemoryStorage::new([("auth-token".to_owned(), "tok".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([(
        "http://127.0.0.1:8787/me".to_owned(),
        json_ok(&account("ada@example.com", true)),
    )])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    // 1. Settings sheet (uses sheets::sheet) must clamp to viewport and actually scroll.
    app.press("id:settings-button").unwrap();
    app.wait_for("Player name").unwrap();
    app.settle();
    let before_y = by_text(&app.screen().layout_nodes(), "Player name").bounds.origin.y.0;
    app.scroll("Player name", px(120.0)).expect("Settings modal should scroll on short viewport");
    app.settle();
    let after_y = by_text(&app.screen().layout_nodes(), "Player name").bounds.origin.y.0;
    assert!(
        after_y < before_y - 20.0,
        "Settings content should move up on scroll: before={before_y}, after={after_y}"
    );
    app.press("Close").unwrap();
    app.wait_for_gone("Player name", Duration::from_secs(2)).unwrap();

    // 2. Profile sheet (uses sheets::sheet) must also scroll.
    app.press("id:profile-button").unwrap();
    app.wait_for("ada@example.com").unwrap();
    app.settle();
    let before_y = by_text(&app.screen().layout_nodes(), "ada@example.com").bounds.origin.y.0;
    app.scroll("ada@example.com", px(140.0)).expect("Profile modal should scroll on short viewport");
    app.settle();
    let after_y = by_text(&app.screen().layout_nodes(), "ada@example.com").bounds.origin.y.0;
    assert!(
        after_y < before_y - 20.0,
        "Profile content should move up on scroll: before={before_y}, after={after_y}"
    );
    app.press("Close").unwrap();
    app.wait_for_gone("ada@example.com", Duration::from_secs(2)).unwrap();

    // 3. Rulebook (How to Play) must scroll too.
    app.press("How to Play").unwrap();
    app.wait_for("Goal & Victory").unwrap();
    app.settle();
    let goal_before = by_text(&app.screen().layout_nodes(), "Goal & Victory").bounds.origin.y.0;
    app.scroll("Goal & Victory", px(160.0)).expect("Rulebook modal should scroll");
    app.settle();
    let goal_after = by_text(&app.screen().layout_nodes(), "Goal & Victory").bounds.origin.y.0;
    assert!(
        goal_after < goal_before - 20.0,
        "Rulebook content should move up on scroll: before={goal_before}, after={goal_after}"
    );
}

#[test]
fn profile_supports_in_app_account_deletion_with_email_confirmation() {
    let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
    cfg.viewport = PHONE;
    cfg.storage = Some(MemoryStorage::new([("auth-token".to_owned(), "tok".to_owned())]));
    cfg.network = Some(std::sync::Arc::new(StubNetwork::new([
        ("http://127.0.0.1:8787/me".to_owned(), json_ok(&account("ada@example.com", true))),
        ("POST http://127.0.0.1:8787/account/delete".to_owned(), json_ok(&OkResponse { ok: true })),
    ])));
    let mut app = Headless::start(cfg).unwrap();
    app.first_render().unwrap();
    app.wait_for("Start Match").unwrap();
    app.settle();

    app.press("id:profile-button").unwrap();
    app.wait_for("Delete account").unwrap();
    app.press("Delete account").unwrap();
    app.wait_for("Delete your account?").unwrap();
    app.type_text("Type your email to confirm", "ada@example.com").unwrap();
    app.press("Confirm delete").unwrap();
    app.wait_for("Account deleted.").unwrap();
}

#[test]
fn splash_emblem_is_unified_proportional_and_centered_across_mobile_and_desktop() {
    const NARROW_PHONE: Size<Points> = Size { width: Points(320.0), height: Points(568.0) };
    const WIDE: Size<Points> = Size { width: Points(1280.0), height: Points(800.0) };

    let mut base_sword_ratio: Option<f32> = None;
    for (name, vp) in [
        ("narrow_phone", NARROW_PHONE),
        ("compact_phone", COMPACT_PHONE),
        ("phone", PHONE),
        ("desktop", WIDE),
    ] {
        let mut cfg = EngineConfig::new(Root::of::<kings_cove_app::App>());
        cfg.viewport = vp;
        let mut app = Headless::start(cfg).unwrap();
        app.first_render().unwrap();
        app.wait_for("King's Cove").unwrap();
        app.settle();

        let nodes = app.screen().layout_nodes();
        let crown = by_test_id(&nodes, "splash-crown");
        let banner = by_test_id(&nodes, "splash-banner");
        let sword = by_test_id(&nodes, "splash-sword");
        let tagline = by_test_id(&nodes, "splash-tagline");
        let group = by_test_id(&nodes, "splash-group");
        let profile = by_test_id(&nodes, "profile-button");

        // Crown sits snugly against the banner (no large floating gap).
        let crown_bottom = crown.bounds.origin.y.0 + crown.bounds.size.height.0;
        let crown_to_banner = banner.bounds.origin.y.0 - crown_bottom;
        assert!(
            crown_to_banner <= 0.5,
            "[{name}] crown should sit tight against banner, got gap {crown_to_banner}"
        );

        // Sword width is ~60% of banner width and preserves its aspect ratio across viewports.
        let ratio = sword.bounds.size.width.0 / banner.bounds.size.width.0;
        assert!(
            (ratio - 0.59).abs() <= 0.04,
            "[{name}] sword width should be ~60% of banner width, got {ratio:.3} (sword={}, banner={})",
            sword.bounds.size.width.0,
            banner.bounds.size.width.0
        );
        let sword_aspect = sword.bounds.size.width.0 / sword.bounds.size.height.0;
        if let Some(expected_aspect) = base_sword_ratio {
            assert!(
                (sword_aspect - expected_aspect).abs() <= 0.5,
                "[{name}] sword aspect ratio drifted: expected {expected_aspect:.3}, got {sword_aspect:.3}"
            );
        } else {
            base_sword_ratio = Some(sword_aspect);
        }

        // Tight vertical progression: crown -> banner -> sword -> tagline.
        let banner_bottom = banner.bounds.origin.y.0 + banner.bounds.size.height.0;
        let sword_bottom = sword.bounds.origin.y.0 + sword.bounds.size.height.0;
        assert!(
            sword.bounds.origin.y.0 >= banner_bottom - 1.0 && sword.bounds.origin.y.0 - banner_bottom <= 6.0,
            "[{name}] tight spacing between banner and sword: gap={}",
            sword.bounds.origin.y.0 - banner_bottom
        );
        assert!(
            tagline.bounds.origin.y.0 >= sword_bottom - 1.0 && tagline.bounds.origin.y.0 - sword_bottom <= 8.0,
            "[{name}] tight spacing between sword and tagline: gap={}",
            tagline.bounds.origin.y.0 - sword_bottom
        );

        // Cohesive splash group is centered horizontally and vertically without clipping or overlapping top controls.
        let group_cx = group.bounds.origin.x.0 + group.bounds.size.width.0 * 0.5;
        let group_cy = group.bounds.origin.y.0 + group.bounds.size.height.0 * 0.5;
        assert!(
            (group_cx - vp.width.0 * 0.5).abs() <= 2.0,
            "[{name}] splash group not horizontally centered: cx={group_cx}, vp_mid={}",
            vp.width.0 * 0.5
        );
        assert!(
            (group_cy - vp.height.0 * 0.5).abs() <= 4.0,
            "[{name}] splash group not vertically centered: cy={group_cy}, vp_mid={}",
            vp.height.0 * 0.5
        );
        assert!(
            banner.bounds.origin.x.0 >= 0.0
                && banner.bounds.origin.x.0 + banner.bounds.size.width.0 <= vp.width.0,
            "[{name}] splash banner clips horizontally: {:?}",
            banner.bounds
        );
        let profile_bottom = profile.bounds.origin.y.0 + profile.bounds.size.height.0;
        assert!(
            group.bounds.origin.y.0 >= profile_bottom + 4.0,
            "[{name}] splash group overlaps top-right controls: group_y={}, profile_bottom={profile_bottom}",
            group.bounds.origin.y.0
        );
    }
}
