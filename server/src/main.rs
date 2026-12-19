//! The authoritative King's Cove server: HTTP + JSON, long-polled.
//!
//! `KC_ADDR` (default `0.0.0.0:8787`) is where it listens; `KC_DATA`
//! (default `kings-cove-data.json`) is where matches are saved asynchronously
//! after changes, and `KC_DB` (default `kings-cove.db`) stores user accounts,
//! sessions, entitlements, purchases, and gifts. Once a second it withdraws
//! bot trade offers nobody answered in time and prunes stale ended matches.

use std::{
    collections::{HashMap, hash_map::RandomState},
    hash::{BuildHasher, Hasher},
    io::Read,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use kings_cove_protocol::{
    ActionRequest, ActivityRequest, AddBotRequest, AdminGrantRequest, AuthStartRequest, AuthVerifyRequest,
    CheckoutGiftRequest, CheckoutResponse, CheckoutSelfRequest, ClaimRequest, ConfigureRequest, CreateRequest,
    DeleteAccountRequest, ErrorBody, HOST_UNLOCK_PRODUCT_ID, IapRestoreAppleRequest, IapRestoreGoogleRequest,
    IapVerifyAppleRequest, IapVerifyGoogleRequest, IapVerifyResponse, JoinRequest, OkResponse, POLL_SECONDS,
    ReactRequest, RemoveBotRequest, ResendGiftRequest, SessionRequest, SetBotStyleRequest, SetFactionRequest,
    SetTeamRequest,
    UpdateGiftRequest,
};
use kings_cove_server::{
    Store,
    accounts::{AccountStore, AccountsConfig, AuthUser, ct_eq, random_hex, sanitize_message},
    email::EmailConfig,
    iap::{AppleIapConfig, AppleWebhookEvent, GooglePlayConfig, VerifiedPurchase},
    stripe::{StripeConfig, StripeEvent, parse_webhook_event, safe_return_url, verify_webhook_signature},
};
use serde::{Serialize, de::DeserializeOwned};
use tiny_http::{Header, Method, Request, Response, Server};

/// Cap on concurrent HTTP worker threads (including active long-polls).
const MAX_CONCURRENT_REQUESTS: usize = 256;
/// Max HTTP request body size (256 KB — roomy enough for Stripe webhook JSON).
const MAX_BODY_BYTES: u64 = 256 * 1024;

/// Per-room wakeup channel: carries the room's latest version so `/poll`
/// threads only wake for their own match.
type RoomSignal = Arc<(Mutex<u64>, Condvar)>;

struct Shared {
    store: Mutex<Store>,
    accounts: Mutex<AccountStore>,
    email: EmailConfig,
    stripe: Option<StripeConfig>,
    apple_iap: Option<AppleIapConfig>,
    google_play: Option<GooglePlayConfig>,
    admin_key: Option<String>,
    dev_checkout: bool,
    dev_iap: bool,
    rooms: Mutex<HashMap<String, RoomSignal>>,
    dirty: Mutex<bool>,
    save_wake: Condvar,
    data_path: String,
    active_requests: AtomicUsize,
}

impl Shared {
    fn room(&self, code: &str) -> RoomSignal {
        let mut rooms = self.rooms.lock().expect("rooms lock");
        rooms.entry(code.to_owned()).or_insert_with(|| Arc::new((Mutex::new(0), Condvar::new()))).clone()
    }

    fn notify_room(&self, code: &str, version: u64) {
        let room = { self.rooms.lock().expect("rooms lock").get(code).cloned() };
        if let Some(room) = room {
            let mut ver = room.0.lock().expect("room version lock");
            if version > *ver {
                *ver = version;
            }
            drop(ver);
            room.1.notify_all();
        }
    }

    fn remove_rooms(&self, codes: &[String]) {
        if codes.is_empty() {
            return;
        }
        let mut rooms = self.rooms.lock().expect("rooms lock");
        for code in codes {
            rooms.remove(code);
        }
    }

    fn mark_dirty(&self) {
        let mut dirty = self.dirty.lock().expect("dirty lock");
        if !*dirty {
            *dirty = true;
            self.save_wake.notify_one();
        }
    }
}

struct RequestGuard(Arc<Shared>);

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.0.active_requests.fetch_sub(1, Ordering::Relaxed);
    }
}

