//! SQLite-backed user accounts, passwordless email OTP sessions, host
//! entitlements, purchases, and email gifts.

use std::path::Path;

use kings_cove_protocol::{AccountView, AuthSessionView, GiftStatus, SentGiftView};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// How long a 6-digit login code remains valid (10 minutes).
pub const OTP_TTL_MS: u64 = 10 * 60 * 1000;
/// Maximum wrong guesses allowed for a single login code.
pub const OTP_MAX_ATTEMPTS: i64 = 5;
/// Minimum spacing between login code emails to the same address (30 seconds).
pub const OTP_COOLDOWN_MS: u64 = 30 * 1000;
/// Window for the per-email login code cap (15 minutes).
pub const OTP_WINDOW_MS: u64 = 15 * 60 * 1000;
/// Maximum login codes sent to one address within [`OTP_WINDOW_MS`].
pub const OTP_WINDOW_MAX: i64 = 5;
/// Minimum spacing between resends of the same pending gift email (60 seconds).
pub const GIFT_RESEND_COOLDOWN_MS: u64 = 60 * 1000;
/// Maximum characters in an optional personal gift note.
pub const MAX_GIFT_MESSAGE: usize = 240;

pub type ApiError = (u16, String);

/// Runtime configuration shared with [`AccountStore`].
#[derive(Clone, Debug)]
pub struct AccountsConfig {
    pub admin_emails: Vec<String>,
    pub price_display: String,
    pub checkout_enabled: bool,
    pub apple_iap_enabled: bool,
    pub google_iap_enabled: bool,
    pub iap_product_id: String,
    /// Optional App Review demo credentials `(normalized_email, 6-digit code)`.
    pub review_login: Option<(String, String)>,
}

impl Default for AccountsConfig {
    fn default() -> Self {
        AccountsConfig {
            admin_emails: Vec::new(),
            price_display: "$5".to_owned(),
            checkout_enabled: false,
            apple_iap_enabled: false,
            google_iap_enabled: false,
            iap_product_id: kings_cove_protocol::HOST_UNLOCK_PRODUCT_ID.to_owned(),
            review_login: None,
        }
    }
}

/// Authenticated user summary returned by [`AccountStore::authenticate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub owns_game: bool,
    pub is_admin: bool,
}

/// Information needed to send a gift notification email after persisting a gift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GiftDelivery {
    pub gift_id: String,
    pub recipient_email: String,
    pub sender_label: String,
    pub message: Option<String>,
    pub already_claimed: bool,
}

pub struct AccountStore {
    conn: Connection,
    config: AccountsConfig,
}

