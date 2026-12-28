//! The client's state: the session, the latest server view, what the player
//! is doing on the board, and the animations events start. The server is
//! the only authority; the client sends actions and shows what comes back.

use std::{
    cell::Cell,
    future::Future,
    pin::Pin,
    rc::Rc,
    task::{Context as TaskContext, Poll},
    time::Duration,
};

use kings_cove_engine::{
    Action, ActionEconomyImpact, Blockade, Building, BuildingKind, CutsceneKind, Enchantment, Event, Faction, Game,
    InactiveReason, Item, ItemKind, LoggedEvent, MageSpellTarget, Phase, PlayerId, RepairTarget, Resource, Resources,
    Rng, Road, Robber, ScenarioGuidance, ScenarioId, ScenarioSpeaker, ScenarioState, Season, Spell, StoryCutscene,
    StructureKind, Target, TeamId, TileBuilding, TileId, Unit, UnitId, UnitKind, balance, bot::Style,
    scenario::HUMAN_SEAT,
};
use kings_cove_protocol::{
    AccountView, ActionRequest, ActivityKind, ActivityRequest, AddBotRequest, AdminGrantRequest, AuthSessionView,
    AuthStartRequest, AuthVerifyRequest, CheckoutGiftRequest, CheckoutResponse, CheckoutSelfRequest, ClaimRequest,
    ConfigureRequest, CreateRequest, DeleteAccountRequest, ErrorBody, HOST_UNLOCK_PRODUCT_ID, Handoff,
    IapRestoreAppleRequest, IapRestoreGoogleRequest, IapVerifyAppleRequest, IapVerifyGoogleRequest, IapVerifyResponse,
    JoinRequest, MatchView, OkResponse, ReactRequest, Reaction, RemoveBotRequest, ResendGiftRequest, SentReaction,
    Session, SessionRequest, SetBotStyleRequest, SetFactionRequest, SetTeamRequest, UpdateGiftRequest,
};
use nsh_core::{prelude::*, share::ShareRequest, storage::Storage};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    board::{self, Anim, AnimKind, Mood},
    fx::{self, Fx, FxKind},
    iap::{self, BillingMode},
    nudge::{self, Anchors, Nudge, Spots},
    palette,
    sound::{self, Cue},
};
use nsh_core::platform::Lifecycle;

/// How far behind the game queued effects may fall before they are dropped:
/// room for a turn passing, played move by move, and the next one's banner.
const MAX_BACKLOG_MS: f64 = 10_000.0;
/// Larger backlog budget when Spectator mode replays slowed-down bot turns.
const MAX_BACKLOG_SPECTATOR_MS: f64 = 120_000.0;
/// The longest one of another player's moves (or a bandit's, as the round
/// ends) holds the board before the next one plays (ms).
const MOVE_STEP_MS: f64 = 220.0;
/// Pacing between consecutive bot actions when Spectator mode is enabled (ms),
/// giving the camera and viewer time to follow each move, build, and attack.
const BOT_MOVE_STEP_MS: f64 = 900.0;
/// Duration multiplier applied to bot piece/combat/build animations in Spectator mode.
const BOT_ANIM_SCALE: f64 = 1.75;
/// Duration of the tap/selection focus ripple shown to spectators (ms).
const SPECTATOR_TAP_MS: f64 = 720.0;
/// The pause between the board settling and the next turn's banner (ms).
const SETTLE_MS: f64 = 120.0;
/// Extra beat after end-of-turn actions (like unit spawns) finish before
/// the camera glides back to center (ms).
const END_TURN_RECENTER_BEAT_MS: f64 = 380.0;
/// Time reserved for the recenter camera glide (`board::FLY_MS`) before the
/// next turn's banner sweeps in (ms).
const TURN_RECENTER_GLIDE_MS: f64 = 340.0;
/// Short beat after end-of-round animations settle before the next round's
/// first player banner sweeps in (ms).
const END_OF_ROUND_SETTLE_BEAT_MS: f64 = 240.0;
/// A roll's tiles light up one after another in an order drawn for the roll:
/// this far apart (ms), each up to `WAVE_JITTER_MS` late, so their badges
/// and pops never land together.
const WAVE_STEP_MS: f64 = 35.0;
/// How soon after a tile starts to wobble its badges (or its "Blocked")
/// show, and it pops (ms).
const YIELD_MS: f64 = 100.0;
/// The clock's period while something animates: every display frame, up to
/// 60 a second (a 120 Hz screen gets every other one).
const FRAME_MS: u64 = 16;
/// Its period while only ambient effects shimmer on the board: vsync-aligned
/// ~30 FPS (`33 ms`) so drifting clouds, bobbing boat, water splashes, and
/// pulsing selection brackets stay silky smooth with zero timer drift.
const SHIMMER_MS: u64 = 33;
/// Client-side timeout for long-poll requests (`POLL_SECONDS` + slack) so a
/// suspended/dropped iOS Safari socket can never hang the poll loop forever.
const POLL_TIMEOUT: Duration = Duration::from_secs(kings_cove_protocol::POLL_SECONDS + 15);
/// Client-side timeout for normal API requests (`/action`, `/create`, etc.)
/// so a dead mobile socket can never leave `busy` or `action_in_flight` stuck.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a reaction stays in the middle of the screen.
const REACTION_SHOW_MS: u64 = 2600;
/// How long a roll's "+x" badges stay on the player's resource cards.
pub const ROLL_GAIN_SHOW_MS: u64 = 5000;
/// Duration of the smooth visual crossfade when the global season changes (ms).
pub const SEASON_TRANSITION_MS: f64 = 1800.0;
const SERVER_KEY: &str = "server";
const SESSION_KEY: &str = "session";
const AUTH_TOKEN_KEY: &str = "auth-token";
const PENDING_HOST_KEY: &str = "pending-host";
const LAST_RESUME_KEY: &str = "last-resume";
const NAME_KEY: &str = "name";
const EFFECTS_KEY: &str = "sound-effects";
const MUSIC_KEY: &str = "music";
const TIPS_KEY: &str = "tips";
const SPECTATOR_KEY: &str = "spectator";
const DOCK_SIDE_KEY: &str = "dock-side";
const CAMPAIGN_COMPLETED_KEY: &str = "campaign-completed";
const CAMPAIGN_UNLOCK_ALL_KEY: &str = "campaign-unlock-all";
const SCENARIO_AUTOSAVE_KEY: &str = "scenario-autosave";
/// The server a fresh install talks to: `KC_SERVER_URL` when the app was
/// built (the published web build sets it), else this machine.
pub const DEFAULT_SERVER: &str = match option_env!("KC_SERVER_URL") {
    Some(url) if !url.is_empty() => url,
    _ => "http://127.0.0.1:8787",
};

/// Where the web client is published: room links from the other builds
/// open it. `KC_WEB_URL` when the app was built, else `https://kingscove.app/`.
pub const DEFAULT_WEB_URL: &str = match option_env!("KC_WEB_URL") {
    Some(url) if !url.is_empty() => url,
    _ => "https://kingscove.app/",
};
/// The query parameter of a room link that names its room.
const ROOM_PARAM: &str = "room";
/// The query parameter of a switch link that carries a single-use handoff code.
const RESUME_PARAM: &str = "resume";
/// The cache-busting query parameter added when reloading the web app.
const REFRESH_PARAM: &str = "_r";
/// The query parameter added by Stripe Checkout when returning to the app.
const CHECKOUT_PARAM: &str = "checkout";
/// The query parameter in gift emails that pre-fills the sign-in email.
const SIGNIN_PARAM: &str = "signin";

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_namespace = ["window", "location"])]
        fn assign(url: &str);
        #[wasm_bindgen(js_namespace = ["window", "location"])]
        fn replace(url: &str);
        #[wasm_bindgen(js_namespace = ["window", "location"])]
        fn reload();
    }

    pub fn reload_page(fresh_url: Option<&str>) {
        match fresh_url {
            Some(url) => replace(url),
            None => reload(),
        }
    }

    pub fn open_checkout(url: &str) {
        assign(url);
    }
}

fn open_checkout_url(url: &str) {
    #[cfg(target_arch = "wasm32")]
    web::open_checkout(url);
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = open_url(url);
    }
}

fn raw_query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split('#').next()?.split_once('?')?.1;
    query
        .split('&')
        .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name))
        .map(|(_, value)| url_decode(value.trim()))
        .filter(|value| !value.is_empty())
}

fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn link_with_param(page: Option<&str>, param: &str, value: &str) -> String {
    let page = page.filter(|p| p.starts_with("https://") || p.starts_with("http://")).unwrap_or(DEFAULT_WEB_URL);
    let base = page.split(['?', '#']).next().unwrap_or(page);
    format!("{base}?{param}={value}")
}

fn query_param(url: &str, name: &str) -> Option<String> {
    let query = url.split('#').next()?.split_once('?')?.1;
    query
        .split('&')
        .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name))
        .map(|(_, value)| value.trim().to_ascii_uppercase())
        .filter(|value| !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// A cache-busting address for reloading the web page and fetching the latest
/// deployed client (`index.html` and content-hashed bundles).
#[cfg(any(target_arch = "wasm32", test))]
pub fn refresh_url(page: Option<&str>, stamp: u64) -> Option<String> {
    let page = page.filter(|p| p.starts_with("https://") || p.starts_with("http://"))?;
    let base = page.split(['?', '#']).next().unwrap_or(page);
    Some(format!("{base}?{REFRESH_PARAM}={stamp}"))
}

/// A link into room `code`: the web client's own address (`page`, when it
/// is a web page) or [`DEFAULT_WEB_URL`], asking for the room.
pub fn room_link(page: Option<&str>, code: &str) -> String {
    link_with_param(page, ROOM_PARAM, code)
}

/// The room a link asks for, if any.
pub fn room_in_link(url: &str) -> Option<String> {
    query_param(url, ROOM_PARAM)
}

/// A link that resumes a seat on another device using single-use handoff `code`.
pub fn resume_link(page: Option<&str>, code: &str) -> String {
    link_with_param(page, RESUME_PARAM, code)
}

/// The handoff code a switch link carries, if any.
pub fn resume_in_link(url: &str) -> Option<String> {
    query_param(url, RESUME_PARAM)
}

/// What a tap on the board does next.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Idle,
    /// Highlighting all legal road edges for 1-tap road construction.
    Road,
    /// Highlighting all legal outpost corners for 1-tap outpost construction.
    Outpost,
    /// Aiming a global spell: for two-tile spells (`Lure`), the first tile once picked.
    Cast(Spell, Option<kings_cove_engine::TileId>),
    /// Aiming one of a mage's spells.
    MageSpell(UnitId, Spell),
    /// Selected unit on the board.
    Unit(UnitId),
    /// Inline 2-tap attack confirmation with live `CombatPreview`.
    ConfirmAttack(UnitId, Target),
    /// Inline 2-tap confirmation for stepping into an enemy ward.
    ConfirmWardMove(UnitId, TileId),
    /// Multi-selected interactive friendly units stacked on a tile (`None` = all, `Some(kind)` = all of that type).
    TileUnits(TileId, Option<UnitKind>),
    /// Inline 2-tap attack confirmation for a stacked group of units on a tile.
    ConfirmGroupAttack(TileId, Option<UnitKind>, Target),
    /// Inline 2-tap ward-entry confirmation for a stacked group of units on a tile.
    ConfirmGroupWardMove(TileId, Option<UnitKind>, TileId),
}

/// Active tab inside the trade composer drawer.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum TradeTab {
    #[default]
    Players,
    Bank,
    Recurring,
}

/// Something the player tapped to look at.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Inspect {
    Tile(kings_cove_engine::TileId),
    Vertex(kings_cove_engine::VertexId),
    Edge(kings_cove_engine::EdgeId),
}

/// Which edge of the screen the in-game dock is anchored to.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DockSide {
    #[default]
    Bottom,
    Left,
    Right,
}

impl DockSide {
    pub fn is_side(self) -> bool {
        !matches!(self, DockSide::Bottom)
    }

    pub fn label(self) -> &'static str {
        match self {
            DockSide::Bottom => "Bottom",
            DockSide::Left => "Left",
            DockSide::Right => "Right",
        }
    }

    fn as_key(self) -> &'static str {
        match self {
            DockSide::Bottom => "bottom",
            DockSide::Left => "left",
            DockSide::Right => "right",
        }
    }

    fn from_key(s: &str) -> Self {
        match s {
            "left" => DockSide::Left,
            "right" => DockSide::Right,
            _ => DockSide::Bottom,
        }
    }
}

/// How much of the screen the HUD covers, in points, as laid out: the top
/// bar from the top edge, the action strip (above the bottom dock or at the
/// bottom of the map when side-docked), the bottom dock height, and the
/// sidebar width (when side-docked). Zero until measured.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Hud {
    pub top: f32,
    pub strip: f32,
    pub dock: f32,
    pub side_w: f32,
}

impl Hud {
    pub fn measured(&self, side: DockSide) -> bool {
        self.top > 0.0 && if side.is_side() { self.side_w > 0.0 } else { self.dock > 0.0 }
    }
}

/// A match mutation queued to run sequentially against the server.
#[derive(Clone)]
enum Queued {
    Act(Action),
    Undo,
}

/// The game menu, and which choice it is asking the player to confirm.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Menu {
    Closed,
    Open,
    SwitchDevice,
    ConfirmForfeit,
    ConfirmLeave,
    ConfirmEnd,
}

/// State of an in-game device handoff request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HandoffState {
    #[default]
    Idle,
    Loading,
    Ready(Handoff),
    Failed(String),
}

/// Which account/paywall modal sheet is open on the home screen.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum AccountModal {
    #[default]
    Closed,
    SignIn,
    VerifyCode,
    Account,
    Paywall,
}

/// Which progressive-disclosure sheet is open on the home screen.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum HomeModal {
    #[default]
    Closed,
    Host,
    Join,
    Resume,
    Settings,
}

/// Which host action the user tapped before being prompted to sign in or unlock.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PendingHostAction {
    Choose,
    Match,
    Tournament,
}

/// Why the email sign-in modal was opened, so copy and post-verify routing
/// clearly distinguish authentication from payment and gift redemption.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SignInPurpose {
    #[default]
    Account,
    Purchase,
    Restore,
    RestoreIap,
    RedeemGift,
}

/// Resources the player received from turn-start harvesting, shown as "+x"
/// badges on their resource cards for [`ROLL_GAIN_SHOW_MS`] after the board's
/// gain bubbles finish. `seq` advances on every display so identical
/// back-to-back gains still pop in afresh.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct RollGains {
    pub seq: u64,
    pub resources: Resources,
}

#[derive(Copy, Clone, Default)]
struct RollGainsGen {
    /// Bumped on leave or backlog drop to cancel pending show timers.
    cancel: u64,
    /// Bumped on every show or leave so an older hide timer never clears a newer badge.
    shown: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CameraStep {
    /// Pan to follow another player's action while Spectator mode is enabled.
    Follow(TileId),
    /// Recenter the whole island after a turn ends (always allowed).
    Recenter,
}

#[derive(Copy, Clone, Debug)]
struct ScheduledCameraStep {
    at: f64,
    step: CameraStep,
}

/// Local client-side runtime for a solo scenario / tutorial match.
struct LocalScenarioRuntime {
    state: ScenarioState,
    game: Game,
    rng: Rng,
    version: u64,
    undo_snapshot: Option<(Game, ScenarioState)>,
}

/// Serializable mid-chapter Story Mode autosave snapshot stored in client `Storage`.
#[derive(Clone, Serialize, Deserialize)]
struct SavedScenario {
    state: ScenarioState,
    game: Game,
    rng: Rng,
    #[serde(default)]
    from_tutorial: bool,
}

impl SavedScenario {
    fn is_valid(&self) -> bool {
        matches!(self.game.phase, Phase::Playing)
            && !self.game.board.tiles.is_empty()
            && !self.game.players.is_empty()
            && !self.state.ai_styles.is_empty()
            && self.game.current.index() < self.game.players.len()
    }
}

fn load_saved_scenario() -> Option<SavedScenario> {
    let raw = Storage::get_item(SCENARIO_AUTOSAVE_KEY)?;
    let saved = serde_json::from_str::<SavedScenario>(&raw).ok()?;
    saved.is_valid().then_some(saved)
}

/// Active reactive character bark displayed during a scenario.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveScenarioBark {
    pub seq: u64,
    pub speaker: ScenarioSpeaker,
    pub line: String,
    pub started_ms: f64,
}

/// Active Story Mode dialogue cinematic (pre-chapter intro or climax outro).
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveStoryCutscene {
    pub scene: StoryCutscene,
    pub index: usize,
    /// Timestamp (ms) when the current beat's typewriter reveal began (`0.0` = fully revealed).
    pub started_ms: f64,
}

#[derive(Clone, Debug)]
struct DeferredScenarioTurnUi {
    guidance: ScenarioGuidance,
    expand_card: bool,
    restart_typewriter: bool,
    achievements: Vec<(String, usize, usize)>,
    bark: Option<(ScenarioSpeaker, String)>,
}

/// Staged next-objective transition showing strictly 1 thing at a time:
///   1. Board action lands cleanly (~450ms)
///   2. Achievement toast shines alone (~900ms, or tap to advance)
///   3. Character bark (Halvar/Torsten) pops alone and pauses until closed via `✕`
///   4. Next objective commits: camera glides, Old Torsten opens, next hint appears.
#[derive(Clone, Debug)]
struct PendingScenarioBeat {
    guidance: ScenarioGuidance,
    expand_card: bool,
    restart_typewriter: bool,
    achievements: Vec<(String, usize, usize)>,
    bark: Option<(ScenarioSpeaker, String)>,
    focus_tile: Option<TileId>,
    waiting_for_achievement: bool,
    waiting_for_bark: bool,
}

/// Active celebratory achievement toast shown when a scenario objective is completed.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenarioAchievement {
    pub seq: u64,
    pub title: String,
    pub completed: usize,
    pub total: usize,
    pub started_ms: f64,
}

#[derive(Copy, Clone)]
pub struct AppState {
    pub server: Signal<String>,
    pub name: Signal<String>,
    pub session: Signal<Option<Session>>,
    pub view: Signal<Option<MatchView>>,
    pub toast: Signal<Option<String>>,
    pub mode: Signal<Mode>,
    pub inspect: Signal<Option<Inspect>>,
    /// How much of the screen the HUD covers, as laid out.
    pub hud: Signal<Hud>,
    /// Which edge of the screen the in-game dock is anchored to.
    pub dock_side: Signal<DockSide>,
    /// Target edge highlighted while the player drags the dock to re-anchor it.
    pub dock_drag: Signal<Option<DockSide>>,
    /// The tile the board is zoomed in on; `None` shows the whole island.
    /// Write it with `look_at`.
    pub focus: Signal<Option<TileId>>,
    pub busy: Signal<bool>,
    pub connected: Signal<bool>,
    pub anims: Signal<Vec<Anim>>,
    /// Screen-wide effects: turn banners, item reveals, mana bursts, confetti.
    pub fx: Signal<Vec<Fx>>,
    /// Milliseconds, ticking while animations run.
    pub clock: Signal<f64>,
    /// Nothing on the board is still playing out: moves, finds and
    /// fights shown, turn banners aside.
    pub settled: Signal<bool>,
    /// Timed board-state keyframes played in lockstep with queued animations
    /// so items, HP bars, buildings, units, and spells mutate when their
    /// animations reach them instead of snapping to `after` at turn start.
    replay: Stored<ReplayTimeline>,
    /// Bumped whenever the active replay keyframe advances or replay finishes,
    /// letting coarse UI layers (`ground_key`, HUD turn/event strips) refresh
    /// on discrete visual transitions without subscribing to 60 fps `clock`.
    pub replay_step: Signal<u64>,
    /// The HUD's Spells chip stays hollow while the big mana drop fills and
    /// flies into it.
    pub mana_refilling: Signal<bool>,
    mana_until: Stored<f64>,
    /// When the last queued effect's beat ends (ms): later ones follow it.
    fx_cursor: Stored<f64>,
    /// When the badges of resources the player just collected rise, so the
    /// inventory can bounce as they do (ms).
    pub gains_at: Stored<f64>,
    /// Resources received from the latest turn harvest, shown as "+x" badges on
    /// the player's resource cards after the harvest bubbles finish.
    pub roll_gains: Signal<RollGains>,
    roll_gains_gen: Stored<RollGainsGen>,
    /// Selected resource card whose lightweight contextual breakdown popover is open.
    pub economy_resource: Signal<Option<Resource>>,
    /// Hovered action card's recurring economy impact, previewed live on the resource bar.
    pub economy_preview: Signal<Option<ActionEconomyImpact>>,
    /// Whether the tray is showing the Build picker sub-view (`Road`, `Outpost`).
    pub build_open: Signal<bool>,
    /// Whether the tray is showing the Units picker sub-view.
    pub units_open: Signal<bool>,
    /// Units the local player chose to hold (skip in ready-unit counts) for this turn only.
    pub held_units: Signal<Vec<UnitId>>,
    pub trade_open: Signal<bool>,
    pub trade_tab: Signal<TradeTab>,
    pub trade_bank_pick: Signal<Option<Resource>>,
    /// The offer being put together, kept while the composer is closed so a
    /// declined offer can be sweetened and sent again.
    pub trade_give: Signal<Resources>,
    pub trade_want: Signal<Resources>,
    pub trade_to: Signal<Option<PlayerId>>,
    /// Draft for a recurring trade agreement proposal.
    pub recurring_give: Signal<Resources>,
    pub recurring_want: Signal<Resources>,
    pub recurring_to: Signal<Option<PlayerId>>,
    /// A counter being put together to the open offer, as the maker would see
    /// it: what they give and what they get.
    pub counter: Signal<Option<(Resources, Resources)>>,
    pub history_open: Signal<bool>,
    /// Compact seasonal info popover opened by tapping the HUD season indicator.
    pub season_open: Signal<bool>,
    /// Turn briefing modal dismissed for `(round, seat)`.
    pub briefing_dismissed: Signal<Option<(u32, PlayerId)>>,
    /// Active visual season transition `(from, to, start_ms)` for smooth terrain crossfading.
    pub season_transition: Signal<Option<(Season, Season, f64)>>,
    /// Everyone's chips, dropped below the active player's.
    pub players_open: Signal<bool>,
    /// The row of reactions to pick from.
    pub reactions_open: Signal<bool>,
    /// Reactions showing beside their senders' chips right now.
    pub reactions_shown: Signal<Vec<SentReaction>>,
    /// The `seq` of the latest reaction seen; `None` before the first view.
    last_reaction: Stored<Option<u64>>,
    pub menu: Signal<Menu>,
    /// Single-use switch code state shown in the "Switch device" menu card.
    pub handoff: Signal<HandoffState>,
    pub rules_open: Signal<bool>,
    pub spellbook_open: Signal<bool>,
    /// Open mage upgrade modal for this mage unit.
    pub mage_upgrade: Signal<Option<UnitId>>,
    /// Confirmation modal when pressing End Turn while meaningful actions remain.
    pub confirm_end_turn: Signal<bool>,
    /// True once the player taps "View map" on the full-screen Victory screen so
    /// they can pan/zoom/inspect the final board and reopen stats anytime.
    pub victory_dismissed: Signal<bool>,
    /// The room or switch code was just copied: the card says so for a moment.
    pub code_copied: Signal<bool>,
    /// The room or switch link was just copied, where there is no share sheet.
    pub link_copied: Signal<bool>,
    /// The room code typed on the home screen, or a room link's.
    pub join_code: Signal<String>,
    /// The switch code typed on the home screen to resume on this device.
    pub resume_code: Signal<String>,
    /// Bearer token for the signed-in account, if any (joining matches needs none).
    pub auth_token: Signal<Option<String>>,
    /// Signed-in account profile, ownership flag, and sent gifts.
    pub account: Signal<Option<AccountView>>,
    /// Open account/sign-in/paywall sheet on the home screen.
    pub account_modal: Signal<AccountModal>,
    /// Context for why the sign-in modal was opened.
    pub sign_in_purpose: Signal<SignInPurpose>,
    /// Open host/join/resume/settings sheet on the home screen.
    pub home_modal: Signal<HomeModal>,
    pub auth_email: Signal<String>,
    pub auth_code: Signal<String>,
    pub gift_email: Signal<String>,
    pub gift_message: Signal<String>,
    pub admin_email: Signal<String>,
    pub admin_message: Signal<String>,
    /// Gift ID currently being edited to fix a typo'd email.
    pub editing_gift_id: Signal<Option<String>>,
    /// Replacement email text while editing a pending gift.
    pub editing_gift_email: Signal<String>,
    /// Localized price returned by StoreKit / Google Play Billing on mobile.
    pub store_price: Signal<Option<String>>,
    /// Whether the inline account-deletion confirmation form is expanded.
    pub deleting_account: Signal<bool>,
    /// Email typed to confirm permanent account deletion.
    pub delete_confirm_email: Signal<String>,
    pending_host: Signal<Option<PendingHostAction>>,
    /// The player's sound settings: effects, and music during a match.
    pub effects_on: Signal<bool>,
    pub music_on: Signal<bool>,
    /// Whether tips pop up over the dock.
    pub tips_on: Signal<bool>,
    /// Whether Spectator mode follows other players' taps/highlights/camera
    /// during their turns and slows down bot turn animations (default: on).
    pub spectator_on: Signal<bool>,
    /// Last observed `TurnActivity::seq` from another active player.
    last_activity_seq: Stored<u64>,
    /// Last `(focus, kind)` sent via `POST /activity` to avoid duplicate posts.
    last_sent_activity: Stored<Option<(Option<TileId>, ActivityKind)>>,
    /// Scheduled camera steps (Spectator follow pans and post-turn recenters)
    /// executed in lockstep with `tick(now)`.
    camera_steps: Stored<Vec<ScheduledCameraStep>>,
    /// One-shot allowance for tap-to-focus camera zoom/pan: armed only when a player's
    /// turn starts or when they explicitly click **Recenter** (`recenter()`), and
    /// consumed on the first focus so small maps never re-pan on every tile tap.
    tap_focus_armed: Stored<bool>,
    /// Timestamp until which live remote `TurnActivity` pans/highlights are
    /// deferred so end-of-turn actions, recentering, end-of-round resolution,
    /// and turn banners play uninterrupted.
    camera_hold_until: Stored<f64>,
    /// True when a fresh remote `TurnActivity` arrived during `camera_hold_until`
    /// or replay and should automatically resume once the hold clears.
    deferred_remote_activity: Stored<bool>,
    /// True when the viewer manually panned/zoomed/inspected during a turn so
    /// live follow pauses until the next turn-end `Recenter` resumes it.
    spectator_paused_until_recenter: Stored<bool>,
    /// The tip showing over the dock, if any.
    pub nudge: Signal<Option<Nudge>>,
    /// Where the tips' anchors were laid out.
    pub spots: Signal<Spots>,
    /// The elements tips point at, for their overlays to follow.
    pub anchors: Anchors,
    /// The tips already shown this turn.
    seen_nudges: Stored<Vec<Nudge>>,
    /// Tips about something that just happened, waiting for the showing one
    /// to go, highest priority first.
    pending_nudges: Stored<Vec<Nudge>>,
    /// Latest authoritative view received from the server (used for rollback
    /// and polling version tracking while optimistic actions are in flight).
    server_view: Stored<Option<MatchView>>,
    /// Queued player actions waiting to be sent sequentially to the server.
    pending_actions: Stored<Vec<Queued>>,
    /// Whether an action/undo HTTP request from `pending_actions` is in flight.
    action_in_flight: Stored<bool>,
    /// Number of silent lobby mutation requests (`configure`, `set_faction`, etc.)
    /// currently in flight so background polls do not overwrite optimistic lobby edits.
    lobby_pending: Stored<u32>,
    /// Tournament view selection: `None` follows our active pod, `Some(0)`
    /// shows the bracket screen, `Some(id)` spectates pod `id`.
    pub watch_pod: Signal<Option<u32>>,
    last_watching_pod: Stored<Option<u32>>,
    last_tournament_round: Stored<Option<usize>>,
    last_seq: Stored<Option<u64>>,
    /// Bumped on `leave()` / `enter()` so in-flight actions and handoffs from a
    /// previous session are ignored without being broken by `poll()` restarts.
    session_generation: Stored<u64>,
    poll_generation: Stored<u64>,
    poll_task: Stored<Option<Spawned<()>>>,
    /// The interval ticking `clock`, with its period (ms) and liveness flag.
    ticker: Stored<Option<(u64, Spawned<()>, Rc<Cell<bool>>)>>,
    /// Active local solo scenario / tutorial runtime (no server session required).
    local_scenario: Stored<Option<LocalScenarioRuntime>>,
    /// Reactive mirror of whether a local solo scenario is active (`Screen` routing & UI).
    pub active_scenario: Signal<Option<ScenarioId>>,
    /// True when the active Chapter 1 run was launched from the Home screen's standalone
    /// **Play Tutorial** button (instead of from the Story Mode Campaign Sea-Chart).
    pub scenario_from_tutorial: Signal<bool>,
    /// True when the Story Mode 15-chapter Campaign Sea-Chart screen is open.
    pub campaign_open: Signal<bool>,
    /// Chapters completed locally in Story Mode (persisted in client storage).
    pub campaign_completed: Signal<Vec<ScenarioId>>,
    /// When true, all 15 Story Mode chapters can be launched in any order.
    pub campaign_unlock_all: Signal<bool>,
    /// Currently highlighted chapter on the Campaign Sea-Chart.
    pub campaign_selected: Signal<ScenarioId>,
    /// Autosaved in-progress Story Mode chapter and round `(ScenarioId, round)`, if any.
    pub scenario_autosave_info: Signal<Option<(ScenarioId, u32)>>,
    /// Live objective & non-intrusive hint state for the active scenario.
    pub scenario_guidance: Signal<Option<ScenarioGuidance>>,
    /// Whether Old Torsten's guide card below the objective chip is expanded.
    pub scenario_guide_expanded: Signal<bool>,
    /// Timestamp (ms) when the current Torsten dialogue line began its typewriter reveal.
    pub scenario_guide_started_ms: Signal<f64>,
    /// Whether the scenario's full objective checklist drawer is expanded.
    pub scenario_checklist_open: Signal<bool>,
    /// Brief hold while Torsten's card animates collapsing into the top pill, so the
    /// next dock tooltip (e.g., Road/Outpost) pops right after the collapse completes.
    pub scenario_hud_hint_hold: Signal<bool>,
    scenario_hint_hold_seq: Stored<u64>,
    /// Deferred tutorial objective focus tile queued when a rival turn replay or
    /// turn banner is still playing, so the camera glides onto the active unit/tile
    /// right when the player's turn settles.
    pending_scenario_focus: Stored<Option<TileId>>,
    /// True while a rival turn replay or the "Your turn!" banner is playing,
    /// hiding the tutorial objective overlay, NPC card, and hints until the
    /// player's turn banner finishes.
    pub scenario_turn_waiting: Signal<bool>,
    pending_scenario_deferred: Stored<Option<DeferredScenarioTurnUi>>,
    /// True during the brief breathing beat right after a tutorial action completes,
    /// hiding stale/upcoming tooltips while the board animation and achievement land.
    pub scenario_beat_active: Signal<bool>,
    scenario_beat_seq: Stored<u64>,
    pending_scenario_beat: Stored<Option<PendingScenarioBeat>>,
    /// Active achievement banner popped when an objective completes.
    pub scenario_achievement: Signal<Option<ScenarioAchievement>>,
    scenario_achievement_seq: Stored<u64>,
    scenario_achievement_queue: Stored<Vec<(String, usize, usize)>>,
    /// Active reactive character bark (Halvar / Torsten), auto-dismissed after a short beat.
    pub scenario_bark: Signal<Option<ActiveScenarioBark>>,
    scenario_bark_seq: Stored<u64>,
    /// Active Story Mode intermediary dialogue cinematic (pre-battle intro or climax outro).
    pub scenario_cutscene: Signal<Option<ActiveStoryCutscene>>,
    /// Guard so a chapter's post-victory outro cinematic triggers at most once per match.
    scenario_outro_shown: Stored<bool>,
    /// Batch of prefetched sprite URIs drawn into a hidden 1×1 canvas on web to
    /// warm `nsh.js`'s decoded `canvasImage` cache before gameplay draws them.
    pub sprite_warm_batch: Signal<Vec<&'static str>>,
    /// True once the 4 painterly ground texture PNGs are warmed and ready for `draw_ground`.
    pub ground_sprites_ready: Signal<bool>,
    /// The app's own scope: requests, polls and timers live as long as the
    /// app, not as long as the button that started them.
    pub(crate) root: Owner,
}

pub fn now_ms() -> f64 {
    thread_local! {
        static ORIGIN: std::cell::Cell<Option<nsh_core::time::Instant>> = const { std::cell::Cell::new(None) };
    }
    let now = nsh_core::time::now();
    let origin = ORIGIN.with(|cell| match cell.get() {
        Some(o) if now >= o => o,
        _ => {
            cell.set(Some(now));
            now
        }
    });
    // Offset by 1_000_000 ms so positive-timestamp sentinels (`> 0.0`) always hold
    // while remaining strictly monotonic (immune to OS wall-clock NTP/DST jumps).
    1_000_000.0 + now.saturating_duration_since(origin).as_secs_f64() * 1000.0
}

