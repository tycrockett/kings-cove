//! The JSON messages between clients and the authoritative server.
//!
//! | Request | Body | Answer |
//! |---|---|---|
//! | `POST /create` | [`CreateRequest`] | [`Session`] |
//! | `POST /practice` (debug servers only) | [`CreateRequest`] | [`Session`] of a started match against a rival the server plays |
//! | `POST /join` | [`JoinRequest`] | [`Session`] |
//! | `POST /configure` | [`ConfigureRequest`] (the host's, in the lobby) | [`MatchView`] |
//! | `POST /add-bot` | [`AddBotRequest`] (the host's, in the lobby) | [`MatchView`], a bot the server plays seated |
//! | `POST /remove-bot` | [`RemoveBotRequest`] (the host's, in the lobby) | [`MatchView`], bot removed |
//! | `POST /set-bot-style` | [`SetBotStyleRequest`] (the host's, in the lobby) | [`MatchView`], bot difficulty updated |
//! | `POST /set-team` | [`SetTeamRequest`] (in the lobby) | [`MatchView`], seat team number updated |
//! | `POST /set-faction` | [`SetFactionRequest`] (in the lobby) | [`MatchView`], seat faction updated |
//! | `POST /start` | [`SessionRequest`] | [`MatchView`] |
//! | `POST /action` | [`ActionRequest`] | [`MatchView`] |
//! | `POST /activity` | [`ActivityRequest`] (active player's live tap/selection) | [`OkResponse`] |
//! | `POST /react` | [`ReactRequest`] | [`MatchView`] |
//! | `POST /undo` | [`SessionRequest`] | [`MatchView`], the seat's last action taken back (when `can_undo`) |
//! | `POST /handoff` | [`SessionRequest`] | [`Handoff`], a single-use code to move this seat to another device |
//! | `POST /claim` | [`ClaimRequest`] | [`Session`], claiming that seat on the new device |
//! | `POST /end` | [`SessionRequest`] (the host's) | [`MatchView`], now `ended` |
//! | `GET /poll?code=&token=&since=` | | [`MatchView`] once its version passes `since` (long poll) |
//! | `POST /auth/start` | [`AuthStartRequest`] | [`OkResponse`], sends a 6-digit login code |
//! | `POST /auth/verify` | [`AuthVerifyRequest`] | [`AuthSessionView`], issues a session token |
//! | `GET /me` | `Authorization: Bearer` | [`AccountView`] |
//! | `POST /auth/logout` | `Authorization: Bearer` | [`OkResponse`] |
//! | `POST /checkout/self` | `Authorization: Bearer`, [`CheckoutSelfRequest`] | [`CheckoutResponse`] |
//! | `POST /checkout/gift` | `Authorization: Bearer`, [`CheckoutGiftRequest`] | [`CheckoutResponse`] |
//! | `POST /iap/apple/verify` | `Authorization: Bearer`, [`IapVerifyAppleRequest`] | [`IapVerifyResponse`] |
//! | `POST /iap/apple/restore` | `Authorization: Bearer`, [`IapRestoreAppleRequest`] | [`IapVerifyResponse`] |
//! | `POST /iap/google/verify` | `Authorization: Bearer`, [`IapVerifyGoogleRequest`] | [`IapVerifyResponse`] |
//! | `POST /iap/google/restore` | `Authorization: Bearer`, [`IapRestoreGoogleRequest`] | [`IapVerifyResponse`] |
//! | `POST /account/delete` | `Authorization: Bearer`, [`DeleteAccountRequest`] | [`OkResponse`] |
//! | `POST /gifts/update` | `Authorization: Bearer`, [`UpdateGiftRequest`] | [`AccountView`] |
//! | `POST /gifts/resend` | `Authorization: Bearer`, [`ResendGiftRequest`] | [`OkResponse`] |
//! | `POST /admin/grant` | `Authorization: Bearer` (admin) or `X-Admin-Key`, [`AdminGrantRequest`] | [`AccountView`] |
//! | `POST /webhooks/stripe` | `Stripe-Signature` | [`OkResponse`] |
//! | `POST /webhooks/apple` | App Store Server Notifications v2 JWS | [`OkResponse`] |
//!
//! Failures answer a 4xx status with an [`ErrorBody`].

use kings_cove_engine::{
    Action, EdgeId, Faction, Game, PlayerColor, PlayerId, Spell, Target, TeamId, TileId, UnitId, VertexId,
    WinCondition,
    balance::{Amount, MapShape, MapSize, Settings},
    bot::Style,
    tournament::TournamentConfig,
};
use serde::{Deserialize, Serialize};