impl AccountStore {
    pub fn open(path: impl AsRef<Path>, config: AccountsConfig) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| format!("open sqlite db: {e}"))?;
        Self::init(conn, config)
    }

    pub fn open_in_memory(config: AccountsConfig) -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("open in-memory sqlite db: {e}"))?;
        Self::init(conn, config)
    }

    fn init(conn: Connection, mut config: AccountsConfig) -> Result<Self, String> {
        config.admin_emails =
            config.admin_emails.into_iter().filter_map(|e| normalize_email(&e).ok()).collect();
        config.review_login = config.review_login.and_then(|(email, code)| {
            let norm = normalize_email(&email).ok()?;
            let digits: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
            (digits.len() == 6).then_some((norm, digits))
        });
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;

             CREATE TABLE IF NOT EXISTS users (
                 id TEXT PRIMARY KEY,
                 email TEXT UNIQUE NOT NULL,
                 created_at_ms INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS login_codes (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 email TEXT NOT NULL,
                 code_hash TEXT NOT NULL,
                 expires_at_ms INTEGER NOT NULL,
                 attempts INTEGER NOT NULL DEFAULT 0,
                 consumed_at_ms INTEGER,
                 created_at_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_login_codes_email
                 ON login_codes (email, created_at_ms DESC);

             CREATE TABLE IF NOT EXISTS auth_sessions (
                 token_hash TEXT PRIMARY KEY,
                 user_id TEXT NOT NULL REFERENCES users(id),
                 created_at_ms INTEGER NOT NULL,
                 last_used_at_ms INTEGER NOT NULL,
                 revoked_at_ms INTEGER
             );
             CREATE INDEX IF NOT EXISTS idx_auth_sessions_user
                 ON auth_sessions (user_id);

             CREATE TABLE IF NOT EXISTS entitlements (
                 id TEXT PRIMARY KEY,
                 user_id TEXT UNIQUE NOT NULL REFERENCES users(id),
                 source TEXT NOT NULL,
                 source_ref TEXT,
                 granted_by_user_id TEXT REFERENCES users(id),
                 created_at_ms INTEGER NOT NULL,
                 revoked_at_ms INTEGER
             );

             CREATE TABLE IF NOT EXISTS purchases (
                 id TEXT PRIMARY KEY,
                 buyer_user_id TEXT NOT NULL REFERENCES users(id),
                 provider TEXT NOT NULL,
                 provider_tx_id TEXT UNIQUE NOT NULL,
                 kind TEXT NOT NULL,
                 amount_cents INTEGER,
                 currency TEXT,
                 status TEXT NOT NULL,
                 created_at_ms INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS gifts (
                 id TEXT PRIMARY KEY,
                 purchase_id TEXT REFERENCES purchases(id),
                 sender_user_id TEXT REFERENCES users(id),
                 sender_label TEXT NOT NULL,
                 recipient_email TEXT NOT NULL,
                 message TEXT,
                 status TEXT NOT NULL,
                 claimed_by_user_id TEXT REFERENCES users(id),
                 claimed_at_ms INTEGER,
                 last_sent_at_ms INTEGER NOT NULL,
                 created_at_ms INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_gifts_recipient
                 ON gifts (recipient_email, status);
             CREATE INDEX IF NOT EXISTS idx_gifts_sender
                 ON gifts (sender_user_id, created_at_ms DESC);",
        )
        .map_err(|e| format!("init sqlite schema: {e}"))?;
        Ok(AccountStore { conn, config })
    }

    pub fn config(&self) -> &AccountsConfig {
        &self.config
    }

    pub fn is_admin_email(&self, email: &str) -> bool {
        self.config.admin_emails.iter().any(|a| a == email)
    }

    /// Creates a new 6-digit login code for `raw_email`, returning
    /// `(normalized_email, raw_code)` to deliver via email.
    pub fn start_login(&mut self, raw_email: &str, now_ms: u64) -> Result<(String, String), ApiError> {
        let email = normalize_email(raw_email).map_err(|e| (400, e))?;
        let now = now_ms as i64;
        let last_sent: Option<i64> = self
            .conn
            .query_row(
                "SELECT created_at_ms FROM login_codes WHERE email = ?1 ORDER BY id DESC LIMIT 1",
                params![email],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if let Some(last) = last_sent
            && now.saturating_sub(last) < OTP_COOLDOWN_MS as i64
        {
            return Err((429, "Please wait a moment before requesting another code".to_owned()));
        }
        let window_start = now.saturating_sub(OTP_WINDOW_MS as i64);
        let recent_count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM login_codes WHERE email = ?1 AND created_at_ms >= ?2",
                params![email, window_start],
                |row| row.get(0),
            )
            .map_err(db_err)?;
        if recent_count >= OTP_WINDOW_MAX {
            return Err((429, "Too many sign-in codes requested; try again in a few minutes".to_owned()));
        }

        let code = if let Some((review_email, review_code)) = &self.config.review_login
            && review_email == &email
        {
            review_code.clone()
        } else {
            random_otp()
        };
        let code_hash = sha256_hex(format!("{email}:{code}").as_bytes());
        let expires_at = now.saturating_add(OTP_TTL_MS as i64);
        self.conn
            .execute(
                "INSERT INTO login_codes (email, code_hash, expires_at_ms, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![email, code_hash, expires_at, now],
            )
            .map_err(db_err)?;
        Ok((email, code))
    }

    /// Verifies a 6-digit login code, upserts the user, claims any pending gift
    /// addressed to their email, and issues a new bearer session token.
    pub fn verify_login(
        &mut self,
        raw_email: &str,
        raw_code: &str,
        now_ms: u64,
    ) -> Result<AuthSessionView, ApiError> {
        let email = normalize_email(raw_email).map_err(|e| (400, e))?;
        let code: String = raw_code.chars().filter(|c| c.is_ascii_digit()).collect();
        if code.len() != 6 {
            return Err((400, "Enter the 6-digit code from your email".to_owned()));
        }
        let now = now_ms as i64;

        let is_review_bypass = self
            .config
            .review_login
            .as_ref()
            .is_some_and(|(re, rc)| re == &email && ct_eq(rc, &code));

        let consumed_code_id = if is_review_bypass {
            None
        } else {
            let row: Option<(i64, String, i64, i64)> = self
                .conn
                .query_row(
                    "SELECT id, code_hash, expires_at_ms, attempts
                     FROM login_codes
                     WHERE email = ?1 AND consumed_at_ms IS NULL
                     ORDER BY id DESC LIMIT 1",
                    params![email],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(db_err)?;

            let Some((code_id, stored_hash, expires_at, attempts)) = row else {
                return Err((401, "No active code for that email; request a new one".to_owned()));
            };
            if now > expires_at {
                return Err((401, "That code expired; request a new one".to_owned()));
            }
            if attempts >= OTP_MAX_ATTEMPTS {
                return Err((401, "Too many wrong attempts; request a new code".to_owned()));
            }

            let candidate_hash = sha256_hex(format!("{email}:{code}").as_bytes());
            if !ct_eq(&stored_hash, &candidate_hash) {
                self.conn
                    .execute("UPDATE login_codes SET attempts = attempts + 1 WHERE id = ?1", params![code_id])
                    .map_err(db_err)?;
                return Err((401, "Incorrect code".to_owned()));
            }
            Some(code_id)
        };

        let tx = self.conn.transaction().map_err(db_err)?;
        if let Some(code_id) = consumed_code_id {
            tx.execute("UPDATE login_codes SET consumed_at_ms = ?1 WHERE id = ?2", params![now, code_id])
                .map_err(db_err)?;
        }

        // Upsert user row.
        let user_id = match tx
            .query_row("SELECT id FROM users WHERE email = ?1", params![email], |r| r.get::<_, String>(0))
            .optional()
            .map_err(db_err)?
        {
            Some(id) => id,
            None => {
                let id = format!("usr_{}", random_hex(12));
                tx.execute(
                    "INSERT INTO users (id, email, created_at_ms) VALUES (?1, ?2, ?3)",
                    params![id, email, now],
                )
                .map_err(db_err)?;
                id
            }
        };

        // Auto-claim any pending gifts sent to this email.
        let gift_claimed = claim_pending_gifts_tx(&tx, &user_id, &email, now)?;

        // Issue a fresh bearer session token.
        let token = format!("kc_{}", random_hex(32));
        let token_hash = sha256_hex(token.as_bytes());
        tx.execute(
            "INSERT INTO auth_sessions (token_hash, user_id, created_at_ms, last_used_at_ms)
             VALUES (?1, ?2, ?3, ?3)",
            params![token_hash, user_id, now],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;

        let account = self.account_view(&user_id)?;
        Ok(AuthSessionView { token, account, gift_claimed })
    }

    /// Resolves a bearer token to its signed-in user and refreshes `last_used_at_ms`.
    pub fn authenticate(&mut self, token: &str, now_ms: u64) -> Result<AuthUser, ApiError> {
        let token = token.trim();
        if token.is_empty() {
            return Err((401, "Sign in required".to_owned()));
        }
        let token_hash = sha256_hex(token.as_bytes());
        let found: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT u.id, u.email
                 FROM auth_sessions s
                 JOIN users u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.revoked_at_ms IS NULL",
                params![token_hash],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        let Some((id, email)) = found else {
            return Err((401, "Session expired; please sign in again".to_owned()));
        };
        let _ = self.conn.execute(
            "UPDATE auth_sessions SET last_used_at_ms = ?1 WHERE token_hash = ?2",
            params![now_ms as i64, token_hash],
        );
        let owns_game = self.user_owns_game(&id)?;
        let is_admin = self.is_admin_email(&email);
        Ok(AuthUser { id, email, owns_game, is_admin })
    }

    pub fn logout(&mut self, token: &str, now_ms: u64) -> Result<(), ApiError> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(());
        }
        let token_hash = sha256_hex(token.as_bytes());
        self.conn
            .execute(
                "UPDATE auth_sessions SET revoked_at_ms = ?1 WHERE token_hash = ?2 AND revoked_at_ms IS NULL",
                params![now_ms as i64, token_hash],
            )
            .map_err(db_err)?;
        Ok(())
    }

    pub fn user_owns_game(&self, user_id: &str) -> Result<bool, ApiError> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM entitlements WHERE user_id = ?1 AND revoked_at_ms IS NULL",
                params![user_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        Ok(exists.is_some())
    }

    pub fn account_view(&self, user_id: &str) -> Result<AccountView, ApiError> {
        let email: String = self
            .conn
            .query_row("SELECT email FROM users WHERE id = ?1", params![user_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| (404, "Account not found".to_owned()))?;
        let owns_game = self.user_owns_game(user_id)?;
        let is_admin = self.is_admin_email(&email);

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, recipient_email, message, status, created_at_ms, claimed_at_ms
                 FROM gifts
                 WHERE sender_user_id = ?1
                 ORDER BY created_at_ms DESC",
            )
            .map_err(db_err)?;
        let sent_gifts = stmt
            .query_map(params![user_id], |r| {
                let status_str: String = r.get(3)?;
                let status = match status_str.as_str() {
                    "claimed" => GiftStatus::Claimed,
                    "revoked" => GiftStatus::Revoked,
                    _ => GiftStatus::Pending,
                };
                Ok(SentGiftView {
                    id: r.get(0)?,
                    recipient_email: r.get(1)?,
                    message: r.get(2)?,
                    status,
                    created_at_ms: r.get::<_, i64>(4)?.max(0) as u64,
                    claimed_at_ms: r.get::<_, Option<i64>>(5)?.map(|t| t.max(0) as u64),
                })
            })
            .map_err(db_err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_err)?;

        Ok(AccountView {
            email,
            owns_game,
            is_admin,
            price_display: self.config.price_display.clone(),
            checkout_enabled: self.config.checkout_enabled,
            apple_iap_enabled: self.config.apple_iap_enabled,
            google_iap_enabled: self.config.google_iap_enabled,
            iap_product_id: Some(self.config.iap_product_id.clone()),
            sent_gifts,
        })
    }

    /// Permanently deletes a user's account, sessions, login codes, and
    /// entitlement records after verifying `confirm_email` matches.
    pub fn delete_account(&mut self, user_id: &str, confirm_email: &str) -> Result<(), ApiError> {
        let confirm = normalize_email(confirm_email).map_err(|e| (400, e))?;
        let tx = self.conn.transaction().map_err(db_err)?;
        let email: Option<String> = tx
            .query_row("SELECT email FROM users WHERE id = ?1", params![user_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        let Some(email) = email else {
            return Err((404, "Account not found".to_owned()));
        };
        if email != confirm {
            return Err((400, "Entered email does not match your account".to_owned()));
        }

        tx.execute("DELETE FROM auth_sessions WHERE user_id = ?1", params![user_id]).map_err(db_err)?;
        tx.execute("DELETE FROM login_codes WHERE email = ?1", params![email]).map_err(db_err)?;
        tx.execute("UPDATE entitlements SET granted_by_user_id = NULL WHERE granted_by_user_id = ?1", params![user_id])
            .map_err(db_err)?;
        tx.execute("DELETE FROM entitlements WHERE user_id = ?1", params![user_id]).map_err(db_err)?;
        tx.execute(
            "UPDATE gifts SET sender_user_id = NULL, sender_label = 'Deleted account' WHERE sender_user_id = ?1",
            params![user_id],
        )
        .map_err(db_err)?;
        tx.execute("UPDATE gifts SET claimed_by_user_id = NULL WHERE claimed_by_user_id = ?1", params![user_id])
            .map_err(db_err)?;
        tx.execute(
            "UPDATE gifts SET purchase_id = NULL WHERE purchase_id IN (SELECT id FROM purchases WHERE buyer_user_id = ?1)",
            params![user_id],
        )
        .map_err(db_err)?;
        tx.execute("DELETE FROM purchases WHERE buyer_user_id = ?1", params![user_id]).map_err(db_err)?;
        tx.execute("DELETE FROM users WHERE id = ?1", params![user_id]).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    /// Validates that `raw_email` is a valid address that does not already own
    /// King's Cove or have a pending gift waiting for it.
    pub fn validate_gift_recipient(&self, raw_email: &str) -> Result<String, ApiError> {
        let email = normalize_email(raw_email).map_err(|e| (400, e))?;
        let already_owns: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1
                 FROM users u
                 JOIN entitlements e ON e.user_id = u.id
                 WHERE u.email = ?1 AND e.revoked_at_ms IS NULL",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if already_owns.is_some() {
            return Err((409, format!("{email} already owns King's Cove")));
        }
        let pending: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM gifts WHERE recipient_email = ?1 AND status = 'pending'",
                params![email],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if pending.is_some() {
            return Err((409, format!("{email} already has a gift waiting to be claimed")));
        }
        Ok(email)
    }

    /// Records a completed self-purchase (idempotent on `provider_tx_id`) and
    /// unlocks hosting for `buyer_user_id`. Returns `true` if newly recorded.
    /// Rejects with `409` if `provider_tx_id` is already owned by another account.
    pub fn record_self_purchase(
        &mut self,
        buyer_user_id: &str,
        provider: &str,
        provider_tx_id: &str,
        amount_cents: Option<i64>,
        currency: Option<&str>,
        now_ms: u64,
    ) -> Result<bool, ApiError> {
        let now = now_ms as i64;
        let tx = self.conn.transaction().map_err(db_err)?;
        let existing: Option<(String, String, String)> = tx
            .query_row(
                "SELECT id, buyer_user_id, status FROM purchases WHERE provider_tx_id = ?1",
                params![provider_tx_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(db_err)?;
        if let Some((purchase_id, owner_id, status)) = existing {
            if owner_id != buyer_user_id {
                return Err((409, "This purchase is already linked to another King's Cove account".to_owned()));
            }
            if status == "refunded" {
                return Err((403, "This purchase was refunded".to_owned()));
            }
            grant_entitlement_tx(&tx, buyer_user_id, provider, Some(&purchase_id), None, now)?;
            tx.commit().map_err(db_err)?;
            return Ok(false);
        }

        let purchase_id = format!("pur_{}", random_hex(12));
        tx.execute(
            "INSERT INTO purchases (id, buyer_user_id, provider, provider_tx_id, kind, amount_cents, currency, status, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, 'self', ?5, ?6, 'completed', ?7)",
            params![purchase_id, buyer_user_id, provider, provider_tx_id, amount_cents, currency, now],
        )
        .map_err(db_err)?;

        grant_entitlement_tx(&tx, buyer_user_id, provider, Some(&purchase_id), None, now)?;
        tx.commit().map_err(db_err)?;
        Ok(true)
    }

    /// Records a completed gift purchase (idempotent on `provider_tx_id`),
    /// unlocking immediately if `recipient_email` already has an account or
    /// storing a `pending` gift otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn record_gift_purchase(
        &mut self,
        buyer_user_id: &str,
        provider: &str,
        provider_tx_id: &str,
        raw_recipient_email: &str,
        message: Option<&str>,
        amount_cents: Option<i64>,
        currency: Option<&str>,
        now_ms: u64,
    ) -> Result<Option<GiftDelivery>, ApiError> {
        let recipient_email = normalize_email(raw_recipient_email).map_err(|e| (400, e))?;
        let clean_msg = sanitize_message(message);
        let now = now_ms as i64;

        let tx = self.conn.transaction().map_err(db_err)?;
        let existing: Option<String> = tx
            .query_row("SELECT id FROM purchases WHERE provider_tx_id = ?1", params![provider_tx_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?;
        if existing.is_some() {
            return Ok(None);
        }

        let sender_email: String = tx
            .query_row("SELECT email FROM users WHERE id = ?1", params![buyer_user_id], |r| r.get(0))
            .optional()
            .map_err(db_err)?
            .ok_or_else(|| (404, "Buyer account not found".to_owned()))?;

        let purchase_id = format!("pur_{}", random_hex(12));
        tx.execute(
            "INSERT INTO purchases (id, buyer_user_id, provider, provider_tx_id, kind, amount_cents, currency, status, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, 'gift', ?5, ?6, 'completed', ?7)",
            params![purchase_id, buyer_user_id, provider, provider_tx_id, amount_cents, currency, now],
        )
        .map_err(db_err)?;

        let delivery = create_gift_tx(
            &tx,
            Some(&purchase_id),
            Some(buyer_user_id),
            &sender_email,
            &recipient_email,
            clean_msg.as_deref(),
            "gift",
            now,
        )?;
        tx.commit().map_err(db_err)?;
        Ok(Some(delivery))
    }

    /// Grants a free founder/admin copy to `raw_recipient_email`.
    pub fn admin_grant(
        &mut self,
        grantor_user_id: Option<&str>,
        grantor_label: &str,
        raw_recipient_email: &str,
        message: Option<&str>,
        now_ms: u64,
    ) -> Result<GiftDelivery, ApiError> {
        let recipient_email = self.validate_gift_recipient(raw_recipient_email)?;
        let clean_msg = sanitize_message(message);
        let now = now_ms as i64;
        let tx = self.conn.transaction().map_err(db_err)?;
        let delivery = create_gift_tx(
            &tx,
            None,
            grantor_user_id,
            grantor_label,
            &recipient_email,
            clean_msg.as_deref(),
            "admin",
            now,
        )?;
        tx.commit().map_err(db_err)?;
        Ok(delivery)
    }

    /// Lets a sender fix the recipient email on an unclaimed (`pending`) gift.
    pub fn update_pending_gift(
        &mut self,
        sender_user_id: &str,
        gift_id: &str,
        raw_new_email: &str,
        now_ms: u64,
    ) -> Result<GiftDelivery, ApiError> {
        let new_email = self.validate_gift_recipient(raw_new_email)?;
        let now = now_ms as i64;
        let tx = self.conn.transaction().map_err(db_err)?;

        let row: Option<(Option<String>, String, Option<String>, String, Option<String>)> = tx
            .query_row(
                "SELECT purchase_id, sender_label, message, status, sender_user_id
                 FROM gifts WHERE id = ?1",
                params![gift_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(db_err)?;

        let Some((purchase_id, sender_label, message, status, owner_id)) = row else {
            return Err((404, "Gift not found".to_owned()));
        };
        if owner_id.as_deref() != Some(sender_user_id) {
            return Err((403, "You can only edit gifts you sent".to_owned()));
        }
        if status != "pending" {
            return Err((409, "That gift has already been claimed or revoked".to_owned()));
        }

        let entitlement_source = if purchase_id.is_some() { "gift" } else { "admin" };
        let existing_user: Option<String> = tx
            .query_row("SELECT id FROM users WHERE email = ?1", params![new_email], |r| r.get(0))
            .optional()
            .map_err(db_err)?;

        let already_claimed = if let Some(recipient_id) = existing_user {
            grant_entitlement_tx(
                &tx,
                &recipient_id,
                entitlement_source,
                Some(gift_id),
                Some(sender_user_id),
                now,
            )?;
            tx.execute(
                "UPDATE gifts
                 SET recipient_email = ?1, status = 'claimed', claimed_by_user_id = ?2,
                     claimed_at_ms = ?3, last_sent_at_ms = ?3
                 WHERE id = ?4",
                params![new_email, recipient_id, now, gift_id],
            )
            .map_err(db_err)?;
            true
        } else {
            tx.execute(
                "UPDATE gifts SET recipient_email = ?1, last_sent_at_ms = ?2 WHERE id = ?3",
                params![new_email, now, gift_id],
            )
            .map_err(db_err)?;
            false
        };
        tx.commit().map_err(db_err)?;

        Ok(GiftDelivery {
            gift_id: gift_id.to_owned(),
            recipient_email: new_email,
            sender_label,
            message,
            already_claimed,
        })
    }

    /// Enforces cooldown and returns delivery details to resend a pending gift email.
    pub fn prepare_resend_gift(
        &mut self,
        sender_user_id: &str,
        gift_id: &str,
        now_ms: u64,
    ) -> Result<GiftDelivery, ApiError> {
        let now = now_ms as i64;
        let row: Option<(String, String, Option<String>, String, i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT recipient_email, sender_label, message, status, last_sent_at_ms, sender_user_id
                 FROM gifts WHERE id = ?1",
                params![gift_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()
            .map_err(db_err)?;

        let Some((recipient_email, sender_label, message, status, last_sent, owner_id)) = row else {
            return Err((404, "Gift not found".to_owned()));
        };
        if owner_id.as_deref() != Some(sender_user_id) {
            return Err((403, "You can only resend gifts you sent".to_owned()));
        }
        if status != "pending" {
            return Err((409, "That gift has already been claimed".to_owned()));
        }
        if now.saturating_sub(last_sent) < GIFT_RESEND_COOLDOWN_MS as i64 {
            return Err((429, "Please wait a minute before resending this gift email".to_owned()));
        }
        self.conn
            .execute("UPDATE gifts SET last_sent_at_ms = ?1 WHERE id = ?2", params![now, gift_id])
            .map_err(db_err)?;
        Ok(GiftDelivery {
            gift_id: gift_id.to_owned(),
            recipient_email,
            sender_label,
            message,
            already_claimed: false,
        })
    }

    /// Revokes the entitlement or gift associated with a refunded provider
    /// transaction (Stripe `charge.refunded` webhook).
    pub fn revoke_by_provider_tx(&mut self, provider_tx_id: &str, now_ms: u64) -> Result<bool, ApiError> {
        let now = now_ms as i64;
        let tx = self.conn.transaction().map_err(db_err)?;
        let purchase: Option<(String, String)> = tx
            .query_row(
                "SELECT id, kind FROM purchases WHERE provider_tx_id = ?1",
                params![provider_tx_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(db_err)?;
        let Some((purchase_id, kind)) = purchase else {
            return Ok(false);
        };
        tx.execute("UPDATE purchases SET status = 'refunded' WHERE id = ?1", params![purchase_id])
            .map_err(db_err)?;
        if kind == "self" {
            tx.execute(
                "UPDATE entitlements SET revoked_at_ms = ?1 WHERE source_ref = ?2 AND revoked_at_ms IS NULL",
                params![now, purchase_id],
            )
            .map_err(db_err)?;
        } else if kind == "gift" {
            let gift_id: Option<String> = tx
                .query_row("SELECT id FROM gifts WHERE purchase_id = ?1", params![purchase_id], |r| r.get(0))
                .optional()
                .map_err(db_err)?;
            if let Some(gid) = gift_id {
                tx.execute("UPDATE gifts SET status = 'revoked' WHERE id = ?1", params![gid]).map_err(db_err)?;
                tx.execute(
                    "UPDATE entitlements SET revoked_at_ms = ?1 WHERE source_ref = ?2 AND revoked_at_ms IS NULL",
                    params![now, gid],
                )
                .map_err(db_err)?;
            }
        }
        tx.commit().map_err(db_err)?;
        Ok(true)
    }
}

fn grant_entitlement_tx(
    tx: &rusqlite::Transaction<'_>,
    user_id: &str,
    source: &str,
    source_ref: Option<&str>,
    granted_by_user_id: Option<&str>,
    now: i64,
) -> Result<(), ApiError> {
    let id = format!("ent_{}", random_hex(12));
    tx.execute(
        "INSERT INTO entitlements (id, user_id, source, source_ref, granted_by_user_id, created_at_ms, revoked_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)
         ON CONFLICT(user_id) DO UPDATE SET
             source = CASE WHEN entitlements.revoked_at_ms IS NULL THEN entitlements.source ELSE excluded.source END,
             source_ref = CASE WHEN entitlements.revoked_at_ms IS NULL THEN entitlements.source_ref ELSE excluded.source_ref END,
             granted_by_user_id = CASE WHEN entitlements.revoked_at_ms IS NULL THEN entitlements.granted_by_user_id ELSE excluded.granted_by_user_id END,
             created_at_ms = CASE WHEN entitlements.revoked_at_ms IS NULL THEN entitlements.created_at_ms ELSE excluded.created_at_ms END,
             revoked_at_ms = NULL",
        params![id, user_id, source, source_ref, granted_by_user_id, now],
    )
    .map_err(db_err)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn create_gift_tx(
    tx: &rusqlite::Transaction<'_>,
    purchase_id: Option<&str>,
    sender_user_id: Option<&str>,
    sender_label: &str,
    recipient_email: &str,
    message: Option<&str>,
    entitlement_source: &str,
    now: i64,
) -> Result<GiftDelivery, ApiError> {
    let gift_id = format!("gft_{}", random_hex(12));
    let existing_user: Option<String> = tx
        .query_row("SELECT id FROM users WHERE email = ?1", params![recipient_email], |r| r.get(0))
        .optional()
        .map_err(db_err)?;

    let already_claimed = if let Some(recipient_id) = existing_user {
        let owns: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM entitlements WHERE user_id = ?1 AND revoked_at_ms IS NULL",
                params![recipient_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?;
        if owns.is_none() {
            grant_entitlement_tx(tx, &recipient_id, entitlement_source, Some(&gift_id), sender_user_id, now)?;
            tx.execute(
                "INSERT INTO gifts (id, purchase_id, sender_user_id, sender_label, recipient_email, message, status, claimed_by_user_id, claimed_at_ms, last_sent_at_ms, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'claimed', ?7, ?8, ?8, ?8)",
                params![gift_id, purchase_id, sender_user_id, sender_label, recipient_email, message, recipient_id, now],
            )
            .map_err(db_err)?;
            true
        } else {
            // Recipient acquired ownership between checkout start and webhook completion:
            // keep the gift pending so the sender can redirect it to another friend.
            tx.execute(
                "INSERT INTO gifts (id, purchase_id, sender_user_id, sender_label, recipient_email, message, status, last_sent_at_ms, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?7)",
                params![gift_id, purchase_id, sender_user_id, sender_label, recipient_email, message, now],
            )
            .map_err(db_err)?;
            false
        }
    } else {
        tx.execute(
            "INSERT INTO gifts (id, purchase_id, sender_user_id, sender_label, recipient_email, message, status, last_sent_at_ms, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7, ?7)",
            params![gift_id, purchase_id, sender_user_id, sender_label, recipient_email, message, now],
        )
        .map_err(db_err)?;
        false
    };

    Ok(GiftDelivery {
        gift_id,
        recipient_email: recipient_email.to_owned(),
        sender_label: sender_label.to_owned(),
        message: message.map(str::to_owned),
        already_claimed,
    })
}

fn claim_pending_gifts_tx(
    tx: &rusqlite::Transaction<'_>,
    user_id: &str,
    email: &str,
    now: i64,
) -> Result<bool, ApiError> {
    let already_owns: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM entitlements WHERE user_id = ?1 AND revoked_at_ms IS NULL",
            params![user_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(db_err)?;
    if already_owns.is_some() {
        return Ok(false);
    }

    let pending: Option<(String, Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT id, purchase_id, sender_user_id
             FROM gifts
             WHERE recipient_email = ?1 AND status = 'pending'
             ORDER BY created_at_ms ASC LIMIT 1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(db_err)?;

    let Some((gift_id, purchase_id, sender_user_id)) = pending else {
        return Ok(false);
    };
    let source = if purchase_id.is_some() { "gift" } else { "admin" };
    grant_entitlement_tx(tx, user_id, source, Some(&gift_id), sender_user_id.as_deref(), now)?;
    tx.execute(
        "UPDATE gifts SET status = 'claimed', claimed_by_user_id = ?1, claimed_at_ms = ?2 WHERE id = ?3",
        params![user_id, now, gift_id],
    )
    .map_err(db_err)?;
    Ok(true)
}

pub fn normalize_email(raw: &str) -> Result<String, String> {
    let email = raw.trim().to_ascii_lowercase();
    if email.is_empty() || email.len() > 254 {
        return Err("Enter a valid email address".to_owned());
    }
    if email.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Enter a valid email address".to_owned());
    }
    let Some((local, domain)) = email.split_once('@') else {
        return Err("Enter a valid email address".to_owned());
    };
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || domain.starts_with('.')
        || domain.ends_with('.')
        || domain.contains("..")
    {
        return Err("Enter a valid email address".to_owned());
    }
    Ok(email)
}

pub fn sanitize_message(raw: Option<&str>) -> Option<String> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    Some(text.chars().take(MAX_GIFT_MESSAGE).collect())
}

pub fn random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    getrandom::fill(&mut buf).expect("os entropy");
    to_hex(&buf)
}

fn random_otp() -> String {
    // Rejection-sample from u32 so all 1,000,000 codes are uniformly distributed.
    let limit = (u32::MAX / 1_000_000) * 1_000_000;
    loop {
        let mut buf = [0u8; 4];
        getrandom::fill(&mut buf).expect("os entropy");
        let n = u32::from_le_bytes(buf);
        if n < limit {
            return format!("{:06}", n % 1_000_000);
        }
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    to_hex(&digest)
}

pub fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn ct_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

fn db_err(e: rusqlite::Error) -> ApiError {
    (500, format!("Database error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> AccountStore {
        AccountStore::open_in_memory(AccountsConfig {
            admin_emails: vec!["founder@kingscove.app".to_owned()],
            price_display: "$5".to_owned(),
            checkout_enabled: true,
            apple_iap_enabled: true,
            google_iap_enabled: true,
            iap_product_id: kings_cove_protocol::HOST_UNLOCK_PRODUCT_ID.to_owned(),
            review_login: Some(("reviewer@apple.com".to_owned(), "424242".to_owned())),
        })
        .expect("in-memory store")
    }

    #[test]
    fn otp_login_attempt_limit_expiry_and_logout() {
        let mut store = test_store();
        let (email, code) = store.start_login("  Alice@Example.COM ", 1_000).expect("start");
        assert_eq!(email, "alice@example.com");
        assert_eq!(code.len(), 6);

        // Cooldown prevents immediate resend.
        assert_eq!(store.start_login(&email, 2_000).unwrap_err().0, 429);

        // Wrong code increments attempts.
        let wrong = if code == "000000" { "111111" } else { "000000" };
        assert_eq!(store.verify_login(&email, wrong, 2_000).unwrap_err().0, 401);

        // Expired code fails.
        assert_eq!(store.verify_login(&email, &code, 1_000 + OTP_TTL_MS + 1).unwrap_err().0, 401);

        // Valid verification issues session.
        let session = store.verify_login(&email, &code, 5_000).expect("verify");
        assert_eq!(session.account.email, "alice@example.com");
        assert!(!session.account.owns_game);
        assert!(!session.gift_claimed);

        // Reusing consumed code fails.
        assert_eq!(store.verify_login(&email, &code, 6_000).unwrap_err().0, 401);

        // Session authenticates, then fails after logout.
        let user = store.authenticate(&session.token, 7_000).expect("auth");
        assert_eq!(user.email, "alice@example.com");
        store.logout(&session.token, 8_000).expect("logout");
        assert_eq!(store.authenticate(&session.token, 9_000).unwrap_err().0, 401);
    }

    #[test]
    fn self_purchase_is_idempotent_and_refund_revokes() {
        let mut store = test_store();
        let (_, code) = store.start_login("bob@example.com", 1_000).unwrap();
        let session = store.verify_login("bob@example.com", &code, 2_000).unwrap();
        let user = store.authenticate(&session.token, 3_000).unwrap();
        assert!(!user.owns_game);

        assert!(store.record_self_purchase(&user.id, "stripe", "pi_123", Some(500), Some("usd"), 4_000).unwrap());
        // Replay is a no-op.
        assert!(!store.record_self_purchase(&user.id, "stripe", "pi_123", Some(500), Some("usd"), 5_000).unwrap());

        let authed = store.authenticate(&session.token, 6_000).unwrap();
        assert!(authed.owns_game);

        // Refund revokes ownership.
        assert!(store.revoke_by_provider_tx("pi_123", 7_000).unwrap());
        let authed = store.authenticate(&session.token, 8_000).unwrap();
        assert!(!authed.owns_game);
    }

    #[test]
    fn gift_before_signup_auto_claims_and_edit_recipient_works() {
        let mut store = test_store();
        let (_, code) = store.start_login("sender@example.com", 1_000).unwrap();
        let sender_sess = store.verify_login("sender@example.com", &code, 2_000).unwrap();
        let sender = store.authenticate(&sender_sess.token, 3_000).unwrap();

        let delivery = store
            .record_gift_purchase(
                &sender.id,
                "stripe",
                "pi_gift_1",
                "typo@example.com",
                Some("Let's play!"),
                Some(500),
                Some("usd"),
                4_000,
            )
            .unwrap()
            .expect("new gift");
        assert!(!delivery.already_claimed);

        // Duplicate gift to same email is blocked.
        assert_eq!(store.validate_gift_recipient("typo@example.com").unwrap_err().0, 409);

        // Sender fixes the typo before claim.
        let updated = store.update_pending_gift(&sender.id, &delivery.gift_id, "friend@example.com", 5_000).unwrap();
        assert_eq!(updated.recipient_email, "friend@example.com");
        assert!(!updated.already_claimed);

        // Friend signs in for the first time → auto-claims gift!
        let (_, fcode) = store.start_login("friend@example.com", 6_000).unwrap();
        let friend_sess = store.verify_login("friend@example.com", &fcode, 7_000).unwrap();
        assert!(friend_sess.gift_claimed);
        assert!(friend_sess.account.owns_game);

        // Sender can no longer edit a claimed gift.
        assert_eq!(
            store.update_pending_gift(&sender.id, &delivery.gift_id, "other@example.com", 8_000).unwrap_err().0,
            409
        );
        // Sender's sent gifts show Claimed.
        let sender_view = store.account_view(&sender.id).unwrap();
        assert_eq!(sender_view.sent_gifts.len(), 1);
        assert_eq!(sender_view.sent_gifts[0].status, GiftStatus::Claimed);
    }

    #[test]
    fn admin_grant_to_existing_user_unlocks_immediately() {
        let mut store = test_store();
        let (_, c1) = store.start_login("founder@kingscove.app", 1_000).unwrap();
        let admin_sess = store.verify_login("founder@kingscove.app", &c1, 2_000).unwrap();
        assert!(admin_sess.account.is_admin);
        let admin = store.authenticate(&admin_sess.token, 3_000).unwrap();

        let (_, c2) = store.start_login("pal@example.com", 4_000).unwrap();
        let pal_sess = store.verify_login("pal@example.com", &c2, 5_000).unwrap();
        assert!(!pal_sess.account.owns_game);

        let delivery =
            store.admin_grant(Some(&admin.id), &admin.email, "pal@example.com", Some("Enjoy!"), 6_000).unwrap();
        assert!(delivery.already_claimed);

        let pal = store.authenticate(&pal_sess.token, 7_000).unwrap();
        assert!(pal.owns_game);
    }

    #[test]
    fn iap_tx_blocks_cross_account_reuse_and_delete_account_cleans_up_safely() {
        let mut store = test_store();
        let (_, c1) = store.start_login("owner@example.com", 1_000).unwrap();
        let owner_sess = store.verify_login("owner@example.com", &c1, 2_000).unwrap();
        let owner = store.authenticate(&owner_sess.token, 3_000).unwrap();

        let (_, c2) = store.start_login("other@example.com", 4_000).unwrap();
        let other_sess = store.verify_login("other@example.com", &c2, 5_000).unwrap();
        let other = store.authenticate(&other_sess.token, 6_000).unwrap();

        // Owner unlocks via Apple IAP; replay on same account is idempotent; reuse on another account fails 409.
        assert!(store.record_self_purchase(&owner.id, "apple", "apple:tx1", Some(499), Some("usd"), 7_000).unwrap());
        assert!(!store.record_self_purchase(&owner.id, "apple", "apple:tx1", Some(499), Some("usd"), 8_000).unwrap());
        assert_eq!(
            store.record_self_purchase(&other.id, "apple", "apple:tx1", Some(499), Some("usd"), 9_000).unwrap_err().0,
            409
        );

        // Wrong confirmation email rejects account deletion.
        assert_eq!(store.delete_account(&owner.id, "wrong@example.com").unwrap_err().0, 400);

        // Matching email deletes user, sessions, purchases, and entitlements cleanly.
        store.delete_account(&owner.id, "OWNER@example.com").unwrap();
        assert_eq!(store.authenticate(&owner_sess.token, 10_000).unwrap_err().0, 401);

        // Review demo credentials sign in cleanly without email delivery.
        let rev = store.verify_login("reviewer@apple.com", "424242", 11_000).unwrap();
        assert_eq!(rev.account.email, "reviewer@apple.com");
    }
}