impl AppState {
    pub fn new() -> Self {
        let session = Storage::get_item(SESSION_KEY).and_then(|s| serde_json::from_str::<Session>(&s).ok());
        let auth_token = Storage::get_item(AUTH_TOKEN_KEY).filter(|t| !t.trim().is_empty());
        let campaign_completed: Vec<ScenarioId> = Storage::get_item(CAMPAIGN_COMPLETED_KEY)
            .map(|raw| raw.split(',').filter_map(ScenarioId::from_slug).collect())
            .unwrap_or_default();
        let campaign_unlock_all = Storage::get_item(CAMPAIGN_UNLOCK_ALL_KEY).as_deref() == Some("on");
        let saved_scenario_info = load_saved_scenario().map(|s| (s.state.id, s.game.round));
        let default_chapter = saved_scenario_info
            .map(|(id, _)| id)
            .or_else(|| ScenarioId::ALL.into_iter().find(|id| !campaign_completed.contains(id)))
            .unwrap_or(ScenarioId::Episode1);
        let state = AppState {
            server: signal(if cfg!(debug_assertions) {
                Storage::get_item(SERVER_KEY).unwrap_or_else(|| DEFAULT_SERVER.to_owned())
            } else {
                DEFAULT_SERVER.to_owned()
            }),
            name: signal(Storage::get_item(NAME_KEY).unwrap_or_default()),
            session: signal(session.clone()),
            view: signal(None),
            toast: signal(None),
            mode: signal(Mode::Idle),
            inspect: signal(None),
            hud: signal(Hud::default()),
            dock_side: signal(
                Storage::get_item(DOCK_SIDE_KEY).as_deref().map(DockSide::from_key).unwrap_or(DockSide::Bottom),
            ),
            dock_drag: signal(None),
            focus: signal(None),
            busy: signal(false),
            connected: signal(true),
            anims: signal(Vec::new()),
            fx: signal(Vec::new()),
            clock: signal(now_ms()),
            settled: signal(true),
            replay: stored(ReplayTimeline::default()),
            replay_step: signal(0),
            mana_refilling: signal(false),
            mana_until: stored(0.0),
            fx_cursor: stored(0.0),
            gains_at: stored(0.0),
            roll_gains: signal(RollGains::default()),
            roll_gains_gen: stored(RollGainsGen::default()),
            economy_resource: signal(None),
            economy_preview: signal(None),
            build_open: signal(false),
            units_open: signal(false),
            held_units: signal(Vec::new()),
            trade_open: signal(false),
            trade_tab: signal(TradeTab::Players),
            trade_bank_pick: signal(None),
            trade_give: signal(Resources::ZERO),
            trade_want: signal(Resources::ZERO),
            trade_to: signal(None),
            recurring_give: signal(Resources::ZERO),
            recurring_want: signal(Resources::ZERO),
            recurring_to: signal(None),
            counter: signal(None),
            history_open: signal(false),
            season_open: signal(false),
            briefing_dismissed: signal(None),
            season_transition: signal(None),
            players_open: signal(false),
            reactions_open: signal(false),
            reactions_shown: signal(Vec::new()),
            last_reaction: stored(None),
            menu: signal(Menu::Closed),
            handoff: signal(HandoffState::Idle),
            rules_open: signal(false),
            spellbook_open: signal(false),
            mage_upgrade: signal(None),
            confirm_end_turn: signal(false),
            victory_dismissed: signal(false),
            code_copied: signal(false),
            link_copied: signal(false),
            join_code: signal(String::new()),
            resume_code: signal(String::new()),
            auth_token: signal(auth_token.clone()),
            account: signal(None),
            account_modal: signal(AccountModal::Closed),
            sign_in_purpose: signal(SignInPurpose::Account),
            home_modal: signal(HomeModal::Closed),
            auth_email: signal(String::new()),
            auth_code: signal(String::new()),
            gift_email: signal(String::new()),
            gift_message: signal(String::new()),
            admin_email: signal(String::new()),
            admin_message: signal(String::new()),
            editing_gift_id: signal(None),
            editing_gift_email: signal(String::new()),
            store_price: signal(None),
            deleting_account: signal(false),
            delete_confirm_email: signal(String::new()),
            pending_host: signal(None),
            effects_on: signal(Storage::get_item(EFFECTS_KEY).as_deref() != Some("off")),
            music_on: signal(Storage::get_item(MUSIC_KEY).as_deref() != Some("off")),
            tips_on: signal(Storage::get_item(TIPS_KEY).as_deref() != Some("off")),
            spectator_on: signal(Storage::get_item(SPECTATOR_KEY).as_deref() != Some("off")),
            last_activity_seq: stored(0),
            last_sent_activity: stored(None),
            camera_steps: stored(Vec::new()),
            tap_focus_armed: stored(true),
            camera_hold_until: stored(0.0),
            deferred_remote_activity: stored(false),
            spectator_paused_until_recenter: stored(false),
            nudge: signal(None),
            spots: signal(Spots::default()),
            anchors: Anchors::new(),
            seen_nudges: stored(Vec::new()),
            pending_nudges: stored(Vec::new()),
            server_view: stored(None),
            pending_actions: stored(Vec::new()),
            action_in_flight: stored(false),
            lobby_pending: stored(0),
            watch_pod: signal(None),
            last_watching_pod: stored(None),
            last_tournament_round: stored(None),
            last_seq: stored(None),
            session_generation: stored(0),
            poll_generation: stored(0),
            poll_task: stored(None),
            ticker: stored(None),
            local_scenario: stored(None),
            active_scenario: signal(None),
            scenario_from_tutorial: signal(false),
            campaign_open: signal(false),
            campaign_completed: signal(campaign_completed),
            campaign_unlock_all: signal(campaign_unlock_all),
            campaign_selected: signal(default_chapter),
            scenario_autosave_info: signal(saved_scenario_info),
            scenario_guidance: signal(None),
            scenario_guide_expanded: signal(true),
            scenario_guide_started_ms: signal(0.0),
            scenario_checklist_open: signal(false),
            scenario_hud_hint_hold: signal(false),
            scenario_hint_hold_seq: stored(0),
            pending_scenario_focus: stored(None),
            scenario_turn_waiting: signal(false),
            pending_scenario_deferred: stored(None),
            scenario_beat_active: signal(false),
            scenario_beat_seq: stored(0),
            pending_scenario_beat: stored(None),
            scenario_achievement: signal(None),
            scenario_achievement_seq: stored(0),
            scenario_achievement_queue: stored(Vec::new()),
            scenario_bark: signal(None),
            scenario_bark_seq: stored(0),
            scenario_cutscene: signal(None),
            scenario_outro_shown: stored(false),
            sprite_warm_batch: signal(Vec::new()),
            ground_sprites_ready: signal(!cfg!(target_arch = "wasm32")),
            root: Owner::current(),
        };
        crate::sprites::start_preload(state.root, state.sprite_warm_batch, state.ground_sprites_ready);
        if session.is_some() {
            state.poll();
        }
        if auth_token.is_some() {
            state.refresh_account(true);
        }
        // A switch link claims the seat; a room link fills in the code to join;
        // checkout/signin query params refresh ownership or open sign-in.
        let this = state;
        state.root.run(|| {
            spawn(async move {
                if let Some(url) = app_url().await {
                    this.handle_incoming_url(&url);
                }
            });
            // Listen for Universal Links, Android App Links, and `kingscove://`
            // deep links arriving while the app is already open.
            spawn(async move {
                loop {
                    let url = next_url_scheme_open().await;
                    if !url.is_empty() {
                        this.handle_incoming_url(&url);
                    }
                }
            });
            // Fetch localized App Store / Google Play price on mobile builds.
            if iap::billing_mode().is_native_iap() {
                spawn(async move {
                    if let Some(price) = iap::fetch_display_price(HOST_UNLOCK_PRODUCT_ID).await {
                        this.store_price.set(Some(price));
                    }
                });
            }
        });
        sound::set_effects(state.effects_on.get_untracked());
        state.root.run(|| spawn(sound::load()));
        state
    }

    /// Processes a launch URL or runtime deep link (`https://kingscove.app/?...`
    /// or `kingscove://?...`).
    pub fn handle_incoming_url(&self, url: &str) {
        if let Some(code) = resume_in_link(url) {
            if let Some(base) = url.split(['?', '#']).next().filter(|b| !b.is_empty()) {
                let _ = set_app_url(base);
            }
            if Storage::get_item(LAST_RESUME_KEY).as_deref() != Some(code.as_str()) {
                self.claim(code);
            }
            return;
        }
        if let Some(code) = room_in_link(url) {
            self.join_code.set(code);
            self.home_modal.set(HomeModal::Join);
            return;
        }
        if let Some(checkout_kind) = raw_query_param(url, CHECKOUT_PARAM) {
            if let Some(base) = url.split(['?', '#']).next().filter(|b| !b.is_empty()) {
                let _ = set_app_url(base);
            }
            match checkout_kind.as_str() {
                "self" | "gift" => self.poll_after_checkout(checkout_kind),
                "cancel" => {
                    Storage::remove_item(PENDING_HOST_KEY);
                    self.pending_host.set(None);
                    self.account_modal.set(AccountModal::Closed);
                    self.show_error("Checkout canceled".to_owned());
                }
                _ => {}
            }
            return;
        }
        if let Some(email) = raw_query_param(url, SIGNIN_PARAM) {
            if let Some(base) = url.split(['?', '#']).next().filter(|b| !b.is_empty()) {
                let _ = set_app_url(base);
            }
            self.auth_email.set(email);
            if self.auth_token.get_untracked().is_none() {
                self.account_modal.set(AccountModal::SignIn);
            }
            return;
        }
        if query_param(url, REFRESH_PARAM).is_some()
            && let Some(base) = url.split(['?', '#']).next().filter(|b| !b.is_empty())
        {
            let _ = set_app_url(base);
        }
    }

    pub fn game(&self) -> Option<Game> {
        self.view.with(|v| v.as_ref().and_then(|v| v.game.clone()))
    }

    /// True while a visual replay timeline is still playing out board mutations.
    pub fn is_replaying(&self, now: f64) -> bool {
        self.replay.with(|r| r.is_active(now))
    }

    /// Returns the round number currently resolving its end-of-round phase
    /// (between the last player's turn and the next round's turn banner), if any.
    pub fn end_of_round_at(&self, now: f64) -> Option<u32> {
        self.replay.with(|r| r.end_of_round_at(now))
    }

    /// True while a turn-end recenter, end-of-round sequence, or turn banner is
    /// holding back live remote `TurnActivity` pans and board highlights.
    pub fn is_camera_held(&self, now: f64) -> bool {
        now < self.camera_hold_until.get()
    }

    /// Runs `f` against the authoritative `MatchView` paired with the board state
    /// synchronized to `now` (replaying queued opponent/bot mutations in step with
    /// their animations, then snapping to the live `mv.game` once caught up).
    pub fn with_display_game<R>(&self, now: f64, f: impl FnOnce(&MatchView, &Game) -> R) -> Option<R> {
        self.view.with(|v| {
            let mv = v.as_ref()?;
            let live = mv.game.as_ref()?;
            Some(self.replay.with(|r| f(mv, r.game_at(now).unwrap_or(live))))
        })
    }

    /// Same as [`with_display_game`] without tracking `self.view` reactively.
    pub fn with_display_game_untracked<R>(&self, now: f64, f: impl FnOnce(&MatchView, &Game) -> R) -> Option<R> {
        self.view.with_untracked(|v| {
            let mv = v.as_ref()?;
            let live = mv.game.as_ref()?;
            Some(self.replay.with(|r| f(mv, r.game_at(now).unwrap_or(live))))
        })
    }

    fn clear_replay(&self) {
        let had = self.replay.with(|r| {
            let non_empty = !r.frames.is_empty();
            r.clear();
            non_empty
        });
        if had {
            self.replay_step.update(|s| *s = s.wrapping_add(1));
        }
    }

    fn advance_replay(&self, now: f64) -> bool {
        let (active, changed) = self.replay.with(|r| r.advance(now));
        if changed {
            self.replay_step.update(|s| *s = s.wrapping_add(1));
        }
        active
    }

    pub fn seat(&self) -> Option<PlayerId> {
        self.view.with(|v| v.as_ref().map(|v| v.seat))
    }

    /// True when viewing a tournament room.
    pub fn is_tournament(&self) -> bool {
        self.view.with(|v| v.as_ref().is_some_and(|v| v.tournament.is_some()))
    }

    /// True when viewing a board read-only (spectating another pod or after
    /// forfeiting the current pod).
    pub fn is_spectating(&self) -> bool {
        self.view.with(|v| {
            let Some(v) = v.as_ref() else { return false };
            if v.tournament.as_ref().is_some_and(|t| t.spectating) {
                return true;
            }
            v.game.as_ref().is_some_and(|g| g.is_inactive_player(v.seat))
        })
    }

    /// Puts the room code on the clipboard, to paste into a message.
    pub fn copy_code(&self, code: String) {
        set_clipboard(code);
        self.code_copied.set(true);
        let copied = self.code_copied;
        self.root.run(|| set_timeout(Duration::from_millis(1800), move || copied.set(false)));
    }

    /// Shares a link into room `code` through the system's share sheet (a
    /// message, mail, another app); where there is none, or it fails, puts
    /// the link on the clipboard.
    pub fn share_room(&self, code: String) {
        self.share_link(room_link, code.clone(), format!("Join my King's Cove match! Room code: {code}"));
    }

    /// Shares a single-use switch link for handoff `code` through the system's
    /// share sheet, falling back to the clipboard.
    pub fn share_handoff(&self, code: String) {
        self.share_link(resume_link, code.clone(), format!("Resume my King's Cove match! Switch code: {code}"));
    }

    fn share_link(&self, build: fn(Option<&str>, &str) -> String, code: String, text: String) {
        let this = *self;
        self.root.run(|| {
            spawn(async move {
                let link = build(app_url().await.as_deref(), &code);
                if share_available().await {
                    let request = ShareRequest::new().title("King's Cove").text(text).url(link.clone());
                    if share(request).await.is_ok() {
                        return;
                    }
                }
                set_clipboard(link);
                this.link_copied.set(true);
                let copied = this.link_copied;
                this.root.run(|| set_timeout(Duration::from_millis(1800), move || copied.set(false)));
            })
        });
    }

    pub fn show_error(&self, message: String) {
        self.toast_message(message);
    }

    pub fn dismiss_briefing(&self) {
        let key = self.view.with_untracked(|v| {
            let mv = v.as_ref()?;
            let g = mv.game.as_ref()?;
            Some((g.round, mv.seat))
        });
        if let Some(k) = key {
            self.briefing_dismissed.set(Some(k));
        }
    }

    pub fn toast_message(&self, message: String) {
        self.toast.set(Some(message.clone()));
        let toast = self.toast;
        self.root.run(|| {
            set_timeout(Duration::from_millis(2800), move || {
                if toast.get_untracked().as_deref() == Some(message.as_str()) {
                    toast.set(None);
                }
            })
        });
    }

    /// Smoothly interpolated visual theme for `current` season at timestamp `now`.
    pub fn current_season_theme(&self, current: Season, now: f64) -> palette::SeasonTheme {
        if let Some((from, to, start)) = self.season_transition.get_untracked()
            && to == current
            && now < start + SEASON_TRANSITION_MS
        {
            let t = crate::art::ease_in_out(((now - start) / SEASON_TRANSITION_MS).clamp(0.0, 1.0) as f32);
            return palette::SeasonTheme::lerp(
                palette::SeasonTheme::for_season(from),
                palette::SeasonTheme::for_season(to),
                t,
            );
        }
        palette::SeasonTheme::for_season(current)
    }

    fn base(&self) -> String {
        self.server.get_untracked().trim().trim_end_matches('/').to_owned()
    }

    // ----- Account, Paywall & Gifting -----

    pub fn open_home_modal(&self, modal: HomeModal) {
        self.close_account_modal();
        self.home_modal.set(modal);
    }

    pub fn close_home_modal(&self) {
        self.home_modal.set(HomeModal::Closed);
    }

    pub fn set_name(&self, name: String) {
        let _ = Storage::set_item(NAME_KEY, &name);
        self.name.set(name);
    }