/// How long `/poll` holds a request open with no change, in seconds.
pub const POLL_SECONDS: u64 = 20;
/// How long a device handoff code stays valid before expiring, in seconds.
pub const HANDOFF_SECONDS: u64 = 5 * 60;
/// How many recent reactions a [`MatchView`] carries.
pub const RECENT_REACTIONS: usize = 8;
/// Default App Store & Google Play non-consumable product identifier for unlocking hosting.
pub const HOST_UNLOCK_PRODUCT_ID: &str = "dev.kingscove.app.host_unlock";

/// A match starts with the default settings; the host picks others in the
/// lobby with `/configure`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CreateRequest {
    pub name: String,
}

/// The host changes the match's settings before starting it; an absent
/// field stays as it is.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConfigureRequest {
    pub code: String,
    pub token: String,
    #[serde(default)]
    pub map_size: Option<MapSize>,
    #[serde(default)]
    pub map_shape: Option<MapShape>,
    #[serde(default)]
    pub shrines: Option<Amount>,
    #[serde(default)]
    pub mines: Option<Amount>,
    #[serde(default)]
    pub mills: Option<Amount>,
    /// Match victory condition (`Conquest` default, `Dominion { lead }`, or `KingOfTheHill`).
    #[serde(default)]
    pub win_condition: Option<WinCondition>,
    /// The server draws every setting when the match starts, to suit its
    /// players, and nobody knows them before.
    #[serde(default)]
    pub random: Option<bool>,
    /// Updated display name for the host seat before the game starts.
    #[serde(default)]
    pub host_name: Option<String>,
}

impl ConfigureRequest {
    /// A request of `code`'s seat `token` that changes nothing yet.
    pub fn new(code: String, token: String) -> Self {
        ConfigureRequest {
            code,
            token,
            map_size: None,
            map_shape: None,
            shrines: None,
            mines: None,
            mills: None,
            win_condition: None,
            random: None,
            host_name: None,
        }
    }
}

/// The host seats a bot of `style` before starting the match.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AddBotRequest {
    pub code: String,
    pub token: String,
    #[serde(default)]
    pub style: Style,
    /// Optional team number for the new bot; defaults to the first unoccupied team.
    #[serde(default)]
    pub team: Option<TeamId>,
    /// Optional faction for the new bot; defaults to `Faction::Human`.
    #[serde(default)]
    pub faction: Option<Faction>,
}

/// The host removes a bot seat from the lobby before starting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoveBotRequest {
    pub code: String,
    pub token: String,
    pub seat: PlayerId,
}

/// The host changes a bot seat's difficulty (`Style`) in the lobby before starting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetBotStyleRequest {
    pub code: String,
    pub token: String,
    pub seat: PlayerId,
    pub style: Style,
}

/// Assign a team number (1–4) to a seat in the lobby before the match starts.
/// Any player may pick their own team; the host may also assign any seat (including bots).
/// Changing a player's team never changes their unique player color.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetTeamRequest {
    pub code: String,
    pub token: String,
    /// Seat to update; defaults to the caller's own seat when `None`.
    #[serde(default)]
    pub seat: Option<PlayerId>,
    pub team: TeamId,
}

/// Assign a playable faction (`Human` or `Undead`) to a seat in the lobby before the match starts.
/// Any player may pick their own faction; the host may also assign any seat (including bots).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SetFactionRequest {
    pub code: String,
    pub token: String,
    /// Seat to update; defaults to the caller's own seat when `None`.
    #[serde(default)]
    pub seat: Option<PlayerId>,
    pub faction: Faction,
}

/// The fixed set of reactions a player may send.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reaction {
    Wave,
    Sad,
    Wow,
    Angry,
    Heart,
    Eyes,
    Shrug,
    Laugh,
    Party,
}

impl Reaction {
    pub const ALL: [Reaction; 9] = [
        Reaction::Wave,
        Reaction::Sad,
        Reaction::Wow,
        Reaction::Angry,
        Reaction::Heart,
        Reaction::Eyes,
        Reaction::Shrug,
        Reaction::Laugh,
        Reaction::Party,
    ];

    pub const fn emoji(self) -> &'static str {
        match self {
            Reaction::Wave => "👋",
            Reaction::Sad => "😢",
            Reaction::Wow => "😮",
            Reaction::Angry => "😡",
            Reaction::Heart => "💖",
            Reaction::Eyes => "👀",
            Reaction::Shrug => "🤷",
            Reaction::Laugh => "😂",
            Reaction::Party => "🥳",
        }
    }
}

/// A seat reacts.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReactRequest {
    pub code: String,
    pub token: String,
    pub reaction: Reaction,
}

/// A reaction a seat sent; `seq` counts the match's reactions from 1.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentReaction {
    pub seq: u64,
    pub seat: PlayerId,
    pub reaction: Reaction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JoinRequest {
    pub code: String,
    pub name: String,
}