fn main() {
    load_dotenv(".env");

    let addr = std::env::var("KC_ADDR").unwrap_or_else(|_| "0.0.0.0:8787".to_owned());
    let data_path = std::env::var("KC_DATA").unwrap_or_else(|_| "kings-cove-data.json".to_owned());
    let db_path = std::env::var("KC_DB").unwrap_or_else(|_| "kings-cove.db".to_owned());

    let email = EmailConfig::from_env();
    let stripe = StripeConfig::from_env();
    let apple_iap = AppleIapConfig::from_env();
    let google_play = GooglePlayConfig::from_env();
    let dev_checkout = cfg!(debug_assertions) && stripe.is_none() && env_truthy("KC_DEV_CHECKOUT");
    let dev_iap = cfg!(debug_assertions) && env_truthy("KC_DEV_IAP");
    let admin_key = std::env::var("KC_ADMIN_KEY").ok().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    let admin_emails: Vec<String> = std::env::var("KC_ADMIN_EMAILS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    let price_display = std::env::var("KC_PRICE_DISPLAY")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "$5".to_owned());
    let iap_product_id = std::env::var("KC_IAP_PRODUCT_ID")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| HOST_UNLOCK_PRODUCT_ID.to_owned());
    let review_login = std::env::var("KC_REVIEW_EMAIL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .zip(
            std::env::var("KC_REVIEW_CODE")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty()),
        );

    let accounts_config = AccountsConfig {
        admin_emails,
        price_display,
        checkout_enabled: stripe.is_some() || dev_checkout,
        apple_iap_enabled: apple_iap.is_some() || dev_iap,
        google_iap_enabled: google_play.is_some() || dev_iap,
        iap_product_id,
        review_login,
    };
    let accounts = AccountStore::open(&db_path, accounts_config).unwrap_or_else(|e| panic!("{db_path}: {e}"));

    let mut store = match std::fs::read_to_string(&data_path) {
        Ok(text) => match serde_json::from_str::<Store>(&text) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("Warning: {data_path} incompatible with current schema ({e}); starting fresh store");
                Store::new(random_seed())
            }
        },
        Err(_) => Store::new(random_seed()),
    };
    store.sanitize_loaded();

    let resend_status = if email.api_key.is_some() { "resend" } else { "console-dev" };
    let checkout_status = if stripe.is_some() {
        "stripe"
    } else if dev_checkout {
        "dev-inline"
    } else {
        "disabled"
    };
    let apple_status = if apple_iap.is_some() { "storekit2" } else if dev_iap { "dev" } else { "disabled" };
    let google_status = if google_play.is_some() { "play-billing" } else if dev_iap { "dev" } else { "disabled" };
    println!(
        "King's Cove config: db={db_path} email={resend_status} checkout={checkout_status} apple_iap={apple_status} google_iap={google_status} admins={}",
        accounts.config().admin_emails.len()
    );

    let shared = Arc::new(Shared {
        store: Mutex::new(store),
        accounts: Mutex::new(accounts),
        email,
        stripe,
        apple_iap,
        google_play,
        admin_key,
        dev_checkout,
        dev_iap,
        rooms: Mutex::new(HashMap::new()),
        dirty: Mutex::new(false),
        save_wake: Condvar::new(),
        data_path,
        active_requests: AtomicUsize::new(0),
    });

    // Background persistence thread: coalesces rapid mutations and keeps
    // disk I/O off the store mutex and HTTP request latency path.
    let saver = shared.clone();
    std::thread::spawn(move || {
        loop {
            let mut dirty = saver.dirty.lock().expect("dirty lock");
            while !*dirty {
                dirty = saver.save_wake.wait(dirty).expect("dirty lock");
            }
            *dirty = false;
            drop(dirty);
            let serialized = {
                let store = saver.store.lock().expect("store lock");
                serde_json::to_string(&*store)
            };
            match serialized {
                Ok(saved) => {
                    let tmp = format!("{}.tmp", saver.data_path);
                    if let Err(e) = std::fs::write(&tmp, saved).and_then(|()| std::fs::rename(&tmp, &saver.data_path)) {
                        eprintln!("save {}: {e}", saver.data_path);
                    }
                }
                Err(e) => eprintln!("serialize store: {e}"),
            }
        }
    });

    // Background ticker: expires unanswered bot offers and prunes stale
    // ended/finished matches.
    let ticker = shared.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = now_ms();
            let (changed, pruned) = {
                let mut store = ticker.store.lock().expect("store lock");
                let changed = store.expire_bot_offers(now);
                let pruned = store.prune_stale(now);
                (changed, pruned)
            };
            if !changed.is_empty() || !pruned.is_empty() {
                ticker.mark_dirty();
            }
            for (code, version) in changed {
                ticker.notify_room(&code, version);
            }
            ticker.remove_rooms(&pruned);
        }
    });

    let server = Server::http(&addr).unwrap_or_else(|e| panic!("listen on {addr}: {e}"));
    println!("King's Cove server listening on http://{addr}");
    for request in server.incoming_requests() {
        let prev = shared.active_requests.fetch_add(1, Ordering::Relaxed);
        if prev >= MAX_CONCURRENT_REQUESTS {
            shared.active_requests.fetch_sub(1, Ordering::Relaxed);
            let json = Header::from_bytes("Content-Type", "application/json").expect("static header");
            let body = serde_json::to_string(&ErrorBody { error: "Server busy".to_owned() }).expect("json");
            let _ = request.respond(with_cors(Response::from_string(body).with_status_code(503).with_header(json)));
            continue;
        }
        let guard = RequestGuard(shared.clone());
        std::thread::spawn(move || {
            handle(&guard.0, request);
            drop(guard);
        });
    }
}

/// Loads `KEY=VALUE` lines from a local `.env` file without overwriting
/// variables already set in the environment.
fn load_dotenv(path: &str) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return;
    };
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let val = val.trim();
        let unquoted = if (val.starts_with('"') && val.ends_with('"') && val.len() >= 2)
            || (val.starts_with('\'') && val.ends_with('\'') && val.len() >= 2)
        {
            &val[1..val.len() - 1]
        } else {
            val
        };
        // SAFETY: called once at the start of `main` before spawning any threads.
        unsafe { std::env::set_var(key, unquoted) };
    }
}