    pub fn set_server(&self, server: String) {
        let trimmed = server.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            let _ = Storage::set_item(SERVER_KEY, trimmed);
        }
        self.server.set(server);
    }

    pub fn open_start_match(&self) {
        self.home_modal.set(HomeModal::Closed);
        if self.auth_token.with_untracked(Option::is_some)
            && self.account.with_untracked(|a| a.as_ref().is_some_and(|a| a.owns_game))
        {
            self.pending_host.set(None);
            self.sign_in_purpose.set(SignInPurpose::Account);
            self.account_modal.set(AccountModal::Closed);
            self.home_modal.set(HomeModal::Host);
            return;
        }
        self.pending_host.set(Some(PendingHostAction::Choose));
        self.sign_in_purpose.set(SignInPurpose::Account);
        self.account_modal.set(AccountModal::Paywall);
        if self.auth_token.with_untracked(Option::is_some) && self.account.with_untracked(Option::is_none) {
            self.refresh_account(true);
        }
    }

    /// Starts the hosting purchase flow: proceeds directly to checkout if
    /// already signed in, or initiates email authentication first and then
    /// continues automatically into checkout.
    pub fn begin_host_purchase(&self) {
        if self.auth_token.with_untracked(Option::is_some) {
            self.start_self_checkout();
        } else {
            self.sign_in_purpose.set(SignInPurpose::Purchase);
            self.account_modal.set(AccountModal::SignIn);
        }
    }

    /// Opens email sign-in from the hosting unlock screen for restoring an
    /// existing purchase or redeeming a gift.
    pub fn begin_sign_in(&self, purpose: SignInPurpose) {
        self.sign_in_purpose.set(purpose);
        self.account_modal.set(AccountModal::SignIn);
    }

    fn continue_pending_host(&self, action: PendingHostAction) {
        Storage::remove_item(PENDING_HOST_KEY);
        self.pending_host.set(None);
        self.sign_in_purpose.set(SignInPurpose::Account);
        self.account_modal.set(AccountModal::Closed);
        match action {
            PendingHostAction::Choose => self.home_modal.set(HomeModal::Host),
            PendingHostAction::Match => self.create(self.name.get_untracked()),
            PendingHostAction::Tournament => self.create_tournament(self.name.get_untracked()),
        }
    }

    pub fn open_account_modal(&self) {
        self.home_modal.set(HomeModal::Closed);
        Storage::remove_item(PENDING_HOST_KEY);
        self.pending_host.set(None);
        self.sign_in_purpose.set(SignInPurpose::Account);
        if self.auth_token.get_untracked().is_some() {
            self.account_modal.set(AccountModal::Account);
            self.refresh_account(true);
        } else {
            self.account_modal.set(AccountModal::SignIn);
        }
    }

    pub fn close_account_modal(&self) {
        Storage::remove_item(PENDING_HOST_KEY);
        self.pending_host.set(None);
        self.sign_in_purpose.set(SignInPurpose::Account);
        self.editing_gift_id.set(None);
        self.editing_gift_email.set(String::new());
        self.deleting_account.set(false);
        self.delete_confirm_email.set(String::new());
        self.account_modal.set(AccountModal::Closed);
    }

    /// Price shown on the Host Unlock button: localized App Store / Play price on
    /// mobile when available, else the server-provided display price.
    pub fn display_price(&self) -> String {
        if let Some(p) = self.store_price.get() {
            return p;
        }
        self.account.with(|a| a.as_ref().map(|a| a.price_display.clone())).unwrap_or_else(|| "$5".to_owned())
    }

    /// True when the current platform's purchase rail is enabled on the server.
    pub fn purchase_enabled_for_account(acct: &AccountView) -> bool {
        match iap::billing_mode() {
            BillingMode::WebStripe => acct.checkout_enabled,
            BillingMode::AppleIap => acct.apple_iap_enabled,
            BillingMode::GooglePlayIap => acct.google_iap_enabled,
        }
    }

    fn iap_product_id(&self) -> String {
        self.account
            .with_untracked(|a| a.as_ref().and_then(|a| a.iap_product_id.clone()))
            .unwrap_or_else(|| HOST_UNLOCK_PRODUCT_ID.to_owned())
    }

    pub fn refresh_account(&self, silent: bool) {
        let Some(token) = self.auth_token.get_untracked() else {
            self.account.set(None);
            return;
        };
        let (this, base) = (*self, self.base());
        self.root.run(|| {
            spawn(async move {
                match get_auth::<AccountView>(&base, "/me", &token).await {
                    Ok(acct) => {
                        let owns = acct.owns_game;
                        this.account.set(Some(acct));
                        if owns
                            && this.account_modal.get_untracked() == AccountModal::Paywall
                            && let Some(action) = this.pending_host.get_untracked()
                        {
                            this.continue_pending_host(action);
                        }
                    }
                    Err((401, _)) => {
                        this.clear_auth();
                        if !silent {
                            this.show_error("Session expired; please sign in again".to_owned());
                        }
                    }
                    Err((_, msg)) => {
                        if !silent {
                            this.show_error(msg);
                        }
                    }
                }
            })
        });
    }

    fn clear_auth(&self) {
        Storage::remove_item(AUTH_TOKEN_KEY);
        self.auth_token.set(None);
        self.account.set(None);
        self.editing_gift_id.set(None);
        self.editing_gift_email.set(String::new());
        self.deleting_account.set(false);
        self.delete_confirm_email.set(String::new());
    }

    pub fn start_sign_in(&self) {
        let email = self.auth_email.get_untracked().trim().to_owned();
        if email.is_empty() {
            self.show_error("Enter your email address".to_owned());
            return;
        }
        let _ = Storage::set_item(SERVER_KEY, self.base());
        let (this, base) = (*self, self.base());
        self.request(
            async move { post::<_, OkResponse>(&base, "/auth/start", &AuthStartRequest { email }).await },
            move |_| {
                this.auth_code.set(String::new());
                this.account_modal.set(AccountModal::VerifyCode);
                this.show_error("Check your email for a 6-digit code".to_owned());
            },
        );
    }

    pub fn verify_sign_in(&self) {
        let email = self.auth_email.get_untracked().trim().to_owned();
        let code = self.auth_code.get_untracked().trim().to_owned();
        let (this, base) = (*self, self.base());
        self.request(
            async move { post::<_, AuthSessionView>(&base, "/auth/verify", &AuthVerifyRequest { email, code }).await },
            move |sess| {
                let _ = Storage::set_item(AUTH_TOKEN_KEY, &sess.token);
                this.auth_token.set(Some(sess.token));
                let owns = sess.account.owns_game;
                let can_purchase = Self::purchase_enabled_for_account(&sess.account);
                this.account.set(Some(sess.account));
                this.auth_code.set(String::new());
                if sess.gift_claimed {
                    this.show_error("Gift claimed! Hosting is unlocked.".to_owned());
                }
                let purpose = this.sign_in_purpose.get_untracked();
                this.sign_in_purpose.set(SignInPurpose::Account);
                if owns {
                    match this.pending_host.get_untracked() {
                        Some(action) => this.continue_pending_host(action),
                        None => this.account_modal.set(AccountModal::Account),
                    }
                    return;
                }
                match purpose {
                    SignInPurpose::Purchase => {
                        this.account_modal.set(AccountModal::Paywall);
                        if can_purchase {
                            this.start_self_checkout();
                        } else {
                            this.show_error("Online checkout is coming soon.".to_owned());
                        }
                    }
                    SignInPurpose::Restore => {
                        this.account_modal.set(AccountModal::Paywall);
                        this.show_error("No host purchase found for this email.".to_owned());
                    }
                    SignInPurpose::RestoreIap => {
                        this.account_modal.set(AccountModal::Paywall);
                        this.restore_store_purchases();
                    }
                    SignInPurpose::RedeemGift => {
                        this.account_modal.set(AccountModal::Paywall);
                        this.show_error("No pending gift found for this email.".to_owned());
                    }
                    SignInPurpose::Account => {
                        if this.pending_host.get_untracked().is_some() {
                            this.account_modal.set(AccountModal::Paywall);
                        } else {
                            this.account_modal.set(AccountModal::Account);
                        }
                    }
                }
            },
        );
    }

    pub fn sign_out(&self) {
        let token = self.auth_token.get_untracked();
        let base = self.base();
        self.clear_auth();
        self.close_account_modal();
        if let Some(token) = token {
            self.root.run(|| {
                spawn(async move {
                    let _ = post_auth::<_, OkResponse>(&base, "/auth/logout", &token, &serde_json::json!({})).await;
                })
            });
        }
    }

    pub fn start_self_checkout(&self) {
        let Some(token) = self.auth_token.get_untracked() else {
            self.sign_in_purpose.set(SignInPurpose::Purchase);
            self.account_modal.set(AccountModal::SignIn);
            return;
        };
        match iap::billing_mode() {
            BillingMode::AppleIap => {
                self.start_apple_iap_purchase(token);
                return;
            }
            BillingMode::GooglePlayIap => {
                self.start_google_iap_purchase(token);
                return;
            }
            BillingMode::WebStripe => {}
        }
        if self.pending_host.get_untracked().is_some() {
            let _ = Storage::set_item(PENDING_HOST_KEY, "1");
        }
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let return_url = app_url().await.unwrap_or_else(|| DEFAULT_WEB_URL.to_owned());
                let res = post_auth::<_, CheckoutResponse>(
                    &base,
                    "/checkout/self",
                    &token,
                    &CheckoutSelfRequest { return_url },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(resp) => {
                        if let Some(acct) = resp.account {
                            this.finish_host_unlock(acct);
                        } else if let Some(url) = resp.url {
                            open_checkout_url(&url);
                        }
                    }
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.sign_in_purpose.set(SignInPurpose::Purchase);
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    fn finish_host_unlock(&self, acct: AccountView) {
        let owns = acct.owns_game;
        self.account.set(Some(acct));
        self.show_error("Hosting unlocked!".to_owned());
        if owns && let Some(action) = self.pending_host.get_untracked() {
            self.continue_pending_host(action);
        } else {
            Storage::remove_item(PENDING_HOST_KEY);
            self.account_modal.set(AccountModal::Closed);
        }
    }

    fn start_apple_iap_purchase(&self, token: String) {
        let (this, base, product_id) = (*self, self.base(), self.iap_product_id());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let purchase = match iap::purchase_apple(&product_id).await {
                    Ok(p) => p,
                    Err(msg) => {
                        this.busy.set(false);
                        this.show_error(msg);
                        return;
                    }
                };
                let res = post_auth::<_, IapVerifyResponse>(
                    &base,
                    "/iap/apple/verify",
                    &token,
                    &IapVerifyAppleRequest {
                        signed_transaction: purchase.signed_transaction,
                        product_id: purchase.product_id,
                    },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(resp) => {
                        iap::finish_apple_transaction(purchase.transaction_id);
                        this.finish_host_unlock(resp.account);
                    }
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.sign_in_purpose.set(SignInPurpose::RestoreIap);
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    fn start_google_iap_purchase(&self, token: String) {
        let (this, base, product_id) = (*self, self.base(), self.iap_product_id());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let purchase = match iap::purchase_google(&product_id).await {
                    Ok(p) => p,
                    Err(msg) => {
                        this.busy.set(false);
                        this.show_error(msg);
                        return;
                    }
                };
                let res = post_auth::<_, IapVerifyResponse>(
                    &base,
                    "/iap/google/verify",
                    &token,
                    &IapVerifyGoogleRequest {
                        purchase_token: purchase.purchase_token,
                        product_id: purchase.product_id,
                        order_id: purchase.order_id,
                    },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(resp) => this.finish_host_unlock(resp.account),
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.sign_in_purpose.set(SignInPurpose::RestoreIap);
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    /// Restores existing Apple App Store or Google Play purchases into the
    /// signed-in King's Cove account (prompting sign-in first if needed).
    pub fn restore_store_purchases(&self) {
        let Some(token) = self.auth_token.get_untracked() else {
            self.sign_in_purpose.set(SignInPurpose::RestoreIap);
            self.account_modal.set(AccountModal::SignIn);
            return;
        };
        if self.account.with_untracked(|a| a.as_ref().is_some_and(|a| a.owns_game)) {
            if let Some(acct) = self.account.get_untracked() {
                self.finish_host_unlock(acct);
            }
            return;
        }
        let (this, base, product_id) = (*self, self.base(), self.iap_product_id());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res = match iap::billing_mode() {
                    BillingMode::AppleIap => match iap::restore_apple(&product_id).await {
                        Ok(signed_transactions) => {
                            post_auth::<_, IapVerifyResponse>(
                                &base,
                                "/iap/apple/restore",
                                &token,
                                &IapRestoreAppleRequest { signed_transactions },
                            )
                            .await
                        }
                        Err(msg) => Err((0, msg)),
                    },
                    BillingMode::GooglePlayIap => match iap::restore_google(&product_id).await {
                        Ok(purchases) => {
                            let req = IapRestoreGoogleRequest {
                                purchases: purchases
                                    .into_iter()
                                    .map(|p| IapVerifyGoogleRequest {
                                        purchase_token: p.purchase_token,
                                        product_id: p.product_id,
                                        order_id: p.order_id,
                                    })
                                    .collect(),
                            };
                            post_auth::<_, IapVerifyResponse>(&base, "/iap/google/restore", &token, &req).await
                        }
                        Err(msg) => Err((0, msg)),
                    },
                    BillingMode::WebStripe => Err((0, "Sign in with your email to restore web purchases.".to_owned())),
                };
                this.busy.set(false);
                match res {
                    Ok(resp) => this.finish_host_unlock(resp.account),
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.sign_in_purpose.set(SignInPurpose::RestoreIap);
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    /// Permanently deletes the signed-in account after email confirmation.
    pub fn delete_account(&self) {
        let Some(token) = self.auth_token.get_untracked() else {
            return;
        };
        let confirm_email = self.delete_confirm_email.get_untracked().trim().to_owned();
        if confirm_email.is_empty() {
            self.show_error("Enter your email address to confirm deletion".to_owned());
            return;
        }
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res = post_auth::<_, OkResponse>(
                    &base,
                    "/account/delete",
                    &token,
                    &DeleteAccountRequest { confirm_email },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(_) => {
                        this.clear_auth();
                        this.close_account_modal();
                        this.show_error("Account deleted.".to_owned());
                    }
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.close_account_modal();
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    pub fn start_gift_checkout(&self) {
        let Some(token) = self.auth_token.get_untracked() else {
            self.account_modal.set(AccountModal::SignIn);
            return;
        };
        let recipient_email = self.gift_email.get_untracked().trim().to_owned();
        let raw_msg = self.gift_message.get_untracked();
        let message = (!raw_msg.trim().is_empty()).then(|| raw_msg.trim().to_owned());
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let return_url = app_url().await.unwrap_or_else(|| DEFAULT_WEB_URL.to_owned());
                let res = post_auth::<_, CheckoutResponse>(
                    &base,
                    "/checkout/gift",
                    &token,
                    &CheckoutGiftRequest { recipient_email, message, return_url },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(resp) => {
                        if let Some(acct) = resp.account {
                            this.account.set(Some(acct));
                            this.gift_email.set(String::new());
                            this.gift_message.set(String::new());
                            this.show_error("Gift sent!".to_owned());
                        } else if let Some(url) = resp.url {
                            open_checkout_url(&url);
                        }
                    }
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.sign_in_purpose.set(SignInPurpose::Account);
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    pub fn update_gift_recipient(&self, gift_id: String, recipient_email: String) {
        let Some(token) = self.auth_token.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res = post_auth::<_, AccountView>(
                    &base,
                    "/gifts/update",
                    &token,
                    &UpdateGiftRequest { gift_id, recipient_email },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(acct) => {
                        this.account.set(Some(acct));
                        this.editing_gift_id.set(None);
                        this.editing_gift_email.set(String::new());
                        this.show_error("Gift recipient updated and emailed".to_owned());
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    pub fn resend_gift(&self, gift_id: String) {
        let Some(token) = self.auth_token.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res =
                    post_auth::<_, OkResponse>(&base, "/gifts/resend", &token, &ResendGiftRequest { gift_id }).await;
                this.busy.set(false);
                match res {
                    Ok(_) => this.show_error("Gift email resent".to_owned()),
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    pub fn admin_grant_copy(&self) {
        let Some(token) = self.auth_token.get_untracked() else {
            return;
        };
        let recipient_email = self.admin_email.get_untracked().trim().to_owned();
        let raw_msg = self.admin_message.get_untracked();
        let message = (!raw_msg.trim().is_empty()).then(|| raw_msg.trim().to_owned());
        let (this, base) = (*self, self.base());
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res = post_auth::<_, AccountView>(
                    &base,
                    "/admin/grant",
                    &token,
                    &AdminGrantRequest { recipient_email, message },
                )
                .await;
                this.busy.set(false);
                match res {
                    Ok(acct) => {
                        this.account.set(Some(acct));
                        this.admin_email.set(String::new());
                        this.admin_message.set(String::new());
                        this.show_error("Free copy granted!".to_owned());
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    fn poll_after_checkout(&self, kind: String) {
        let prev_gifts = self.account.with_untracked(|a| a.as_ref().map(|a| a.sent_gifts.len()).unwrap_or(0));
        self.poll_checkout_step(kind, prev_gifts, 8);
    }

    fn poll_checkout_step(&self, kind: String, prev_gifts: usize, remaining: u8) {
        let Some(token) = self.auth_token.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        self.root.run(|| {
            spawn(async move {
                if let Ok(acct) = get_auth::<AccountView>(&base, "/me", &token).await {
                    let done = match kind.as_str() {
                        "self" => acct.owns_game,
                        "gift" => acct.sent_gifts.len() > prev_gifts,
                        _ => true,
                    };
                    this.account.set(Some(acct));
                    if done {
                        if kind == "self" {
                            this.show_error("Hosting unlocked! Ready to create matches.".to_owned());
                            let resume_host = Storage::get_item(PENDING_HOST_KEY).is_some()
                                || this.pending_host.get_untracked().is_some();
                            if resume_host {
                                let action = this.pending_host.get_untracked().unwrap_or(PendingHostAction::Choose);
                                this.continue_pending_host(action);
                            } else {
                                this.account_modal.set(AccountModal::Closed);
                            }
                        } else if kind == "gift" {
                            this.gift_email.set(String::new());
                            this.gift_message.set(String::new());
                            this.show_error("Gift sent!".to_owned());
                            this.account_modal.set(AccountModal::Account);
                        }
                        return;
                    }
                }
                if remaining > 1 {
                    set_timeout(Duration::from_millis(1200), move || {
                        this.poll_checkout_step(kind, prev_gifts, remaining - 1);
                    });
                } else {
                    this.show_error("Payment received. Refresh Profile if it takes a moment.".to_owned());
                }
            })
        });
    }

    // ----- Session -----

    pub fn create(&self, name: String) {
        self.host_request(PendingHostAction::Match, "/create", name);
    }

    pub fn create_tournament(&self, name: String) {
        self.host_request(PendingHostAction::Tournament, "/create-tournament", name);
    }

    fn host_request(&self, kind: PendingHostAction, path: &'static str, name: String) {
        let _ = Storage::set_item(SERVER_KEY, self.base());
        let trimmed = name.trim();
        let effective_name = if trimmed.is_empty() {
            "Host".to_owned()
        } else {
            let _ = Storage::set_item(NAME_KEY, trimmed);
            trimmed.to_owned()
        };
        let Some(token) = self.auth_token.get_untracked() else {
            self.home_modal.set(HomeModal::Closed);
            self.pending_host.set(Some(kind));
            self.sign_in_purpose.set(SignInPurpose::Account);
            self.account_modal.set(AccountModal::Paywall);
            return;
        };
        if self.account.with_untracked(|a| a.as_ref().is_some_and(|a| !a.owns_game)) {
            self.home_modal.set(HomeModal::Closed);
            self.pending_host.set(Some(kind));
            self.account_modal.set(AccountModal::Paywall);
            return;
        }
        let (this, base) = (*self, self.base());
        let body = CreateRequest { name: effective_name };
        self.busy.set(true);
        self.root.run(|| {
            spawn(async move {
                let res = post_auth::<_, Session>(&base, path, &token, &body).await;
                this.busy.set(false);
                match res {
                    Ok(sess) => this.enter(sess),
                    Err((401, msg)) => {
                        this.clear_auth();
                        this.home_modal.set(HomeModal::Closed);
                        this.pending_host.set(Some(kind));
                        this.account_modal.set(AccountModal::SignIn);
                        this.show_error(msg);
                    }
                    Err((402, _)) => {
                        this.refresh_account(true);
                        this.home_modal.set(HomeModal::Closed);
                        this.pending_host.set(Some(kind));
                        this.account_modal.set(AccountModal::Paywall);
                    }
                    Err((_, msg)) => this.show_error(msg),
                }
            })
        });
    }

    /// A started match against a rival the server plays, set up mid-game:
    /// for trying the client alone. Debug servers only.
    pub fn practice(&self, name: String) {
        self.remember_lobby_inputs(&name);
        let (this, base) = (*self, self.base());
        let body = CreateRequest { name };
        self.request(async move { post::<_, Session>(&base, "/practice", &body).await }, move |s| this.enter(s));
    }

    /// True while playing a local client-side solo scenario / tutorial.
    pub fn is_local_scenario(&self) -> bool {
        self.active_scenario.with(Option::is_some)
    }

    /// Untracked check for local solo scenario mode.
    pub fn is_local_scenario_untracked(&self) -> bool {
        self.active_scenario.with_untracked(Option::is_some)
    }

    /// Opens the 15-chapter Story Mode Campaign Sea-Chart screen.
    pub fn open_campaign(&self) {
        self.close_home_modal();
        self.close_account_modal();
        self.campaign_open.set(true);
    }

    /// Closes the Story Mode Campaign screen and returns to Home.
    pub fn close_campaign(&self) {
        self.campaign_open.set(false);
    }

    /// Selects a chapter on the Campaign Sea-Chart to preview its briefing.
    pub fn select_campaign_chapter(&self, id: ScenarioId) {
        self.campaign_selected.set(id);
    }

    pub fn is_chapter_completed(&self, id: ScenarioId) -> bool {
        self.campaign_completed.with(|list| list.contains(&id))
    }

    pub fn is_chapter_unlocked(&self, id: ScenarioId) -> bool {
        if id == ScenarioId::Episode1 || self.campaign_unlock_all.get() {
            return true;
        }
        self.campaign_completed.with(|done| {
            if done.contains(&id) {
                return true;
            }
            let prev = ScenarioId::ALL.into_iter().find(|c| c.next() == Some(id));
            prev.is_some_and(|p| done.contains(&p))
        })
    }

    pub fn toggle_campaign_unlock_all(&self) {
        let next = !self.campaign_unlock_all.get_untracked();
        self.campaign_unlock_all.set(next);
        let _ = Storage::set_item(CAMPAIGN_UNLOCK_ALL_KEY, if next { "on" } else { "off" });
    }

    pub fn mark_chapter_completed(&self, id: ScenarioId) {
        self.campaign_completed.update(|done| {
            if !done.contains(&id) {
                done.push(id);
            }
            let serialized: Vec<&'static str> = done.iter().map(|c| c.slug()).collect();
            let _ = Storage::set_item(CAMPAIGN_COMPLETED_KEY, &serialized.join(","));
        });
        if let Some(next_id) = id.next() {
            self.campaign_selected.set(next_id);
        }
    }

    /// Exits the current Story Mode chapter and returns directly to the Campaign Sea-Chart.
    pub fn exit_to_campaign(&self) {
        let current = self.active_scenario.get_untracked();
        self.leave();
        self.close_home_modal();
        self.close_account_modal();
        if let Some(id) = current {
            if self.is_chapter_completed(id) && let Some(nxt) = id.next() {
                self.campaign_selected.set(nxt);
            } else {
                self.campaign_selected.set(id);
            }
        }
        self.campaign_open.set(true);
    }

    /// True while a Story Mode intermediary cutscene is covering the board.
    pub fn has_scenario_cutscene(&self) -> bool {
        self.scenario_cutscene.with(Option::is_some)
    }

    /// Opens a Story Mode dialogue cinematic from beat 0.
    pub fn open_scenario_cutscene(&self, scene: StoryCutscene) {
        self.scenario_cutscene.set(Some(ActiveStoryCutscene { scene, index: 0, started_ms: now_ms() }));
        self.shimmer();
    }

    /// Replays the currently active chapter's intro cinematic on demand.
    pub fn replay_scenario_intro(&self) {
        if let Some(id) = self.active_scenario.get_untracked() {
            self.menu.set(Menu::Closed);
            self.open_scenario_cutscene(id.intro_cutscene());
        }
    }

    /// Tapping the dialogue card snaps an in-progress typewriter reveal to completion,
    /// or advances to the next beat once the current line is fully visible.
    pub fn advance_scenario_cutscene(&self) {
        let now = now_ms();
        let next = self.scenario_cutscene.with_untracked(|slot| {
            let active = slot.as_ref()?;
            let line = active.scene.lines.get(active.index)?;
            let (_, done) = crate::tutorial::revealed_dialogue(line.line, active.started_ms, now);
            if !done {
                return Some(Some(ActiveStoryCutscene { started_ms: 0.0, ..active.clone() }));
            }
            if active.index + 1 < active.scene.lines.len() {
                Some(Some(ActiveStoryCutscene {
                    scene: active.scene,
                    index: active.index + 1,
                    started_ms: now,
                }))
            } else {
                Some(None)
            }
        });
        match next {
            Some(Some(updated)) => {
                self.scenario_cutscene.set(Some(updated));
                self.shimmer();
            }
            Some(None) => self.finish_scenario_cutscene(),
            None => {}
        }
    }

    /// Explicitly advances to the next beat (or finishes on the last beat) without
    /// waiting for the current typewriter reveal to complete.
    pub fn step_next_scenario_cutscene(&self) {
        let now = now_ms();
        let next = self.scenario_cutscene.with_untracked(|slot| {
            let active = slot.as_ref()?;
            if active.index + 1 < active.scene.lines.len() {
                Some(Some(ActiveStoryCutscene {
                    scene: active.scene,
                    index: active.index + 1,
                    started_ms: now,
                }))
            } else {
                Some(None)
            }
        });
        match next {
            Some(Some(updated)) => {
                self.scenario_cutscene.set(Some(updated));
                self.shimmer();
            }
            Some(None) => self.finish_scenario_cutscene(),
            None => {}
        }
    }

    /// Steps back to the previous dialogue beat (shown immediately without re-typing).
    pub fn prev_scenario_cutscene(&self) {
        let prev = self.scenario_cutscene.with_untracked(|slot| {
            let active = slot.as_ref()?;
            (active.index > 0).then(|| ActiveStoryCutscene {
                scene: active.scene,
                index: active.index - 1,
                started_ms: 0.0,
            })
        });
        if let Some(updated) = prev {
            self.scenario_cutscene.set(Some(updated));
        }
    }

    /// Immediately dismisses the active Story Mode cutscene.
    pub fn skip_scenario_cutscene(&self) {
        self.finish_scenario_cutscene();
    }

    fn finish_scenario_cutscene(&self) {
        self.scenario_cutscene.set(None);
        self.scenario_guide_started_ms.set(now_ms());
        self.shimmer();
    }

    fn maybe_trigger_outro_cutscene(&self, completed: bool) {
        if !completed || self.scenario_outro_shown.get() {
            return;
        }
        if let Some(outro) = self.active_scenario.get_untracked().and_then(ScenarioId::outro_cutscene) {
            self.scenario_outro_shown.replace(true);
            self.open_scenario_cutscene(outro);
        }
    }

    /// True when the signed-in account owns King's Cove (paid / host unlocked).
    pub fn has_paid(&self) -> bool {
        self.auth_token.with_untracked(Option::is_some)
            && self.account.with_untracked(|a| a.as_ref().is_some_and(|a| a.owns_game))
    }

    /// Finishes a standalone **Play Tutorial** run:
    /// - Paid players move to the Story Mode Campaign Sea-Chart.
    /// - Unpaid players return to the Home screen with the Become a Host unlock modal open.
    pub fn finish_tutorial(&self) {
        if self.has_paid() {
            self.exit_to_campaign();
        } else {
            self.leave();
            self.open_start_match();
        }
    }

    /// Launches Chapter 1 (*Saltwind Cove*) from the standalone Home **Play Tutorial** button
    /// (free, zero sign-in required; completing it routes to Story Map if paid or Home + unlock modal if unpaid).
    pub fn start_tutorial(&self) {
        self.start_scenario_with_options(ScenarioId::Episode1, true, true);
    }

    /// Starts a local client-side solo scenario from Story Mode, opening its pre-battle dialogue cinematic.
    pub fn start_scenario(&self, id: ScenarioId) {
        self.start_scenario_with_options(id, true, false);
    }

    fn start_scenario_with_options(&self, id: ScenarioId, show_intro: bool, from_tutorial: bool) {
        self.close_home_modal();
        self.close_account_modal();
        self.campaign_open.set(false);
        self.campaign_selected.set(id);
        self.stop_poll();
        self.session_generation.with(|g| *g += 1);
        self.poll_generation.with(|g| *g += 1);
        self.session.set(None);
        self.reset_match_state();

        let saved_name = self.name.get_untracked();
        let player_name = if saved_name.trim().is_empty() { "Commander".to_owned() } else { saved_name };
        let (game, scen_state) = ScenarioState::start(id, &player_name);
        let guidance = scen_state.guidance(&game);
        let seed = (nsh_core::time::unix_ms() as u64) ^ 0x5A17_C07E;
        let rt = LocalScenarioRuntime {
            state: scen_state,
            game,
            rng: Rng::new(seed),
            version: 1,
            undo_snapshot: None,
        };
        let mv = build_local_scenario_view(&rt);
        self.local_scenario.replace(Some(rt));
        self.active_scenario.set(Some(id));
        self.scenario_from_tutorial.set(from_tutorial);
        let initial_focus = scenario_board_focus(&guidance);
        self.scenario_guidance.set(Some(guidance));
        self.scenario_guide_expanded.set(true);
        self.scenario_guide_started_ms.set(now_ms());
        self.scenario_checklist_open.set(true);
        self.scenario_hud_hint_hold.set(false);
        self.pending_scenario_focus.replace(None);
        self.scenario_turn_waiting.set(false);
        self.pending_scenario_deferred.replace(None);
        self.cancel_scenario_beat();
        self.scenario_achievement.set(None);
        self.scenario_achievement_queue.replace(Vec::new());
        self.scenario_bark.set(None);
        self.scenario_outro_shown.replace(false);
        if show_intro {
            self.scenario_cutscene.set(Some(ActiveStoryCutscene {
                scene: id.intro_cutscene(),
                index: 0,
                started_ms: now_ms(),
            }));
        } else {
            self.scenario_cutscene.set(None);
        }
        self.connected.set(true);
        self.apply_server_view(mv);
        if let Some(tile) = initial_focus {
            self.focus.set(Some(tile));
        }
        // Start of Turn 1 always allows 1 initial tap-to-focus.
        self.tap_focus_armed.replace(true);
        self.shimmer();
    }

    /// Persists the active Story Mode chapter mid-progress so page refreshes or app
    /// restarts never lose progress, or clears the autosave once the chapter ends.
    fn persist_scenario_autosave(&self) {
        let payload = self.local_scenario.with(|slot| {
            let rt = slot.as_ref()?;
            if !matches!(rt.game.phase, Phase::Playing) {
                return Some(None);
            }
            let saved = SavedScenario {
                state: rt.state.clone(),
                game: rt.game.clone(),
                rng: rt.rng.clone(),
                from_tutorial: self.scenario_from_tutorial.get_untracked(),
            };
            let info = (saved.state.id, saved.game.round);
            serde_json::to_string(&saved).ok().map(|json| Some((json, info)))
        });
        match payload {
            Some(Some((json, info))) => {
                if Storage::set_item(SCENARIO_AUTOSAVE_KEY, json).is_ok() {
                    self.scenario_autosave_info.set(Some(info));
                }
            }
            Some(None) => self.clear_scenario_autosave(),
            None => {}
        }
    }

    /// Removes any stored mid-chapter Story Mode autosave.
    pub fn clear_scenario_autosave(&self) {
        Storage::remove_item(SCENARIO_AUTOSAVE_KEY);
        if self.scenario_autosave_info.with_untracked(Option::is_some) {
            self.scenario_autosave_info.set(None);
        }
    }

    /// Resumes an autosaved mid-chapter Story Mode run from client storage.
    pub fn resume_scenario(&self) -> bool {
        let Some(saved) = load_saved_scenario() else {
            self.clear_scenario_autosave();
            return false;
        };
        let id = saved.state.id;
        let from_tutorial = saved.from_tutorial;
        self.close_home_modal();
        self.close_account_modal();
        self.campaign_open.set(false);
        self.campaign_selected.set(id);
        self.stop_poll();
        self.session_generation.with(|g| *g += 1);
        self.poll_generation.with(|g| *g += 1);
        self.session.set(None);
        self.reset_match_state();

        let guidance = saved.state.guidance(&saved.game);
        let latest_seq = saved.game.event_seq;
        let rt = LocalScenarioRuntime {
            state: saved.state,
            game: saved.game,
            rng: saved.rng,
            version: 1,
            undo_snapshot: None,
        };
        let mv = build_local_scenario_view(&rt);
        self.local_scenario.replace(Some(rt));
        self.active_scenario.set(Some(id));
        self.scenario_from_tutorial.set(from_tutorial);
        let initial_focus = scenario_board_focus(&guidance);
        self.scenario_guidance.set(Some(guidance));
        self.scenario_guide_expanded.set(true);
        self.scenario_guide_started_ms.set(now_ms());
        self.scenario_checklist_open.set(false);
        self.scenario_hud_hint_hold.set(false);
        self.pending_scenario_focus.replace(None);
        self.scenario_turn_waiting.set(false);
        self.pending_scenario_deferred.replace(None);
        self.cancel_scenario_beat();
        self.scenario_achievement.set(None);
        self.scenario_achievement_queue.replace(Vec::new());
        self.scenario_bark.set(None);
        self.scenario_outro_shown.replace(false);
        self.scenario_cutscene.set(None);
        self.last_seq.replace(Some(latest_seq));
        self.connected.set(true);
        self.apply_server_view(mv);
        if let Some(tile) = initial_focus {
            self.focus.set(Some(tile));
        }
        self.tap_focus_armed.replace(true);
        self.shimmer();
        true
    }

    /// Restarts the currently active solo scenario directly from Turn 1 (without replaying the intro).
    pub fn restart_scenario(&self) {
        if let Some(id) = self.active_scenario.get_untracked() {
            if self.scenario_autosave_info.with_untracked(|info| info.is_some_and(|(saved_id, _)| saved_id == id)) {
                self.clear_scenario_autosave();
            }
            let from_tutorial = self.scenario_from_tutorial.get_untracked();
            self.start_scenario_with_options(id, false, from_tutorial);
        }
    }

    /// Pans gently to the current objective's suggested landmark tile (if any) and
    /// toggles or expands Old Torsten's guide card.
    pub fn focus_scenario_hint(&self) {
        self.flush_scenario_beat();
        let focus = self
            .scenario_guidance
            .with_untracked(|g| g.as_ref().and_then(|g| g.hint.as_ref().and_then(|h| h.focus_tile)));
        if let Some(tile) = focus {
            self.pending_scenario_focus.replace(None);
            self.look_at(Some(tile));
        }
        let next_open = !self.scenario_guide_expanded.get_untracked();
        self.scenario_guide_expanded.set(next_open);
        if !next_open {
            self.scenario_checklist_open.set(false);
        }
    }

    fn cancel_scenario_beat(&self) {
        self.scenario_beat_seq.with(|n| *n += 1);
        self.pending_scenario_beat.replace(None);
        self.scenario_beat_active.set(false);
    }

    /// Starts a staged 1-at-a-time tutorial transition: hides stale hints and card
    /// while the move settles, then steps cleanly through achievement -> bark -> next objective.
    fn begin_scenario_beat(&self, beat: PendingScenarioBeat, lead_in_ms: u64) {
        self.scenario_beat_active.set(true);
        self.scenario_guide_expanded.set(false);
        self.scenario_checklist_open.set(false);
        self.pending_scenario_beat.replace(Some(beat));
        let seq = self.scenario_beat_seq.with(|n| {
            *n += 1;
            *n
        });
        let this = *self;
        self.root.run(|| {
            set_timeout(Duration::from_millis(lead_in_ms), move || {
                this.advance_scenario_beat(seq);
            });
        });
    }

    /// Advances the strict 1-at-a-time tutorial beat sequence:
    /// 1. Pop achievement toast alone (wait ~900ms or until tapped).
    /// 2. Pop character bark alone and pause until the player taps it.
    /// 3. Commit the next objective, pan the camera, and open Old Torsten's card.
    fn advance_scenario_beat(&self, seq: u64) {
        if self.scenario_beat_seq.get() != seq {
            return;
        }
        enum NextStage {
            Achievement(Vec<(String, usize, usize)>),
            Bark(ScenarioSpeaker, String),
            Commit,
            None,
        }
        let stage = self.pending_scenario_beat.with(|slot| {
            let Some(beat) = slot.as_mut() else {
                return NextStage::None;
            };
            if !beat.achievements.is_empty() {
                beat.waiting_for_achievement = true;
                return NextStage::Achievement(std::mem::take(&mut beat.achievements));
            }
            beat.waiting_for_achievement = false;
            if let Some((speaker, line)) = beat.bark.take() {
                beat.waiting_for_bark = true;
                return NextStage::Bark(speaker, line);
            }
            beat.waiting_for_bark = false;
            NextStage::Commit
        });

        match stage {
            NextStage::Achievement(achs) => {
                for (title, done, total) in achs {
                    self.enqueue_scenario_achievement(title, done, total);
                }
                let this = *self;
                self.root.run(|| {
                    set_timeout(Duration::from_millis(900), move || {
                        this.advance_scenario_beat(seq);
                    });
                });
            }
            NextStage::Bark(speaker, line) => {
                // Show ONLY the bark and wait until the player taps it.
                self.show_scenario_bark(speaker, line);
            }
            NextStage::Commit => {
                self.flush_scenario_beat();
            }
            NextStage::None => {}
        }
    }

    /// Immediately completes any pending post-action breathing beat (used when
    /// the player takes a fast follow-up action or taps the objective pill).
    fn flush_scenario_beat(&self) {
        self.scenario_beat_seq.with(|n| *n += 1);
        self.scenario_beat_active.set(false);
        let Some(beat) = self.pending_scenario_beat.replace(None) else {
            return;
        };
        let now = now_ms();
        let completed = beat.guidance.completed;
        self.scenario_guidance.set(Some(beat.guidance));
        for (title, done_count, total_count) in beat.achievements {
            self.enqueue_scenario_achievement(title, done_count, total_count);
        }
        if let Some((speaker, line)) = beat.bark {
            self.show_scenario_bark(speaker, line);
        }
        if beat.expand_card {
            self.scenario_guide_expanded.set(true);
        }
        if beat.restart_typewriter {
            self.scenario_guide_started_ms.set(now);
        }
        if let Some(tile) = beat.focus_tile {
            self.pan_to_scenario_focus(tile);
        }
        self.maybe_trigger_outro_cutscene(completed);
        self.shimmer();
    }

    /// Smoothly pans the camera to `tile` immediately, or queues it until any active
    /// rival-turn replay and turn-banner hold finishes.
    pub fn pan_to_scenario_focus(&self, tile: TileId) {
        let now = now_ms();
        let busy = self.is_replaying(now)
            || now < self.camera_hold_until.get()
            || self.camera_steps.with(|q| !q.is_empty());
        if busy {
            self.pending_scenario_focus.replace(Some(tile));
            self.run_clock();
        } else {
            self.pending_scenario_focus.replace(None);
            self.look_at(Some(tile));
        }
    }

    /// Immediately finishes the current Torsten dialogue reveal (tap-to-complete).
    pub fn reveal_scenario_guide_now(&self) {
        self.scenario_guide_started_ms.set(0.0);
    }

    /// Collapses Torsten's guide card and checklist up into the slim top Objective Pill
    /// so the map stays unobstructed while the player builds, trades, casts, or taps the board.
    /// Holds the next dock tooltip briefly while the collapse animation finishes.
    pub fn collapse_scenario_card(&self) {
        if !self.is_local_scenario_untracked() {
            return;
        }
        let was_expanded = self.scenario_guide_expanded.get_untracked();
        self.scenario_guide_expanded.set(false);
        self.scenario_checklist_open.set(false);
        if was_expanded {
            let seq = self.scenario_hint_hold_seq.with(|n| {
                *n += 1;
                *n
            });
            self.scenario_hud_hint_hold.set(true);
            let this = *self;
            self.root.run(|| {
                set_timeout(Duration::from_millis(270), move || {
                    if this.scenario_hint_hold_seq.get() == seq {
                        this.scenario_hud_hint_hold.set(false);
                    }
                });
            });
        }
    }

    /// Dismisses the currently showing reactive character bark and, if a tutorial
    /// objective transition was paused waiting for the player to read it, resumes
    /// smoothly after a brief beat.
    pub fn dismiss_scenario_bark(&self) {
        self.scenario_bark.set(None);
        let resume = self.pending_scenario_beat.with(|slot| {
            let Some(beat) = slot.as_mut() else {
                return false;
            };
            if beat.waiting_for_bark {
                beat.waiting_for_bark = false;
                true
            } else {
                false
            }
        });
        if resume {
            let seq = self.scenario_beat_seq.with(|n| {
                *n += 1;
                *n
            });
            let this = *self;
            self.root.run(|| {
                set_timeout(Duration::from_millis(250), move || {
                    this.advance_scenario_beat(seq);
                });
            });
        }
    }

    /// Toggles the objective checklist drawer inside the tutorial panel.
    pub fn toggle_scenario_checklist(&self) {
        let next = !self.scenario_checklist_open.get_untracked();
        self.scenario_checklist_open.set(next);
        if next {
            self.scenario_guide_expanded.set(true);
        }
    }

    /// Dismisses the active achievement toast immediately and displays the next queued one, if any.
    pub fn dismiss_scenario_achievement(&self) {
        self.scenario_achievement.set(None);
        self.pop_next_scenario_achievement();
        // If a 1-at-a-time tutorial beat was waiting on this toast, move right along to the next beat!
        let resume = self.pending_scenario_beat.with(|slot| {
            slot.as_mut().is_some_and(|beat| {
                if beat.waiting_for_achievement {
                    beat.waiting_for_achievement = false;
                    true
                } else {
                    false
                }
            })
        });
        if resume {
            let seq = self.scenario_beat_seq.with(|n| {
                *n += 1;
                *n
            });
            let this = *self;
            self.root.run(|| {
                set_timeout(Duration::from_millis(160), move || {
                    this.advance_scenario_beat(seq);
                });
            });
        }
    }

    fn enqueue_scenario_achievement(&self, title: String, completed: usize, total: usize) {
        self.scenario_achievement_queue.with(|q| q.push((title, completed, total)));
        if self.scenario_achievement.with_untracked(Option::is_none) {
            self.pop_next_scenario_achievement();
        }
    }

    fn pop_next_scenario_achievement(&self) {
        let next = self.scenario_achievement_queue.with(|q| if q.is_empty() { None } else { Some(q.remove(0)) });
        let Some((title, completed, total)) = next else {
            return;
        };
        let seq = self.scenario_achievement_seq.with(|n| {
            *n += 1;
            *n
        });
        let started_ms = now_ms();
        self.scenario_achievement.set(Some(ScenarioAchievement { seq, title, completed, total, started_ms }));
        sound::play(Cue::Item, 0.34, 1.14);
        self.shimmer();
        let this = *self;
        self.root.run(|| {
            set_timeout(Duration::from_millis(2900), move || {
                if this.scenario_achievement.with_untracked(|a| a.as_ref().is_some_and(|a| a.seq == seq)) {
                    this.scenario_achievement.set(None);
                    this.pop_next_scenario_achievement();
                }
            });
        });
    }

    fn show_scenario_bark(&self, speaker: ScenarioSpeaker, line: String) {
        let seq = self.scenario_bark_seq.with(|n| {
            *n += 1;
            *n
        });
        let started_ms = now_ms();
        self.scenario_bark.set(Some(ActiveScenarioBark { seq, speaker, line, started_ms }));
        self.shimmer();
    }

    fn apply_local_scenario_action(&self, action: Action) {
        if self.scenario_cutscene.with_untracked(|c| c.as_ref().is_some_and(|c| c.scene.kind == CutsceneKind::Intro)) {
            self.scenario_cutscene.set(None);
        }
        let result = self.local_scenario.with(|slot| {
            let rt = slot.as_mut()?;
            let before_game = rt.game.clone();
            let before_state = rt.state.clone();
            let before_seq = rt.game.event_seq;
            if let Err(err) = rt.game.apply(HUMAN_SEAT, action.clone(), &mut rt.rng) {
                return Some(Err(err.to_string()));
            }
            let player_events: Vec<Event> =
                rt.game.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            let undoable = action.is_undoable_kind()
                && action.undoable(&player_events)
                && matches!(rt.game.phase, Phase::Playing)
                && rt.game.current == HUMAN_SEAT;
            if matches!(rt.game.phase, Phase::Playing)
                && (rt.game.current != HUMAN_SEAT || rt.game.is_inactive_player(HUMAN_SEAT))
            {
                rt.state.take_rival_turn(&mut rt.game, &mut rt.rng);
                rt.undo_snapshot = None;
            } else if undoable {
                rt.undo_snapshot = Some((before_game, before_state));
            } else {
                rt.undo_snapshot = None;
            }
            let fresh: Vec<Event> =
                rt.game.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            let bark = rt.state.observe_events(&fresh);
            rt.state.sync_scripted_items(&mut rt.game);
            let completed_id = match rt.game.phase {
                Phase::Finished { winner, .. } if rt.game.are_allies(winner, HUMAN_SEAT) => Some(rt.state.id),
                _ => None,
            };
            let guidance = rt.state.guidance(&rt.game);
            rt.version += 1;
            let mv = build_local_scenario_view(rt);
            Some(Ok((mv, guidance, bark, completed_id)))
        });

        match result {
            Some(Ok((mv, guidance, bark, completed_id))) => {
                if let Some(id) = completed_id {
                    self.mark_chapter_completed(id);
                }
                self.persist_scenario_autosave();
                if matches!(action, Action::TradeWithBank { .. } | Action::TradeAtMarket { .. }) {
                    self.trade_open.set(false);
                }
                // If a previous breathing beat or deferred rival-turn UI hasn't landed yet,
                // commit its guidance, achievements, and bark first so fast play never drops them.
                if let Some(prev_deferred) = self.pending_scenario_deferred.replace(None) {
                    self.scenario_turn_waiting.set(false);
                    self.scenario_guidance.set(Some(prev_deferred.guidance));
                    for (title, done, total) in prev_deferred.achievements {
                        self.enqueue_scenario_achievement(title, done, total);
                    }
                    if let Some((speaker, line)) = prev_deferred.bark {
                        self.show_scenario_bark(speaker, line);
                    }
                }
                if let Some(prev_beat) = self.pending_scenario_beat.replace(None) {
                    self.scenario_beat_seq.with(|n| *n += 1);
                    self.scenario_beat_active.set(false);
                    self.scenario_guidance.set(Some(prev_beat.guidance));
                    for (title, done, total) in prev_beat.achievements {
                        self.enqueue_scenario_achievement(title, done, total);
                    }
                    if let Some((speaker, line)) = prev_beat.bark {
                        self.show_scenario_bark(speaker, line);
                    }
                }
                let prev_info = self.scenario_guidance.with_untracked(|g| {
                    g.as_ref().map(|g| {
                        let done_ids: Vec<String> =
                            g.objectives.iter().filter(|o| o.done).map(|o| o.id.clone()).collect();
                        (g.step, g.title.clone(), g.guide_line.clone(), done_ids)
                    })
                });
                let newly_completed: Vec<String> = guidance
                    .objectives
                    .iter()
                    .filter(|o| {
                        o.done
                            && !prev_info
                                .as_ref()
                                .is_some_and(|(_, _, _, prev_done)| prev_done.iter().any(|id| id == &o.id))
                    })
                    .map(|o| o.title.clone())
                    .collect();
                let done_count = guidance.objectives.iter().filter(|o| o.done).count();
                let total_count = guidance.objectives.len().max(1);
                let title_changed =
                    prev_info.as_ref().is_none_or(|(_, prev_title, _, _)| prev_title != &guidance.title);
                let line_changed =
                    prev_info.as_ref().is_none_or(|(_, _, prev_line, _)| prev_line != &guidance.guide_line);
                let step_changed = prev_info.as_ref().map(|(s, _, _, _)| *s) != Some(guidance.step);

                // Apply server view first so rival-turn replays, end-of-round animations,
                // and the "Your turn!" banner schedule `camera_hold_until`.
                self.apply_server_view(mv);
                let now = now_ms();
                let waiting_for_turn = self.is_camera_held(now);
                if waiting_for_turn {
                    // Hide tutorial pill/card/hints during the rival's turn and "Your turn!" banner,
                    // then step cleanly 1-at-a-time once the banner and harvest wave settle.
                    self.scenario_turn_waiting.set(true);
                    self.scenario_guide_expanded.set(false);
                    self.scenario_checklist_open.set(false);
                    let achievements: Vec<(String, usize, usize)> =
                        newly_completed.into_iter().map(|t| (t, done_count, total_count)).collect();
                    let bark_owned = bark.map(|b| (b.speaker, b.line.to_owned()));
                    self.pending_scenario_deferred.with(|slot| {
                        let mut prev_achs = Vec::new();
                        let mut prev_bark = None;
                        let mut prev_expand = false;
                        let mut prev_restart = false;
                        if let Some(prev) = slot.take() {
                            prev_achs = prev.achievements;
                            prev_bark = prev.bark;
                            prev_expand = prev.expand_card;
                            prev_restart = prev.restart_typewriter;
                        }
                        prev_achs.extend(achievements);
                        *slot = Some(DeferredScenarioTurnUi {
                            guidance,
                            expand_card: prev_expand || step_changed || line_changed,
                            restart_typewriter: prev_restart || line_changed || step_changed,
                            achievements: prev_achs,
                            bark: bark_owned.or(prev_bark),
                        });
                    });
                    self.run_clock();
                } else if !newly_completed.is_empty() || bark.is_some() || step_changed || line_changed || title_changed {
                    // Strictly 1 thing at a time (including the victory finale so the player
                    // sees Halvar's defeat bark and Old Torsten's closing message on the board):
                    //   action settles (~450ms) -> achievement toast -> bark (pauses until tapped) -> next/closing card.
                    let achievements: Vec<(String, usize, usize)> =
                        newly_completed.into_iter().map(|t| (t, done_count, total_count)).collect();
                    let bark_owned = bark.map(|b| (b.speaker, b.line.to_owned()));
                    let lead_in_ms = if !achievements.is_empty() || bark_owned.is_some() { 450 } else { 650 };
                    self.begin_scenario_beat(
                        PendingScenarioBeat {
                            guidance,
                            expand_card: step_changed || line_changed,
                            restart_typewriter: line_changed || step_changed,
                            achievements,
                            bark: bark_owned,
                            focus_tile: None,
                            waiting_for_achievement: false,
                            waiting_for_bark: false,
                        },
                        lead_in_ms,
                    );
                } else {
                    if step_changed || line_changed {
                        self.scenario_guide_expanded.set(true);
                    }
                    let completed = guidance.completed;
                    self.scenario_guidance.set(Some(guidance));
                    if line_changed {
                        self.scenario_guide_started_ms.set(now);
                    }
                    for title in newly_completed {
                        self.enqueue_scenario_achievement(title, done_count, total_count);
                    }
                    if let Some(bark) = bark {
                        self.show_scenario_bark(bark.speaker, bark.line.to_owned());
                    }
                    self.maybe_trigger_outro_cutscene(completed);
                }
                self.shimmer();
            }
            Some(Err(msg)) => self.show_error(msg),
            None => {}
        }
    }

    fn undo_local_scenario(&self) {
        let next = self.local_scenario.with(|slot| {
            let rt = slot.as_mut()?;
            let (prev_game, prev_state) = rt.undo_snapshot.take()?;
            rt.game = prev_game;
            rt.state = prev_state;
            rt.version += 1;
            let guidance = rt.state.guidance(&rt.game);
            let mv = build_local_scenario_view(rt);
            Some((mv, guidance))
        });
        if let Some((mv, guidance)) = next {
            self.persist_scenario_autosave();
            self.scenario_turn_waiting.set(false);
            self.pending_scenario_deferred.replace(None);
            self.cancel_scenario_beat();
            self.scenario_guidance.set(Some(guidance));
            self.last_seq.replace(mv.game.as_ref().map(|g| g.event_seq));
            self.apply_server_view(mv);
            self.shimmer();
        }
    }

    /// The host updates their display name from the game setup lobby and saves it locally.
    pub fn set_host_name(&self, name: String) {
        let trimmed = name.trim().to_owned();
        if trimmed.is_empty() {
            return;
        }
        self.set_name(trimmed.clone());
        self.configure(|c| c.host_name = Some(trimmed));
    }

    /// The host changes the match's settings in the lobby: those `edit` sets.
    /// Applies optimistically without toggling `busy` so toggling lobby options
    /// never flashes or dims the whole lobby card.
    pub fn configure(&self, edit: impl FnOnce(&mut ConfigureRequest)) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let base = self.base();
        let mut body = ConfigureRequest::new(s.code, s.token);
        edit(&mut body);
        // Optimistically reflect the host's lobby setting immediately (zero flicker).
        self.view.update(|slot| {
            let Some(mv) = slot.as_mut() else { return };
            if mv.game.is_some() || mv.ended {
                return;
            }
            if let Some(tv) = mv.tournament.as_mut() {
                if tv.started {
                    return;
                }
                if let Some(sh) = body.map_shape {
                    tv.config.map_shape = sh;
                }
                if let Some(a) = body.shrines {
                    tv.config.shrines = a;
                }
                if let Some(a) = body.mines {
                    tv.config.mines = a;
                }
                if let Some(a) = body.mills {
                    tv.config.mills = a;
                }
                if let Some(r) = body.random {
                    tv.config.random = r;
                }
                if let Some(ref name) = body.host_name
                    && let Some(slot_name) = mv.players.get_mut(mv.seat.index())
                {
                    *slot_name = name.clone();
                }
            } else {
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
                if let Some(ref name) = body.host_name
                    && let Some(slot_name) = mv.players.get_mut(mv.seat.index())
                {
                    *slot_name = name.clone();
                }
            }
        });
        self.lobby_request(async move { post::<_, MatchView>(&base, "/configure", &body).await });
    }

    /// Sends a lobby mutation without toggling `busy` so the lobby card never
    /// dims or flickers while a setting, faction, team, or bot change saves.
    fn lobby_request(&self, work: impl Future<Output = Result<MatchView, String>> + 'static) {
        let this = *self;
        let sess_gen = self.session_generation.get();
        self.lobby_pending.replace(self.lobby_pending.get().saturating_add(1));
        self.root.run(|| {
            spawn(async move {
                let res = work.await;
                if this.session_generation.get() != sess_gen {
                    return;
                }
                let remaining = this.lobby_pending.get().saturating_sub(1);
                this.lobby_pending.replace(remaining);
                match res {
                    Ok(v) => {
                        this.receive(v);
                        if remaining == 0
                            && let Some(latest) = this.server_view.with(|sv| sv.clone())
                        {
                            this.apply_server_view(latest);
                        }
                    }
                    Err(e) => {
                        if remaining == 0
                            && let Some(auth) = this.server_view.with(|sv| sv.clone())
                        {
                            this.view.set(Some(auth));
                        }
                        this.show_error(e);
                    }
                }
            })
        });
    }

    pub fn join(&self, code: String, name: String) {
        self.remember_lobby_inputs(&name);
        let (this, base) = (*self, self.base());
        self.request(async move { post::<_, Session>(&base, "/join", &JoinRequest { code, name }).await }, move |s| {
            this.enter(s)
        });
    }

    /// Opens the in-game "Switch device" card and requests a fresh handoff code.
    pub fn open_switch_device(&self) {
        self.code_copied.set(false);
        self.link_copied.set(false);
        self.menu.set(Menu::SwitchDevice);
        self.request_handoff();
    }

    /// Requests a single-use code to move this seat to another device.
    pub fn request_handoff(&self) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        self.handoff.set(HandoffState::Loading);
        let (this, base) = (*self, self.base());
        let generation = self.session_generation.get();
        let body = SessionRequest { code: s.code, token: s.token };
        self.root.run(|| {
            spawn(async move {
                let result = post::<_, Handoff>(&base, "/handoff", &body).await;
                if this.session_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(h) => this.handoff.set(HandoffState::Ready(h)),
                    Err(e) => this.handoff.set(HandoffState::Failed(e)),
                }
            })
        });
    }

    /// Claims a seat on this device using a single-use switch code.
    pub fn claim(&self, code: String) {
        let _ = Storage::set_item(SERVER_KEY, self.base());
        let normalized: String =
            code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
        let (this, base) = (*self, self.base());
        self.request(async move { post::<_, Session>(&base, "/claim", &ClaimRequest { code }).await }, move |s| {
            let _ = Storage::set_item(LAST_RESUME_KEY, &normalized);
            this.resume_code.set(String::new());
            this.enter(s);
        });
    }

    pub fn start_match(&self) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        let body = SessionRequest { code: s.code, token: s.token };
        self.request(async move { post::<_, MatchView>(&base, "/start", &body).await }, move |v| this.receive(v));
    }

    /// The tournament host starts the next round once every map in the current
    /// round has finished.
    pub fn next_round(&self) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        let body = SessionRequest { code: s.code, token: s.token };
        self.request(async move { post::<_, MatchView>(&base, "/next-round", &body).await }, move |v| {
            this.watch_pod.set(None);
            this.receive(v);
        });
    }

    /// Withdraws from the current map: turns are skipped and last standing wins.
    pub fn forfeit(&self) {
        self.menu.set(Menu::Closed);
        self.send(Action::Forfeit);
    }

    /// Opens the tournament bracket screen.
    pub fn open_bracket(&self) {
        self.watch(Some(0));
    }

    /// Switches which tournament pod is shown (`None` = own active pod,
    /// `Some(0)` = bracket screen, `Some(id)` = spectate pod `id`).
    pub fn watch(&self, pod_id: Option<u32>) {
        self.menu.set(Menu::Closed);
        self.mode.set(Mode::Idle);
        self.inspect.set(None);
        self.focus.set(None);
        self.tap_focus_armed.replace(true);
        self.dock_drag.set(None);
        self.economy_resource.set(None);
        self.economy_preview.set(None);
        self.dismiss_briefing();
        self.season_open.set(false);
        self.briefing_dismissed.set(None);
        self.season_transition.set(None);
        self.build_open.set(false);
        self.units_open.set(false);
        self.clear_held_units();
        self.trade_open.set(false);
        self.counter.set(None);
        self.history_open.set(false);
        self.players_open.set(false);
        self.reactions_open.set(false);
        self.rules_open.set(false);
        self.spellbook_open.set(false);
        self.mage_upgrade.set(None);
        self.confirm_end_turn.set(false);
        self.victory_dismissed.set(false);
        self.nudge.set(None);
        self.watch_pod.set(pod_id);
        self.clear_replay();
        if self.session.with_untracked(Option::is_some) {
            self.poll();
        }
    }

    /// The host seats a bot of `style` the server plays.
    pub fn add_bot(&self, style: Style) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let base = self.base();
        let body = AddBotRequest { code: s.code, token: s.token, style, team: None, faction: None };
        self.lobby_request(async move { post::<_, MatchView>(&base, "/add-bot", &body).await });
    }

    /// The host removes a bot seat from the lobby before the match starts.
    pub fn remove_bot(&self, seat: PlayerId) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let base = self.base();
        let body = RemoveBotRequest { code: s.code, token: s.token, seat };
        self.lobby_request(async move { post::<_, MatchView>(&base, "/remove-bot", &body).await });
    }

    /// The host changes a bot's difficulty (`Style`) in the lobby.
    pub fn set_bot_style(&self, seat: PlayerId, style: Style) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        self.view.update(|slot| {
            let Some(mv) = slot.as_mut() else { return };
            if mv.game.is_some() || mv.ended {
                return;
            }
            if let Some(entry) = mv.bots.get_mut(seat.index())
                && entry.is_some()
            {
                *entry = Some(style);
            }
        });
        let base = self.base();
        let body = SetBotStyleRequest { code: s.code, token: s.token, seat, style };
        self.lobby_request(async move { post::<_, MatchView>(&base, "/set-bot-style", &body).await });
    }

    /// Assigns `team` (1–4) to `seat` (or our own seat when `None`) in the lobby.
    pub fn set_team(&self, seat: Option<PlayerId>, team: TeamId) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        self.view.update(|slot| {
            let Some(mv) = slot.as_mut() else { return };
            if mv.game.is_some() || mv.ended || mv.tournament.is_some() {
                return;
            }
            let target = seat.unwrap_or(mv.seat).index();
            if mv.teams.len() < mv.players.len() {
                mv.teams = (0..mv.players.len()).map(TeamId::from_index).collect();
            }
            if let Some(entry) = mv.teams.get_mut(target) {
                *entry = team;
            }
        });
        let base = self.base();
        let body = SetTeamRequest { code: s.code, token: s.token, seat, team };
        self.lobby_request(async move { post::<_, MatchView>(&base, "/set-team", &body).await });
    }

    /// Assigns `faction` to `seat` (or our own seat when `None`) in the lobby.
    pub fn set_faction(&self, seat: Option<PlayerId>, faction: Faction) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        self.view.update(|slot| {
            let Some(mv) = slot.as_mut() else { return };
            if mv.game.is_some() || mv.ended {
                return;
            }
            let target = seat.unwrap_or(mv.seat).index();
            if mv.factions.len() < mv.players.len() {
                mv.factions.resize(mv.players.len(), Faction::default());
            }
            if let Some(entry) = mv.factions.get_mut(target) {
                *entry = faction;
            }
        });
        let base = self.base();
        let body = SetFactionRequest { code: s.code, token: s.token, seat, faction };
        self.lobby_request(async move { post::<_, MatchView>(&base, "/set-faction", &body).await });
    }

    /// The host ends the match for every player.
    pub fn end_match(&self) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        let (this, base) = (*self, self.base());
        let body = SessionRequest { code: s.code, token: s.token };
        self.request(async move { post::<_, MatchView>(&base, "/end", &body).await }, move |v| {
            this.menu.set(Menu::Closed);
            this.receive(v)
        });
    }

    /// Refreshes the app: on the web, reloads the page with a cache-busting
    /// address so the browser fetches the latest deployed build while keeping
    /// the saved session; on native builds, re-syncs the match from the server.
    pub fn refresh(&self) {
        self.menu.set(Menu::Closed);
        #[cfg(target_arch = "wasm32")]
        {
            self.root.run(|| {
                spawn(async move {
                    let fresh = refresh_url(app_url().await.as_deref(), nsh_core::time::unix_ms() as u64);
                    web::reload_page(fresh.as_deref());
                })
            });
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pending_actions.replace(Vec::new());
            self.action_in_flight.replace(false);
            self.lobby_pending.replace(0);
            self.busy.set(false);
            self.server_view.replace(None);
            self.last_seq.replace(None);
            if self.session.with_untracked(Option::is_some) {
                self.poll();
            }
        }
    }

    /// Gives up this device's seat and goes back home. In a tournament, tells
    /// the server so a bot takes over the seat (or removes it in the lobby).
    pub fn leave_room(&self) {
        if self.is_tournament()
            && let Some(s) = self.session.get_untracked()
        {
            let base = self.base();
            let body = SessionRequest { code: s.code, token: s.token };
            self.root.run(|| {
                spawn(async move {
                    let _ = post::<_, MatchView>(&base, "/leave", &body).await;
                })
            });
        }
        self.leave();
    }

    /// Gives up this device's seat and goes back home. The match goes on
    /// on the server; the host can end it.
    pub fn leave(&self) {
        Storage::remove_item(SESSION_KEY);
        self.session_generation.with(|g| *g += 1);
        self.poll_generation.with(|g| *g += 1);
        self.stop_poll();
        self.stop_clock();
        self.session.set(None);
        self.reset_match_state();
    }

    fn stop_poll(&self) {
        if let Some(task) = self.poll_task.replace(None) {
            task.cancel();
        }
    }

    /// Called when the app moves into the background: pauses long-polling so
    /// mobile OSes do not spin failed sockets while suspended.
    pub fn on_background(&self) {
        self.stop_poll();
    }

    /// Called when the app returns from the background (e.g., unlocking iPhone,
    /// returning from Mail with a 6-digit login code, or switching back):
    /// restarts long-polling and refreshes account state.
    pub fn on_foreground(&self) {
        if self.session.with_untracked(Option::is_some)
            && !self.view.with_untracked(|v| v.as_ref().is_some_and(|v| v.ended))
        {
            self.poll();
        }
        if self.auth_token.with_untracked(Option::is_some) {
            self.refresh_account(true);
        }
    }

    /// Handles the Android hardware/gesture Back button. Returns `true` when an
    /// open modal, sheet, or overlay was dismissed so the app does not exit.
    pub fn handle_back_press(&self) -> bool {
        if self.rules_open.get_untracked() {
            self.rules_open.set(false);
            return true;
        }
        if self.account_modal.get_untracked() != AccountModal::Closed {
            self.close_account_modal();
            return true;
        }
        if self.home_modal.get_untracked() != HomeModal::Closed {
            self.close_home_modal();
            return true;
        }
        if self.campaign_open.get_untracked() {
            self.close_campaign();
            return true;
        }
        if self.scenario_cutscene.with_untracked(Option::is_some) {
            self.skip_scenario_cutscene();
            return true;
        }
        if self.confirm_end_turn.get_untracked() {
            self.confirm_end_turn.set(false);
            return true;
        }
        if self.mage_upgrade.get_untracked().is_some() {
            self.mage_upgrade.set(None);
            return true;
        }
        if self.menu.get_untracked() != Menu::Closed {
            self.menu.set(Menu::Closed);
            return true;
        }
        if self.spellbook_open.get_untracked() {
            self.spellbook_open.set(false);
            return true;
        }
        if self.trade_open.get_untracked() {
            self.trade_open.set(false);
            return true;
        }
        if self.history_open.get_untracked() {
            self.history_open.set(false);
            return true;
        }
        if self.players_open.get_untracked() {
            self.players_open.set(false);
            return true;
        }
        if self.reactions_open.get_untracked() {
            self.reactions_open.set(false);
            return true;
        }
        if self.season_open.get_untracked() {
            self.season_open.set(false);
            return true;
        }
        if self.build_open.get_untracked() {
            self.build_open.set(false);
            return true;
        }
        if self.units_open.get_untracked() {
            self.units_open.set(false);
            return true;
        }
        if self.economy_resource.get_untracked().is_some() {
            self.economy_resource.set(None);
            return true;
        }
        if self.mode.get_untracked() != Mode::Idle {
            self.mode.set(Mode::Idle);
            return true;
        }
        false
    }

    fn reset_match_state(&self) {
        self.view.set(None);
        self.server_view.replace(None);
        self.pending_actions.replace(Vec::new());
        self.action_in_flight.replace(false);
        self.lobby_pending.replace(0);
        self.watch_pod.set(None);
        self.last_watching_pod.replace(None);
        self.last_tournament_round.replace(None);
        self.busy.set(false);
        self.mode.set(Mode::Idle);
        self.inspect.set(None);
        self.focus.set(None);
        self.tap_focus_armed.replace(true);
        self.dock_drag.set(None);
        self.economy_resource.set(None);
        self.economy_preview.set(None);
        self.dismiss_briefing();
        self.season_open.set(false);
        self.briefing_dismissed.set(None);
        self.season_transition.set(None);
        self.build_open.set(false);
        self.units_open.set(false);
        self.clear_held_units();
        self.trade_open.set(false);
        self.trade_tab.set(TradeTab::Players);
        self.trade_bank_pick.set(None);
        self.trade_give.set(Resources::ZERO);
        self.trade_want.set(Resources::ZERO);
        self.trade_to.set(None);
        self.recurring_give.set(Resources::ZERO);
        self.recurring_want.set(Resources::ZERO);
        self.recurring_to.set(None);
        self.counter.set(None);
        self.history_open.set(false);
        self.players_open.set(false);
        self.reactions_open.set(false);
        self.reactions_shown.set(Vec::new());
        self.last_reaction.replace(None);
        self.menu.set(Menu::Closed);
        self.home_modal.set(HomeModal::Closed);
        self.handoff.set(HandoffState::Idle);
        self.rules_open.set(false);
        self.spellbook_open.set(false);
        self.mage_upgrade.set(None);
        self.confirm_end_turn.set(false);
        self.victory_dismissed.set(false);
        self.nudge.set(None);
        self.spots.set(Spots::default());
        self.seen_nudges.replace(Vec::new());
        self.pending_nudges.replace(Vec::new());
        self.anims.set(Vec::new());
        self.fx.set(Vec::new());
        self.fx_cursor.replace(0.0);
        self.clear_replay();
        self.mana_refilling.set(false);
        self.mana_until.replace(0.0);
        self.roll_gains_gen.with(|g| {
            g.cancel += 1;
            g.shown += 1;
        });
        self.roll_gains.set(RollGains::default());
        self.settled.set(true);
        self.last_seq.replace(None);
        self.last_activity_seq.replace(0);
        self.last_sent_activity.replace(None);
        self.clear_camera_steps();
        self.local_scenario.replace(None);
        self.active_scenario.set(None);
        self.scenario_from_tutorial.set(false);
        self.scenario_guidance.set(None);
        self.scenario_guide_expanded.set(true);
        self.scenario_guide_started_ms.set(0.0);
        self.scenario_checklist_open.set(false);
        self.scenario_hud_hint_hold.set(false);
        self.pending_scenario_focus.replace(None);
        self.scenario_turn_waiting.set(false);
        self.pending_scenario_deferred.replace(None);
        self.cancel_scenario_beat();
        self.scenario_achievement.set(None);
        self.scenario_achievement_queue.replace(Vec::new());
        self.scenario_bark.set(None);
        self.scenario_cutscene.set(None);
        self.scenario_outro_shown.replace(false);
        sound::hush();
    }

    fn remember_lobby_inputs(&self, name: &str) {
        let _ = Storage::set_item(NAME_KEY, name);
        let _ = Storage::set_item(SERVER_KEY, self.base());
    }

    fn enter(&self, session: Session) {
        self.session_generation.with(|g| *g += 1);
        self.reset_match_state();
        let _ = Storage::set_item(SESSION_KEY, serde_json::to_string(&session).expect("json"));
        self.session.set(Some(session));
        self.poll();
    }

    // ----- Sound -----

    pub fn set_effects(&self, on: bool) {
        self.effects_on.set(on);
        let _ = Storage::set_item(EFFECTS_KEY, if on { "on" } else { "off" });
        sound::set_effects(on);
        sound::play(Cue::Tap, 0.3, 1.0);
    }

    pub fn set_music(&self, on: bool) {
        self.music_on.set(on);
        let _ = Storage::set_item(MUSIC_KEY, if on { "on" } else { "off" });
    }

    pub fn set_tips(&self, on: bool) {
        self.tips_on.set(on);
        if !on {
            self.nudge.set(None);
            self.pending_nudges.replace(Vec::new());
        }
        let _ = Storage::set_item(TIPS_KEY, if on { "on" } else { "off" });
    }

    pub fn set_spectator(&self, on: bool) {
        self.spectator_on.set(on);
        if !on {
            // Stop following other players immediately while keeping turn-end recenters intact.
            self.camera_steps.with(|q| q.retain(|s| matches!(s.step, CameraStep::Recenter)));
            self.deferred_remote_activity.replace(false);
            self.spectator_paused_until_recenter.replace(false);
        }
        let _ = Storage::set_item(SPECTATOR_KEY, if on { "on" } else { "off" });
    }

    /// Clears all queued camera steps and hold timers (used on match reset,
    /// pod switch, or when starting the local player's own action).
    pub fn clear_camera_steps(&self) {
        self.camera_steps.with(Vec::clear);
        self.camera_hold_until.replace(0.0);
        self.deferred_remote_activity.replace(false);
        self.pending_scenario_focus.replace(None);
        self.scenario_turn_waiting.set(false);
        self.pending_scenario_deferred.replace(None);
        self.cancel_scenario_beat();
        self.spectator_paused_until_recenter.replace(false);
    }

    /// Temporarily pauses Spectator camera following for the current turn when
    /// the viewer manually pans/zooms or inspects the map. Upcoming turn-end
    /// recentering stays intact and Spectator automatically resumes on the next turn.
    pub fn pause_spectator_follow(&self) {
        let has_recenter = self.camera_steps.with(|q| {
            if let Some(idx) = q.iter().position(|s| matches!(s.step, CameraStep::Recenter)) {
                let mut keep = Vec::with_capacity(q.len());
                for (i, s) in q.iter().copied().enumerate() {
                    if i >= idx || matches!(s.step, CameraStep::Recenter) {
                        keep.push(s);
                    }
                }
                *q = keep;
                true
            } else {
                q.retain(|s| matches!(s.step, CameraStep::Recenter));
                false
            }
        });
        if has_recenter {
            self.spectator_paused_until_recenter.replace(true);
        }
    }

    /// Broadcasts our current board focus/selection during our active turn so
    /// other seats with Spectator mode on can follow along live. Fire-and-forget.
    pub fn broadcast_activity(&self, focus: Option<TileId>, kind: ActivityKind) {
        let Some(sess) = self.session.get_untracked() else {
            return;
        };
        let now = now_ms();
        // Never broadcast live activity while still replaying prior turns,
        // during end-of-round / turn-banner holds, or while spectating.
        if self.is_spectating()
            || !self.settled.get_untracked()
            || self.is_replaying(now)
            || now < self.camera_hold_until.get()
        {
            return;
        }
        let is_my_active_turn = self.view.with_untracked(|v| {
            v.as_ref().and_then(|mv| mv.game.as_ref().map(|g| (g, mv.seat))).is_some_and(|(g, seat)| {
                g.winner().is_none() && g.is_active(seat)
            })
        });
        if !is_my_active_turn {
            return;
        }
        let payload = (focus, kind.clone());
        let should_send = self.last_sent_activity.with(|last| {
            // Do not fire an initial all-idle broadcast before the player touches anything.
            if last.is_none() && focus.is_none() && kind == ActivityKind::Idle {
                return false;
            }
            if last.as_ref() == Some(&payload) {
                return false;
            }
            *last = Some(payload);
            true
        });
        if !should_send {
            return;
        }
        let base = self.base();
        let body = ActivityRequest { code: sess.code, token: sess.token, focus, kind };
        self.root.run(|| {
            spawn(async move {
                let _ = post::<_, OkResponse>(&base, "/activity", &body).await;
            })
        });
    }

    pub fn set_dock_side(&self, side: DockSide) {
        if self.dock_side.get_untracked() == side {
            return;
        }
        self.dock_side.set(side);
        self.spots.set(Spots::default());
        self.hud.update(|h| {
            if side.is_side() {
                h.dock = 0.0;
                h.strip = 0.0;
            } else {
                h.side_w = 0.0;
            }
        });
        let _ = Storage::set_item(DOCK_SIDE_KEY, side.as_key());
    }

    /// Starts or stops the music, in the app's scope so that it outlives
    /// what asked.
    pub fn play_music(&self, on: bool) {
        self.root.run(|| sound::music(on));
    }

    // ----- Actions -----

    /// Sends an action; deterministic actions apply optimistically at once so
    /// the board and HUD respond on the same frame while the server validates
    /// them in order. Ending the turn takes the board back to the whole island.
    pub fn is_unit_held(&self, id: UnitId) -> bool {
        self.held_units.with(|held| held.contains(&id))
    }

    pub fn hold_unit(&self, id: UnitId) {
        self.held_units.update(|held| {
            if !held.contains(&id) {
                held.push(id);
            }
        });
    }

    pub fn unhold_unit(&self, id: UnitId) {
        self.held_units.update(|held| {
            held.retain(|&u| u != id);
        });
    }

    pub fn clear_held_units(&self) {
        if self.held_units.with_untracked(|held| !held.is_empty()) {
            self.held_units.set(Vec::new());
        }
    }

    /// Closes board drawers/modals and submits `Action::EndTurn`.
    pub fn commit_end_turn(&self) {
        self.confirm_end_turn.set(false);
        self.victory_dismissed.set(false);
        self.mode.set(Mode::Idle);
        self.inspect.set(None);
        self.clear_replay();
        self.build_open.set(false);
        self.units_open.set(false);
        self.trade_open.set(false);
        self.economy_resource.set(None);
        self.send(Action::EndTurn);
    }

    /// Submits a sequential batch of actions (e.g., moving or attacking with
    /// multiple selected units stacked on one tile) in FIFO order.
    pub fn send_batch(&self, actions: Vec<Action>) {
        for action in actions {
            self.send(action);
        }
    }

    pub fn send(&self, action: Action) {
        let is_local = self.is_local_scenario_untracked();
        if (!is_local && self.session.get_untracked().is_none()) || self.is_spectating() {
            return;
        }
        self.economy_preview.set(None);
        self.dismiss_briefing();
        let now = now_ms();
        let interrupting_replay = self.is_replaying(now) || self.fx_cursor.get() > now + 200.0;
        self.clear_replay();
        if interrupting_replay {
            self.anims.update(|a| a.retain(|x| x.start <= now));
            self.fx.update(|f| f.retain(|x| x.start <= now));
            self.fx_cursor.replace(now);
            self.follow_settled(now);
        }
        match &action {
            Action::EndTurn => {
                self.confirm_end_turn.set(false);
                self.victory_dismissed.set(false);
                self.inspect.set(None);
                self.build_open.set(false);
                self.units_open.set(false);
                self.clear_held_units();
                self.economy_resource.set(None);
            }
            Action::MoveUnit { unit, .. }
            | Action::Attack { unit, .. }
            | Action::Repair { unit, .. }
            | Action::LayBlockade { unit }
            | Action::LiftBlockade { unit }
            | Action::CastMageSpell { unit, .. }
            | Action::UpgradeMage { unit, .. } => {
                self.unhold_unit(*unit);
            }
            Action::MoveUnits { units, .. } => {
                for &unit in units {
                    self.unhold_unit(unit);
                }
            }
            _ => {}
        }
        if is_local {
            self.apply_local_scenario_action(action);
            return;
        }
        let predicted = self.predict(&action);
        if !predicted {
            if self.busy.get_untracked() {
                return;
            }
            self.busy.set(true);
        }
        self.pending_actions.with(|q| q.push(Queued::Act(action)));
        self.drain_actions();
    }

    /// Takes back the player's last action: the server answers with the view
    /// from before it (or restores the local scenario snapshot immediately).
    pub fn undo(&self) {
        let is_local = self.is_local_scenario_untracked();
        if (!is_local && self.session.get_untracked().is_none()) || self.busy.get_untracked() {
            return;
        }
        self.mode.set(Mode::Idle);
        self.inspect.set(None);
        self.clear_replay();
        self.build_open.set(false);
        self.units_open.set(false);
        self.clear_held_units();
        self.trade_open.set(false);
        if is_local {
            self.undo_local_scenario();
            return;
        }
        self.busy.set(true);
        self.pending_actions.with(|q| q.push(Queued::Undo));
        self.drain_actions();
    }

    /// Applies `action` locally when it is purely deterministic, updating the
    /// view and playing its animations immediately. Returns `true` if applied.
    fn predict(&self, action: &Action) -> bool {
        let Some(mut mv) = self.view.with_untracked(|v| v.clone()) else {
            return false;
        };
        let Some(before) = mv.game.clone() else {
            return false;
        };
        let seat = mv.seat;
        if !before.can_predict_action(seat, action) {
            return false;
        }
        let before_seq = before.event_seq;
        let mut after = before.clone();
        let mut rng = Rng::new(0);
        if after.apply(seat, action.clone(), &mut rng).is_err() {
            return false;
        }
        let fresh: Vec<Event> = after.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
        self.follow_trade(Some(&before), &after);
        self.animate(Some(&before), &after, seat, &mv.players, &mv.bots, &fresh, false);
        self.follow_trade_events(Some(&before), &after, seat, &fresh);
        self.follow_nudges(Some(&before), &after, seat, &fresh);
        self.last_seq.replace(Some(after.event_seq));
        if !after.is_active(seat) {
            self.mode.set(Mode::Idle);
        } else {
            self.reconcile_unit_mode(&after, seat);
        }
        mv.can_undo = action.is_undoable_kind()
            && action.undoable(&fresh)
            && matches!(after.phase, Phase::Playing)
            && after.current == seat;
        mv.game = Some(after);
        self.view.set(Some(mv));
        self.advance_camera(now_ms());
        self.shimmer();
        true
    }

    /// Sends queued actions and undos one at a time in FIFO order, reconciling
    /// with the authoritative server view once the queue empties.
    fn drain_actions(&self) {
        if self.action_in_flight.get() {
            return;
        }
        let Some(next) = self.pending_actions.with(|q| q.first().cloned()) else {
            self.busy.set(false);
            return;
        };
        let Some(s) = self.session.get_untracked() else {
            self.pending_actions.replace(Vec::new());
            self.busy.set(false);
            return;
        };
        self.action_in_flight.replace(true);
        let (this, base) = (*self, self.base());
        let generation = self.session_generation.get();
        self.root.run(|| {
            spawn(async move {
                let result = match next {
                    Queued::Act(action) => {
                        let body = ActionRequest { code: s.code, token: s.token, action };
                        post::<_, MatchView>(&base, "/action", &body).await
                    }
                    Queued::Undo => {
                        let body = SessionRequest { code: s.code, token: s.token };
                        post::<_, MatchView>(&base, "/undo", &body).await
                    }
                };
                if this.session_generation.get() != generation {
                    return;
                }
                this.action_in_flight.replace(false);
                match result {
                    Ok(server_mv) => {
                        this.pending_actions.with(|q| {
                            if !q.is_empty() {
                                q.remove(0);
                            }
                        });
                        let stale =
                            this.server_view.with(|v| v.as_ref().is_some_and(|cur| cur.version >= server_mv.version));
                        if !stale {
                            this.server_view.replace(Some(server_mv.clone()));
                        }
                        let remaining = this.pending_actions.with(|q| q.clone());
                        if remaining.is_empty() {
                            this.busy.set(false);
                            if !stale {
                                this.apply_server_view(server_mv);
                            } else if let Some(latest) = this.server_view.with(|v| v.clone()) {
                                this.apply_server_view(latest);
                            }
                        } else {
                            this.reproject_remaining(&remaining);
                            this.drain_actions();
                        }
                    }
                    Err(e) => {
                        this.pending_actions.replace(Vec::new());
                        this.busy.set(false);
                        this.rollback_optimistic();
                        this.show_error(e);
                    }
                }
            })
        });
    }

    /// Re-applies still-queued predictable actions silently onto the latest
    /// server view so intermediate server updates stay reflected in the UI.
    fn reproject_remaining(&self, remaining: &[Queued]) {
        let Some(mut mv) = self.server_view.with(|v| v.clone()) else {
            return;
        };
        let Some(mut game) = mv.game.clone() else {
            return;
        };
        let seat = mv.seat;
        let mut rng = Rng::new(0);
        for item in remaining {
            let Queued::Act(action) = item else { return };
            if !game.can_predict_action(seat, action) {
                return;
            }
            if game.apply(seat, action.clone(), &mut rng).is_err() {
                return;
            }
        }
        mv.game = Some(game);
        self.clear_replay();
        self.view.set(Some(mv));
    }

    /// Restores the last authoritative server view after a rejected action.
    fn rollback_optimistic(&self) {
        if let Some(sv) = self.server_view.with(|v| v.clone()) {
            let seq = sv.game.as_ref().map(|g| g.event_seq);
            self.last_seq.replace(seq);
            self.clear_replay();
            self.view.set(Some(sv));
        }
    }

    /// Points the board at `tile`, or returns to the recentered overview (`None`).
    /// The camera flies there even when it is already the focus, as the player may
    /// have panned away. Focusing a specific tile consumes the 1-shot tap-to-focus
    /// allowance so subsequent tile taps stay put; returning to the recentered
    /// overview (`None`) re-arms 1 tap-to-focus.
    pub fn look_at(&self, tile: Option<TileId>) {
        self.tap_focus_armed.replace(tile.is_none());
        self.focus.update(|f| *f = tile);
    }

    /// Explicitly recenters the camera to full-island fit (the **Recenter** button)
    /// and re-arms the 1-shot tap-to-focus zoom/pan.
    pub fn recenter(&self) {
        self.look_at(None);
    }

    /// Focuses `tile` in response to the player's 1-shot tap-to-focus click,
    /// cancelling any queued turn-transition camera steps (`Recenter` / `Follow`)
    /// so a delayed recenter beat cannot yank the camera back out after the tap.
    pub fn focus_from_tap(&self, tile: TileId) {
        self.camera_steps.with(Vec::clear);
        self.look_at(Some(tile));
    }

    /// Consumes the 1-shot tap-to-focus allowance if currently armed (returns `true`
    /// at most once after a turn starts or while in the recentered position).
    pub fn take_tap_focus(&self) -> bool {
        self.tap_focus_armed.replace(false)
    }

    /// Re-arms the 1-shot tap-to-focus allowance when the player's turn starts.
    pub fn arm_tap_focus(&self) {
        self.tap_focus_armed.replace(true);
    }

    /// Clears the 1-shot tap-to-focus allowance when the player manually pans or zooms.
    pub fn disarm_tap_focus(&self) {
        self.tap_focus_armed.replace(false);
    }

    /// Sends a reaction everyone sees. Neither held back by an action in
    /// flight nor holding one back.
    pub fn react(&self, reaction: Reaction) {
        let Some(s) = self.session.get_untracked() else {
            return;
        };
        self.reactions_open.set(false);
        let (this, base) = (*self, self.base());
        let body = ReactRequest { code: s.code, token: s.token, reaction };
        self.root.run(|| {
            spawn(async move {
                match post::<_, MatchView>(&base, "/react", &body).await {
                    Ok(v) => this.receive(v),
                    Err(e) => this.show_error(e),
                }
            })
        });
    }

    /// Shows reactions newer than the last seen beside their senders' chips
    /// for a moment; ones sent before this device arrived are not replayed.
    fn show_reactions(&self, reactions: &[SentReaction]) {
        let latest = reactions.last().map_or(0, |r| r.seq);
        let Some(seen) = self.last_reaction.replace(Some(latest)) else {
            return;
        };
        let fresh: Vec<SentReaction> = reactions.iter().filter(|r| r.seq > seen).copied().collect();
        if fresh.is_empty() {
            return;
        }
        self.reactions_shown.update(|shown| shown.extend(fresh.iter().copied()));
        let shown = self.reactions_shown;
        self.root.run(|| {
            set_timeout(Duration::from_millis(REACTION_SHOW_MS), move || {
                shown.update(|s| s.retain(|r| !fresh.iter().any(|f| f.seq == r.seq)))
            })
        });
    }

    /// Shows `nudge` over the dock until the next press.
    fn show_nudge(&self, nudge: Nudge) {
        self.seen_nudges.with(|s| s.push(nudge));
        self.nudge.set(Some(nudge));
    }

    /// Hides the showing tip, and shows the next one waiting, if any.
    pub fn hide_nudge(&self) {
        self.nudge.set(None);
        let next = self.pending_nudges.with(|p| (!p.is_empty()).then(|| p.remove(0)));
        if let Some(n) = next {
            self.show_nudge(n);
        }
    }

    /// Hides the showing tip when it is no longer on offer, and shows what
    /// just became so. Each shows once a turn, which starts afresh when the
    /// player's turn does. Tips about something that just happened wait for
    /// the showing one to go; the rest show only when nothing else does.
    fn follow_nudges(&self, before: Option<&Game>, after: &Game, seat: PlayerId, events: &[Event]) {
        if events.iter().any(|e| matches!(e, Event::TurnStarted { player, .. } if *player == seat)) {
            self.seen_nudges.replace(Vec::new());
            self.pending_nudges.replace(Vec::new());
        }
        if !self.tips_on.get_untracked() {
            return;
        }
        let on_offer = nudge::available(after, seat);
        self.pending_nudges.with(|p| p.retain(|n| on_offer.contains(n)));
        if self.nudge.get_untracked().is_some_and(|n| !on_offer.contains(&n)) {
            self.hide_nudge();
        }
        let Some(before) = before else {
            return;
        };
        let (seen, pending) = (self.seen_nudges.get(), self.pending_nudges.get());
        let showing = self.nudge.get_untracked();
        let fresh: Vec<Nudge> = nudge::fresh(before, after, seat, &on_offer, &seen)
            .into_iter()
            .filter(|n| !pending.contains(n) && showing != Some(*n))
            .collect();
        self.pending_nudges.with(|p| {
            p.extend(fresh.iter().copied().filter(|n| n.queues()));
            // `available` lists them by priority.
            p.sort_by_key(|n| on_offer.iter().position(|o| o == n));
        });
        if showing.is_some() {
            return;
        }
        let next = self.pending_nudges.with(|p| (!p.is_empty()).then(|| p.remove(0)));
        if let Some(n) = next.or_else(|| fresh.first().copied()) {
            self.show_nudge(n);
        }
    }

    fn request<T: 'static>(
        &self,
        call: impl Future<Output = Result<T, String>> + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        let this = *self;
        self.root.run(|| {
            spawn(async move {
                let result = call.await;
                this.busy.set(false);
                match result {
                    Ok(value) => done(value),
                    Err(e) => this.show_error(e),
                }
            })
        });
    }

    /// Long-polls the server for every new version of the match.
    fn poll(&self) {
        self.stop_poll();
        let generation = self.poll_generation.with(|g| {
            *g += 1;
            *g
        });
        let this = *self;
        let task = self.root.run(|| {
            spawn(async move {
                loop {
                    if this.poll_generation.get() != generation {
                        return;
                    }
                    let Some(s) = this.session.get_untracked() else {
                        return;
                    };
                    let watch = this.watch_pod.get_untracked();
                    let same_watch = this.server_view.with(|v| {
                        v.as_ref().is_some_and(|v| {
                            let cur = v.tournament.as_ref().and_then(|t| t.watching_pod);
                            match watch {
                                Some(0) => cur.is_none(),
                                Some(id) => cur == Some(id),
                                None => v.tournament.as_ref().is_none_or(|t| cur == t.my_pod),
                            }
                        })
                    });
                    let prev_version = this.server_view.with(|v| v.as_ref().map_or(0, |v| v.version));
                    let since = if same_watch { prev_version } else { 0 };
                    let url = match watch {
                        Some(id) => {
                            format!("{}/poll?code={}&token={}&since={since}&watch={id}", this.base(), s.code, s.token)
                        }
                        None => format!("{}/poll?code={}&token={}&since={since}", this.base(), s.code, s.token),
                    };
                    match get_poll::<MatchView>(&url).await {
                        Ok(view) if this.poll_generation.get() == generation => {
                            this.connected.set(true);
                            let ended = view.ended;
                            let unchanged = !same_watch && prev_version > 0 && view.version <= prev_version;
                            this.receive(view);
                            // Nothing more will change in an ended match.
                            if ended {
                                return;
                            }
                            // Guard against tight polling if a requested `watch` pod
                            // does not match the server's returned `watching_pod`.
                            if unchanged {
                                timer(Duration::from_millis(500)).await;
                            }
                        }
                        Ok(_) => return,
                        Err(e)
                            if e.contains("not seated")
                                || e.contains("No match")
                                || e.contains("No tournament")
                                || e.contains("Moved to another device") =>
                        {
                            this.show_error(e);
                            this.leave();
                            return;
                        }
                        Err(_) => {
                            this.connected.set(false);
                            timer(Duration::from_secs(2)).await;
                        }
                    }
                }
            })
        });
        self.poll_task.replace(Some(task));
    }

    /// Takes a view from the server if it is newer than ours (or switches the
    /// watched tournament pod), animating the events it brings. Defers UI
    /// replacement while optimistic actions are in flight so a concurrent poll
    /// never clobbers a predicted state.
    fn receive(&self, view: MatchView) {
        let stale = self.server_view.with(|v| {
            v.as_ref().is_some_and(|cur| {
                cur.version > view.version
                    || (cur.version == view.version
                        && cur.tournament.as_ref().and_then(|t| t.watching_pod)
                            == view.tournament.as_ref().and_then(|t| t.watching_pod))
            })
        });
        if stale {
            return;
        }
        self.server_view.replace(Some(view.clone()));
        if self.action_in_flight.get()
            || self.pending_actions.with(|q| !q.is_empty())
            || (view.game.is_none() && self.lobby_pending.get() > 0)
        {
            return;
        }
        self.apply_server_view(view);
    }

    fn apply_server_view(&self, view: MatchView) {
        if view.tournament.is_none()
            && let Some(mut sess) = self.session.get_untracked()
            && sess.code == view.code
            && sess.seat != view.seat
        {
            sess.seat = view.seat;
            if let Ok(json) = serde_json::to_string(&sess) {
                let _ = Storage::set_item(SESSION_KEY, json);
            }
            self.session.set(Some(sess));
        }
        let mut jump_to_new_round = false;
        let watching = view.tournament.as_ref().and_then(|t| t.watching_pod);
        let spectating = view.tournament.as_ref().is_some_and(|t| t.spectating)
            || view.game.as_ref().is_some_and(|g| g.is_inactive_player(view.seat));
        if let Some(tv) = &view.tournament {
            let prev_round = self.last_tournament_round.replace(tv.started.then_some(tv.current_round));
            if tv.started
                && prev_round.is_some_and(|r| r != tv.current_round)
                && tv.my_pod.is_some()
                && self.watch_pod.get_untracked().is_some()
            {
                // A new round started and we're seated in it: pull us into our map!
                jump_to_new_round = true;
            }
            let prev_pod = self.last_watching_pod.replace(watching);
            if prev_pod != watching {
                self.last_seq.replace(None);
                self.last_reaction.replace(None);
                self.last_activity_seq.replace(0);
                self.last_sent_activity.replace(None);
                self.clear_camera_steps();
                self.anims.set(Vec::new());
                self.fx.set(Vec::new());
                self.fx_cursor.replace(0.0);
                self.mana_refilling.set(false);
                self.mana_until.replace(0.0);
                self.mode.set(Mode::Idle);
                self.inspect.set(None);
                self.focus.set(None);
                self.economy_resource.set(None);
                self.economy_preview.set(None);
                self.dismiss_briefing();
                self.clear_replay();
                self.build_open.set(false);
                self.units_open.set(false);
                self.clear_held_units();
                self.trade_open.set(false);
                self.spellbook_open.set(false);
                self.mage_upgrade.set(None);
                self.confirm_end_turn.set(false);
                self.victory_dismissed.set(false);
                self.nudge.set(None);
            }
        }
        if let Some(game) = &view.game {
            let previous = self.game();
            // Clear board-indexed UI state if the map geometry changed (e.g. advancing
            // tournament rounds onto a different-sized board without changing `watching_pod`).
            let board_changed = previous.as_ref().is_some_and(|p| {
                p.board.tiles.len() != game.board.tiles.len()
                    || p.board.vertices.len() != game.board.vertices.len()
                    || p.board.edges.len() != game.board.edges.len()
            });
            if board_changed {
                self.last_seq.replace(None);
                self.last_activity_seq.replace(0);
                self.last_sent_activity.replace(None);
                self.clear_camera_steps();
                self.anims.set(Vec::new());
                self.fx.set(Vec::new());
                self.fx_cursor.replace(0.0);
                self.clear_replay();
                self.mode.set(Mode::Idle);
                self.inspect.set(None);
                self.focus.set(None);
            }
            let game_changed = previous.as_ref().is_none_or(|p| {
                p.event_seq != game.event_seq || p.phase != game.phase || p.current != game.current
            });
            self.follow_trade(previous.as_ref(), game);
            let latest = game.event_seq;
            match self.last_seq.get() {
                // First sight of this match: show it as it is, animate nothing
                // old, but say whose turn it is while the island is set up.
                None if matches!(game.phase, Phase::Setup { .. }) => {
                    self.animate(None, game, view.seat, &view.players, &view.bots, &[], spectating)
                }
                None => {}
                Some(seen) => {
                    let fresh: Vec<Event> =
                        game.events.iter().filter(|e| e.seq > seen).map(|e| e.event.clone()).collect();
                    // Skip re-animating no-op views (e.g. reactions or activity broadcasts) so
                    // an active replay timeline and queued spectator camera pans are never wiped.
                    if !fresh.is_empty() || game_changed {
                        self.animate(previous.as_ref(), game, view.seat, &view.players, &view.bots, &fresh, spectating);
                        if !spectating {
                            self.follow_trade_events(previous.as_ref(), game, view.seat, &fresh);
                            self.follow_nudges(previous.as_ref(), game, view.seat, &fresh);
                        }
                    }
                }
            }
            self.last_seq.replace(Some(latest));
            if spectating || !game.is_active(view.seat) {
                self.mode.set(Mode::Idle);
                self.confirm_end_turn.set(false);
                // In the local tutorial, stay on the board when the final outpost falls
                // so Halvar's defeat bark and Old Torsten's victory note play out cleanly
                // instead of jumping straight into the Victory Stats screen.
                if self.is_local_scenario_untracked() && matches!(game.phase, Phase::Finished { .. }) {
                    self.victory_dismissed.set(true);
                } else {
                    self.victory_dismissed.set(false);
                }
                self.clear_held_units();
                self.last_sent_activity.replace(None);
            } else if game_changed {
                if previous.is_none()
                    || previous.as_ref().is_some_and(|p| {
                        p.round != game.round
                            || p.current != game.current
                            || (matches!(p.phase, Phase::Setup { .. }) && matches!(game.phase, Phase::Playing))
                    })
                {
                    self.clear_held_units();
                    self.arm_tap_focus();
                } else if self.held_units.with_untracked(|h| !h.is_empty()) {
                    self.held_units.update(|held| {
                        held.retain(|&id| game.unit(id).is_some_and(|u| u.owner == view.seat));
                    });
                }
                self.reconcile_unit_mode(game, view.seat);
            }
        }
        let has_board = view.game.is_some();
        let reactions = view.reactions.clone();
        // If we are still in the lobby and an optimistic configure already rendered
        // the exact same visible lobby state, avoid a redundant second card rebuild.
        let same_lobby = !has_board
            && self.view.with_untracked(|cur| {
                cur.as_ref().is_some_and(|c| {
                    c.game.is_none()
                        && c.code == view.code
                        && c.seat == view.seat
                        && c.players == view.players
                        && c.teams == view.teams
                        && c.colors == view.colors
                        && c.factions == view.factions
                        && c.ended == view.ended
                        && c.settings == view.settings
                        && c.random == view.random
                        && c.bots == view.bots
                        && c.tournament == view.tournament
                })
            });
        if !same_lobby {
            self.view.set(Some(view));
        }
        self.show_reactions(&reactions);
        let now = now_ms();
        self.advance_camera(now);
        if let Some(latest_view) = self.view.get_untracked() {
            self.follow_remote_activity(&latest_view, spectating);
        }
        // Keep ambient board animations (sprites, waves, clouds, spells) ticking.
        if has_board {
            self.shimmer();
        }
        if jump_to_new_round {
            self.watch(None);
        }
    }

    /// Keeps the current targeting mode active after an update only while valid
    /// targets remain; otherwise returns cleanly to `Mode::Idle` without
    /// altering which menu drawer is open.
    fn reconcile_unit_mode(&self, g: &Game, seat: PlayerId) {
        let cur = self.mode.get_untracked();
        match cur {
            Mode::Unit(id) | Mode::MageSpell(id, _) | Mode::ConfirmAttack(id, _) | Mode::ConfirmWardMove(id, _) => {
                if g.unit_context(seat, id).is_some_and(|ctx| ctx.has_remaining_actions) {
                    if !matches!(cur, Mode::Unit(_) | Mode::MageSpell(_, _)) {
                        self.mode.set(Mode::Unit(id));
                    }
                } else {
                    self.mode.set(Mode::Idle);
                }
            }
            Mode::TileUnits(tile, filter)
            | Mode::ConfirmGroupAttack(tile, filter, _)
            | Mode::ConfirmGroupWardMove(tile, filter, _) => {
                let ready: Vec<UnitId> = crate::board::tile_group_units_filtered(g, seat, tile, filter)
                    .into_iter()
                    .filter(|&id| g.unit_context(seat, id).is_some_and(|ctx| ctx.has_remaining_actions))
                    .collect();
                match ready.as_slice() {
                    [] => self.mode.set(Mode::Idle),
                    [only] => self.mode.set(Mode::Unit(*only)),
                    _ => {
                        if !matches!(cur, Mode::TileUnits(_, _)) {
                            self.mode.set(Mode::TileUnits(tile, filter));
                        }
                    }
                }
            }
            Mode::Road if !g.has_road_spot(seat) => self.mode.set(Mode::Idle),
            Mode::Outpost if !g.has_outpost_spot(seat) => self.mode.set(Mode::Idle),
            _ => {}
        }
    }

    /// Clears a counter draft when the offer it answers changes or closes.
    fn follow_trade(&self, before: Option<&Game>, after: &Game) {
        let same = match (before.and_then(|g| g.trade.as_ref()), after.trade.as_ref()) {
            (Some(a), Some(b)) => (a.from, a.to, a.give, a.want) == (b.from, b.to, b.give, b.want),
            _ => false,
        };
        if !same {
            self.counter.set(None);
        }
    }

    /// Follows the player's own offer: a declined one reopens the composer
    /// with the draft intact; a completed one clears the draft. Bots answer
    /// within the same view, so the offer may open and close in `events`.
    fn follow_trade_events(&self, before: Option<&Game>, after: &Game, seat: PlayerId, events: &[Event]) {
        let was_mine = before.and_then(|g| g.trade.as_ref()).is_some_and(|o| o.from == seat)
            || events.iter().any(|e| matches!(e, Event::TradeProposed { from, .. } if *from == seat));
        let traded = events.iter().any(|e| matches!(e, Event::Traded { from, .. } if *from == seat));
        if traded {
            self.trade_give.set(Resources::ZERO);
            self.trade_want.set(Resources::ZERO);
            self.trade_to.set(None);
        } else if was_mine
            && after.trade.is_none()
            && after.is_active(seat)
            && events.iter().any(|e| matches!(e, Event::TradeDeclined { .. }))
            && !events.iter().any(|e| matches!(e, Event::TradeCancelled { .. }))
        {
            self.trade_tab.set(TradeTab::Players);
            self.trade_open.set(true);
        }
    }

    /// Pans the camera and pulses a tap highlight when another active player
    /// broadcasts a fresh `TurnActivity` while Spectator mode is on.
    fn follow_remote_activity(&self, view: &MatchView, spectating: bool) {
        if !self.spectator_on.get_untracked() {
            return;
        }
        let Some(game) = view.game.as_ref() else {
            return;
        };
        let Some(act) = view.activity.as_ref() else {
            return;
        };
        if !game.is_active(act.seat) || (!spectating && act.seat == view.seat) {
            return;
        }
        if act.seq <= self.last_activity_seq.get() {
            return;
        }
        let now = now_ms();
        if now < self.camera_hold_until.get() || self.is_replaying(now) {
            // Defer live Spectator follow until the end-turn beat, recenter,
            // end-of-round actions, and turn banner complete, then resume automatically.
            self.deferred_remote_activity.replace(true);
            self.run_clock();
            return;
        }
        self.deferred_remote_activity.replace(false);
        self.last_activity_seq.replace(act.seq);
        // Do not yank the camera while the observer is inspecting something themselves
        // or paused following for the current turn.
        if self.inspect.get_untracked().is_some() || self.spectator_paused_until_recenter.get() {
            return;
        }
        if let Some(tile) = board::activity_focus_tile(game, act) {
            // Drop only stale Follow steps for the current turn; never cancel upcoming Recenter.
            self.camera_steps.with(|q| {
                let cut = q.iter().position(|s| matches!(s.step, CameraStep::Recenter)).unwrap_or(q.len());
                let mut i = 0;
                q.retain(|s| {
                    let keep = i >= cut || matches!(s.step, CameraStep::Recenter);
                    i += 1;
                    keep
                });
            });
            // Spectator follow pans must not consume the player's turn-start tap-to-focus.
            self.focus.update(|f| *f = Some(tile));
        }
        if let Some((at, radius)) = board::activity_world_pos(game, act) {
            let color = palette::player_in(game, act.seat);
            self.anims.update(|a| {
                a.push(Anim { start: now, dur: SPECTATOR_TAP_MS, kind: AnimKind::SpectatorFocus { at, color, radius } });
            });
            self.run_clock();
        }
    }

    /// Enqueues smooth camera pans synced to the replay clock (e.g. a bot's
    /// slowed-down turn, end-of-turn recentering, or another player's action burst).
    fn schedule_camera_steps(&self, steps: Vec<(f64, CameraStep)>) {
        if steps.is_empty() {
            return;
        }
        let spectator = self.spectator_on.get_untracked();
        let mut last_sent: Option<(f64, CameraStep)> = None;
        let mut added = false;
        self.camera_steps.with(|q| {
            for (at, step) in steps {
                if matches!(step, CameraStep::Follow(_)) && !spectator {
                    continue;
                }
                if let Some((prev_at, prev_step)) = last_sent
                    && prev_step == step
                    && (at - prev_at).abs() < 350.0
                {
                    continue;
                }
                last_sent = Some((at, step));
                q.push(ScheduledCameraStep { at, step });
                added = true;
            }
            if added {
                q.sort_by(|a, b| a.at.total_cmp(&b.at));
            }
        });
        if added {
            self.run_clock();
        }
    }

    /// Executes any due scheduled camera steps and resumes deferred remote
    /// `TurnActivity` once `camera_hold_until` and replay finish.
    fn advance_camera(&self, now: f64) {
        let mut due: Vec<CameraStep> = Vec::new();
        self.camera_steps.with(|q| {
            let split = q.partition_point(|s| s.at <= now);
            if split > 0 {
                due.extend(q.drain(..split).map(|s| s.step));
            }
        });
        let mut target: Option<Option<TileId>> = None;
        let mut saw_recenter = false;
        for step in due {
            match step {
                CameraStep::Recenter => {
                    self.spectator_paused_until_recenter.replace(false);
                    saw_recenter = true;
                    if self.inspect.get_untracked().is_none() {
                        target = Some(None);
                    }
                }
                CameraStep::Follow(tile) => {
                    if self.spectator_on.get_untracked()
                        && !self.spectator_paused_until_recenter.get()
                        && self.inspect.get_untracked().is_none()
                    {
                        target = Some(Some(tile));
                    }
                }
            }
        }
        if let Some(t) = target {
            // Automated spectator Follow steps must not disarm the player's
            // turn-start tap-to-focus allowance; Recenter always re-arms it.
            self.focus.update(|f| *f = t);
        }
        if saw_recenter {
            self.arm_tap_focus();
        }
        let hold = self.camera_hold_until.get();
        if hold > 0.0 && now >= hold {
            self.camera_hold_until.replace(0.0);
            if self.focus.get_untracked().is_none()
                && self.view.with_untracked(|v| {
                    v.as_ref().is_some_and(|mv| mv.game.as_ref().is_some_and(|g| g.is_active(mv.seat)))
                })
            {
                self.arm_tap_focus();
            }
            // Refresh board highlights now that the turn-banner hold cleared.
            self.replay_step.update(|s| *s = s.wrapping_add(1));
        }
        if self.deferred_remote_activity.get() && now >= self.camera_hold_until.get() && !self.is_replaying(now) {
            self.deferred_remote_activity.replace(false);
            if self.spectator_on.get_untracked() {
                let spectating = self.is_spectating();
                if let Some(latest) = self.view.get_untracked() {
                    self.follow_remote_activity(&latest, spectating);
                }
            }
        }
        if now >= self.camera_hold_until.get()
            && !self.is_replaying(now)
            && self.camera_steps.with(|q| q.is_empty())
        {
            if self.scenario_turn_waiting.get_untracked() {
                self.scenario_turn_waiting.set(false);
                let focus_tile = self.pending_scenario_focus.replace(None);
                if let Some(deferred) = self.pending_scenario_deferred.replace(None) {
                    if !deferred.achievements.is_empty() || deferred.bark.is_some() {
                        // Step cleanly 1-at-a-time: achievement -> bark (pauses until `✕`) -> next objective.
                        self.begin_scenario_beat(
                            PendingScenarioBeat {
                                guidance: deferred.guidance,
                                expand_card: deferred.expand_card,
                                restart_typewriter: deferred.restart_typewriter,
                                achievements: deferred.achievements,
                                bark: deferred.bark,
                                focus_tile,
                                waiting_for_achievement: false,
                                waiting_for_bark: false,
                            },
                            180,
                        );
                    } else {
                        let completed = deferred.guidance.completed;
                        self.scenario_guidance.set(Some(deferred.guidance));
                        if deferred.expand_card {
                            self.scenario_guide_expanded.set(true);
                        }
                        if deferred.restart_typewriter {
                            self.scenario_guide_started_ms.set(now);
                        }
                        if let Some(tile) = focus_tile {
                            self.look_at(Some(tile));
                        }
                        self.maybe_trigger_outro_cutscene(completed);
                        self.shimmer();
                    }
                } else if let Some(tile) = focus_tile {
                    self.look_at(Some(tile));
                }
            } else if let Some(tile) = self.pending_scenario_focus.replace(None) {
                self.look_at(Some(tile));
            }
        }
    }

    /// Schedules what `events` show, one beat after another: turn-start harvests,
    /// upkeep/deficits, each move on the board, and only once the board has
    /// settled, the next turn's banner.
    fn animate(
        &self,
        before: Option<&Game>,
        after: &Game,
        seat: PlayerId,
        names: &[String],
        bots: &[Option<Style>],
        events: &[Event],
        spectating: bool,
    ) {
        let now = now_ms();
        let spectator = self.spectator_on.get_untracked();
        // Catching up on several turns at once: keep a full round of turns when
        // Spectator mode is on so multi-bot turns all replay visibly.
        let turns: Vec<usize> =
            events.iter().enumerate().filter(|(_, e)| matches!(e, Event::TurnStarted { .. })).map(|(i, _)| i).collect();
        let keep_turns = if spectator { after.players.len().max(2) + 1 } else { 2 };
        let skip_idx = turns.len().checked_sub(keep_turns).map_or(0, |i| turns[i] + 1);
        let (skipped_events, events) = events.split_at(skip_idx);
        let mut sim = before.cloned();
        if let Some(g) = sim.as_mut() {
            for ev in skipped_events {
                apply_visual_event(g, ev, after);
            }
        }
        let replay_base = sim.clone();
        let mut visual_changes: Vec<VisualChange> = Vec::new();
        let name = |p: PlayerId| crate::rules::player_name(names, p);
        let is_mine = |player: PlayerId| !spectating && player == seat;
        let is_bot_seat = |player: PlayerId| bots.get(player.index()).is_some_and(Option::is_some);
        let banner = |player: PlayerId, round: u32, start: f64| {
            let mine = is_mine(player);
            let subtitle = match after.phase {
                Phase::Setup { step, .. } if mine => format!("Place your {}", after.setup_building_kind(step).name()),
                Phase::Setup { .. } => "Setting up the island".to_owned(),
                _ => format!("Round {round}"),
            };
            if mine {
                haptic(Haptic::Notification(HapticNotification::Success));
            }
            Fx {
                start,
                dur: if mine { fx::MY_BANNER_MS } else { fx::BANNER_MS },
                kind: FxKind::Banner {
                    title: if mine { "Your turn!".to_owned() } else { format!("{}'s turn", name(player)) },
                    subtitle,
                    color: palette::player_in(after, player),
                    mine,
                },
            }
        };

        let (mut anims, mut effects) = (Vec::new(), Vec::new());
        // The sounds that go with them, and when.
        let mut cues: Vec<(f64, (Cue, f32, f32))> = Vec::new();
        // Camera waypoints: Spectator follow pans and post-turn-end recenters.
        let mut camera_steps: Vec<(f64, CameraStep)> = Vec::new();
        let mut turn_camera_hold: f64 = 0.0;
        let mut turn_start_floor: f64 = now;
        let mut zoomed_this_turn: bool = self.focus.get_untracked().is_some();
        let turn_cue = |player: PlayerId| {
            if is_mine(player) { (Cue::Horn, 0.25, 1.0) } else { (Cue::TurnOther, 0.5, 1.0) }
        };
        // The player's own moves show at once (never waiting behind an earlier
        // turn banner or harvest wave). Anyone else's, and what the
        // round's end does (bandits wander, items come and go), play one
        // after another so each can be followed.
        let starts_mine = !spectating && before.is_some_and(|b| b.current == seat);
        let own =
            starts_mine && after.current == seat && !events.iter().any(|e| matches!(e, Event::TurnStarted { .. }));
        // Effects play one after another, after those already queued; when
        // the queue falls far behind the game or the player acts over a pending
        // opponent replay, drop future stale animations so `settled` and End Turn
        // are never left stuck behind a cleared replay.
        let mut cursor = if starts_mine { now } else { now.max(self.fx_cursor.get()) };
        let mut reset_replay = starts_mine;
        let max_backlog = if spectator { MAX_BACKLOG_SPECTATOR_MS } else { MAX_BACKLOG_MS };
        if (starts_mine && self.fx_cursor.get() > now) || cursor - now > max_backlog {
            self.anims.update(|a| a.retain(|x| x.start <= now));
            self.fx.update(|f| f.retain(|x| x.start <= now));
            self.mana_until.replace(now);
            self.roll_gains_gen.with(|g| g.cancel += 1);
            self.clear_replay();
            reset_replay = true;
            cursor = now;
            self.fx_cursor.replace(now);
        }
        let mut turn_actor = sim.as_ref().map_or(after.current, |b| b.current);
        let advance_cursor = |cursor: &mut f64, dur: f64, slow_bot: bool| {
            if slow_bot {
                *cursor += dur.max(BOT_MOVE_STEP_MS);
            } else {
                *cursor += dur.min(MOVE_STEP_MS);
            }
        };
        // A turn's banner waits for the board and any prior banner/overlay to settle, so it hides none of it.
        let queued = self.anims.with_untracked(|a| a.iter().map(Anim::end).fold(0.0, f64::max));
        let calm = |anims: &[Anim]| anims.iter().map(Anim::end).fold(queued, f64::max) + SETTLE_MS;
        let queued_fx = self.fx.with_untracked(|f| f.iter().map(Fx::end).fold(0.0, f64::max));
        let calm_fx = |effects: &[Fx]| effects.iter().map(Fx::end).fold(queued_fx, f64::max);
        // When this batch's tiles light up, each one's place in the wave, and
        // how many badges each has had.
        let mut harvest = cursor;
        let mut wave: Vec<(TileId, f64)> = Vec::new();
        let lag = |wave: &[(TileId, f64)], tile: TileId| wave.iter().find(|w| w.0 == tile).map_or(0.0, |w| w.1);
        let mut badges: Vec<(TileId, u32)> = Vec::new();
        // Each roll in this batch: when its bubbles finish and what `seat` got.
        let mut pending_roll_gains: Vec<(f64, Resources)> = Vec::new();
        let mut cur_roll: Option<(f64, Resources)> = None;
        // Track coupled event chains so visual impacts and board-state mutations
        // happen on landing/impact rather than immediately or one step late.
        let mut last_unit_move: Option<(TileId, f64)> = None;
        let mut last_robber_move: Option<(TileId, f64)> = None;
        let mut pending_attack_impact: Option<(TileId, f64)> = None;
        let mut pending_tile_impact: Option<(TileId, f64)> = None;
        let mut pending_spell_impact: Option<f64> = None;
        let mut last_building_damage: Option<(kings_cove_engine::VertexId, f64)> = None;
        let mut last_road_damage: Option<(kings_cove_engine::EdgeId, f64)> = None;
        let mut last_tb_damage: Option<(TileId, f64)> = None;
        let mut last_kill_at: Option<f64> = None;
        let mut matched_structure_attackers: Vec<UnitId> = Vec::new();
        // When a Bandit's Hoard spawns a bandit, delay its dramatic ambush until after the icon reveals.
        let mut pending_hoard_ambush: Option<f64> = None;
        // When Lure is cast, delay the bandit's slide briefly so the hook casts out before reeling it in.
        let mut pending_lure_reel: Option<f64> = None;
        let mut setup_banner_start: Option<f64> = None;

        // Identify end-of-round spans so the camera recenters right after the
        // last player's end-of-turn spawns, the HUD switches to "End of round",
        // and end-of-round actions run outside Spectator mode without float badges.
        let eor_spans = find_end_of_round_spans(events);
        let mut in_end_of_round = false;
        let mut just_ended_round = false;

        for (ev_order, event) in events.iter().enumerate() {
            let cur_game = sim.as_ref().unwrap_or(after);
            if let Some(&(_, _, eor_round)) = eor_spans.iter().find(|&&(start, _, _)| start == ev_order) {
                let last_anim_end = anims.iter().map(Anim::end).fold(queued, f64::max);
                let has_prior_anims = last_anim_end > turn_start_floor;
                let settled_at = cursor.max(calm(&anims)).max(calm_fx(&effects));
                let recenter_at = settled_at + if has_prior_anims { END_TURN_RECENTER_BEAT_MS } else { 0.0 };
                let should_glide_wait = has_prior_anims || zoomed_this_turn;
                let eor_start = recenter_at + if should_glide_wait { TURN_RECENTER_GLIDE_MS } else { 0.0 };
                camera_steps.push((recenter_at, CameraStep::Recenter));
                visual_changes.push(VisualChange {
                    at: recenter_at,
                    order: ev_order * 2,
                    kind: VisualChangeKind::EnterEndOfRound(eor_round),
                });
                cursor = eor_start;
                turn_start_floor = eor_start;
                zoomed_this_turn = false;
                in_end_of_round = true;
                last_unit_move = None;
                last_robber_move = None;
                turn_camera_hold = turn_camera_hold.max(eor_start);
            }
            let actor = event_actor(event).unwrap_or(turn_actor);
            let slow_bot = spectator && !own && !in_end_of_round && is_bot_seat(actor);
            // Clear stale chain trackers whenever a brand-new primary action begins.
            if matches!(
                event,
                Event::TurnStarted { .. }
                    | Event::UnitMoved { .. }
                    | Event::UnitAttacked { .. }
                    | Event::Built { .. }
                    | Event::Upgraded { .. }
                    | Event::BuiltRoad { .. }
                    | Event::TileBuildingBuilt { .. }
                    | Event::SpellCast { .. }
                    | Event::MageSpellCast { .. }
                    | Event::RobberWandered { .. }
                    | Event::RobberRelocated { .. }
                    | Event::BlockadeLaid { .. }
                    | Event::BlockadeLifting { .. }
                    | Event::BlockadeEnded { .. }
                    | Event::ItemAppeared { .. }
                    | Event::ItemVanished { .. }
            ) {
                pending_attack_impact = None;
                pending_tile_impact = None;
                pending_spell_impact = None;
                last_building_damage = None;
                last_road_damage = None;
                last_tb_damage = None;
                last_kill_at = None;
            }
            if spectator && !own && !in_end_of_round {
                if let Some(tile) = event_focus_tile(cur_game, event) {
                    let pan_at = (cursor - 120.0).max(turn_start_floor);
                    camera_steps.push((pan_at, CameraStep::Follow(tile)));
                    zoomed_this_turn = true;
                }
                if slow_bot
                    && let Some((at, radius, who)) = event_focus_spot(cur_game, event)
                {
                    anims.push(Anim {
                        start: cursor,
                        dur: SPECTATOR_TAP_MS,
                        kind: AnimKind::SpectatorFocus {
                            at,
                            color: palette::player_in(cur_game, who.unwrap_or(actor)),
                            radius,
                        },
                    });
                }
            }
            let anims_before = anims.len();
            let mut visual_at: Option<f64> = None;
            match *event {
                Event::Produced { player, tile, resource, amount } => {
                    let of =
                        events.iter().filter(|e| matches!(e, Event::Produced { tile: t, .. } if *t == tile)).count();
                    let slot = match badges.iter_mut().find(|(t, _)| *t == tile) {
                        Some((_, n)) => {
                            *n += 1;
                            *n - 1
                        }
                        None => {
                            badges.push((tile, 1));
                            let idx = wave.len();
                            let delay = idx as f64 * WAVE_STEP_MS;
                            wave.push((tile, delay));
                            let spell = cur_game.enchantment_at(tile).map(|e| e.spell);
                            let mood = if spell.is_some_and(Spell::doubles) {
                                Mood::Doubled(Spell::Bounty)
                            } else {
                                Mood::Normal
                            };
                            anims.push(Anim {
                                start: harvest + delay,
                                dur: board::JELLY_MS,
                                kind: AnimKind::Jelly { tile, mood },
                            });
                            const STEPS: [f32; 6] = [0.0, 2.0, 4.0, 7.0, 9.0, 12.0];
                            let rate = 2f32.powf(STEPS[idx.min(STEPS.len() - 1)] / 12.0);
                            cues.push((harvest + delay + YIELD_MS, (Cue::Harvest, 0.85, rate)));
                            0
                        }
                    };
                    let start = harvest + lag(&wave, tile) + YIELD_MS + slot as f64 * 120.0;
                    let mine = is_mine(player);
                    let color = palette::player_in(cur_game, player);
                    let kind = AnimKind::Gain { tile, resource, amount, color, mine, slot, of: of as u32 };
                    let anim = Anim { start, dur: board::GAIN_MS, kind };
                    let bounce = start + 500.0;
                    if mine {
                        if let Some((show_at, gained)) = &mut cur_roll {
                            *show_at = show_at.max(bounce);
                            *gained.get_mut(resource) += amount;
                        }
                        self.gains_at.replace(self.gains_at.get().max(bounce));
                    }
                    cursor = cursor.max(start + 320.0);
                    anims.push(anim);
                }
                Event::TurnStarted { player, round } => {
                    turn_actor = player;
                    in_end_of_round = false;
                    let from_eor = just_ended_round;
                    just_ended_round = false;
                    last_unit_move = None;
                    last_robber_move = None;
                    if let Some(prev) = cur_roll.take() {
                        pending_roll_gains.push(prev);
                    }
                    let last_anim_end = anims.iter().map(Anim::end).fold(queued, f64::max);
                    let has_prior_anims = last_anim_end > turn_start_floor;
                    let settled_at = cursor.max(calm(&anims)).max(calm_fx(&effects));
                    let (recenter_at, banner_at) = if from_eor {
                        // Already recentered before end-of-round actions ran; pause briefly
                        // for the last animation to read cleanly, then show the turn banner.
                        let at = settled_at + if has_prior_anims { END_OF_ROUND_SETTLE_BEAT_MS } else { 0.0 };
                        (at, at)
                    } else {
                        let recenter_at = settled_at + if has_prior_anims { END_TURN_RECENTER_BEAT_MS } else { 0.0 };
                        let should_glide_wait = has_prior_anims || zoomed_this_turn;
                        let banner_at = recenter_at + if should_glide_wait { TURN_RECENTER_GLIDE_MS } else { 0.0 };
                        (recenter_at, banner_at)
                    };
                    let b = banner(player, round, banner_at);
                    let banner_start = b.start;
                    let banner_end = b.end();
                    // Play strictly one beat at a time: end-turn actions -> beat -> map
                    // recenter -> turn banner -> turn-start harvest & spectator resume.
                    cursor = banner_end;
                    harvest = banner_end;
                    turn_start_floor = banner_end;
                    zoomed_this_turn = false;
                    wave.clear();
                    badges.clear();
                    cur_roll = Some((harvest, Resources::ZERO));
                    if !from_eor {
                        camera_steps.push((recenter_at, CameraStep::Recenter));
                    }
                    turn_camera_hold = turn_camera_hold.max(banner_end);
                    cues.push((banner_start, turn_cue(player)));
                    effects.push(b);
                    visual_at = Some(banner_start);
                }
                Event::ManaGenerated { player, amount, .. } => {
                    if amount > 0 {
                        let at = cur_game
                            .buildings
                            .iter()
                            .enumerate()
                            .filter_map(|(i, b)| b.filter(|b| b.owner == player).map(|b| (i, b.kind)))
                            .max_by_key(|(_, k)| match k {
                                BuildingKind::City => 3,
                                BuildingKind::Town => 2,
                                BuildingKind::Outpost => 1,
                            })
                            .map(|(i, _)| board::vertex_pos(cur_game, kings_cove_engine::VertexId(i as u16)))
                            .unwrap_or((0.0, 0.0));
                        anims.push(Anim {
                            start: harvest + 180.0,
                            dur: 1300.0,
                            kind: AnimKind::Float { at, color: palette::MANA, label: format!("+{amount} Mana") },
                        });
                        cursor = cursor.max(harvest + 520.0);
                        if is_mine(player) {
                            let bounce = harvest + 420.0;
                            self.gains_at.replace(self.gains_at.get().max(bounce));
                            if let Some((show_at, gained)) = &mut cur_roll {
                                *show_at = show_at.max(bounce);
                                gained.mana += amount;
                            }
                            cues.push((harvest + 180.0, (Cue::Magic, 0.4, 1.15)));
                        }
                    }
                }
                Event::UpkeepPaid { .. } => {}
                Event::SettlementWinterDeficit { vertex, damage, .. } => {
                    let at_t = harvest + 280.0;
                    if damage > 0 {
                        anims.push(Anim {
                            start: at_t,
                            dur: 1400.0,
                            kind: AnimKind::Float {
                                at: board::vertex_pos(cur_game, vertex),
                                color: palette::DANGER,
                                label: format!("-{damage} HP · Cold"),
                            },
                        });
                        cues.push((at_t, (Cue::Omen, 0.45, 0.95)));
                    }
                    visual_at = Some(at_t);
                }
                Event::TileBuildingStatusChanged { tile, kind, inactive, .. } => {
                    let at_t = last_kill_at.map_or(harvest + 260.0, |t| t + 80.0);
                    let (col, text) = match inactive {
                        Some(reason) => (
                            palette::WARM,
                            format!(
                                "{} inactive ({})",
                                crate::rules::tile_building_title(kind),
                                crate::rules::inactive_label(reason)
                            ),
                        ),
                        None => (palette::GO, format!("{} active!", crate::rules::tile_building_title(kind))),
                    };
                    anims.push(Anim {
                        start: at_t,
                        dur: 1400.0,
                        kind: AnimKind::Float { at: board::tile_pos(cur_game, tile), color: col, label: text },
                    });
                    visual_at = Some(at_t);
                }
                Event::TileBuildingDecayed { tile, kind, damage, destroyed, .. } => {
                    let at_t = harvest + 280.0;
                    let at = board::tile_pos(cur_game, tile);
                    if destroyed {
                        anims.push(Anim { start: at_t, dur: 550.0, kind: AnimKind::Pop { at, color: palette::DANGER } });
                        anims.push(Anim {
                            start: at_t + 20.0,
                            dur: 1500.0,
                            kind: AnimKind::Float {
                                at,
                                color: palette::DANGER,
                                label: format!("{} collapsed!", crate::rules::tile_building_title(kind)),
                            },
                        });
                    } else {
                        anims.push(Anim {
                            start: at_t,
                            dur: 1400.0,
                            kind: AnimKind::Float {
                                at,
                                color: palette::DANGER,
                                label: format!("-{damage} HP · Decay"),
                            },
                        });
                    }
                    cues.push((at_t, (Cue::Omen, 0.55, 1.0)));
                    visual_at = Some(at_t);
                }
                Event::UnitUpkeepDeficit { unit, deficit, damage, .. } => {
                    let at_t = harvest + 280.0;
                    if let Some(u) = cur_game.unit(unit).or_else(|| after.unit(unit)) {
                        let label = if damage > 0 {
                            format!("-{damage} HP · {}", crate::rules::deficit_label(deficit))
                        } else {
                            crate::rules::deficit_label(deficit)
                        };
                        anims.push(Anim {
                            start: at_t,
                            dur: 1400.0,
                            kind: AnimKind::Float {
                                at: board::piece_pos(cur_game, u.tile),
                                color: palette::DANGER,
                                label,
                            },
                        });
                        cues.push((at_t, (Cue::Omen, 0.45, 0.95)));
                    }
                    visual_at = Some(at_t);
                }
                Event::FinalStandActivated { vertex, bonus_hp, .. } => {
                    let at_t = last_kill_at.map_or(cursor, |t| t + 120.0);
                    let at = board::vertex_pos(cur_game, vertex);
                    anims.push(Anim { start: at_t, dur: 750.0, kind: AnimKind::Pop { at, color: palette::GOLD } });
                    anims.push(Anim {
                        start: at_t + 120.0,
                        dur: 1500.0,
                        kind: AnimKind::Float { at, color: palette::GOLD, label: format!("Final Stand! +{bonus_hp} HP") },
                    });
                    cues.push((at_t, (Cue::Horn, 0.45, 1.15)));
                    visual_at = Some(at_t);
                }
                Event::PlayerEliminated { player, .. } => {
                    let at_t = last_kill_at.map_or(cursor, |t| t + 120.0);
                    anims.push(Anim {
                        start: at_t,
                        dur: 1800.0,
                        kind: AnimKind::Float {
                            at: (0.0, 0.0),
                            color: palette::DANGER,
                            label: format!("{} eliminated!", name(player)),
                        },
                    });
                    cues.push((at_t, (Cue::Omen, 0.75, 0.8)));
                    visual_at = Some(at_t);
                }
                Event::RecurringTradeEstablished { .. }
                | Event::RecurringTradeSettled { .. }
                | Event::RecurringTradeSkipped { .. }
                | Event::RecurringTradeCancelled { .. } => {
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((cursor, cue));
                    }
                    visual_at = Some(cursor);
                }
                Event::SeasonChanged { from, to, .. } => {
                    self.season_transition.set(Some((from, to, cursor)));
                    cues.push((cursor, (Cue::Horn, 0.35, 1.05)));
                    visual_at = Some(cursor);
                }
                Event::SeasonApproaching { .. } => {}
                Event::SeasonalEventStarted { event, .. } => {
                    cues.push((
                        cursor,
                        if event.is_positive() { (Cue::Fanfare, 0.4, 1.1) } else { (Cue::Omen, 0.45, 0.95) },
                    ));
                }
                Event::SeasonalEventEnded { .. } => {}
                Event::UnitAttacked { attacker, unit, from, to, damage } => {
                    let attacker_unit = cur_game.unit(unit).or_else(|| after.unit(unit));
                    let attacker_kind = attacker_unit.map_or(kings_cove_engine::UnitKind::Knight, |u| u.kind);
                    let attacker_level = attacker_unit.map_or(1, |u| u.level);
                    let is_ranged = attacker_kind.attack_range() > 1;
                    let from_pos = board::unit_pos(cur_game, unit).unwrap_or_else(|| board::piece_pos(cur_game, from));
                    let to_pos = board::piece_pos(cur_game, to);
                    let attack_start = cursor;
                    let (attack_dur, impact) = if is_ranged {
                        let d = if slow_bot { board::ARROW_SHOT_MS * BOT_ANIM_SCALE } else { board::ARROW_SHOT_MS };
                        let impact = attack_start + d * board::ARROW_IMPACT_FRAC;
                        anims.push(Anim {
                            start: attack_start,
                            dur: d,
                            kind: AnimKind::ArrowShot {
                                attacker: Some(unit),
                                from: from_pos,
                                to: to_pos,
                                target_tile: Some(to),
                                color: palette::player_in(cur_game, attacker),
                                volley: if attacker_level >= 2 { 2 } else { 1 },
                            },
                        });
                        anims.push(Anim {
                            start: impact,
                            dur: 1100.0,
                            kind: AnimKind::Float {
                                at: to_pos,
                                color: palette::DANGER,
                                label: format!("-{damage} HP"),
                            },
                        });
                        (d, impact)
                    } else {
                        let d = if slow_bot { board::CLASH_MS * BOT_ANIM_SCALE } else { board::CLASH_MS };
                        let impact = attack_start + d * board::CLASH_IMPACT_FRAC;
                        let defender_color =
                            cur_game.unit_at(to).map(|u| palette::player_in(cur_game, u.owner));
                        anims.push(Anim {
                            start: attack_start,
                            dur: d,
                            kind: AnimKind::Clash {
                                attacker: Some(unit),
                                attacker_kind,
                                from: from_pos,
                                to: to_pos,
                                target_tile: Some(to),
                                attacker_color: palette::player_in(cur_game, attacker),
                                defender_color,
                            },
                        });
                        anims.push(Anim {
                            start: impact,
                            dur: 1100.0,
                            kind: AnimKind::Float {
                                at: to_pos,
                                color: palette::DANGER,
                                label: format!("-{damage} HP"),
                            },
                        });
                        (d, impact)
                    };
                    pending_attack_impact = Some((to, impact));
                    pending_tile_impact = Some((to, impact));
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((impact - 40.0, cue));
                    }
                    if !own {
                        advance_cursor(&mut cursor, attack_dur, slow_bot);
                    }
                }
                Event::UnitDamaged { tile, damage, .. } => {
                    let from_attack = pending_attack_impact.filter(|(t, _)| *t == tile).map(|(_, at)| at);
                    let at_t = from_attack
                        .or_else(|| pending_tile_impact.filter(|(t, _)| *t == tile).map(|(_, at)| at))
                        .or(pending_spell_impact)
                        .unwrap_or(cursor);
                    if from_attack.is_none() && damage > 0 {
                        anims.push(Anim {
                            start: at_t,
                            dur: 1100.0,
                            kind: AnimKind::Float {
                                at: board::piece_pos(cur_game, tile),
                                color: palette::DANGER,
                                label: format!("-{damage} HP"),
                            },
                        });
                    }
                    visual_at = Some(at_t);
                }
                Event::UnitDied { tile, .. } => {
                    let attached = pending_attack_impact
                        .filter(|(t, _)| *t == tile)
                        .or_else(|| pending_tile_impact.filter(|(t, _)| *t == tile))
                        .map(|(_, at)| at)
                        .or(pending_spell_impact);
                    let at_t = attached.unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if attached.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    last_kill_at = Some(at_t);
                    visual_at = Some(at_t);
                }
                Event::SummonDismissed { .. } => {
                    let at_t = last_kill_at.or(pending_spell_impact).unwrap_or(cursor);
                    visual_at = Some(at_t);
                }
                Event::RobberDamaged { tile, damage, .. } => {
                    let from_attack = pending_attack_impact.filter(|(t, _)| *t == tile).map(|(_, at)| at);
                    let at_t = from_attack
                        .or_else(|| pending_tile_impact.filter(|(t, _)| *t == tile).map(|(_, at)| at))
                        .or(pending_spell_impact)
                        .unwrap_or(cursor);
                    if from_attack.is_none() && damage > 0 {
                        anims.push(Anim {
                            start: at_t,
                            dur: 1100.0,
                            kind: AnimKind::Float {
                                at: board::piece_pos(cur_game, tile),
                                color: palette::DANGER,
                                label: format!("-{damage} HP"),
                            },
                        });
                    }
                    visual_at = Some(at_t);
                }
                Event::RobberKilled { by, tile, bounty, .. } => {
                    let attached = pending_attack_impact
                        .filter(|(t, _)| *t == tile)
                        .or_else(|| pending_tile_impact.filter(|(t, _)| *t == tile))
                        .map(|(_, at)| at)
                        .or(pending_spell_impact);
                    let at_t = attached.unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((shown.first().map_or(at_t, |a| a.start), cue));
                    }
                    if !bounty.is_empty() {
                        anims.push(Anim {
                            start: at_t + 140.0,
                            dur: 1400.0,
                            kind: AnimKind::Float {
                                at: board::piece_pos(cur_game, tile),
                                color: palette::player_in(cur_game, by),
                                label: format!("+{bounty}"),
                            },
                        });
                    }
                    if attached.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    last_kill_at = Some(at_t);
                    visual_at = Some(at_t);
                }
                Event::TileBuildingDamaged { tile, .. } => {
                    if let Some((_, impact)) = pending_attack_impact.filter(|(t, _)| *t == tile) {
                        // `UnitAttacked` already showed `-damage HP` at `impact`.
                        anims.push(Anim {
                            start: impact,
                            dur: if slow_bot { 500.0 * BOT_ANIM_SCALE } else { 500.0 },
                            kind: AnimKind::Burst { at: board::tile_pos(cur_game, tile), heavy: false },
                        });
                        last_tb_damage = Some((tile, impact));
                        visual_at = Some(impact);
                    } else {
                        let at_t = pending_spell_impact.unwrap_or(cursor);
                        let mut shown = board::anims_for(cur_game, event, at_t);
                        if slow_bot {
                            scale_for_bot_anims(&mut shown);
                        }
                        if pending_spell_impact.is_none() && !own && let Some(lead) = shown.first() {
                            advance_cursor(&mut cursor, lead.dur, slow_bot);
                        }
                        anims.extend(shown);
                        last_tb_damage = Some((tile, at_t));
                        visual_at = Some(at_t);
                    }
                }
                Event::TileBuildingDestroyed { tile, .. } => {
                    let attached = pending_attack_impact
                        .filter(|(t, _)| *t == tile)
                        .or_else(|| last_tb_damage.filter(|(t, _)| *t == tile))
                        .map(|(_, at)| at)
                        .or(pending_spell_impact);
                    let at_t = attached.unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if attached.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    last_kill_at = Some(at_t);
                    visual_at = Some(at_t);
                }
                Event::BuildingDamaged { owner, vertex, .. } => {
                    let target_pos = board::vertex_pos(cur_game, vertex);
                    let mut at_t = pending_spell_impact.unwrap_or(cursor);
                    let mut lead_dur = None;
                    if pending_spell_impact.is_none()
                        && let Some(u) = find_structure_attacker(
                            cur_game,
                            after,
                            &cur_game.board.vertex(vertex).tiles,
                            owner,
                            &matched_structure_attackers,
                        )
                    {
                        matched_structure_attackers.push(u.id);
                        let from_pos =
                            board::unit_pos(cur_game, u.id).unwrap_or_else(|| board::piece_pos(cur_game, u.tile));
                        let atk_col = palette::player_in(cur_game, u.owner);
                        if u.kind.attack_range() > 1 {
                            let d = if slow_bot { board::ARROW_SHOT_MS * BOT_ANIM_SCALE } else { board::ARROW_SHOT_MS };
                            at_t = cursor + d * board::ARROW_IMPACT_FRAC;
                            lead_dur = Some(d);
                            anims.push(Anim {
                                start: cursor,
                                dur: d,
                                kind: AnimKind::ArrowShot {
                                    attacker: Some(u.id),
                                    from: from_pos,
                                    to: target_pos,
                                    target_tile: None,
                                    color: atk_col,
                                    volley: if u.level >= 2 { 2 } else { 1 },
                                },
                            });
                        } else {
                            let d = if slow_bot { board::CLASH_MS * BOT_ANIM_SCALE } else { board::CLASH_MS };
                            at_t = cursor + d * board::CLASH_IMPACT_FRAC;
                            lead_dur = Some(d);
                            anims.push(Anim {
                                start: cursor,
                                dur: d,
                                kind: AnimKind::Clash {
                                    attacker: Some(u.id),
                                    attacker_kind: u.kind,
                                    from: from_pos,
                                    to: target_pos,
                                    target_tile: None,
                                    attacker_color: atk_col,
                                    defender_color: Some(palette::player_in(cur_game, owner)),
                                },
                            });
                        }
                    }
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if pending_spell_impact.is_none()
                        && !own
                        && let Some(d) = lead_dur.or_else(|| shown.first().map(|a| a.dur))
                    {
                        advance_cursor(&mut cursor, d, slow_bot);
                    }
                    anims.extend(shown);
                    last_building_damage = Some((vertex, at_t));
                    visual_at = Some(at_t);
                }
                Event::BuildingDestroyed { vertex, .. } => {
                    let attached = last_building_damage.filter(|(v, _)| *v == vertex).map(|(_, at)| at);
                    let at_t = attached.or(pending_spell_impact).unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if attached.is_none() && pending_spell_impact.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    last_kill_at = Some(at_t);
                    visual_at = Some(at_t);
                }
                Event::RoadDamaged { owner, edge, .. } => {
                    let target_pos = board::edge_mid(cur_game, edge);
                    let mut at_t = pending_spell_impact.unwrap_or(cursor);
                    let mut lead_dur = None;
                    if pending_spell_impact.is_none()
                        && let Some(u) = find_structure_attacker(
                            cur_game,
                            after,
                            &cur_game.board.edge(edge).tiles,
                            owner,
                            &matched_structure_attackers,
                        )
                    {
                        matched_structure_attackers.push(u.id);
                        let from_pos =
                            board::unit_pos(cur_game, u.id).unwrap_or_else(|| board::piece_pos(cur_game, u.tile));
                        let atk_col = palette::player_in(cur_game, u.owner);
                        if u.kind.attack_range() > 1 {
                            let d = if slow_bot { board::ARROW_SHOT_MS * BOT_ANIM_SCALE } else { board::ARROW_SHOT_MS };
                            at_t = cursor + d * board::ARROW_IMPACT_FRAC;
                            lead_dur = Some(d);
                            anims.push(Anim {
                                start: cursor,
                                dur: d,
                                kind: AnimKind::ArrowShot {
                                    attacker: Some(u.id),
                                    from: from_pos,
                                    to: target_pos,
                                    target_tile: None,
                                    color: atk_col,
                                    volley: if u.level >= 2 { 2 } else { 1 },
                                },
                            });
                        } else {
                            let d = if slow_bot { board::CLASH_MS * BOT_ANIM_SCALE } else { board::CLASH_MS };
                            at_t = cursor + d * board::CLASH_IMPACT_FRAC;
                            lead_dur = Some(d);
                            anims.push(Anim {
                                start: cursor,
                                dur: d,
                                kind: AnimKind::Clash {
                                    attacker: Some(u.id),
                                    attacker_kind: u.kind,
                                    from: from_pos,
                                    to: target_pos,
                                    target_tile: None,
                                    attacker_color: atk_col,
                                    defender_color: Some(palette::player_in(cur_game, owner)),
                                },
                            });
                        }
                    }
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if pending_spell_impact.is_none()
                        && !own
                        && let Some(d) = lead_dur.or_else(|| shown.first().map(|a| a.dur))
                    {
                        advance_cursor(&mut cursor, d, slow_bot);
                    }
                    anims.extend(shown);
                    last_road_damage = Some((edge, at_t));
                    visual_at = Some(at_t);
                }
                Event::RoadDestroyed { edge, .. } => {
                    let attached = last_road_damage.filter(|(e, _)| *e == edge).map(|(_, at)| at);
                    let at_t = attached.or(pending_spell_impact).unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if attached.is_none() && pending_spell_impact.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::UnitPromoted { .. } | Event::MageUpgraded { .. } | Event::UnitHealed { .. } => {
                    let attached = last_kill_at.map(|t| t + 120.0).or(pending_spell_impact);
                    let at_t = attached.unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if attached.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::Repaired { .. } => {
                    let at_t = pending_spell_impact.unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if pending_spell_impact.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::Won { .. } => {
                    effects.push(Fx { start: cursor, dur: fx::CONFETTI_MS, kind: FxKind::Confetti });
                    cues.push((cursor, (Cue::Fanfare, 0.8, 1.0)));
                    visual_at = Some(cursor);
                }
                Event::SpellFaded { .. } if in_end_of_round => {
                    visual_at = Some(cursor);
                    cursor += 120.0;
                }
                Event::ProductionBlocked { tile }
                | Event::ProductionBlockaded { tile, .. }
                | Event::ProductionStopped { tile, .. }
                | Event::SpellFaded { tile, .. } => {
                    let (label, delay, mood) = match *event {
                        Event::ProductionBlocked { .. } => ("Blocked", YIELD_MS, Some(Mood::Blocked)),
                        Event::ProductionBlockaded { .. } => ("Blockaded!", YIELD_MS, Some(Mood::Blocked)),
                        Event::ProductionStopped { spell, .. } => ("Frozen!", YIELD_MS, Some(Mood::Stopped(spell))),
                        Event::SpellFaded { spell, .. } => (
                            match spell {
                                Spell::Frost => "The frost melts",
                                Spell::HexWard => "The hex ward fades",
                                Spell::GraveHex => "The grave hex fades",
                                Spell::SeaMist => "The sea-mist clears",
                                Spell::Bounty => "Bounty ended",
                                Spell::Ward => "The ward fades",
                                Spell::FogShroud => "The fog-shroud lifts",
                                _ => "Spell faded",
                            },
                            800.0,
                            None,
                        ),
                        _ => continue,
                    };
                    if let Some(mood) = mood {
                        anims.push(Anim {
                            start: harvest + lag(&wave, tile),
                            dur: board::JELLY_MS,
                            kind: AnimKind::Jelly { tile, mood },
                        });
                    }
                    let color = match *event {
                        Event::ProductionStopped { spell, .. } | Event::SpellFaded { spell, .. } => {
                            crate::art::spell_colors(spell).1
                        }
                        _ => 0x2b2b2e,
                    };
                    let start_t = harvest + lag(&wave, tile) + delay;
                    let kind = AnimKind::Float { at: board::tile_pos(cur_game, tile), color, label: label.to_owned() };
                    anims.push(Anim { start: start_t, dur: 1300.0, kind });
                    if matches!(event, Event::SpellFaded { .. }) {
                        visual_at = Some(start_t);
                    }
                }
                Event::WindfallPaid { player, gained } => {
                    let label = format!("{} windfall: +{}", if is_mine(player) { "Your" } else { "A" }, gained.total());
                    let color = crate::art::spell_colors(Spell::Windfall).1;
                    let kind = AnimKind::Float { at: (0.0, 0.0), color, label };
                    let anim = Anim { start: harvest + 400.0, dur: 1800.0, kind };
                    anims.push(Anim {
                        start: harvest + 260.0,
                        dur: board::WINDFALL_SWIRL_MS,
                        kind: AnimKind::WindfallSwirl { player, gained },
                    });
                    if is_mine(player) {
                        let bounce = anim.start + 500.0;
                        self.gains_at.replace(self.gains_at.get().max(bounce));
                        if let Some((show_at, roll_gained)) = &mut cur_roll {
                            *show_at = show_at.max(bounce);
                            for r in Resource::ALL {
                                *roll_gained.get_mut(r) += gained.get(r);
                            }
                        }
                    }
                    anims.push(anim);
                }
                Event::StructurePaid { player, tile, kind: skind, resource, amount } => {
                    let color = palette::player_in(cur_game, player);
                    let mine = is_mine(player);
                    let kind = AnimKind::Gain { tile, resource, amount, color, mine, slot: 0, of: 1 };
                    anims.push(Anim { start: cursor, dur: board::GAIN_MS, kind });
                    match skind {
                        StructureKind::LumberMill => {
                            anims.push(Anim { start: cursor, dur: board::MILL_SPIN_MS, kind: AnimKind::MillSpin { tile } });
                        }
                        StructureKind::Mine => {
                            anims.push(Anim { start: cursor, dur: board::MINE_SPARK_MS, kind: AnimKind::MineSpark { tile } });
                        }
                        StructureKind::Shrine => {
                            anims.push(Anim {
                                start: cursor,
                                dur: board::SHRINE_FLARE_MS,
                                kind: AnimKind::ShrineFlare { tile, color, snuffed: false },
                            });
                        }
                    }
                    if mine {
                        cues.push((cursor, (Cue::Harvest, 0.5, 1.1)));
                    }
                }
                Event::ItemFound { player, tile, kind, count, gained, scroll } => {
                    let item_start = last_unit_move
                        .filter(|(t, _)| *t == tile)
                        .map_or(cursor, |(_, landed)| landed);
                    visual_at = Some(item_start);
                    if kind == ItemKind::Trap {
                        pending_tile_impact = Some((tile, item_start));
                    }
                    let mine = is_mine(player);
                    let res_list: Vec<Resource> =
                        Resource::ALL.into_iter().filter(|&r| gained.get(r) > 0).collect();
                    if !res_list.is_empty() {
                        // Nearest matching tile(s) rumble simultaneously, then fire arcs of magic into the knight.
                        for r in res_list {
                            if let Some(src) = board::nearest_resource_tile(cur_game, tile, r) {
                                anims.push(Anim {
                                    start: item_start,
                                    dur: board::RUMBLE_MS,
                                    kind: AnimKind::TileRumble { tile: src, resource: r },
                                });
                                anims.push(Anim {
                                    start: item_start + 260.0,
                                    dur: board::ARC_MS,
                                    kind: AnimKind::MagicArc { from: src, to: tile, resource: r },
                                });
                            }
                        }
                        let arrive = item_start + 260.0 + board::ARC_MS;
                        anims.push(Anim {
                            start: arrive - 40.0,
                            dur: 650.0,
                            kind: AnimKind::Pop {
                                at: board::piece_pos(cur_game, tile),
                                color: palette::player_in(cur_game, player),
                            },
                        });
                        cues.push((item_start, (Cue::Harvest, 0.55, 0.72)));
                        cues.push((item_start + 260.0, (Cue::Magic, 0.45, 1.15)));
                        cues.push((arrive, (Cue::Item, 0.65, 1.0)));
                        if mine {
                            self.gains_at.replace(self.gains_at.get().max(arrive));
                            effects.push(Fx {
                                start: arrive,
                                dur: fx::ITEM_REVEAL_MS,
                                kind: FxKind::ItemReveal {
                                    kind,
                                    gained,
                                    scroll,
                                    count,
                                    player_name: name(player),
                                    player_color: palette::player_in(cur_game, player),
                                    mine,
                                },
                            });
                        }
                        if kind == ItemKind::Hoard {
                            pending_hoard_ambush = Some(arrive + 450.0);
                        }
                        if !own {
                            cursor = cursor.max(arrive + 180.0);
                        }
                    } else {
                        let shown = board::anims_for(cur_game, event, item_start);
                        anims.extend(shown);
                        if let Some(cue) = sound::cue_for(event) {
                            cues.push((item_start, cue));
                        }
                        let chain_mana = kind == ItemKind::ManaCrystal && mine;
                        let reveal_dur = if chain_mana { fx::ITEM_REVEAL_SHORT_MS } else { fx::ITEM_REVEAL_MS };
                        if mine {
                            effects.push(Fx {
                                start: item_start,
                                dur: reveal_dur,
                                kind: FxKind::ItemReveal {
                                    kind,
                                    gained,
                                    scroll,
                                    count,
                                    player_name: name(player),
                                    player_color: palette::player_in(cur_game, player),
                                    mine,
                                },
                            });
                        }
                        if chain_mana {
                            let refill_start = item_start + reveal_dur - 180.0;
                            effects.push(Fx {
                                start: refill_start,
                                dur: fx::MANA_REFILL_MS,
                                kind: FxKind::ManaRefill { amount: kings_cove_engine::balance::MANA_CRYSTAL_FIND },
                            });
                            cues.push((refill_start + 140.0, (Cue::Magic, 0.55, 1.15)));
                            let landed = refill_start + fx::MANA_LANDED_MS;
                            self.mana_refilling.set(true);
                            self.mana_until.replace(self.mana_until.get().max(landed));
                        }
                        if !own {
                            cursor = cursor.max(item_start + 220.0);
                        }
                    }
                }
                Event::ItemStolen { tile } => {
                    let at_t = last_robber_move.filter(|(t, _)| *t == tile).map_or(cursor, |(_, landed)| landed);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if !own {
                        cursor = cursor.max(at_t + 220.0);
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::StructureTaken { tile, .. } => {
                    let at_t = last_unit_move.filter(|(t, _)| *t == tile).map_or(cursor, |(_, landed)| landed);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if !own && let Some(lead) = shown.first() {
                        cursor = cursor.max(at_t + lead.dur.min(MOVE_STEP_MS));
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::StructureSeized { tile, .. } => {
                    let at_t = last_robber_move.filter(|(t, _)| *t == tile).map_or(cursor, |(_, landed)| landed);
                    let mut shown = board::anims_for(cur_game, event, at_t);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((at_t, cue));
                    }
                    if !own {
                        cursor = cursor.max(at_t + 220.0);
                    }
                    anims.extend(shown);
                    visual_at = Some(at_t);
                }
                Event::RobberSpawned { robber, tile } if pending_hoard_ambush.is_some() => {
                    if let Some(ambush_start) = pending_hoard_ambush.take() {
                        anims.push(Anim {
                            start: ambush_start,
                            dur: board::AMBUSH_MS,
                            kind: AnimKind::BanditAmbush { robber, tile },
                        });
                        cues.push((ambush_start + 220.0, (Cue::Omen, 0.75, 0.92)));
                        if !own {
                            cursor = cursor.max(ambush_start + board::AMBUSH_MS * 0.7);
                        }
                        visual_at = Some(ambush_start);
                    }
                }
                Event::WardStruck { caster, tile, .. } => {
                    let ward_start = last_unit_move
                        .filter(|(t, _)| *t == tile)
                        .or_else(|| last_robber_move.filter(|(t, _)| *t == tile))
                        .map(|(_, landed)| landed)
                        .or(pending_spell_impact)
                        .unwrap_or(cursor);
                    let from = cur_game
                        .wards_over(tile)
                        .chain(after.wards_over(tile))
                        .find(|e| e.caster == caster)
                        .map_or(tile, |e| e.tile);
                    let (_, deep, _) = crate::art::spell_colors(Spell::Ward);
                    let dur = if slow_bot { board::WARD_ZAP_MS * BOT_ANIM_SCALE } else { board::WARD_ZAP_MS };
                    anims.push(Anim {
                        start: ward_start,
                        dur,
                        kind: AnimKind::WardZap { from, to: tile, color: palette::player_in(cur_game, caster) },
                    });
                    anims.push(Anim {
                        start: ward_start,
                        dur: 1300.0,
                        kind: AnimKind::Float {
                            at: board::piece_pos(cur_game, tile),
                            color: deep,
                            label: "Warded!".to_owned(),
                        },
                    });
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((ward_start, cue));
                    }
                    pending_tile_impact = Some((tile, ward_start + 140.0));
                    if !own {
                        cursor = cursor.max(ward_start + dur.min(MOVE_STEP_MS));
                    }
                }
                Event::SpellCast { spell: Spell::Lure, .. } => {
                    let mut shown = board::anims_for(cur_game, event, cursor);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((cursor, cue));
                    }
                    pending_lure_reel = Some(cursor + if slow_bot { 420.0 } else { 260.0 });
                    anims.extend(shown);
                }
                Event::MageSpellCast { .. } => {
                    let spell_start = cursor;
                    let mut shown = board::anims_for(cur_game, event, spell_start);
                    let has_channel = shown.iter().any(|a| matches!(a.kind, AnimKind::MageCast { .. }));
                    if slow_bot {
                        for a in &mut shown {
                            if a.start > spell_start {
                                a.start = spell_start + (a.start - spell_start) * BOT_ANIM_SCALE;
                            }
                        }
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((spell_start, cue));
                    }
                    let impact_offset = if has_channel {
                        if slow_bot { board::MAGE_CAST_IMPACT_MS * BOT_ANIM_SCALE } else { board::MAGE_CAST_IMPACT_MS }
                    } else if slow_bot {
                        300.0
                    } else {
                        200.0
                    };
                    pending_spell_impact = Some(spell_start + impact_offset);
                    if !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(spell_start + impact_offset);
                }
                Event::RobberRelocated { robber, from, to, .. } if pending_lure_reel.is_some() => {
                    if let Some(reel_start) = pending_lure_reel.take() {
                        let reel_dur = if slow_bot { 720.0 } else { 460.0 };
                        let reel_end = reel_start + reel_dur;
                        anims.push(Anim {
                            start: reel_start,
                            dur: reel_dur,
                            kind: AnimKind::Slide {
                                piece: board::Piece::Robber(robber),
                                from: board::piece_pos(cur_game, from),
                                to: board::piece_pos(cur_game, to),
                            },
                        });
                        last_robber_move = Some((to, reel_end));
                        if !own {
                            cursor = cursor.max(reel_end + if slow_bot { 200.0 } else { 0.0 });
                        }
                        visual_at = Some(reel_end);
                    }
                }
                Event::RobberWandered { to, .. } | Event::RobberRelocated { to, .. } => {
                    let mut shown = board::anims_for(cur_game, event, cursor);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((shown.first().map_or(cursor, |a| a.start), cue));
                    }
                    if let Some(lead) = shown.first() {
                        let landed = lead.end();
                        last_robber_move = Some((to, landed));
                        visual_at = Some(landed);
                        if !own {
                            advance_cursor(&mut cursor, lead.dur, slow_bot);
                        }
                    } else {
                        visual_at = Some(cursor);
                    }
                    anims.extend(shown);
                }
                Event::BankTraded { player, get, .. } => {
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((cursor, cue));
                    }
                    if is_mine(player) {
                        effects.push(Fx {
                            start: now,
                            dur: fx::BANK_COIN_MS,
                            kind: FxKind::BankCoin { resource: get },
                        });
                    }
                    visual_at = Some(cursor);
                }
                Event::UnitMoved { to, .. } => {
                    let mut shown = board::anims_for(cur_game, event, cursor);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((shown.first().map_or(cursor, |a| a.start), cue));
                    }
                    if let Some(lead) = shown.first() {
                        let landed = lead.end();
                        last_unit_move = Some((to, landed));
                        visual_at = Some(landed);
                        if !own {
                            advance_cursor(&mut cursor, lead.dur, slow_bot);
                        }
                    } else {
                        visual_at = Some(cursor);
                    }
                    anims.extend(shown);
                }
                Event::UnitSpawned { unit, .. } | Event::Summoned { unit, .. } => {
                    let spawn_at = pending_spell_impact
                        .or_else(|| {
                            // Recruit item spawns when the item chest opens.
                            last_unit_move.map(|(_, landed)| landed).filter(|&l| l > cursor - 1.0)
                        })
                        .unwrap_or(cursor);
                    let mut shown = board::anims_for(cur_game, event, spawn_at);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if !own || (matches!(event, Event::Summoned { .. }) && pending_spell_impact.is_some()) {
                        anims.push(Anim { start: spawn_at, dur: 1.0, kind: AnimKind::UnitAppear { unit } });
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((shown.first().map_or(spawn_at, |a| a.start), cue));
                    }
                    if pending_spell_impact.is_none() && !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(spawn_at);
                }
                Event::RoundEnded { .. } => {
                    if in_end_of_round {
                        in_end_of_round = false;
                        just_ended_round = true;
                        turn_camera_hold = turn_camera_hold.max(cursor);
                    }
                }
                _ => {
                    let ev_start = cursor;
                    let mut shown = board::anims_for(cur_game, event, ev_start);
                    if slow_bot {
                        scale_for_bot_anims(&mut shown);
                    }
                    if let Some(cue) = sound::cue_for(event) {
                        cues.push((shown.first().map_or(ev_start, |a| a.start), cue));
                    }
                    if !own && let Some(lead) = shown.first() {
                        advance_cursor(&mut cursor, lead.dur, slow_bot);
                    }
                    anims.extend(shown);
                    visual_at = Some(ev_start);
                }
            }
            if in_end_of_round {
                // End-of-round actions rely on animations and piece appearances alone — no floating text badges.
                let mut idx = anims_before;
                while idx < anims.len() {
                    if matches!(anims[idx].kind, AnimKind::Float { .. }) {
                        anims.remove(idx);
                    } else {
                        idx += 1;
                    }
                }
                turn_camera_hold = turn_camera_hold.max(cursor);
            }
            if let Some(g) = sim.as_mut() {
                apply_visual_event(g, event, after);
            }
            if let Some(at) = visual_at {
                visual_changes.push(VisualChange {
                    at,
                    order: ev_order * 2 + 1,
                    kind: VisualChangeKind::Event(event.clone()),
                });
            }
        }
        // Check if any production ring (all 6 roads and 6 corner buildings owned
        // by one player) was just completed by this batch of actions.
        if let Some(prev) = before {
            for tile in after.board.tile_ids() {
                let Some(owner) = after.ring_owner(tile) else {
                    continue;
                };
                if prev.ring_owner(tile).is_some() {
                    continue;
                }
                let verts = after.board.tile(tile).vertices;
                let castle_corner = verts
                    .iter()
                    .position(|&v| after.building(v).is_some_and(|b| b.kind == BuildingKind::City))
                    .unwrap_or(0);
                let ring_start = if own { now } else { cursor };
                anims.push(Anim {
                    start: ring_start,
                    dur: board::RING_COMPLETE_MS,
                    kind: AnimKind::RingComplete { tile, castle_corner, color: palette::player_in(after, owner) },
                });
                cues.push((ring_start, (Cue::Magic, 0.65, 1.05)));
                cues.push((ring_start + board::RING_COMPLETE_MS * 0.50, (Cue::Fanfare, 0.55, 1.15)));
                if !own {
                    cursor = cursor.max(ring_start + board::RING_COMPLETE_MS * 0.7);
                }
            }
        }
        if let Some(last) = cur_roll.take() {
            pending_roll_gains.push(last);
        }
        // Setup turns pass without a TurnStarted.
        if matches!(after.phase, Phase::Setup { .. }) && before.is_none_or(|b| b.current != after.current) {
            let settled_at = (cursor + 250.0).max(calm(&anims)).max(calm_fx(&effects));
            let banner_at = if before.is_some() {
                let has_prior_anims = anims.iter().map(Anim::end).fold(queued, f64::max) > now;
                let recenter_at = settled_at + if has_prior_anims { 200.0 } else { 0.0 };
                camera_steps.push((recenter_at, CameraStep::Recenter));
                recenter_at + TURN_RECENTER_GLIDE_MS
            } else {
                settled_at
            };
            let b = banner(after.current, 0, banner_at);
            setup_banner_start = Some(b.start);
            cursor = b.end();
            if before.is_some() {
                turn_camera_hold = turn_camera_hold.max(b.end());
            }
            cues.push((b.start, turn_cue(after.current)));
            effects.push(b);
        }
        let replay_changed = if let Some(base) = replay_base {
            let changed = self.replay.with(|tl| {
                if reset_replay {
                    tl.clear();
                }
                tl.append_batch(now, base, visual_changes, after, setup_banner_start)
            });
            if changed {
                self.replay_step.update(|s| *s = s.wrapping_add(1));
            }
            changed
        } else {
            false
        };
        self.fx_cursor.replace(if own { self.fx_cursor.get().max(cursor) } else { cursor });
        let now = now_ms();
        self.root.run(|| {
            for (start, (cue, volume, rate)) in cues {
                sound::play_in(start - now, cue, volume, rate);
            }
        });
        for (show_at, gained) in pending_roll_gains {
            self.schedule_roll_gains(show_at, gained);
        }
        if reset_replay {
            self.clear_camera_steps();
        }
        if turn_camera_hold > 0.0 {
            self.camera_hold_until.replace(self.camera_hold_until.get().max(turn_camera_hold));
        }
        self.schedule_camera_steps(camera_steps);
        if anims.is_empty() && effects.is_empty() && !replay_changed {
            return;
        }
        self.anims.update(|a| a.extend(anims));
        self.fx.update(|f| f.extend(effects));
        let now = now_ms();
        self.clock.set(now);
        self.follow_settled(now);
        self.run_clock();
    }

    /// Schedules the "+x" badges on the player's resource cards to appear at
    /// `show_at` (once the roll's bubbles finish) and stay for
    /// [`ROLL_GAIN_SHOW_MS`].
    fn schedule_roll_gains(&self, show_at: f64, gained: Resources) {
        let cancel = self.roll_gains_gen.get().cancel;
        let roll_gains = self.roll_gains;
        let roll_gains_gen = self.roll_gains_gen;
        let root = self.root;
        let show = move || {
            if roll_gains_gen.get().cancel != cancel {
                return;
            }
            let seq = roll_gains_gen.with(|g| {
                g.shown += 1;
                g.shown
            });
            if gained != Resources::ZERO {
                roll_gains.set(RollGains { seq, resources: gained });
                root.run(|| {
                    set_timeout(Duration::from_millis(ROLL_GAIN_SHOW_MS), move || {
                        if roll_gains_gen.get().shown == seq {
                            roll_gains.set(RollGains::default());
                        }
                    })
                });
            } else if roll_gains.get_untracked().resources != Resources::ZERO {
                roll_gains.set(RollGains::default());
            }
        };
        let delay = show_at - now_ms();
        if !delay.is_finite() || delay < 1.0 {
            show();
        } else {
            let clamped_ms = delay.min(3_600_000.0);
            self.root.run(|| set_timeout(Duration::from_secs_f64(clamped_ms / 1000.0), show));
        }
    }

    /// Updates `settled`: whether the board has finished playing out what
    /// happened (turn banners, mana refills and bank trade glints aside).
    fn follow_settled(&self, now: f64) {
        let playing = self.is_replaying(now)
            || self.anims.with_untracked(|a| a.iter().any(|x| x.end() > now))
            || self.fx.with_untracked(|f| {
                f.iter().any(|x| {
                    x.end() > now && !matches!(x.kind, FxKind::Banner { .. } | FxKind::ManaRefill { .. } | FxKind::BankCoin { .. })
                })
            });
        if self.settled.get_untracked() == playing {
            self.settled.set(!playing);
        }
    }

    /// Ticks `clock` every frame while anything animates.
    fn run_clock(&self) {
        self.tick_every(FRAME_MS);
    }

    /// Ticks `clock` slowly for spells on the board, unless it already ticks.
    fn shimmer(&self) {
        if self.ticker.with(|t| t.as_ref().is_none_or(|(_, _, alive)| !alive.get())) {
            self.tick_every(SHIMMER_MS);
        }
    }

    /// Ticks on display frames, at most once every `ms`, unless the clock
    /// already ticks at least as often. In step with the screen, so motion
    /// does not judder as a free-running timer drifts against it.
    fn tick_every(&self, ms: u64) {
        if self.ticker.with(|t| t.as_ref().is_some_and(|(period, _, alive)| alive.get() && *period <= ms)) {
            return;
        }
        self.stop_clock();
        struct TickerGuard(Rc<Cell<bool>>);
        impl Drop for TickerGuard {
            fn drop(&mut self) {
                // Plain `Cell` write: never touches the reactive runtime, so it is safe
                // during panic unwinds and engine teardown alike.
                self.0.set(false);
            }
        }
        let alive = Rc::new(Cell::new(true));
        let guard = TickerGuard(Rc::clone(&alive));
        let this = *self;
        let task = self.root.run(|| {
            spawn(async move {
                let _guard = guard;
                let mut last = f64::MIN;
                loop {
                    // Pace to display vsync (`next_frame`) and cap active animations at ~60 FPS
                    // (`14.5ms` gate) so 120 Hz ProMotion screens (iPad Pro) never flood WASM/JSON
                    // serialization and Safari's Canvas2D compositor at 120 FPS.
                    if ms <= FRAME_MS || cfg!(target_arch = "wasm32") {
                        next_frame().await;
                    } else {
                        timer(Duration::from_millis(ms)).await;
                    }
                    let now = now_ms();
                    let gate = if ms <= FRAME_MS { 14.5 } else { (ms as f64 - 2.0).max(0.0) };
                    if now - last >= gate {
                        last = now;
                        this.tick(ms);
                    }
                }
            })
        });
        self.ticker.replace(Some((ms, task, alive)));
    }

    fn stop_clock(&self) {
        if let Some((_, task, alive)) = self.ticker.replace(None) {
            alive.set(false);
            task.cancel();
        }
    }

    /// Starts the clock again, back in the foreground, if anything moves.
    pub fn resume_clock(&self) {
        let now = now_ms();
        let pending = self.is_replaying(now)
            || self.camera_steps.with(|q| !q.is_empty())
            || self.deferred_remote_activity.get()
            || self.pending_scenario_focus.get().is_some()
            || self.scenario_turn_waiting.get_untracked()
            || now < self.camera_hold_until.get()
            || self.anims.with_untracked(|a| !a.is_empty())
            || self.fx.with_untracked(|f| !f.is_empty())
            || self.mana_until.get() > now;
        if pending {
            self.run_clock();
        } else if self.has_ambient_anim() {
            self.shimmer();
        }
    }

    fn has_ambient_anim(&self) -> bool {
        self.view.with_untracked(|v| v.as_ref().is_some_and(|v| v.game.is_some()))
    }

    fn tick(&self, period: u64) {
        // Nothing is seen in the background: rest until the app is back.
        if lifecycle() == Lifecycle::Background {
            self.stop_clock();
            return;
        }
        let now = now_ms();
        self.clock.set(now);
        let mana_until = self.mana_until.get();
        if mana_until <= now && self.mana_refilling.get_untracked() {
            self.mana_refilling.set(false);
        }
        let season_trans = self.season_transition.get_untracked();
        let season_fading = match season_trans {
            Some((_, _, start)) if start + SEASON_TRANSITION_MS > now => true,
            Some(_) => {
                self.season_transition.set(None);
                false
            }
            None => false,
        };
        let replaying = self.advance_replay(now);
        self.advance_camera(now);
        let camera_pending = self.camera_steps.with(|q| !q.is_empty())
            || self.deferred_remote_activity.get()
            || self.pending_scenario_focus.get().is_some()
            || self.scenario_turn_waiting.get_untracked()
            || now < self.camera_hold_until.get();
        let anims_active = self.anims.with_untracked(|a| a.iter().any(|x| x.end() > now));
        let fx_active = self.fx.with_untracked(|f| f.iter().any(|x| x.end() > now));
        // Clear finished board animations right away (even while a screen-wide turn
        // banner or camera hold continues) so `jelly_tiles` / `road_build_edges`
        // return to the cached `ground` layer instead of redrawing every frame.
        if !replaying && !anims_active && self.anims.with_untracked(|a| !a.is_empty()) {
            self.anims.set(Vec::new());
        }
        if !fx_active && self.fx.with_untracked(|f| !f.is_empty()) {
            self.fx.set(Vec::new());
        }
        let busy = replaying
            || camera_pending
            || anims_active
            || fx_active
            || mana_until > now
            || season_fading;
        self.follow_settled(now);
        if busy {
            return;
        }
        if self.anims.with_untracked(|a| !a.is_empty()) {
            self.anims.set(Vec::new());
        }
        if self.fx.with_untracked(|f| !f.is_empty()) {
            self.fx.set(Vec::new());
        }
        let ambient = self.has_ambient_anim();
        // Spells alone shimmer at a few frames a second.
        if !ambient {
            self.stop_clock();
        } else if period != SHIMMER_MS {
            self.stop_clock();
            self.tick_every(SHIMMER_MS);
        }
    }
}

struct TimeoutFetch {
    fetch: nsh_core::element::Fetch,
    deadline: nsh_core::element::Delay,
}

impl Future for TimeoutFetch {
    type Output = Result<HttpResponse, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        if let Poll::Ready(res) = Pin::new(&mut self.fetch).poll(cx) {
            return Poll::Ready(res);
        }
        if Pin::new(&mut self.deadline).poll(cx).is_ready() {
            return Poll::Ready(Err("Request timed out".to_owned()));
        }
        Poll::Pending
    }
}

async fn fetch_timeout(request: impl Into<HttpRequest>, timeout: Duration) -> Result<HttpResponse, String> {
    TimeoutFetch { fetch: fetch(request), deadline: timer(timeout) }.await
}

async fn post<B: Serialize, R: DeserializeOwned>(base: &str, path: &str, body: &B) -> Result<R, String> {
    let request = HttpRequest::post(format!("{base}{path}"), serde_json::to_vec(body).map_err(|e| e.to_string())?)
        .header("Content-Type", "application/json");
    decode(fetch_timeout(request, REQUEST_TIMEOUT).await.map_err(|_| "Cannot reach the server".to_owned())?)
}

async fn post_auth<B: Serialize, R: DeserializeOwned>(
    base: &str,
    path: &str,
    token: &str,
    body: &B,
) -> Result<R, (u16, String)> {
    let bytes = serde_json::to_vec(body).map_err(|e| (0, e.to_string()))?;
    let request = HttpRequest::post(format!("{base}{path}"), bytes)
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {token}"));
    let resp = fetch_timeout(request, REQUEST_TIMEOUT).await.map_err(|_| (0, "Cannot reach the server".to_owned()))?;
    decode_status(resp)
}

async fn get_auth<R: DeserializeOwned>(base: &str, path: &str, token: &str) -> Result<R, (u16, String)> {
    let request = HttpRequest::get(format!("{base}{path}")).header("Authorization", format!("Bearer {token}"));
    let resp = fetch_timeout(request, REQUEST_TIMEOUT).await.map_err(|_| (0, "Cannot reach the server".to_owned()))?;
    decode_status(resp)
}

async fn get_poll<R: DeserializeOwned>(url: &str) -> Result<R, String> {
    decode(fetch_timeout(url.to_owned(), POLL_TIMEOUT).await?)
}

fn decode<R: DeserializeOwned>(response: HttpResponse) -> Result<R, String> {
    decode_status(response).map_err(|(_, msg)| msg)
}

fn decode_status<R: DeserializeOwned>(response: HttpResponse) -> Result<R, (u16, String)> {
    let status = response.status();
    let text = response.text();
    if response.ok() {
        serde_json::from_str(&text).map_err(|e| (status, format!("Unreadable answer: {e}")))
    } else {
        let msg = serde_json::from_str::<ErrorBody>(&text)
            .map(|e| e.error)
            .unwrap_or_else(|_| format!("Server answered {status}"));
        Err((status, msg))
    }
}

/// Finds the enemy unit that struck a corner building or road (when not caused by a spell)
/// by matching a unit in `cur_game` whose attack action was consumed in `after` within range.
fn find_structure_attacker<'a>(
    cur_game: &'a Game,
    after: &Game,
    target_tiles: &[TileId],
    victim_owner: PlayerId,
    already_matched: &[UnitId],
) -> Option<&'a kings_cove_engine::Unit> {
    let mut best: Option<(&kings_cove_engine::Unit, bool, u32)> = None;
    for u in &cur_game.units {
        if already_matched.contains(&u.id) || cur_game.are_allies(u.owner, victim_owner) {
            continue;
        }
        let range = u.kind.attack_range();
        if range == 0 {
            continue;
        }
        let min_dist = target_tiles
            .iter()
            .map(|&t| cur_game.board.tile_hex_distance(u.tile, t))
            .min()
            .unwrap_or(u32::MAX);
        if min_dist > range.saturating_sub(1) {
            continue;
        }
        let consumed_attack = after
            .unit(u.id)
            .is_some_and(|au| (!u.attacked_this_turn && au.attacked_this_turn) || (u.action_ready && !au.action_ready));
        if !consumed_attack && u.owner != cur_game.current {
            continue;
        }
        let rank = (consumed_attack, std::cmp::Reverse(min_dist));
        if best.is_none_or(|(_, b_consumed, b_dist)| rank > (b_consumed, std::cmp::Reverse(b_dist))) {
            best = Some((u, consumed_attack, min_dist));
        }
    }
    best.map(|(u, _, _)| u)
}

/// Scales animation durations for slowed-down bot replay in Spectator mode so
/// players can easily watch each unit move, combat strike, build, and spell.
fn scale_for_bot_anims(anims: &mut [Anim]) {
    for a in anims {
        match a.kind {
            AnimKind::Slide { .. } => a.dur = (a.dur * 2.6).max(580.0),
            AnimKind::RoadBuild { .. } => a.dur = (a.dur * 2.0).max(480.0),
            AnimKind::BuildDrop { .. } => a.dur = (a.dur * 1.8).max(640.0),
            AnimKind::Clash { .. }
            | AnimKind::ArrowShot { .. }
            | AnimKind::MageCast { .. }
            | AnimKind::Heal { .. }
            | AnimKind::Repair { .. }
            | AnimKind::Cast { .. }
            | AnimKind::Pop { .. }
            | AnimKind::Burst { .. }
            | AnimKind::BlockadeAnim { .. }
            | AnimKind::LureHook { .. }
            | AnimKind::WardZap { .. } => a.dur *= BOT_ANIM_SCALE,
            _ => {}
        }
    }
}

/// Identifies the acting seat for an event when explicitly encoded (important
/// during `Phase::Setup` where `TurnStarted` is not emitted between seats).
fn event_actor(event: &Event) -> Option<PlayerId> {
    match *event {
        Event::TurnStarted { player, .. }
        | Event::SpellCast { player, .. }
        | Event::MageSpellCast { player, .. }
        | Event::ItemFound { player, .. }
        | Event::BlockadeLaid { player, .. }
        | Event::BlockadeLifting { player, .. }
        | Event::BuiltRoad { player, .. }
        | Event::Built { player, .. }
        | Event::Upgraded { player, .. }
        | Event::TileBuildingBuilt { player, .. }
        | Event::UnitPromoted { player, .. }
        | Event::MageUpgraded { player, .. }
        | Event::Summoned { player, .. }
        | Event::UnitMoved { player, .. }
        | Event::Repaired { player, .. }
        | Event::UnitHealed { player, .. }
        | Event::RobberRelocated { player, .. }
        | Event::StructureTaken { player, .. }
        | Event::BankTraded { player, .. } => Some(player),
        Event::UnitSpawned { owner, .. } => Some(owner),
        Event::UnitAttacked { attacker, .. }
        | Event::BuildingDestroyed { attacker, .. }
        | Event::RoadDestroyed { attacker, .. }
        | Event::TileBuildingDestroyed { attacker, .. } => Some(attacker),
        Event::RobberKilled { by, .. } => Some(by),
        _ => None,
    }
}

/// Focal tile for smooth Spectator camera following on a board event.
fn event_focus_tile(g: &Game, event: &Event) -> Option<TileId> {
    match event {
        Event::Built { vertex, .. }
        | Event::Upgraded { vertex, .. }
        | Event::BuildingDamaged { vertex, .. }
        | Event::BuildingDestroyed { vertex, .. }
        | Event::FinalStandActivated { vertex, .. } => {
            g.board.vertices.get(vertex.index()).and_then(|v| v.tiles.first().copied())
        }
        Event::BuiltRoad { edge, .. } | Event::RoadDamaged { edge, .. } | Event::RoadDestroyed { edge, .. } => {
            g.board.edges.get(edge.index()).and_then(|e| e.tiles.first().copied())
        }
        Event::TileBuildingBuilt { tile, .. }
        | Event::TileBuildingDestroyed { tile, .. }
        | Event::UnitSpawned { tile, .. }
        | Event::Summoned { tile, .. }
        | Event::ItemFound { tile, .. }
        | Event::BlockadeLaid { tile, .. }
        | Event::BlockadeLifting { tile, .. }
        | Event::RobberKilled { tile, .. }
        | Event::RobberSpawned { tile, .. }
        | Event::SpiderWebSpun { tile, .. }
        | Event::SpiderWebDamaged { tile, .. }
        | Event::SpiderWebDestroyed { tile, .. }
        | Event::SpiderWebFaded { tile }
        | Event::UnitWebbed { tile, .. }
        | Event::UnitFreedFromWeb { tile, .. }
        | Event::StoneGiantStomped { tile, .. }
        | Event::StructureTaken { tile, .. }
        | Event::StructureSeized { tile, .. }
        | Event::WardStruck { tile, .. }
        | Event::UnitHealed { tile, .. } => Some(*tile),
        Event::UnitMoved { to, .. }
        | Event::UnitAttacked { to, .. }
        | Event::RobberWandered { to, .. }
        | Event::RobberRelocated { to, .. } => Some(*to),
        Event::SpellCast { tiles, .. } => tiles.last().or(tiles.first()).copied(),
        Event::MageSpellCast { target, .. } => match *target {
            MageSpellTarget::Tile(t) => Some(t),
            MageSpellTarget::Building(v) => g.board.vertices.get(v.index()).and_then(|v| v.tiles.first().copied()),
            MageSpellTarget::Road(e) => g.board.edges.get(e.index()).and_then(|e| e.tiles.first().copied()),
        },
        Event::Repaired { target, .. } => match *target {
            RepairTarget::Building(v) => g.board.vertices.get(v.index()).and_then(|v| v.tiles.first().copied()),
            RepairTarget::Road(e) => g.board.edges.get(e.index()).and_then(|e| e.tiles.first().copied()),
            RepairTarget::TileBuilding(t) => Some(t),
        },
        Event::MageUpgraded { unit, .. } => g.unit(*unit).map(|u| u.tile),
        _ => None,
    }
}

/// World-space tap highlight spot for slowed-down bot actions in Spectator mode.
fn event_focus_spot(g: &Game, event: &Event) -> Option<((f32, f32), f32, Option<PlayerId>)> {
    let s = board::S;
    match event {
        Event::Built { player, vertex, .. } | Event::Upgraded { player, vertex, .. } => {
            Some((board::vertex_pos(g, *vertex), 0.44 * s, Some(*player)))
        }
        Event::BuiltRoad { player, edge } => Some((board::edge_mid(g, *edge), 0.36 * s, Some(*player))),
        Event::TileBuildingBuilt { player, tile, .. } => Some((board::tile_pos(g, *tile), 0.70 * s, Some(*player))),
        Event::UnitSpawned { owner, tile, .. } => Some((board::piece_pos(g, *tile), 0.48 * s, Some(*owner))),
        Event::Summoned { player, tile, .. } => Some((board::piece_pos(g, *tile), 0.48 * s, Some(*player))),
        Event::UnitMoved { player, from, .. } => Some((board::piece_pos(g, *from), 0.48 * s, Some(*player))),
        Event::UnitAttacked { attacker, to, .. } => Some((board::piece_pos(g, *to), 0.52 * s, Some(*attacker))),
        Event::Repaired { player, target, .. } => {
            let (at, r) = match *target {
                RepairTarget::Building(v) => (board::vertex_pos(g, v), 0.44 * s),
                RepairTarget::Road(e) => (board::edge_mid(g, e), 0.36 * s),
                RepairTarget::TileBuilding(t) => (board::tile_pos(g, t), 0.60 * s),
            };
            Some((at, r, Some(*player)))
        }
        Event::SpellCast { player, tiles, .. } => {
            tiles.last().or(tiles.first()).map(|&t| (board::tile_pos(g, t), 0.72 * s, Some(*player)))
        }
        Event::MageSpellCast { player, target, .. } => {
            let (at, r) = match *target {
                MageSpellTarget::Tile(t) => (board::tile_pos(g, t), 0.68 * s),
                MageSpellTarget::Building(v) => (board::vertex_pos(g, v), 0.44 * s),
                MageSpellTarget::Road(e) => (board::edge_mid(g, e), 0.36 * s),
            };
            Some((at, r, Some(*player)))
        }
        Event::BlockadeLaid { player, tile, .. } | Event::StructureTaken { player, tile, .. } => {
            Some((board::piece_pos(g, *tile), 0.56 * s, Some(*player)))
        }
        _ => None,
    }
}

/// Identifies contiguous end-of-round event ranges `(start_idx, end_idx, round)`
/// where `events[end_idx]` is `Event::RoundEnded { round }` and `start_idx < end_idx`
/// (i.e. at least one end-of-round action occurred before `RoundEnded`).
///
/// Mirrors the exact monotonic phase order of `Game::end_round`:
/// 1. `settle_recurring_trades` -> `RecurringTradeSettled | RecurringTradeSkipped`
/// 2. `advance_bandits` -> `RobberWandered` / non-hoard `RobberSpawned` + `robber_landed` effects
/// 3. `expire_enchantments` -> `SpellFaded`
/// 4. `tick_blockades` -> `BlockadeEnded`
/// 5. `expire_and_replenish_items` -> `ItemVanished | ItemAppeared`
/// 6. `advance_season` -> `SeasonalEventEnded | SeasonChanged | SeasonApproaching | SeasonalEventStarted`
fn find_end_of_round_spans(events: &[Event]) -> Vec<(usize, usize, u32)> {
    fn is_robber_landed_effect(ev: &Event) -> bool {
        matches!(
            ev,
            Event::ItemStolen { .. }
                | Event::StructureSeized { .. }
                | Event::WardStruck { victim: None, .. }
                | Event::RobberDamaged { .. }
                | Event::RobberKilled { .. }
        )
    }

    let mut spans = Vec::new();
    for (end_idx, ev) in events.iter().enumerate() {
        let Event::RoundEnded { round } = *ev else { continue };
        let mut start_idx = end_idx;
        let mut max_phase: u8 = 6;
        while start_idx > 0 {
            let j = start_idx - 1;
            let prev = &events[j];
            if max_phase >= 6
                && matches!(
                    prev,
                    Event::SeasonalEventEnded { .. }
                        | Event::SeasonChanged { .. }
                        | Event::SeasonApproaching { .. }
                        | Event::SeasonalEventStarted { .. }
                )
            {
                start_idx = j;
                max_phase = 6;
                continue;
            }
            if max_phase >= 5 && matches!(prev, Event::ItemVanished { .. } | Event::ItemAppeared { .. }) {
                start_idx = j;
                max_phase = 5;
                continue;
            }
            if max_phase >= 4 && matches!(prev, Event::BlockadeEnded { .. }) {
                start_idx = j;
                max_phase = 4;
                continue;
            }
            if max_phase >= 3 && matches!(prev, Event::SpellFaded { .. }) {
                // Ensure contiguous SpellFaded events did not come from an in-turn dispel/destroy.
                let mut k = j;
                while k > 0 && matches!(events[k - 1], Event::SpellFaded { .. }) {
                    k -= 1;
                }
                let in_turn_lift = k > 0
                    && matches!(
                        events[k - 1],
                        Event::SpellCast { .. }
                            | Event::MageSpellCast { .. }
                            | Event::BuildingDestroyed { .. }
                            | Event::UnitDied { .. }
                            | Event::TileBuildingDestroyed { .. }
                    );
                if in_turn_lift {
                    break;
                }
                start_idx = k;
                max_phase = 3;
                continue;
            }
            if max_phase >= 2 {
                if is_robber_landed_effect(prev) {
                    let mut k = j;
                    while k > 0 && is_robber_landed_effect(&events[k - 1]) {
                        k -= 1;
                    }
                    let valid_trigger = k > 0
                        && (matches!(events[k - 1], Event::RobberWandered { .. })
                            || (matches!(events[k - 1], Event::RobberSpawned { .. })
                                && (k == 1
                                    || !matches!(
                                        events[k - 2],
                                        Event::ItemFound { kind: ItemKind::Hoard, .. }
                                    ))));
                    if valid_trigger {
                        start_idx = k - 1;
                        max_phase = 2;
                        continue;
                    }
                    break;
                }
                if matches!(prev, Event::RobberWandered { .. })
                    || (matches!(prev, Event::RobberSpawned { .. })
                        && (j == 0 || !matches!(events[j - 1], Event::ItemFound { kind: ItemKind::Hoard, .. })))
                {
                    start_idx = j;
                    max_phase = 2;
                    continue;
                }
            }
            if max_phase >= 1
                && matches!(prev, Event::RecurringTradeSettled { .. } | Event::RecurringTradeSkipped { .. })
            {
                start_idx = j;
                max_phase = 1;
                continue;
            }
            break;
        }
        if start_idx < end_idx {
            spans.push((start_idx, end_idx, round));
        }
    }
    spans
}

#[derive(Clone)]
struct ReplayFrame {
    at: f64,
    game: Game,
    /// Set to `Some(round)` while end-of-round actions play out between the last
    /// player's turn and the next round's turn banner.
    end_of_round: Option<u32>,
}

#[derive(Clone)]
enum VisualChangeKind {
    Event(Event),
    EnterEndOfRound(u32),
}

#[derive(Clone)]
struct VisualChange {
    at: f64,
    order: usize,
    kind: VisualChangeKind,
}

/// Time-indexed sequence of board states played in sync with queued animations.
#[derive(Clone, Default)]
struct ReplayTimeline {
    frames: Vec<ReplayFrame>,
    until: f64,
    active_idx: Option<usize>,
}

impl ReplayTimeline {
    fn clear(&mut self) {
        self.frames.clear();
        self.until = 0.0;
        self.active_idx = None;
    }

    fn is_active(&self, now: f64) -> bool {
        !self.frames.is_empty() && now < self.until
    }

    fn index_at(&self, now: f64) -> Option<usize> {
        if !self.is_active(now) {
            return None;
        }
        let pos = self.frames.partition_point(|f| f.at <= now);
        Some(pos.saturating_sub(1))
    }

    fn game_at(&self, now: f64) -> Option<&Game> {
        self.index_at(now).and_then(|i| self.frames.get(i)).map(|f| &f.game)
    }

    fn end_of_round_at(&self, now: f64) -> Option<u32> {
        self.index_at(now).and_then(|i| self.frames.get(i)).and_then(|f| f.end_of_round)
    }

    /// Advances active keyframe tracking for `now`, returning `(still_active, stepped_or_finished)`.
    fn advance(&mut self, now: f64) -> (bool, bool) {
        if !self.is_active(now) {
            if !self.frames.is_empty() {
                self.clear();
                return (false, true);
            }
            return (false, false);
        }
        let next = self.index_at(now);
        let changed = next != self.active_idx;
        self.active_idx = next;
        (true, changed)
    }

    /// Appends or replaces board-state keyframes for a newly received batch of
    /// events, returning `true` when the timeline now has active future frames.
    fn append_batch(
        &mut self,
        now: f64,
        base: Game,
        mut changes: Vec<VisualChange>,
        after: &Game,
        hold_until: Option<f64>,
    ) -> bool {
        changes.sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.order.cmp(&b.order)));
        let max_change_at = changes.last().map_or(0.0, |c| c.at);
        let batch_end = max_change_at.max(hold_until.unwrap_or(0.0));
        if batch_end <= now + 0.5 {
            return false;
        }

        let chaining = self.is_active(now);
        let handoff_at = if chaining {
            if let Some(cur_idx) = self.index_at(now) {
                self.frames.drain(..cur_idx);
            }
            let h = self.until;
            self.frames.retain(|f| f.at < h - 0.5);
            h
        } else {
            self.clear();
            now
        };

        let mut cur = base;
        let mut cur_eor = if chaining { self.frames.last().and_then(|f| f.end_of_round) } else { None };
        let apply_change = |cur: &mut Game, cur_eor: &mut Option<u32>, kind: &VisualChangeKind| match kind {
            VisualChangeKind::EnterEndOfRound(round) => *cur_eor = Some(*round),
            VisualChangeKind::Event(ev) => {
                if matches!(ev, Event::TurnStarted { .. }) {
                    *cur_eor = None;
                }
                apply_visual_event(cur, ev, after);
            }
        };
        let mut i = 0;
        while i < changes.len() && changes[i].at <= handoff_at + 0.5 {
            apply_change(&mut cur, &mut cur_eor, &changes[i].kind);
            i += 1;
        }
        self.frames.push(ReplayFrame { at: handoff_at, game: cur.clone(), end_of_round: cur_eor });

        while i < changes.len() {
            let group_at = changes[i].at;
            apply_change(&mut cur, &mut cur_eor, &changes[i].kind);
            i += 1;
            while i < changes.len() && changes[i].at <= group_at + 1.0 {
                apply_change(&mut cur, &mut cur_eor, &changes[i].kind);
                i += 1;
            }
            if group_at < batch_end - 0.5 {
                self.frames.push(ReplayFrame { at: group_at, game: cur.clone(), end_of_round: cur_eor });
            }
        }

        self.until = self.until.max(batch_end);
        self.active_idx = self.index_at(now);
        true
    }
}