/// A seat in a match: what a client keeps to reconnect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub code: String,
    pub token: String,
    pub seat: PlayerId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRequest {
    pub code: String,
    pub token: String,
}

/// A single-use code that moves a seat to another device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    pub code: String,
    /// Seconds until the code expires.
    pub expires_in: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClaimRequest {
    pub code: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActionRequest {
    pub code: String,
    pub token: String,
    pub action: Action,
}

/// What targeting mode or selection the active player currently has open.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityKind {
    #[default]
    Idle,
    Road,
    Outpost,
    Cast { spell: Spell, first: Option<TileId> },
    MageSpell { unit: UnitId, spell: Spell },
    Unit(UnitId),
    ConfirmAttack { unit: UnitId, target: Target },
    ConfirmWardMove { unit: UnitId, tile: TileId },
    InspectTile(TileId),
    InspectVertex(VertexId),
    InspectEdge(EdgeId),
}

/// Live focus and selection broadcast by the active player so other seats with
/// Spectator mode on can follow their taps, highlights, and moves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnActivity {
    pub seat: PlayerId,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub focus: Option<TileId>,
    #[serde(default)]
    pub kind: ActivityKind,
}

/// Active player updates their live tap/selection presence for spectators.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityRequest {
    pub code: String,
    pub token: String,
    #[serde(default)]
    pub focus: Option<TileId>,
    #[serde(default)]
    pub kind: ActivityKind,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
}

/// A match as one seat sees it. The server's random generator never leaves it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchView {
    pub code: String,
    /// Grows with every change.
    pub version: u64,
    pub seat: PlayerId,
    /// Names in seat order; seat 0 hosts and starts the match.
    pub players: Vec<String>,
    /// Team number (1–4) per seat (same order as `players`). Players sharing a team are allies.
    #[serde(default)]
    pub teams: Vec<TeamId>,
    /// Unique visual player color per seat (same order as `players`), independent of `teams`.
    #[serde(default)]
    pub colors: Vec<PlayerColor>,
    /// Playable faction (`Human` or `Undead`) per seat (same order as `players`).
    #[serde(default)]
    pub factions: Vec<Faction>,
    /// `None` while in the lobby.
    pub game: Option<Game>,
    /// The host ended the match; it takes no more actions.
    #[serde(default)]
    pub ended: bool,
    /// Island size/shape and structures, known from the lobby on (drawn at
    /// the start when `random`).
    #[serde(flatten)]
    pub settings: Settings,
    /// The settings are drawn when the match starts; until then the ones
    /// above mean nothing.
    #[serde(default)]
    pub random: bool,
    /// The latest reactions, oldest first, at most [`RECENT_REACTIONS`].
    #[serde(default)]
    pub reactions: Vec<SentReaction>,
    /// Per seat, how the server plays it: a bot's style, `None` for people
    /// (and a practice rival, which only passes).
    #[serde(default)]
    pub bots: Vec<Option<Style>>,
    /// The seat may take back its last action with `POST /undo`.
    #[serde(default)]
    pub can_undo: bool,
    /// Present when this room is a tournament.
    #[serde(default)]
    pub tournament: Option<TournamentView>,
    /// Ephemeral live selection/tap activity of the currently active player.
    #[serde(default)]
    pub activity: Option<TurnActivity>,
}

/// Lifecycle of one bracket pod.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PodStatus {
    Upcoming,
    Playing,
    Finished,
}

/// One player's standing inside a tournament pod.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodPlayerView {
    /// Tournament-wide seat ID.
    pub seat: PlayerId,
    pub name: String,
    #[serde(default)]
    pub bot: Option<Style>,
    /// Remaining corner buildings (Outposts + Towns + Castles).
    #[serde(default, alias = "points")]
    pub buildings: u32,
    #[serde(default)]
    pub eliminated: bool,
    #[serde(default)]
    pub forfeited: bool,
    #[serde(default)]
    pub winner: bool,
}

/// Summary of one map/pod inside a tournament round.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodSummary {
    pub id: u32,
    pub round: usize,
    pub index: usize,
    pub label: String,
    pub status: PodStatus,
    pub players: Vec<PodPlayerView>,
    #[serde(default)]
    pub settings: Option<Settings>,
    #[serde(default)]
    pub winner: Option<PlayerId>,
    #[serde(default)]
    pub active_turn: Option<PlayerId>,
}

/// One round of the tournament bracket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundSummary {
    pub index: usize,
    pub name: String,
    pub pods: Vec<PodSummary>,
}