fn env_truthy(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Server entropy: never from a client.
fn random_seed() -> u64 {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    h.finish()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn handle(shared: &Shared, mut request: Request) {
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .map(|h| (h.field.as_str().to_string(), h.value.as_str().to_owned()))
        .collect();
    let mut raw_body = Vec::new();
    let _ = request.as_reader().take(MAX_BODY_BYTES).read_to_end(&mut raw_body);

    // Browsers ask before cross-origin JSON posts: the web client is served
    // from another origin (GitHub Pages / kingscove.app).
    if *request.method() == Method::Options {
        let _ = request.respond(with_cors(Response::from_string("").with_status_code(204)));
        return;
    }

    let result = dispatch(shared, request.method(), path, query, &headers, &raw_body, now_ms());
    let json = Header::from_bytes("Content-Type", "application/json").expect("static header");
    let response = match result {
        Ok(text) => Response::from_string(text).with_header(json),
        Err((status, error)) => Response::from_string(serde_json::to_string(&ErrorBody { error }).expect("json"))
            .with_status_code(status)
            .with_header(json),
    };
    let _ = request.respond(with_cors(response));
}

fn dispatch(
    shared: &Shared,
    method: &Method,
    path: &str,
    query: &str,
    headers: &[(String, String)],
    raw_body: &[u8],
    now: u64,
) -> Answer {
    // Stripe webhook needs the exact raw bytes for HMAC signature verification.
    if *method == Method::Post && path == "/webhooks/stripe" {
        return handle_stripe_webhook(shared, headers, raw_body, now);
    }
    if *method == Method::Post && path == "/webhooks/apple" {
        return handle_apple_webhook(shared, raw_body, now);
    }

    let body = std::str::from_utf8(raw_body).map_err(|_| (400, "Invalid UTF-8 body".to_owned()))?;
    match (method, path) {
        // --- Auth, account, checkout & gifting ---
        (Method::Post, "/auth/start") => with_body(body, |r: AuthStartRequest| {
            let (email, code) = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                accounts.start_login(&r.email, now)?
            };
            shared.email.send_login_code(&email, &code).map_err(|e| (502, e))?;
            ok_json(&OkResponse { ok: true })
        }),
        (Method::Post, "/auth/verify") => with_body(body, |r: AuthVerifyRequest| {
            let session = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                accounts.verify_login(&r.email, &r.code, now)?
            };
            ok_json(&session)
        }),
        (Method::Get, "/me") => {
            let user = require_user(shared, headers, now)?;
            let view = {
                let accounts = shared.accounts.lock().expect("accounts lock");
                accounts.account_view(&user.id)?
            };
            ok_json(&view)
        }
        (Method::Post, "/auth/logout") => {
            if let Some(token) = bearer_token(headers) {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                let _ = accounts.logout(token, now);
            }
            ok_json(&OkResponse { ok: true })
        }
        (Method::Post, "/account/delete") => with_body(body, |r: DeleteAccountRequest| {
            let user = require_user(shared, headers, now)?;
            let mut accounts = shared.accounts.lock().expect("accounts lock");
            accounts.delete_account(&user.id, &r.confirm_email)?;
            ok_json(&OkResponse { ok: true })
        }),
        (Method::Post, "/iap/apple/verify") => with_body(body, |r: IapVerifyAppleRequest| {
            let user = require_user(shared, headers, now)?;
            let verified = verify_apple_purchase(shared, &r.signed_transaction, &r.product_id)?;
            record_iap_grant(shared, &user.id, verified, now)
        }),
        (Method::Post, "/iap/apple/restore") => with_body(body, |r: IapRestoreAppleRequest| {
            let user = require_user(shared, headers, now)?;
            if r.signed_transactions.is_empty() {
                return Err((404, "No Apple purchases found to restore".to_owned()));
            }
            let mut last_err: Option<(u16, String)> = None;
            let mut any_verified = false;
            let mut newly_granted = false;
            for jws in &r.signed_transactions {
                match verify_apple_purchase(shared, jws, &expected_iap_product(shared)) {
                    Ok(verified) => {
                        let mut accounts = shared.accounts.lock().expect("accounts lock");
                        match accounts.record_self_purchase(
                            &user.id,
                            verified.provider,
                            &verified.provider_tx_id,
                            verified.amount_cents,
                            verified.currency.as_deref(),
                            now,
                        ) {
                            Ok(added) => {
                                any_verified = true;
                                newly_granted |= added;
                            }
                            Err(e) => last_err = Some(e),
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !any_verified {
                return Err(last_err.unwrap_or_else(|| (404, "No valid Apple purchases found to restore".to_owned())));
            }
            let account = shared.accounts.lock().expect("accounts lock").account_view(&user.id)?;
            ok_json(&IapVerifyResponse { account, newly_granted })
        }),
        (Method::Post, "/iap/google/verify") => with_body(body, |r: IapVerifyGoogleRequest| {
            let user = require_user(shared, headers, now)?;
            let verified = verify_google_purchase(shared, &r.purchase_token, &r.product_id)?;
            record_iap_grant(shared, &user.id, verified, now)
        }),
        (Method::Post, "/iap/google/restore") => with_body(body, |r: IapRestoreGoogleRequest| {
            let user = require_user(shared, headers, now)?;
            if r.purchases.is_empty() {
                return Err((404, "No Google Play purchases found to restore".to_owned()));
            }
            let mut last_err: Option<(u16, String)> = None;
            let mut any_verified = false;
            let mut newly_granted = false;
            for item in &r.purchases {
                match verify_google_purchase(shared, &item.purchase_token, &item.product_id) {
                    Ok(verified) => {
                        let mut accounts = shared.accounts.lock().expect("accounts lock");
                        match accounts.record_self_purchase(
                            &user.id,
                            verified.provider,
                            &verified.provider_tx_id,
                            verified.amount_cents,
                            verified.currency.as_deref(),
                            now,
                        ) {
                            Ok(added) => {
                                any_verified = true;
                                newly_granted |= added;
                            }
                            Err(e) => last_err = Some(e),
                        }
                    }
                    Err(e) => last_err = Some(e),
                }
            }
            if !any_verified {
                return Err(last_err
                    .unwrap_or_else(|| (404, "No valid Google Play purchases found to restore".to_owned())));
            }
            let account = shared.accounts.lock().expect("accounts lock").account_view(&user.id)?;
            ok_json(&IapVerifyResponse { account, newly_granted })
        }),
        (Method::Post, "/checkout/self") => with_body(body, |r: CheckoutSelfRequest| {
            let user = require_user(shared, headers, now)?;
            if user.owns_game {
                return Err((409, "Your account already owns King's Cove".to_owned()));
            }
            if let Some(stripe) = shared.stripe.as_ref() {
                let ret = safe_return_url(&r.return_url, &shared.email.web_url);
                let url = stripe.create_self_checkout(&user.id, &user.email, &ret).map_err(|e| (502, e))?;
                return ok_json(&CheckoutResponse { url: Some(url), account: None });
            }
            if shared.dev_checkout {
                let tx_id = format!("dev_self_{}", random_hex(8));
                let account = {
                    let mut accounts = shared.accounts.lock().expect("accounts lock");
                    accounts.record_self_purchase(&user.id, "dev", &tx_id, Some(500), Some("usd"), now)?;
                    accounts.account_view(&user.id)?
                };
                return ok_json(&CheckoutResponse { url: None, account: Some(account) });
            }
            Err((503, "Online checkout is not enabled yet".to_owned()))
        }),
        (Method::Post, "/checkout/gift") => with_body(body, |r: CheckoutGiftRequest| {
            let user = require_user(shared, headers, now)?;
            let recipient = {
                let accounts = shared.accounts.lock().expect("accounts lock");
                accounts.validate_gift_recipient(&r.recipient_email)?
            };
            let clean_msg = sanitize_message(r.message.as_deref());
            if let Some(stripe) = shared.stripe.as_ref() {
                let ret = safe_return_url(&r.return_url, &shared.email.web_url);
                let url = stripe
                    .create_gift_checkout(&user.id, &user.email, &recipient, clean_msg.as_deref(), &ret)
                    .map_err(|e| (502, e))?;
                return ok_json(&CheckoutResponse { url: Some(url), account: None });
            }
            if shared.dev_checkout {
                let tx_id = format!("dev_gift_{}", random_hex(8));
                let (delivery, account) = {
                    let mut accounts = shared.accounts.lock().expect("accounts lock");
                    let delivery = accounts.record_gift_purchase(
                        &user.id,
                        "dev",
                        &tx_id,
                        &recipient,
                        clean_msg.as_deref(),
                        Some(500),
                        Some("usd"),
                        now,
                    )?;
                    let account = accounts.account_view(&user.id)?;
                    (delivery, account)
                };
                if let Some(delivery) = delivery
                    && let Err(e) = shared.email.send_gift(&delivery)
                {
                    eprintln!("send gift email: {e}");
                }
                return ok_json(&CheckoutResponse { url: None, account: Some(account) });
            }
            Err((503, "Online checkout is not enabled yet".to_owned()))
        }),
        (Method::Post, "/gifts/update") => with_body(body, |r: UpdateGiftRequest| {
            let user = require_user(shared, headers, now)?;
            let (delivery, account) = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                let delivery = accounts.update_pending_gift(&user.id, &r.gift_id, &r.recipient_email, now)?;
                let account = accounts.account_view(&user.id)?;
                (delivery, account)
            };
            if let Err(e) = shared.email.send_gift(&delivery) {
                eprintln!("send updated gift email: {e}");
            }
            ok_json(&account)
        }),
        (Method::Post, "/gifts/resend") => with_body(body, |r: ResendGiftRequest| {
            let user = require_user(shared, headers, now)?;
            let delivery = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                accounts.prepare_resend_gift(&user.id, &r.gift_id, now)?
            };
            shared.email.send_gift(&delivery).map_err(|e| (502, e))?;
            ok_json(&OkResponse { ok: true })
        }),
        (Method::Post, "/admin/grant") => with_body(body, |r: AdminGrantRequest| {
            let admin_key_ok = shared
                .admin_key
                .as_deref()
                .zip(header_value(headers, "x-admin-key"))
                .is_some_and(|(expected, provided)| ct_eq(expected, provided));

            if admin_key_ok && bearer_token(headers).is_none() {
                let delivery = {
                    let mut accounts = shared.accounts.lock().expect("accounts lock");
                    accounts.admin_grant(None, "King's Cove", &r.recipient_email, r.message.as_deref(), now)?
                };
                if let Err(e) = shared.email.send_gift(&delivery) {
                    eprintln!("send admin grant email: {e}");
                }
                return ok_json(&OkResponse { ok: true });
            }

            let user = require_user(shared, headers, now)?;
            if !user.is_admin && !admin_key_ok {
                return Err((403, "Admin access required".to_owned()));
            }
            let (delivery, account) = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                let delivery = accounts.admin_grant(
                    Some(&user.id),
                    &user.email,
                    &r.recipient_email,
                    r.message.as_deref(),
                    now,
                )?;
                let account = accounts.account_view(&user.id)?;
                (delivery, account)
            };
            if let Err(e) = shared.email.send_gift(&delivery) {
                eprintln!("send admin grant email: {e}");
            }
            ok_json(&account)
        }),

        // --- Paywalled match & tournament creation ---
        (Method::Post, "/create") => with_body(body, |r: CreateRequest| {
            require_paid_host(shared, headers, now)?;
            mutate(shared, |s| s.create(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),
        (Method::Post, "/create-tournament") => with_body(body, |r: CreateRequest| {
            require_paid_host(shared, headers, now)?;
            mutate(shared, |s| s.create_tournament(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),

        // --- Free join / gameplay / dev practice endpoints ---
        // Practice matches are for development: debug builds only.
        (Method::Post, "/practice") if cfg!(debug_assertions) => with_body(body, |r: CreateRequest| {
            mutate(shared, |s| s.practice(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),
        (Method::Post, "/configure") => with_body(body, |r: ConfigureRequest| {
            mutate(shared, |s| s.configure(&r).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/react") => with_body(body, |r: ReactRequest| {
            mutate(shared, |s| s.react(&r.code, &r.token, r.reaction).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/join") => with_body(body, |r: JoinRequest| {
            mutate(shared, |s| {
                let sess = s.join(&r.code, &r.name)?;
                let ver = s.version(&sess.code).unwrap_or(1);
                Ok((sess.code.clone(), ver, sess))
            })
        }),
        (Method::Post, "/start") => with_body(body, |r: SessionRequest| {
            mutate(shared, |s| s.start(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/next-round") => with_body(body, |r: SessionRequest| {
            mutate(shared, |s| s.next_round(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/leave") => with_body(body, |r: SessionRequest| {
            mutate(shared, |s| s.leave(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/add-bot") => with_body(body, |r: AddBotRequest| {
            mutate(shared, |s| {
                s.add_bot_with_options(&r.code, &r.token, r.style, r.team, r.faction)
                    .map(|v| (v.code.clone(), v.version, v))
            })
        }),
        (Method::Post, "/remove-bot") => with_body(body, |r: RemoveBotRequest| {
            mutate(shared, |s| s.remove_bot(&r.code, &r.token, r.seat).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/set-bot-style") => with_body(body, |r: SetBotStyleRequest| {
            mutate(shared, |s| s.set_bot_style(&r.code, &r.token, r.seat, r.style).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/set-team") => with_body(body, |r: SetTeamRequest| {
            mutate(shared, |s| s.set_team(&r.code, &r.token, r.seat, r.team).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/set-faction") => with_body(body, |r: SetFactionRequest| {
            mutate(shared, |s| {
                s.set_faction(&r.code, &r.token, r.seat, r.faction).map(|v| (v.code.clone(), v.version, v))
            })
        }),
        (Method::Post, "/action") => with_body(body, |r: ActionRequest| {
            mutate(shared, |s| s.act(&r.code, &r.token, r.action).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/activity") => with_body(body, |r: ActivityRequest| {
            mutate_ephemeral(shared, |s| {
                s.set_activity(&r.code, &r.token, r.focus, r.kind).map(|(code, ver)| (code, ver, OkResponse { ok: true }))
            })
        }),
        (Method::Post, "/undo") => with_body(body, |r: SessionRequest| {
            mutate(shared, |s| s.undo(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/handoff") => with_body(body, |r: SessionRequest| {
            let handoff = {
                let mut store = shared.store.lock().expect("store lock");
                store.handoff(&r.code, &r.token, now).map_err(|e| (409, e))?
            };
            ok_json(&handoff)
        }),
        (Method::Post, "/claim") => with_body(body, |r: ClaimRequest| {
            mutate(shared, |s| {
                let sess = s.claim(&r.code, now)?;
                let ver = s.version(&sess.code).unwrap_or(1);
                Ok((sess.code.clone(), ver, sess))
            })
        }),
        (Method::Post, "/end") => with_body(body, |r: SessionRequest| {
            mutate(shared, |s| s.end(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Get, "/poll") => poll(shared, query),
        (Method::Get, "/") => Ok("\"King's Cove\"".to_owned()),
        _ => Err((404, "Not found".to_owned())),
    }
}

fn handle_apple_webhook(shared: &Shared, raw_body: &[u8], now: u64) -> Answer {
    let Some(apple) = shared.apple_iap.as_ref() else {
        return Err((503, "Apple IAP is not configured".to_owned()));
    };
    let event = apple.parse_server_notification(raw_body).map_err(|e| (400, e))?;
    if let Some(AppleWebhookEvent::Revoke { provider_tx_id }) = event {
        let mut accounts = shared.accounts.lock().expect("accounts lock");
        accounts.revoke_by_provider_tx(&provider_tx_id, now)?;
    }
    ok_json(&OkResponse { ok: true })
}

fn expected_iap_product(shared: &Shared) -> String {
    shared.accounts.lock().expect("accounts lock").config().iap_product_id.clone()
}

fn verify_apple_purchase(
    shared: &Shared,
    signed_transaction: &str,
    product_id: &str,
) -> Result<VerifiedPurchase, (u16, String)> {
    if let Some(apple) = shared.apple_iap.as_ref() {
        if !product_id.is_empty() && product_id != apple.product_id {
            return Err((400, format!("Unexpected Apple productId ({product_id})")));
        }
        return apple.verify_signed_transaction(signed_transaction).map_err(|e| (400, e));
    }
    if shared.dev_iap && let Some(tx_id) = signed_transaction.strip_prefix("dev_apple:") {
        let tx_id = tx_id.trim();
        if !tx_id.is_empty() {
            return Ok(VerifiedPurchase {
                provider: "apple",
                provider_tx_id: format!("apple:dev:{tx_id}"),
                amount_cents: Some(499),
                currency: Some("usd".to_owned()),
            });
        }
    }
    Err((503, "Apple In-App Purchase verification is not configured".to_owned()))
}

fn verify_google_purchase(
    shared: &Shared,
    purchase_token: &str,
    product_id: &str,
) -> Result<VerifiedPurchase, (u16, String)> {
    if let Some(google) = shared.google_play.as_ref() {
        return google.verify_and_acknowledge(purchase_token, product_id).map_err(|e| (400, e));
    }
    if shared.dev_iap && let Some(tx_id) = purchase_token.strip_prefix("dev_google:") {
        let tx_id = tx_id.trim();
        if !tx_id.is_empty() {
            return Ok(VerifiedPurchase {
                provider: "google",
                provider_tx_id: format!("google:dev:{tx_id}"),
                amount_cents: Some(499),
                currency: Some("usd".to_owned()),
            });
        }
    }
    Err((503, "Google Play verification is not configured".to_owned()))
}

fn record_iap_grant(shared: &Shared, user_id: &str, verified: VerifiedPurchase, now: u64) -> Answer {
    let mut accounts = shared.accounts.lock().expect("accounts lock");
    let newly_granted = accounts.record_self_purchase(
        user_id,
        verified.provider,
        &verified.provider_tx_id,
        verified.amount_cents,
        verified.currency.as_deref(),
        now,
    )?;
    let account = accounts.account_view(user_id)?;
    ok_json(&IapVerifyResponse { account, newly_granted })
}

fn handle_stripe_webhook(shared: &Shared, headers: &[(String, String)], raw_body: &[u8], now: u64) -> Answer {
    let secret = shared
        .stripe
        .as_ref()
        .and_then(|s| s.webhook_secret.as_deref())
        .ok_or_else(|| (503, "Stripe webhook secret not configured".to_owned()))?;
    let sig = header_value(headers, "stripe-signature")
        .ok_or_else(|| (400, "Missing Stripe-Signature header".to_owned()))?;
    verify_webhook_signature(secret, sig, raw_body, now / 1000).map_err(|e| (400, e))?;

    match parse_webhook_event(raw_body).map_err(|e| (400, e))? {
        StripeEvent::SelfCheckoutCompleted { tx_id, buyer_user_id, amount_cents, currency } => {
            let mut accounts = shared.accounts.lock().expect("accounts lock");
            accounts.record_self_purchase(&buyer_user_id, "stripe", &tx_id, amount_cents, currency.as_deref(), now)?;
        }
        StripeEvent::GiftCheckoutCompleted { tx_id, buyer_user_id, recipient_email, message, amount_cents, currency } => {
            let delivery = {
                let mut accounts = shared.accounts.lock().expect("accounts lock");
                accounts.record_gift_purchase(
                    &buyer_user_id,
                    "stripe",
                    &tx_id,
                    &recipient_email,
                    message.as_deref(),
                    amount_cents,
                    currency.as_deref(),
                    now,
                )?
            };
            if let Some(delivery) = delivery
                && let Err(e) = shared.email.send_gift(&delivery)
            {
                eprintln!("send stripe gift email: {e}");
            }
        }
        StripeEvent::ChargeRefunded { tx_id } => {
            let mut accounts = shared.accounts.lock().expect("accounts lock");
            let _ = accounts.revoke_by_provider_tx(&tx_id, now)?;
        }
        StripeEvent::Ignored => {}
    }
    ok_json(&OkResponse { ok: true })
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

fn bearer_token(headers: &[(String, String)]) -> Option<&str> {
    let val = header_value(headers, "authorization")?.trim();
    let (scheme, token) = val.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("bearer") && !token.trim().is_empty() {
        Some(token.trim())
    } else {
        None
    }
}

fn require_user(shared: &Shared, headers: &[(String, String)], now: u64) -> Result<AuthUser, (u16, String)> {
    let token = bearer_token(headers).ok_or_else(|| (401, "Sign in required".to_owned()))?;
    let mut accounts = shared.accounts.lock().expect("accounts lock");
    accounts.authenticate(token, now)
}

fn require_paid_host(shared: &Shared, headers: &[(String, String)], now: u64) -> Result<AuthUser, (u16, String)> {
    let user = require_user(shared, headers, now)?;
    if !user.owns_game {
        return Err((402, "Unlock King's Cove to create matches or tournaments".to_owned()));
    }
    Ok(user)
}

/// Any origin may call: auth uses `Authorization: Bearer` tokens and seats use
/// body tokens, never cookies.
fn with_cors<R: Read>(response: Response<R>) -> Response<R> {
    let header = |name: &str, value: &str| Header::from_bytes(name, value).expect("static header");
    response
        .with_header(header("Access-Control-Allow-Origin", "*"))
        .with_header(header("Access-Control-Allow-Methods", "GET, POST, OPTIONS"))
        .with_header(header("Access-Control-Allow-Headers", "Content-Type, Authorization, X-Admin-Key"))
        .with_header(header("Access-Control-Max-Age", "86400"))
}

type Answer = Result<String, (u16, String)>;

fn ok_json<T: Serialize>(value: &T) -> Answer {
    Ok(serde_json::to_string(value).expect("json"))
}

fn with_body<T: DeserializeOwned>(body: &str, f: impl FnOnce(T) -> Answer) -> Answer {
    let request = serde_json::from_str(body).map_err(|e| (400, format!("Bad request: {e}")))?;
    f(request)
}

/// Runs a change, queues a background save, and wakes only pollers in that
/// room. Serializes the HTTP response after releasing the store lock.
fn mutate<T: Serialize>(shared: &Shared, f: impl FnOnce(&mut Store) -> Result<(String, u64, T), String>) -> Answer {
    let (code, version, value) = {
        let mut store = shared.store.lock().expect("store lock");
        f(&mut store).map_err(|e| (409, e))?
    };
    shared.mark_dirty();
    shared.notify_room(&code, version);
    ok_json(&value)
}

/// Ephemeral presence update: wakes pollers in the room without queuing a disk save.
fn mutate_ephemeral<T: Serialize>(
    shared: &Shared,
    f: impl FnOnce(&mut Store) -> Result<(String, u64, T), String>,
) -> Answer {
    let (code, version, value) = {
        let mut store = shared.store.lock().expect("store lock");
        f(&mut store).map_err(|e| (409, e))?
    };
    shared.notify_room(&code, version);
    ok_json(&value)
}

fn poll(shared: &Shared, query: &str) -> Answer {
    let param = |key: &str| {
        query.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_owned()))
    };
    let code = param("code").unwrap_or_default().to_ascii_uppercase();
    let token = param("token").unwrap_or_default();
    let since: u64 = param("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    let watch: Option<u32> = param("watch").and_then(|s| s.parse().ok());
    let deadline = Instant::now() + Duration::from_secs(POLL_SECONDS);

    // Register the room channel before checking the store so a concurrent
    // mutation between unlocking `store` and waiting cannot be missed.
    let room = shared.room(&code);
    {
        let store = shared.store.lock().expect("store lock");
        let version = store.poll_check(&code, &token).map_err(|e| (404, e))?;
        if version > since {
            let view = store.view_with_watch(&code, &token, watch).map_err(|e| (404, e))?;
            drop(store);
            return ok_json(&view);
        }
        let mut ver = room.0.lock().expect("room version lock");
        if version > *ver {
            *ver = version;
        }
    }

    // Sleep on this room's condvar alone — no global store lock held and no
    // wakeups from unrelated matches.
    let mut ver = room.0.lock().expect("room version lock");
    while *ver <= since {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        ver = room.1.wait_timeout(ver, deadline - now).expect("room version lock").0;
    }
    drop(ver);

    let view = {
        let store = shared.store.lock().expect("store lock");
        store.view_with_watch(&code, &token, watch).map_err(|e| (404, e))?
    };
    ok_json(&view)
}

#[cfg(test)]
mod tests {
    use hmac::{Hmac, KeyInit, Mac};
    use kings_cove_protocol::{AccountView, AuthSessionView, Session};
    use kings_cove_server::accounts::to_hex;
    use sha2::Sha256;

    use super::*;

    fn test_shared(webhook_secret: Option<&str>) -> Shared {
        let accounts = AccountStore::open_in_memory(AccountsConfig {
            admin_emails: vec!["admin@kingscove.app".to_owned()],
            price_display: "$5".to_owned(),
            checkout_enabled: true,
            apple_iap_enabled: true,
            google_iap_enabled: true,
            iap_product_id: HOST_UNLOCK_PRODUCT_ID.to_owned(),
            review_login: None,
        })
        .unwrap();
        Shared {
            store: Mutex::new(Store::new(42)),
            accounts: Mutex::new(accounts),
            email: EmailConfig {
                api_key: None,
                from: "King's Cove <noreply@kingscove.app>".to_owned(),
                reply_to: Some("support@kingscove.app".to_owned()),
                web_url: "https://kingscove.app/".to_owned(),
            },
            stripe: webhook_secret.map(|ws| StripeConfig {
                secret_key: "sk_test_dummy".to_owned(),
                price_id: "price_dummy".to_owned(),
                webhook_secret: Some(ws.to_owned()),
            }),
            apple_iap: None,
            google_play: None,
            admin_key: Some("secret_admin_key".to_owned()),
            dev_checkout: webhook_secret.is_none(),
            dev_iap: true,
            rooms: Mutex::new(HashMap::new()),
            dirty: Mutex::new(false),
            save_wake: Condvar::new(),
            data_path: String::new(),
            active_requests: AtomicUsize::new(0),
        }
    }

    fn sign_stripe(secret: &str, ts_secs: u64, payload: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(ts_secs.to_string().as_bytes());
        mac.update(b".");
        mac.update(payload);
        format!("t={ts_secs},v1={}", to_hex(&mac.finalize().into_bytes()))
    }

    fn login_user(shared: &Shared, email: &str, now: u64) -> AuthSessionView {
        let (_, code) = shared.accounts.lock().unwrap().start_login(email, now).unwrap();
        let body = serde_json::to_vec(&AuthVerifyRequest { email: email.to_owned(), code }).unwrap();
        let resp = dispatch(shared, &Method::Post, "/auth/verify", "", &[], &body, now + 1000).unwrap();
        serde_json::from_str(&resp).unwrap()
    }

    #[test]
    fn paywall_blocks_unpaid_create_but_allows_free_join() {
        let shared = test_shared(Some("whsec_test"));
        let create_body = br#"{"name":"Host"}"#;

        // Unauthenticated create -> 401.
        assert_eq!(dispatch(&shared, &Method::Post, "/create", "", &[], create_body, 1_000).unwrap_err().0, 401);

        // Signed-in unpaid user -> 402 for both match and tournament creation.
        let host = login_user(&shared, "host@example.com", 2_000);
        let auth = vec![("Authorization".to_owned(), format!("Bearer {}", host.token))];
        assert_eq!(dispatch(&shared, &Method::Post, "/create", "", &auth, create_body, 5_000).unwrap_err().0, 402);
        assert_eq!(
            dispatch(&shared, &Method::Post, "/create-tournament", "", &auth, create_body, 5_000).unwrap_err().0,
            402
        );

        // Signed Stripe webhook completes purchase -> host can now create.
        let user_id = shared.accounts.lock().unwrap().authenticate(&host.token, 6_000).unwrap().id;
        let webhook_payload = serde_json::to_vec(&serde_json::json!({
            "type": "checkout.session.completed",
            "data": {
                "object": {
                    "id": "cs_1",
                    "payment_intent": "pi_host_1",
                    "payment_status": "paid",
                    "amount_total": 500,
                    "currency": "usd",
                    "metadata": { "kind": "self", "buyer_user_id": user_id }
                }
            }
        }))
        .unwrap();
        let now_ms = 1_700_000_000_000u64;
        let sig = sign_stripe("whsec_test", now_ms / 1000, &webhook_payload);
        let wh_headers = vec![("Stripe-Signature".to_owned(), sig)];
        dispatch(&shared, &Method::Post, "/webhooks/stripe", "", &wh_headers, &webhook_payload, now_ms).unwrap();

        let created: Session = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/create", "", &auth, create_body, now_ms + 1000).unwrap(),
        )
        .unwrap();

        // Guest joins the created match with zero authentication!
        let join_body = serde_json::to_vec(&JoinRequest { code: created.code, name: "Guest".to_owned() }).unwrap();
        let joined: Session = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/join", "", &[], &join_body, now_ms + 2000).unwrap(),
        )
        .unwrap();
        assert_eq!(joined.seat.0, 1);
    }

    #[test]
    fn admin_grant_unlocks_friend_without_stripe() {
        let shared = test_shared(None);
        let admin = login_user(&shared, "admin@kingscove.app", 1_000);
        let admin_auth = vec![("Authorization".to_owned(), format!("Bearer {}", admin.token))];

        let grant_body = serde_json::to_vec(&AdminGrantRequest {
            recipient_email: "lucky@example.com".to_owned(),
            message: Some("Welcome!".to_owned()),
        })
        .unwrap();
        let view: AccountView = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/admin/grant", "", &admin_auth, &grant_body, 3_000).unwrap(),
        )
        .unwrap();
        assert_eq!(view.sent_gifts.len(), 1);

        // Recipient signs in -> gift claimed automatically -> can create matches!
        let friend = login_user(&shared, "lucky@example.com", 5_000);
        assert!(friend.gift_claimed);
        assert!(friend.account.owns_game);
        let friend_auth = vec![("Authorization".to_owned(), format!("Bearer {}", friend.token))];
        dispatch(&shared, &Method::Post, "/create", "", &friend_auth, br#"{"name":"Lucky"}"#, 7_000).unwrap();
    }

    #[test]
    fn cross_platform_web_apple_google_entitlements_and_account_deletion() {
        let shared = test_shared(None);

        // 1. User buys via Web checkout -> signs in on a second device (iOS/Android) -> immediately owns_game.
        let web_sess = login_user(&shared, "cross@example.com", 1_000);
        let web_auth = vec![("Authorization".to_owned(), format!("Bearer {}", web_sess.token))];
        let checkout_body = serde_json::to_vec(&CheckoutSelfRequest {
            return_url: "https://kingscove.app/".to_owned(),
        })
        .unwrap();
        dispatch(&shared, &Method::Post, "/checkout/self", "", &web_auth, &checkout_body, 2_000).unwrap();

        let mobile_sess = login_user(&shared, "cross@example.com", 60_000);
        assert!(mobile_sess.account.owns_game, "web purchase must unlock mobile app on sign-in");
        let mobile_auth = vec![("Authorization".to_owned(), format!("Bearer {}", mobile_sess.token))];
        dispatch(&shared, &Method::Post, "/create", "", &mobile_auth, br#"{"name":"Mobile"}"#, 62_000).unwrap();

        // 2. User buys via Apple IAP -> unlocks hosting, restore is idempotent, another user gets 409.
        let ios_sess = login_user(&shared, "ios@example.com", 70_000);
        let ios_auth = vec![("Authorization".to_owned(), format!("Bearer {}", ios_sess.token))];
        let apple_body = serde_json::to_vec(&IapVerifyAppleRequest {
            signed_transaction: "dev_apple:orig_tx_1".to_owned(),
            product_id: HOST_UNLOCK_PRODUCT_ID.to_owned(),
        })
        .unwrap();
        let apple_resp: IapVerifyResponse = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/iap/apple/verify", "", &ios_auth, &apple_body, 72_000).unwrap(),
        )
        .unwrap();
        assert!(apple_resp.account.owns_game && apple_resp.newly_granted);

        let restore_body = serde_json::to_vec(&IapRestoreAppleRequest {
            signed_transactions: vec!["dev_apple:orig_tx_1".to_owned()],
        })
        .unwrap();
        let restore_resp: IapVerifyResponse = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/iap/apple/restore", "", &ios_auth, &restore_body, 74_000).unwrap(),
        )
        .unwrap();
        assert!(restore_resp.account.owns_game && !restore_resp.newly_granted);

        // 3. User buys via Google Play IAP -> unlocks hosting, then deletes account -> token revoked.
        let android_sess = login_user(&shared, "android@example.com", 80_000);
        let android_auth = vec![("Authorization".to_owned(), format!("Bearer {}", android_sess.token))];
        let google_body = serde_json::to_vec(&IapVerifyGoogleRequest {
            purchase_token: "dev_google:ptok_1".to_owned(),
            product_id: HOST_UNLOCK_PRODUCT_ID.to_owned(),
            order_id: None,
        })
        .unwrap();
        let google_resp: IapVerifyResponse = serde_json::from_str(
            &dispatch(&shared, &Method::Post, "/iap/google/verify", "", &android_auth, &google_body, 82_000).unwrap(),
        )
        .unwrap();
        assert!(google_resp.account.owns_game && google_resp.newly_granted);

        let del_body = serde_json::to_vec(&DeleteAccountRequest {
            confirm_email: "android@example.com".to_owned(),
        })
        .unwrap();
        dispatch(&shared, &Method::Post, "/account/delete", "", &android_auth, &del_body, 84_000).unwrap();
        assert_eq!(dispatch(&shared, &Method::Get, "/me", "", &android_auth, b"", 85_000).unwrap_err().0, 401);
    }
}