/// Applies the board-visible effect of a single engine [`Event`] onto a replay
/// snapshot `g` so the rendered board stays locked in step with animations.
fn apply_visual_event(g: &mut Game, event: &Event, after: &Game) {
    match *event {
        Event::TurnStarted { player, round } => {
            let prev = g.current;
            if prev != player {
                for i in 0..g.structures.len() {
                    let tile = g.structures[i].tile;
                    let occupied = g.units.iter().any(|u| u.tile == tile && u.owner == prev);
                    if occupied && !g.structures[i].owner.is_some_and(|o| g.are_allies(o, prev)) {
                        g.structures[i].capturing = Some(prev);
                    } else if g.structures[i].capturing == Some(prev) {
                        g.structures[i].capturing = None;
                    }
                }
            }
            g.current = player;
            g.round = round;
        }
        Event::Built { player, vertex, kind } => {
            if let Some(slot) = g.buildings.get_mut(vertex.index()) {
                *slot = Some(Building::new(player, kind));
            }
        }
        Event::Upgraded { player, vertex, to } => {
            let is_final = g.is_final_settlement(vertex);
            if let Some(slot) = g.buildings.get_mut(vertex.index()) {
                let prev = slot.unwrap_or_else(|| Building::new(player, to));
                let bonus = if prev.final_stand_granted && is_final { balance::FINAL_SETTLEMENT_BONUS_HP } else { 0 };
                *slot = Some(Building {
                    owner: player,
                    kind: to,
                    hp: to.max_hp() + bonus,
                    spawn_cooldown: prev.spawn_cooldown,
                    final_stand_granted: prev.final_stand_granted,
                    cold: prev.cold,
                    winter_unfunded_turns: prev.winter_unfunded_turns,
                });
            }
        }
        Event::BuiltRoad { player, edge } => {
            if let Some(slot) = g.roads.get_mut(edge.index()) {
                *slot = Some(Road { owner: player, hp: balance::ROAD_HP });
            }
        }
        Event::TileBuildingBuilt { player, tile, kind } => {
            if let Some(slot) = g.tile_buildings.get_mut(tile.index()) {
                *slot = Some(TileBuilding::new(player, kind));
            }
        }
        Event::TileBuildingStatusChanged { tile, inactive, .. } => {
            if let Some(tb) = g.tile_buildings.get_mut(tile.index()).and_then(Option::as_mut) {
                tb.inactive = inactive;
            }
        }
        Event::TileBuildingPauseChanged { tile, paused, resume_pending, .. } => {
            if let Some(tb) = g.tile_buildings.get_mut(tile.index()).and_then(Option::as_mut) {
                tb.resume_pending = resume_pending;
                if paused {
                    tb.inactive = Some(InactiveReason::Paused);
                } else if tb.inactive == Some(InactiveReason::Paused) {
                    tb.inactive = None;
                }
            }
        }
        Event::TileBuildingDecayed { tile, damage, destroyed, .. } => {
            if destroyed {
                if let Some(slot) = g.tile_buildings.get_mut(tile.index()) {
                    *slot = None;
                }
            } else if let Some(tb) = g.tile_buildings.get_mut(tile.index()).and_then(Option::as_mut) {
                tb.hp = tb.hp.saturating_sub(damage);
            }
        }
        Event::TileBuildingDamaged { tile, hp_left, .. } => {
            if let Some(tb) = g.tile_buildings.get_mut(tile.index()).and_then(Option::as_mut) {
                tb.hp = hp_left;
            }
        }
        Event::TileBuildingDestroyed { tile, .. } => {
            if let Some(slot) = g.tile_buildings.get_mut(tile.index()) {
                *slot = None;
            }
        }
        Event::BuildingDamaged { vertex, hp_left, .. } => {
            if let Some(b) = g.buildings.get_mut(vertex.index()).and_then(Option::as_mut) {
                b.hp = hp_left;
            }
        }
        Event::SettlementWinterDeficit { vertex, hp_left, .. } => {
            if let Some(b) = g.buildings.get_mut(vertex.index()).and_then(Option::as_mut) {
                b.hp = hp_left;
                b.cold = true;
            }
        }
        Event::BuildingDestroyed { vertex, .. } => {
            if let Some(slot) = g.buildings.get_mut(vertex.index()) {
                *slot = None;
            }
        }
        Event::FinalStandActivated { vertex, bonus_hp, .. } => {
            if let Some(b) = g.buildings.get_mut(vertex.index()).and_then(Option::as_mut) {
                b.final_stand_granted = true;
                b.hp += bonus_hp;
            }
        }
        Event::RoadDamaged { edge, hp_left, .. } => {
            if let Some(r) = g.roads.get_mut(edge.index()).and_then(Option::as_mut) {
                r.hp = hp_left;
            }
        }
        Event::RoadDestroyed { edge, .. } => {
            if let Some(slot) = g.roads.get_mut(edge.index()) {
                *slot = None;
            }
        }
        Event::Repaired { target, hp, .. } => match target {
            RepairTarget::Building(v) => {
                if let Some(b) = g.buildings.get_mut(v.index()).and_then(Option::as_mut) {
                    b.hp = hp;
                }
            }
            RepairTarget::Road(e) => {
                if let Some(r) = g.roads.get_mut(e.index()).and_then(Option::as_mut) {
                    r.hp = hp;
                }
            }
            RepairTarget::TileBuilding(t) => {
                if let Some(tb) = g.tile_buildings.get_mut(t.index()).and_then(Option::as_mut) {
                    tb.hp = hp;
                }
            }
        },
        Event::UnitSpawned { unit, owner, kind, tile, .. } => {
            if !g.units.iter().any(|u| u.id == unit) {
                let mut u = Unit::new(unit, owner, kind, tile);
                if let Some(final_u) = after.unit(unit) {
                    u.recruit_origin = final_u.recruit_origin;
                }
                g.units.push(u);
            }
        }
        Event::Summoned { player, mage, unit, kind, tile } => {
            if !g.units.iter().any(|u| u.id == unit) {
                let mut u = Unit::new(unit, player, kind, tile);
                u.summoner = Some(mage);
                g.units.push(u);
            }
        }
        Event::UnitMoved { unit, to, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.tile = to;
            }
        }
        Event::UnitDamaged { unit, hp_left, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.hp = hp_left;
            }
        }
        Event::UnitUpkeepDeficit { unit, damage, .. } => {
            if damage > 0
                && let Some(u) = g.units.iter_mut().find(|u| u.id == unit)
            {
                u.hp = u.hp.saturating_sub(damage);
            }
        }
        Event::UnitHealed { unit, hp, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.hp = hp;
            }
        }
        Event::UnitPromoted { unit, level, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                let old_max = u.max_hp();
                u.level = level;
                u.hp += u.max_hp().saturating_sub(old_max);
            }
        }
        Event::MageUpgraded { unit, branch, level, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                let old_max = u.max_hp();
                u.mage_branch = Some(branch);
                u.level = level;
                u.hp += u.max_hp().saturating_sub(old_max);
            }
        }
        Event::UnitDied { unit, .. } | Event::SummonDismissed { unit, .. } => {
            g.units.retain(|u| u.id != unit);
        }
        Event::BlockadeLaid { unit, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.blockade = Some(Blockade::Holding);
            }
        }
        Event::BlockadeLifting { unit, free_after, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.blockade = Some(Blockade::Lifting { free_after });
            }
        }
        Event::BlockadeEnded { unit, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.blockade = None;
            }
        }
        Event::RobberSpawned { robber, tile } => {
            if !g.robbers.iter().any(|r| r.id == robber) {
                let spawned = after
                    .robbers
                    .iter()
                    .find(|r| r.id == robber)
                    .cloned()
                    .unwrap_or_else(|| Robber::bandit(robber, tile));
                g.robbers.push(spawned);
            }
        }
        Event::SpiderWebSpun { tile, last_round, .. } => {
            if !g.spider_webs.iter().any(|w| w.tile == tile) {
                g.spider_webs.push(kings_cove_engine::SpiderWeb {
                    tile,
                    hp: balance::SPIDER_WEB_HP,
                    last_round,
                });
            }
        }
        Event::SpiderWebDamaged { tile, hp_left, .. } => {
            if let Some(w) = g.spider_webs.iter_mut().find(|w| w.tile == tile) {
                w.hp = hp_left;
            }
        }
        Event::SpiderWebDestroyed { tile, .. } | Event::SpiderWebFaded { tile } => {
            g.spider_webs.retain(|w| w.tile != tile);
        }
        Event::UnitWebbed { unit, tile, turns, .. } => {
            g.spider_webs.retain(|w| w.tile != tile);
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.webbed_turns = turns;
                u.ap = 0;
                u.action_ready = false;
            }
        }
        Event::UnitFreedFromWeb { unit, .. } => {
            if let Some(u) = g.units.iter_mut().find(|u| u.id == unit) {
                u.webbed_turns = 0;
            }
        }
        Event::StoneGiantStomped { crack_id, ref edges, .. } => {
            if !g.earth_cracks.iter().any(|c| c.id == crack_id) {
                let crack = after
                    .earth_cracks
                    .iter()
                    .find(|c| c.id == crack_id)
                    .cloned()
                    .unwrap_or(kings_cove_engine::EarthCrack {
                        id: crack_id,
                        edges: edges.clone(),
                        created_round: g.round,
                        total_rounds: balance::EARTH_CRACK_DURATION_ROUNDS,
                        rounds_remaining: balance::EARTH_CRACK_DURATION_ROUNDS,
                    });
                g.earth_cracks.push(crack);
            }
        }
        Event::EarthCrackShrunk { crack_id, rounds_remaining, .. } => {
            if let Some(c) = g.earth_cracks.iter_mut().find(|c| c.id == crack_id) {
                c.rounds_remaining = rounds_remaining;
            }
        }
        Event::EarthCrackSealed { crack_id, .. } => {
            g.earth_cracks.retain(|c| c.id != crack_id);
        }
        Event::RobberWandered { robber, to, .. } | Event::RobberRelocated { robber, to, .. } => {
            if let Some(r) = g.robbers.iter_mut().find(|r| r.id == robber) {
                r.tile = to;
            }
        }
        Event::RobberDamaged { robber, hp_left, .. } => {
            if let Some(r) = g.robbers.iter_mut().find(|r| r.id == robber) {
                r.hp = hp_left;
            }
        }
        Event::RobberKilled { robber, .. } => {
            g.robbers.retain(|r| r.id != robber);
        }
        Event::ItemAppeared { tile } => {
            if !g.items.iter().any(|it| it.tile == tile) {
                let item = after
                    .items
                    .iter()
                    .find(|it| it.tile == tile)
                    .copied()
                    .unwrap_or(Item {
                        tile,
                        kind: None,
                        revealed: false,
                        count: 1,
                        last_round: g.round + balance::ITEM_ROUNDS,
                    });
                g.items.push(item);
            }
        }
        Event::ItemFound { tile, .. } | Event::ItemVanished { tile } | Event::ItemStolen { tile } => {
            g.items.retain(|it| it.tile != tile);
        }
        Event::StructureTaken { player, tile, .. } => {
            if let Some(st) = g.structures.iter_mut().find(|s| s.tile == tile) {
                st.owner = Some(player);
                st.capturing = None;
            }
        }
        Event::StructureSeized { tile, .. } => {
            if let Some(st) = g.structures.iter_mut().find(|s| s.tile == tile) {
                st.owner = None;
                st.capturing = None;
            }
        }
        Event::SpellCast { player, spell, ref tiles } => {
            if matches!(spell, Spell::Frost | Spell::HexWard | Spell::GraveHex | Spell::Bounty | Spell::Ward | Spell::SeaMist | Spell::FogShroud) {
                for &tile in tiles {
                    if spell != Spell::SeaMist || after.enchantment_at(tile).is_some_and(|e| e.spell == Spell::SeaMist) {
                        apply_visual_enchantment(g, after, player, spell, tile);
                    }
                }
            }
        }
        Event::MageSpellCast { player, spell, target: MageSpellTarget::Tile(tile), .. } => {
            if matches!(spell, Spell::Frost | Spell::HexWard | Spell::GraveHex | Spell::Bounty | Spell::Ward | Spell::FogShroud) {
                apply_visual_enchantment(g, after, player, spell, tile);
            }
        }
        Event::SpellFaded { tile, spell } => {
            g.enchantments.retain(|e| !(e.tile == tile && e.spell == spell));
        }
        Event::SeasonChanged { to, .. } => {
            g.season.current = to;
        }
        Event::PlayerEliminated { player, .. } => {
            if let Some(p) = g.players.get_mut(player.index()) {
                p.eliminated = true;
            }
            g.units.retain(|u| u.owner != player);
            for slot in &mut g.buildings {
                if slot.is_some_and(|b| b.owner == player) {
                    *slot = None;
                }
            }
            for slot in &mut g.roads {
                if slot.is_some_and(|r| r.owner == player) {
                    *slot = None;
                }
            }
            for slot in &mut g.tile_buildings {
                if slot.is_some_and(|tb| tb.owner == player) {
                    *slot = None;
                }
            }
            for st in &mut g.structures {
                if st.owner == Some(player) {
                    st.owner = None;
                }
                if st.capturing == Some(player) {
                    st.capturing = None;
                }
            }
        }
        Event::Won { player, reason } => {
            g.phase = Phase::Finished { winner: player, reason };
        }
        _ => {}
    }
    g.event_seq += 1;
    let seq = g.event_seq;
    g.events.push(LoggedEvent { seq, event: event.clone() });
}