/// The bracket state of a tournament room, included on every [`MatchView`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TournamentView {
    pub config: TournamentConfig,
    pub started: bool,
    pub current_round: usize,
    pub rounds: Vec<RoundSummary>,
    pub host: PlayerId,
    pub my_seat: PlayerId,
    #[serde(default)]
    pub my_pod: Option<u32>,
    #[serde(default)]
    pub watching_pod: Option<u32>,
    #[serde(default)]
    pub spectating: bool,
    #[serde(default)]
    pub can_start_next_round: bool,
    #[serde(default)]
    pub champion: Option<PlayerId>,
    pub entrants: Vec<String>,
    #[serde(default)]
    pub entrant_bots: Vec<Option<Style>>,
}

/// Request a one-time 6-digit sign-in code sent to `email`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthStartRequest {
    pub email: String,
}

/// Verify a 6-digit sign-in code and open a user session.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthVerifyRequest {
    pub email: String,
    pub code: String,
}

/// Generic success acknowledgment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OkResponse {
    pub ok: bool,
}

/// Lifecycle of a gifted copy of King's Cove.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GiftStatus {
    Pending,
    Claimed,
    Revoked,
}

/// One gift sent by the signed-in account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentGiftView {
    pub id: String,
    pub recipient_email: String,
    #[serde(default)]
    pub message: Option<String>,
    pub status: GiftStatus,
    pub created_at_ms: u64,
    #[serde(default)]
    pub claimed_at_ms: Option<u64>,
}

/// Signed-in account profile, entitlement status, and sent gifts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountView {
    pub email: String,
    pub owns_game: bool,
    #[serde(default)]
    pub is_admin: bool,
    /// Human-readable one-time price label (e.g. `"$5"`).
    pub price_display: String,
    /// True when Stripe Checkout (or debug dev checkout) is enabled for web.
    #[serde(default)]
    pub checkout_enabled: bool,
    /// True when Apple StoreKit 2 IAP verification is enabled on the server.
    #[serde(default)]
    pub apple_iap_enabled: bool,
    /// True when Google Play Billing verification is enabled on the server.
    #[serde(default)]
    pub google_iap_enabled: bool,
    /// Product identifier for the one-time Host Unlock mobile IAP.
    #[serde(default)]
    pub iap_product_id: Option<String>,
    /// Gifts sent by this account, newest first.
    #[serde(default)]
    pub sent_gifts: Vec<SentGiftView>,
}

/// Issued after verifying an email sign-in code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSessionView {
    pub token: String,
    pub account: AccountView,
    /// True when signing in automatically claimed a pending gift for this email.
    #[serde(default)]
    pub gift_claimed: bool,
}

/// Start a one-time checkout to unlock hosting for the signed-in account.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckoutSelfRequest {
    pub return_url: String,
}

/// Start a one-time checkout to gift King's Cove to `recipient_email`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CheckoutGiftRequest {
    pub recipient_email: String,
    #[serde(default)]
    pub message: Option<String>,
    pub return_url: String,
}

/// Result of starting checkout: either an external Stripe Checkout `url`, or an
/// updated `account` when completed inline (local dev checkout).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutResponse {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub account: Option<AccountView>,
}

/// Change the recipient email on an unclaimed (`Pending`) gift.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateGiftRequest {
    pub gift_id: String,
    pub recipient_email: String,
}

/// Resend the gift invitation email for an unclaimed (`Pending`) gift.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResendGiftRequest {
    pub gift_id: String,
}

/// Admin/founder grant of a free copy to `recipient_email`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AdminGrantRequest {
    pub recipient_email: String,
    #[serde(default)]
    pub message: Option<String>,
}

/// Verify a completed Apple StoreKit 2 signed transaction (JWS) and grant hosting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IapVerifyAppleRequest {
    /// StoreKit 2 `VerificationResult<Transaction>.jwsRepresentation`.
    pub signed_transaction: String,
    pub product_id: String,
}

/// Restore one or more Apple StoreKit 2 signed transactions from `Transaction.currentEntitlements`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IapRestoreAppleRequest {
    pub signed_transactions: Vec<String>,
}

/// Verify a completed Google Play Billing purchase token and grant hosting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IapVerifyGoogleRequest {
    pub purchase_token: String,
    pub product_id: String,
    #[serde(default)]
    pub order_id: Option<String>,
}

/// Restore one or more Google Play Billing purchases returned by `queryPurchasesAsync`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IapRestoreGoogleRequest {
    pub purchases: Vec<IapVerifyGoogleRequest>,
}

/// Result of verifying or restoring an Apple or Google in-app purchase.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IapVerifyResponse {
    pub account: AccountView,
    /// True when this call newly unlocked hosting (false if already unlocked).
    #[serde(default)]
    pub newly_granted: bool,
}

/// Permanently delete the signed-in account and revoke all sessions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeleteAccountRequest {
    pub confirm_email: String,
}