fn apply_visual_enchantment(g: &mut Game, after: &Game, caster: PlayerId, spell: Spell, tile: TileId) {
    g.enchantments.retain(|e| !(e.tile == tile && (e.spell == spell || e.spell != Spell::Ward && spell != Spell::Ward)));
    let ench = after
        .enchantments
        .iter()
        .find(|e| e.tile == tile && e.spell == spell)
        .copied()
        .unwrap_or(Enchantment { tile, spell, caster, last_round: g.round + 1 });
    g.enchantments.push(ench);
}

/// Returns the focus tile for a scenario objective when its active hint points
/// at a board target (`Tile`, `Edge`, or `Vertex`), skipping pure HUD-button steps.
fn scenario_board_focus(g: &ScenarioGuidance) -> Option<TileId> {
    let hint = g.hint.as_ref()?;
    match hint.target {
        kings_cove_engine::ScenarioHintTarget::Tile(_)
        | kings_cove_engine::ScenarioHintTarget::Edge(_)
        | kings_cove_engine::ScenarioHintTarget::Vertex(_) => hint.focus_tile,
        kings_cove_engine::ScenarioHintTarget::EndTurn
        | kings_cove_engine::ScenarioHintTarget::Trade
        | kings_cove_engine::ScenarioHintTarget::Spells => None,
    }
}

fn build_local_scenario_view(rt: &LocalScenarioRuntime) -> MatchView {
    let mut visible = rt.game.clone();
    visible.redact_for_client();
    let players: Vec<String> = visible.players.iter().map(|p| p.name.clone()).collect();
    let teams: Vec<TeamId> = visible.players.iter().map(|p| p.team_id).collect();
    let colors = visible.players.iter().map(|p| p.color).collect();
    let factions: Vec<Faction> = visible.players.iter().map(|p| p.faction).collect();
    let bots: Vec<Option<Style>> = (0..visible.players.len())
        .map(|i| {
            if i == HUMAN_SEAT.index() {
                None
            } else {
                Some(rt.state.ai_styles.get(i).copied().unwrap_or(Style::Balanced))
            }
        })
        .collect();
    MatchView {
        code: rt.state.id.ui_title().to_owned(),
        version: rt.version,
        seat: HUMAN_SEAT,
        players,
        teams,
        colors,
        factions,
        game: Some(visible),
        ended: false,
        settings: balance::Settings::default(),
        random: false,
        reactions: Vec::new(),
        bots,
        can_undo: rt.undo_snapshot.is_some(),
        tournament: None,
        activity: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_link_and_parser_round_trip() {
        let link = resume_link(Some("https://example.com/game/?room=OLD#frag"), "K7M9P2");
        assert_eq!(link, "https://example.com/game/?resume=K7M9P2");
        assert_eq!(resume_in_link(&link).as_deref(), Some("K7M9P2"));
        assert_eq!(room_in_link(&link), None);
        assert_eq!(resume_in_link("https://example.com/?resume=k7m9p2#top").as_deref(), Some("K7M9P2"));
        assert_eq!(resume_in_link("https://example.com/?room=ABCDE"), None);
    }

    #[test]
    fn refresh_url_replaces_query_with_cache_buster() {
        assert_eq!(
            refresh_url(Some("https://example.com/game/?room=OLD#frag"), 12345).as_deref(),
            Some("https://example.com/game/?_r=12345")
        );
        assert_eq!(refresh_url(Some("http://localhost:8080/"), 99).as_deref(), Some("http://localhost:8080/?_r=99"));
        assert_eq!(refresh_url(Some("kingscove://open"), 1), None);
        assert_eq!(refresh_url(None, 1), None);
    }

    #[test]
    fn bot_spectator_scaling_slows_animations_and_locates_events() {
        let mut rng = Rng::new(42);
        let g = Game::new(&["Alice".into(), "Bot 1".into()], &kings_cove_engine::balance::Settings::default(), &mut rng);
        let t0 = TileId(0);
        let t1 = g.board.tile(t0).neighbors[0];
        let v0 = g.board.tile(t0).vertices[0];
        let e0 = g.board.tile(t0).edges[0];

        let mut anims = vec![
            Anim {
                start: 100.0,
                dur: 200.0,
                kind: AnimKind::Slide {
                    piece: board::Piece::Unit(UnitId(1)),
                    from: board::piece_pos(&g, t0),
                    to: board::piece_pos(&g, t1),
                },
            },
            Anim {
                start: 100.0,
                dur: board::CLASH_MS,
                kind: AnimKind::Clash {
                    attacker: Some(UnitId(1)),
                    attacker_kind: kings_cove_engine::UnitKind::Knight,
                    from: board::piece_pos(&g, t0),
                    to: board::piece_pos(&g, t1),
                    target_tile: Some(t1),
                    attacker_color: 0xff0000,
                    defender_color: None,
                },
            },
            Anim {
                start: 100.0,
                dur: board::ROAD_BUILD_MS,
                kind: AnimKind::RoadBuild { edge: e0, from_vertex: v0, color: 0x0000ff },
            },
        ];
        scale_for_bot_anims(&mut anims);
        assert!(anims[0].dur >= 580.0, "bot slide should be slowed to >= 580ms, got {}", anims[0].dur);
        assert!(anims[1].dur > board::CLASH_MS * 1.5, "bot clash should be slowed");
        assert!(anims[2].dur >= 480.0, "bot road build should be slowed");

        let move_ev = Event::UnitMoved { player: PlayerId(1), unit: UnitId(1), from: t0, to: t1 };
        assert_eq!(event_actor(&move_ev), Some(PlayerId(1)));
        assert_eq!(event_focus_tile(&g, &move_ev), Some(t1));
        assert!(event_focus_spot(&g, &move_ev).is_some());

        let build_ev = Event::Built { player: PlayerId(1), vertex: v0, kind: BuildingKind::Town };
        assert_eq!(event_actor(&build_ev), Some(PlayerId(1)));
        assert!(event_focus_tile(&g, &build_ev).is_some());
        assert!(event_focus_spot(&g, &build_ev).is_some());
    }

    #[test]
    fn mage_cast_heal_repair_and_structure_attacker_anims_wire_cleanly() {
        let mut rng = Rng::new(77);
        let mut g =
            Game::new(&["Alice".into(), "Bob".into()], &kings_cove_engine::balance::Settings::default(), &mut rng);
        g.phase = Phase::Playing;
        g.current = PlayerId(0);
        let t0 = TileId(0);
        let t1 = g.board.tile(t0).neighbors[0];
        let v0 = g.board.tile(t0).vertices[0];
        let e0 = g.board.tile(t0).edges[0];

        let mage_id = UnitId(401);
        let archer_id = UnitId(402);
        let mut mage = kings_cove_engine::Unit::new(mage_id, PlayerId(0), kings_cove_engine::UnitKind::Mage, t0);
        mage.action_ready = true;
        let mut archer = kings_cove_engine::Unit::new(archer_id, PlayerId(0), kings_cove_engine::UnitKind::Archer, t1);
        archer.action_ready = true;
        g.units.extend([mage, archer]);

        let cast_anims = board::anims_for(
            &g,
            &Event::MageSpellCast {
                player: PlayerId(0),
                unit: mage_id,
                spell: Spell::Bolt,
                target: kings_cove_engine::MageSpellTarget::Tile(t1),
            },
            1000.0,
        );
        assert!(
            cast_anims.iter().any(|a| matches!(a.kind, AnimKind::MageCast { caster: Some(id), spell: Spell::Bolt, .. } if id == mage_id)),
            "MageSpellCast should emit a MageCast channel from the casting mage"
        );
        let cast_impact = cast_anims
            .iter()
            .find(|a| matches!(a.kind, AnimKind::Cast { tile, spell: Spell::Bolt } if tile == t1))
            .expect("target tile Cast anim should follow MageCast");
        assert!(
            (cast_impact.start - (1000.0 + board::MAGE_CAST_IMPACT_MS)).abs() < 0.01,
            "target Cast anim should start on projectile arrival"
        );

        let heal_anims = board::anims_for(
            &g,
            &Event::UnitHealed { player: PlayerId(0), unit: archer_id, tile: t1, hp: 2 },
            500.0,
        );
        assert!(heal_anims.iter().any(|a| matches!(a.kind, AnimKind::Heal { .. })));

        let repair_anims = board::anims_for(
            &g,
            &Event::Repaired { player: PlayerId(0), target: kings_cove_engine::RepairTarget::Road(e0), hp: 3 },
            500.0,
        );
        assert!(repair_anims.iter().any(|a| matches!(a.kind, AnimKind::Repair { .. })));

        let mut after = g.clone();
        after.units.iter_mut().find(|u| u.id == archer_id).unwrap().attacked_this_turn = true;
        after.units.iter_mut().find(|u| u.id == archer_id).unwrap().action_ready = false;
        let found = find_structure_attacker(&g, &after, &g.board.vertex(v0).tiles, PlayerId(1), &[]);
        assert_eq!(found.map(|u| u.id), Some(archer_id), "archer shooting a corner building should be matched");
    }

    #[test]
    fn replay_timeline_delays_item_pickup_combat_hp_and_upgrades_until_animations_hit() {
        let mut rng = Rng::new(7);
        let mut before = Game::new(
            &["Alice".into(), "Bot 1".into()],
            &kings_cove_engine::balance::Settings::default(),
            &mut rng,
        );
        before.phase = Phase::Playing;
        before.round = 3;
        before.current = PlayerId(1);

        let t0 = TileId(0);
        let t1 = before.board.tile(t0).neighbors[0];
        let t2 = *before.board.tile(t1).neighbors.iter().find(|&&t| t != t0).unwrap();
        let v0 = before.board.tile(t0).vertices[0];
        let e0 = before.board.tile(t0).edges[0];

        // Place Bot 1's knight on t0, an unclaimed item on t1, Alice's knight (full HP) on t2,
        // and Bot 1's Outpost on v0.
        let bot_unit = UnitId(10);
        let alice_unit = UnitId(11);
        before.units.push(Unit::new(bot_unit, PlayerId(1), kings_cove_engine::UnitKind::Knight, t0));
        before.units.push(Unit::new(alice_unit, PlayerId(0), kings_cove_engine::UnitKind::Knight, t2));
        before.items.push(Item { tile: t1, kind: None, revealed: false, count: 1, last_round: 5 });
        before.buildings[v0.index()] = Some(Building::new(PlayerId(1), BuildingKind::Outpost));
        let start_hp = before.unit(alice_unit).unwrap().hp;
        assert!(start_hp >= 3);

        // Final authoritative state after Bot 1's whole turn completes.
        let mut after = before.clone();
        after.items.clear();
        after.units.iter_mut().find(|u| u.id == bot_unit).unwrap().tile = t1;
        after.units.iter_mut().find(|u| u.id == alice_unit).unwrap().hp = start_hp - 2;
        after.buildings[v0.index()] = Some(Building::new(PlayerId(1), BuildingKind::Town));
        after.roads[e0.index()] = Some(Road { owner: PlayerId(1), hp: balance::ROAD_HP });
        after.current = PlayerId(0);

        let changes = vec![
            VisualChange {
                at: 1_580.0,
                order: 0,
                kind: VisualChangeKind::Event(Event::UnitMoved { player: PlayerId(1), unit: bot_unit, from: t0, to: t1 }),
            },
            VisualChange {
                at: 1_580.0,
                order: 1,
                kind: VisualChangeKind::Event(Event::ItemFound {
                    player: PlayerId(1),
                    tile: t1,
                    kind: ItemKind::Supplies,
                    count: 1,
                    gained: Resources { wood: 2, ..Resources::ZERO },
                    scroll: None,
                }),
            },
            VisualChange {
                at: 2_840.0,
                order: 2,
                kind: VisualChangeKind::Event(Event::UnitDamaged {
                    player: PlayerId(0),
                    unit: alice_unit,
                    tile: t2,
                    damage: 2,
                    hp_left: start_hp - 2,
                }),
            },
            VisualChange {
                at: 3_400.0,
                order: 3,
                kind: VisualChangeKind::Event(Event::Upgraded { player: PlayerId(1), vertex: v0, to: BuildingKind::Town }),
            },
            VisualChange {
                at: 4_300.0,
                order: 4,
                kind: VisualChangeKind::Event(Event::BuiltRoad { player: PlayerId(1), edge: e0 }),
            },
            VisualChange {
                at: 5_000.0,
                order: 5,
                kind: VisualChangeKind::Event(Event::TurnStarted { player: PlayerId(0), round: 3 }),
            },
        ];

        let mut tl = ReplayTimeline::default();
        assert!(tl.append_batch(1_000.0, before.clone(), changes, &after, None));

        // 1. At turn start (1000..1579ms): item is STILL on t1, Alice's knight STILL at full HP,
        //    Outpost is STILL an Outpost, road is NOT built yet, still Bot 1's turn.
        let s0 = tl.game_at(1_200.0).expect("active before move lands");
        assert!(s0.items.iter().any(|it| it.tile == t1), "item must remain visible until unit lands");
        assert_eq!(s0.unit(bot_unit).unwrap().tile, t0);
        assert_eq!(s0.unit(alice_unit).unwrap().hp, start_hp, "HP must stay intact until attack lands");
        assert_eq!(s0.building(v0).unwrap().kind, BuildingKind::Outpost);
        assert!(s0.road(e0).is_none());
        assert_eq!(s0.current, PlayerId(1));

        // 2. Right when the unit lands on t1 (1580ms): unit is on t1 and item disappears,
        //    but Alice's knight STILL has full HP until the later attack impact!
        let s1 = tl.game_at(1_580.0).expect("active after pickup");
        assert!(s1.items.is_empty(), "item disappears right on unit arrival");
        assert_eq!(s1.unit(bot_unit).unwrap().tile, t1);
        assert_eq!(s1.unit(alice_unit).unwrap().hp, start_hp, "HP must still not drop before attack");

        // 3. Just before attack impact (2839ms): HP is still untouched.
        assert_eq!(tl.game_at(2_839.0).unwrap().unit(alice_unit).unwrap().hp, start_hp);

        // 4. At attack impact (2840ms): HP drops, while the later Town upgrade and road are still pending.
        let s2 = tl.game_at(2_840.0).expect("active at attack impact");
        assert_eq!(s2.unit(alice_unit).unwrap().hp, start_hp - 2);
        assert_eq!(s2.building(v0).unwrap().kind, BuildingKind::Outpost);
        assert!(s2.road(e0).is_none());

        // 5. At upgrade (3400ms): Outpost upgrades to Town, road still pending.
        let s3 = tl.game_at(3_400.0).expect("active at upgrade");
        assert_eq!(s3.building(v0).unwrap().kind, BuildingKind::Town);
        assert!(s3.road(e0).is_none());

        // 6. At road build (4300ms): road appears.
        let s4 = tl.game_at(4_300.0).expect("active at road build");
        assert!(s4.road(e0).is_some());
        assert_eq!(s4.current, PlayerId(1));

        // 7. Once replay finishes (5000ms): timeline hands off cleanly to live `after`.
        assert!(tl.game_at(5_000.0).is_none());
        assert_eq!(tl.advance(5_000.0), (false, true));
    }

    #[test]
    fn replay_timeline_chains_back_to_back_opponent_batches_without_snapping_first() {
        let mut rng = Rng::new(9);
        let mut g0 = Game::new(
            &["Alice".into(), "Bob".into()],
            &kings_cove_engine::balance::Settings::default(),
            &mut rng,
        );
        g0.phase = Phase::Playing;
        g0.current = PlayerId(1);
        let t0 = TileId(0);
        let t1 = g0.board.tile(t0).neighbors[0];
        let t2 = *g0.board.tile(t1).neighbors.iter().find(|&&t| t != t0).unwrap();
        let u = UnitId(20);
        g0.units.push(Unit::new(u, PlayerId(1), kings_cove_engine::UnitKind::Knight, t0));
        g0.items.push(Item { tile: t1, kind: None, revealed: false, count: 1, last_round: 4 });

        // Batch 1: Bob moves t0 -> t1 and collects item at t = 200ms.
        let mut g1 = g0.clone();
        g1.units[0].tile = t1;
        g1.items.clear();

        // Batch 2 arrives at t = 80ms (while batch 1 is still sliding!): Bob moves t1 -> t2 at t = 450ms.
        let mut g2 = g1.clone();
        g2.units[0].tile = t2;

        let mut tl = ReplayTimeline::default();
        assert!(tl.append_batch(
            0.0,
            g0.clone(),
            vec![
                VisualChange {
                    at: 200.0,
                    order: 0,
                    kind: VisualChangeKind::Event(Event::UnitMoved { player: PlayerId(1), unit: u, from: t0, to: t1 }),
                },
                VisualChange {
                    at: 200.0,
                    order: 1,
                    kind: VisualChangeKind::Event(Event::ItemFound {
                        player: PlayerId(1),
                        tile: t1,
                        kind: ItemKind::Supplies,
                        count: 1,
                        gained: Resources::ZERO,
                        scroll: None,
                    }),
                },
            ],
            &g1,
            None,
        ));

        // Second poll arrives at t = 80ms before batch 1 landed.
        assert!(tl.append_batch(
            80.0,
            g1.clone(),
            vec![VisualChange {
                at: 450.0,
                order: 0,
                kind: VisualChangeKind::Event(Event::UnitMoved { player: PlayerId(1), unit: u, from: t1, to: t2 }),
            }],
            &g2,
            None,
        ));

        // At t = 120ms: batch 1 hasn't landed yet -> unit still at t0, item still on t1!
        let mid1 = tl.game_at(120.0).unwrap();
        assert_eq!(mid1.unit(u).unwrap().tile, t0);
        assert!(mid1.items.iter().any(|it| it.tile == t1));

        // At t = 250ms: batch 1 landed -> unit at t1, item gone, batch 2 not landed yet!
        let mid2 = tl.game_at(250.0).unwrap();
        assert_eq!(mid2.unit(u).unwrap().tile, t1);
        assert!(mid2.items.is_empty());

        // At t = 450ms: replay complete -> snaps to live `g2`.
        assert!(tl.game_at(450.0).is_none());
    }

    #[test]
    fn find_end_of_round_spans_separates_last_player_actions_from_end_of_round() {
        let t0 = TileId(0);
        let t1 = TileId(1);
        let events = vec![
            // In-turn Lure -> RobberRelocated -> ItemStolen (must NOT be grouped into end-of-round)
            Event::SpellCast { player: PlayerId(1), spell: Spell::Lure, tiles: vec![t0, t1] },
            Event::RobberRelocated { player: PlayerId(1), robber: kings_cove_engine::RobberId(1), from: t0, to: t1 },
            Event::ItemStolen { tile: t1 },
            // In-turn Hoard -> RobberSpawned (must NOT be grouped into end-of-round)
            Event::ItemFound {
                player: PlayerId(1),
                tile: t0,
                kind: ItemKind::Hoard,
                count: 1,
                gained: Resources::ZERO,
                scroll: None,
            },
            Event::RobberSpawned { robber: kings_cove_engine::RobberId(2), tile: t0 },
            // End-of-turn unit spawn for last player (must NOT be grouped into end-of-round)
            Event::UnitSpawned {
                unit: UnitId(5),
                owner: PlayerId(1),
                kind: kings_cove_engine::UnitKind::Villager,
                source: kings_cove_engine::RecruitSource::Settlement(kings_cove_engine::VertexId(0)),
                tile: t0,
            },
            // End-of-round starts here (index 6):
            Event::RobberWandered { robber: kings_cove_engine::RobberId(1), from: t1, to: t0 },
            Event::ItemStolen { tile: t0 },
            Event::RobberSpawned { robber: kings_cove_engine::RobberId(3), tile: t1 },
            Event::SpellFaded { tile: t0, spell: Spell::Frost },
            Event::BlockadeEnded { player: PlayerId(0), unit: UnitId(2), tile: t1 },
            Event::ItemVanished { tile: t0 },
            Event::ItemAppeared { tile: t1 },
            Event::SeasonChanged { from: Season::Spring, to: Season::Summer, round: 4 },
            Event::RoundEnded { round: 3 },
            Event::TurnStarted { player: PlayerId(0), round: 4 },
        ];
        assert_eq!(find_end_of_round_spans(&events), vec![(6, 14, 3)]);

        // Bare RoundEnded with no end-of-round actions emits no span.
        let bare = vec![
            Event::UnitSpawned {
                unit: UnitId(5),
                owner: PlayerId(1),
                kind: kings_cove_engine::UnitKind::Villager,
                source: kings_cove_engine::RecruitSource::Settlement(kings_cove_engine::VertexId(0)),
                tile: t0,
            },
            Event::RoundEnded { round: 3 },
            Event::TurnStarted { player: PlayerId(0), round: 4 },
        ];
        assert_eq!(find_end_of_round_spans(&bare), vec![]);
    }

    #[test]
    fn replay_timeline_tracks_end_of_round_state_between_last_player_and_next_turn() {
        let mut rng = Rng::new(11);
        let mut before = Game::new(
            &["Alice".into(), "Bot 1".into()],
            &kings_cove_engine::balance::Settings::default(),
            &mut rng,
        );
        before.phase = Phase::Playing;
        before.round = 3;
        before.current = PlayerId(1);
        let t0 = TileId(0);
        let mut after = before.clone();
        after.round = 4;
        after.current = PlayerId(0);
        after.items.push(Item { tile: t0, kind: None, revealed: false, count: 1, last_round: 6 });

        let changes = vec![
            VisualChange { at: 1_200.0, order: 0, kind: VisualChangeKind::EnterEndOfRound(3) },
            VisualChange { at: 1_540.0, order: 1, kind: VisualChangeKind::Event(Event::ItemAppeared { tile: t0 }) },
            VisualChange {
                at: 2_600.0,
                order: 2,
                kind: VisualChangeKind::Event(Event::TurnStarted { player: PlayerId(0), round: 4 }),
            },
        ];
        let mut tl = ReplayTimeline::default();
        assert!(tl.append_batch(1_000.0, before, changes, &after, None));
        assert_eq!(tl.end_of_round_at(1_100.0), None);
        assert_eq!(tl.end_of_round_at(1_200.0), Some(3));
        assert_eq!(tl.end_of_round_at(1_540.0), Some(3));
        assert_eq!(tl.end_of_round_at(2_599.0), Some(3));
        assert_eq!(tl.end_of_round_at(2_600.0), None);
    }

    #[test]
    fn tutorial_bark_tap_to_close_with_arrow_and_finale_skips_victory_screen() {
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        #[component]
        fn TutorialTestRoot() -> impl IntoElement {
            let app = AppState::new();
            view()
                .size_full()
                .child(
                    view()
                        .size(px(40.0))
                        .test_id("trigger-finale")
                        .on_press(move || {
                            app.start_scenario(ScenarioId::Episode1);
                            let (knight_id, final_outpost) = app.local_scenario.with(|slot| {
                                let rt = slot.as_mut().unwrap();
                                let lm = rt.state.landmarks;
                                // Remove Halvar's other building so `halvar_camp` is his last standing outpost.
                                rt.game.buildings[lm.halvar_watch.index()] = None;
                                if let Some(b) = rt.game.buildings[lm.halvar_camp.index()].as_mut() {
                                    b.hp = 1;
                                }
                                let adj_tile = rt.game.board.vertex(lm.halvar_camp).tiles[0];
                                let kid = UnitId(99);
                                let mut k = kings_cove_engine::Unit::new(
                                    kid,
                                    HUMAN_SEAT,
                                    kings_cove_engine::UnitKind::Knight,
                                    adj_tile,
                                );
                                k.ap = 2;
                                k.action_ready = true;
                                rt.game.units.push(k);
                                (kid, lm.halvar_camp)
                            });
                            app.send(Action::Attack {
                                unit: knight_id,
                                target: kings_cove_engine::Target::Building(final_outpost),
                            });
                        }),
                )
                .child(crate::tutorial::objective_overlay(app))
                .child(crate::tutorial::bark_overlay(app))
                .child(crate::sheets::winner(app))
        }

        let mut cfg = EngineConfig::new(Root::of::<TutorialTestRoot>());
        cfg.viewport = Size { width: Points(400.0), height: Points(820.0) };
        let mut h = Headless::start(cfg).unwrap();
        h.first_render().unwrap();

        h.press("id:trigger-finale").unwrap();

        // Must NOT auto-open the Victory Stats screen when destroying the last outpost.
        h.wait_for("Enough—we're pulling out! Take the cove; I still have ships at the strait!").unwrap();
        h.settle();
        let texts_during_bark: Vec<String> = h.screen().texts().into_iter().map(str::to_owned).collect();
        assert!(
            !texts_during_bark.iter().any(|t| t == "You win!" || t == "Match Statistics"),
            "tutorial finale must not jump into Victory Stats screen: {texts_during_bark:?}"
        );

        // Bark bubble uses right-pointing arrow (`→`) instead of `✕` and whole bubble is tappable to close.
        let nodes = h.screen().layout_nodes();
        assert!(
            nodes.iter().any(|n| n.test_id.as_deref() == Some("tutorial-bark-arrow")),
            "expected right-pointing arrow indicator on bark bubble"
        );
        assert!(
            !nodes.iter().any(|n| n.test_id.as_deref() == Some("tutorial-bark-close")),
            "legacy X close button should be removed from bark bubble"
        );
        assert!(
            texts_during_bark.iter().any(|t| t == "→"),
            "expected right-pointing arrow text on bark bubble: {texts_during_bark:?}"
        );

        // Tapping anywhere on the bark banner closes Halvar's bark and reveals Old Torsten's victory message.
        h.press("id:tutorial-bark-banner").unwrap();
        h.wait_for_gone("Enough—we're pulling out! Take the cove; I still have ships at the strait!", Duration::from_secs(3)).unwrap();
        h.wait_for("King's Cove Secured!").unwrap();
        h.wait_for("Halvar fled and left half his iron behind. Let's follow him and find out who he's supplying.")
            .unwrap();
        h.settle();

        let texts_after_bark: Vec<String> = h.screen().texts().into_iter().map(str::to_owned).collect();
        assert!(
            !texts_after_bark.iter().any(|t| t == "You win!" || t == "Match Statistics"),
            "Victory Stats screen must stay closed while reading Old Torsten's finale message: {texts_after_bark:?}"
        );
    }

    #[test]
    fn chapter_9_victory_triggers_outro_cutscene_before_next_chapter_card() {
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        #[component]
        fn Ch9OutroRoot() -> impl IntoElement {
            let app = AppState::new();
            view()
                .size_full()
                .child(
                    view()
                        .size(px(40.0))
                        .test_id("trigger-ch9-evac")
                        .on_press(move || {
                            app.start_scenario(ScenarioId::Episode9);
                            app.skip_scenario_cutscene();
                            app.local_scenario.with(|slot| {
                                let rt = slot.as_mut().unwrap();
                                for b in rt.game.buildings.iter_mut().flatten() {
                                    if b.owner == HUMAN_SEAT {
                                        b.hp = 50;
                                    }
                                }
                                // Keep enemy Round 5 bot turns brief so the replay settles well within test timeout.
                                rt.game.units.retain(|u| u.owner == HUMAN_SEAT);
                                for p in &mut rt.game.players[1..] {
                                    p.resources = Resources::default();
                                }
                                rt.game.round = 5;
                            });
                            app.send(Action::EndTurn);
                            // Fast-forward the turn-banner camera hold in this headless unit test.
                            app.camera_hold_until.replace(0.0);
                            app.replay.with(|r| r.clear());
                            app.camera_steps.with(Vec::clear);
                        }),
                )
                .child(
                    view()
                        .size(px(40.0))
                        .test_id("trigger-ch9-shatter")
                        .on_press(move || {
                            let (attacker, shrine_v) = app.local_scenario.with(|slot| {
                                let rt = slot.as_mut().unwrap();
                                let kings_cove_engine::scenario::ScenarioVictoryRule::EvacuateThenShatter {
                                    shrine_vertex,
                                    ..
                                } = rt.state.victory_rule
                                else {
                                    panic!("expected EvacuateThenShatter on Ch. 9");
                                };
                                assert_eq!(
                                    rt.game.building(shrine_vertex).expect("weakened shrine").hp,
                                    1,
                                    "Cursed Shrine must weaken to 1 HP on Round 6"
                                );
                                // Position one of the player's Knights adjacent to the weakened Cursed Shrine to land the final blow.
                                let adjacent_tile = rt.game.board.vertex(shrine_vertex).tiles[0];
                                let knight = rt
                                    .game
                                    .units
                                    .iter_mut()
                                    .find(|u| u.owner == HUMAN_SEAT && u.kind == kings_cove_engine::UnitKind::Knight)
                                    .expect("player starting Knight in Ch. 9");
                                knight.tile = adjacent_tile;
                                (knight.id, shrine_vertex)
                            });
                            app.send(Action::Attack {
                                unit: attacker,
                                target: kings_cove_engine::Target::Building(shrine_v),
                            });
                            app.camera_hold_until.replace(0.0);
                            app.replay.with(|r| r.clear());
                            app.camera_steps.with(Vec::clear);
                        }),
                )
                .child(crate::tutorial::objective_overlay(app))
                .child(crate::tutorial::bark_overlay(app))
                .child(crate::cutscene::overlay(app))
        }

        let mut cfg = EngineConfig::new(Root::of::<Ch9OutroRoot>());
        cfg.viewport = Size { width: Points(820.0), height: Points(820.0) };
        let mut h = Headless::start(cfg).unwrap();
        h.first_render().unwrap();

        // Stage 1: Round 6 evacuation completes -> Halvar signals the player to shatter the weakened Shrine.
        h.press("id:trigger-ch9-evac").unwrap();
        h.wait_for("The last boat cleared the breakwater! Everyone is safe—shatter the Cursed Shrine now, Commander!")
            .unwrap();
        h.press("id:tutorial-bark-banner").unwrap();

        // Stage 2: Player lands the final blow on the 2-HP Cursed Shrine -> Act III Outro Cutscene erupts!
        h.press("id:trigger-ch9-shatter").unwrap();
        h.wait_for("The Fall of King's Cove").unwrap();
        h.wait_for("ACT III FINALE · BENEATH THE TIDE").unwrap();

        // Skipping or finishing the outro reveals the victory card with the Ch. 10 launch button.
        h.press("id:story-cutscene-skip").unwrap();
        h.wait_for("The Cursed Shrine Shattered!").unwrap();
        h.wait_for("Ch. 10 · The Salt-Grave →").unwrap();
    }

    #[test]
    fn tap_focus_fires_only_once_per_turn_or_after_recenter() {
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        #[component]
        fn TapFocusRoot() -> impl IntoElement {
            let app = AppState::new();
            view()
                .size(px(40.0))
                .test_id("run-tap-focus-checks")
                .on_press(move || {
                    // Fresh match starts armed once, then disarms on first consumption.
                    assert!(app.take_tap_focus(), "fresh turn should allow 1 tap-to-focus");
                    assert!(!app.take_tap_focus(), "second tap in same turn must not auto-focus");

                    // Returning to the recentered view via look_at(None) re-arms 1 tap-to-focus.
                    app.look_at(None);
                    assert!(app.take_tap_focus(), "recentered view (look_at(None)) should re-arm 1 tap-to-focus");
                    assert!(!app.take_tap_focus(), "second tap after recentering must not auto-focus");

                    // Manual pan/zoom disarms tap-to-focus until Recenter or next turn.
                    app.recenter();
                    app.disarm_tap_focus();
                    assert!(!app.take_tap_focus(), "manual pan/zoom must disarm tap-to-focus");

                    // Clicking Recenter explicitly re-arms tap-to-focus for 1 tap only.
                    app.recenter();
                    assert!(app.focus.get_untracked().is_none());
                    assert!(app.take_tap_focus(), "Recenter must re-arm 1 tap-to-focus");
                    assert!(!app.take_tap_focus(), "subsequent taps after Recenter focus must not re-pan");

                    // Story Mode Ch. 1 Turn 1 still allows 1 initial tap-to-focus, then disarms.
                    app.start_scenario(ScenarioId::Episode1);
                    app.skip_scenario_cutscene();
                    assert!(app.focus.get_untracked().is_some());
                    assert!(app.take_tap_focus(), "Turn 1 in Story Mode should still allow 1 initial tap-to-focus");
                    assert!(!app.take_tap_focus(), "second tap on Turn 1 must not re-focus");

                    // Clicking Recenter in Ch. 1 re-arms once; look_at(Some) consumes it.
                    app.recenter();
                    app.look_at(Some(TileId(2)));
                    assert!(!app.take_tap_focus(), "look_at(Some) must consume tap-to-focus");

                    // Moving a unit in Story Mode must NOT auto-pan the camera to the destination tile.
                    let villager_id = app
                        .game()
                        .unwrap()
                        .units
                        .iter()
                        .find(|u| u.owner == HUMAN_SEAT)
                        .unwrap()
                        .id;
                    let focus_before_move = app.focus.get_untracked();
                    app.send(Action::MoveUnit { unit: villager_id, to: TileId(0) });
                    assert_eq!(
                        app.focus.get_untracked(),
                        focus_before_move,
                        "moving a unit must not pan camera focus to the destination tile"
                    );

                    // Spectator Follow steps during a rival's turn must NOT disarm the
                    // player's turn-start tap-to-focus, and tapping to focus must cancel
                    // any queued turn-transition Recenter so it never snaps back out.
                    app.arm_tap_focus();
                    app.schedule_camera_steps(vec![
                        (0.0, CameraStep::Follow(TileId(0))),
                        (10_000.0, CameraStep::Recenter),
                    ]);
                    app.advance_camera(1.0);
                    assert!(
                        app.take_tap_focus(),
                        "spectator Follow step must not disarm player's turn-start tap-to-focus"
                    );
                    app.focus_from_tap(TileId(1));
                    app.advance_camera(20_000.0);
                    assert_eq!(
                        app.focus.get_untracked(),
                        Some(TileId(1)),
                        "focus_from_tap must cancel queued Recenter so camera stays zoomed on tapped tile"
                    );

                    // Ending turn and starting Round 2 re-arms tap-to-focus for the new turn.
                    app.send(Action::EndTurn);
                    assert!(app.take_tap_focus(), "starting Round 2 must re-arm 1 tap-to-focus");
                    assert!(!app.take_tap_focus(), "second tap in Round 2 must stay put");
                })
        }

        let mut cfg = EngineConfig::new(Root::of::<TapFocusRoot>());
        cfg.viewport = Size { width: Points(820.0), height: Points(820.0) };
        let mut h = Headless::start(cfg).unwrap();
        h.first_render().unwrap();
        h.press("id:run-tap-focus-checks").unwrap();
    }

    #[test]
    fn play_tutorial_completion_routes_unpaid_to_home_paywall_and_paid_to_story_map() {
        use nsh_engine::{EngineConfig, Root};
        use nsh_testing::Headless;

        fn win_episode_1(app: AppState) {
            let (knight_id, final_outpost) = app.local_scenario.with(|slot| {
                let rt = slot.as_mut().unwrap();
                let lm = rt.state.landmarks;
                rt.game.buildings[lm.halvar_watch.index()] = None;
                if let Some(b) = rt.game.buildings[lm.halvar_camp.index()].as_mut() {
                    b.hp = 1;
                }
                let adj_tile = rt.game.board.vertex(lm.halvar_camp).tiles[0];
                let kid = UnitId(99);
                let mut k = kings_cove_engine::Unit::new(
                    kid,
                    HUMAN_SEAT,
                    kings_cove_engine::UnitKind::Knight,
                    adj_tile,
                );
                k.ap = 2;
                k.action_ready = true;
                rt.game.units.push(k);
                (kid, lm.halvar_camp)
            });
            app.send(Action::Attack {
                unit: knight_id,
                target: kings_cove_engine::Target::Building(final_outpost),
            });
        }

        #[component]
        fn PlayTutorialFinishRoot() -> impl IntoElement {
            let app = AppState::new();
            view()
                .size_full()
                .child(
                    view()
                        .size(px(40.0))
                        .test_id("win-unpaid")
                        .on_press(move || {
                            app.auth_token.set(None);
                            app.account.set(None);
                            app.start_tutorial();
                            win_episode_1(app);
                        }),
                )
                .child(
                    view()
                        .size(px(40.0))
                        .test_id("win-paid")
                        .on_press(move || {
                            app.auth_token.set(Some("paid-tok".into()));
                            app.account.set(Some(AccountView {
                                email: "paid@example.com".into(),
                                owns_game: true,
                                is_admin: false,
                                price_display: "$5".into(),
                                checkout_enabled: true,
                                apple_iap_enabled: false,
                                google_iap_enabled: false,
                                iap_product_id: None,
                                sent_gifts: vec![],
                            }));
                            app.start_tutorial();
                            win_episode_1(app);
                        }),
                )
                .child(dynamic(move || {
                    Some(text(format!(
                        "STATE:scen={:?},camp={},sel={:?},modal={:?}",
                        app.active_scenario.get(),
                        app.campaign_open.get(),
                        app.campaign_selected.get(),
                        app.account_modal.get(),
                    )))
                }))
                .child(crate::tutorial::objective_overlay(app))
                .child(crate::tutorial::bark_overlay(app))
        }

        let mut cfg = EngineConfig::new(Root::of::<PlayTutorialFinishRoot>());
        cfg.viewport = Size { width: Points(820.0), height: Points(820.0) };
        let mut h = Headless::start(cfg).unwrap();
        h.first_render().unwrap();

        // 1. Unpaid player finishes Play Tutorial -> no Next Chapter button; Continue opens Home + Paywall.
        h.press("id:win-unpaid").unwrap();
        h.wait_for("Enough—we're pulling out! Take the cove; I still have ships at the strait!").unwrap();
        h.press("id:tutorial-bark-banner").unwrap();
        h.wait_for("King's Cove Secured!").unwrap();
        h.wait_for("Continue →").unwrap();
        let unpaid_nodes = h.screen().layout_nodes();
        assert!(
            !unpaid_nodes.iter().any(|n| n.test_id.as_deref() == Some("story-next-chapter-button")),
            "Play Tutorial must not show Next Chapter button"
        );
        h.press("id:tutorial-finish-button").unwrap();
        h.wait_for("STATE:scen=None,camp=false,sel=Episode2,modal=Paywall").unwrap();

        // 2. Paid player finishes Play Tutorial -> no Next Chapter button; Story Map opens Campaign Chart.
        h.press("id:win-paid").unwrap();
        h.wait_for("Enough—we're pulling out! Take the cove; I still have ships at the strait!").unwrap();
        h.press("id:tutorial-bark-banner").unwrap();
        h.wait_for("King's Cove Secured!").unwrap();
        h.wait_for("Story Map →").unwrap();
        let paid_nodes = h.screen().layout_nodes();
        assert!(
            !paid_nodes.iter().any(|n| n.test_id.as_deref() == Some("story-next-chapter-button")),
            "Play Tutorial must not show Next Chapter button for paid players either"
        );
        h.press("id:tutorial-finish-button").unwrap();
        h.wait_for("STATE:scen=None,camp=true,sel=Episode2,modal=Closed").unwrap();
    }
}
