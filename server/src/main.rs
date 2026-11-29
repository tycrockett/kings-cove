//! The authoritative King's Cove server: HTTP + JSON, long-polled.
//!
//! `KC_ADDR` (default `0.0.0.0:8787`) is where it listens; `KC_DATA`
//! (default `kings-cove-data.json`) is where matches are saved asynchronously
//! after changes, so a restarted server resumes them. Once a second it
//! withdraws bot trade offers nobody answered in time and prunes stale ended
//! matches.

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
    ActionRequest, AddBotRequest, ClaimRequest, ConfigureRequest, CreateRequest, ErrorBody, JoinRequest, POLL_SECONDS,
    ReactRequest, SessionRequest,
};
use kings_cove_server::Store;
use serde::{Serialize, de::DeserializeOwned};
use tiny_http::{Header, Method, Request, Response, Server};

/// Cap on concurrent HTTP worker threads (including active long-polls).
const MAX_CONCURRENT_REQUESTS: usize = 256;

/// Per-room wakeup channel: carries the room's latest version so `/poll`
/// threads only wake for their own match.
type RoomSignal = Arc<(Mutex<u64>, Condvar)>;

struct Shared {
    store: Mutex<Store>,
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
    let addr = std::env::var("KC_ADDR").unwrap_or_else(|_| "0.0.0.0:8787".to_owned());
    let data_path = std::env::var("KC_DATA").unwrap_or_else(|_| "kings-cove-data.json".to_owned());
    let store = match std::fs::read_to_string(&data_path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| panic!("{data_path}: {e}")),
        Err(_) => Store::new(random_seed()),
    };
    let shared = Arc::new(Shared {
        store: Mutex::new(store),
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
    let mut body = String::new();
    let _ = request.as_reader().take(64 * 1024).read_to_string(&mut body);
    // Browsers ask before cross-origin JSON posts: the web client is served
    // from another origin (GitHub Pages).
    if *request.method() == Method::Options {
        let _ = request.respond(with_cors(Response::from_string("").with_status_code(204)));
        return;
    }
    let result = match (request.method(), path) {
        (Method::Post, "/create") => with_body(&body, |r: CreateRequest| {
            mutate(shared, |s| s.create(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),
        (Method::Post, "/create-tournament") => with_body(&body, |r: CreateRequest| {
            mutate(shared, |s| s.create_tournament(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),
        // Practice matches are for development: debug builds only.
        (Method::Post, "/practice") if cfg!(debug_assertions) => with_body(&body, |r: CreateRequest| {
            mutate(shared, |s| s.practice(&r.name).map(|sess| (sess.code.clone(), 1, sess)))
        }),
        (Method::Post, "/configure") => with_body(&body, |r: ConfigureRequest| {
            mutate(shared, |s| s.configure(&r).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/react") => with_body(&body, |r: ReactRequest| {
            mutate(shared, |s| s.react(&r.code, &r.token, r.reaction).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/join") => with_body(&body, |r: JoinRequest| {
            mutate(shared, |s| {
                let sess = s.join(&r.code, &r.name)?;
                let ver = s.version(&sess.code).unwrap_or(1);
                Ok((sess.code.clone(), ver, sess))
            })
        }),
        (Method::Post, "/start") => with_body(&body, |r: SessionRequest| {
            mutate(shared, |s| s.start(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/next-round") => with_body(&body, |r: SessionRequest| {
            mutate(shared, |s| s.next_round(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/leave") => with_body(&body, |r: SessionRequest| {
            mutate(shared, |s| s.leave(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/add-bot") => with_body(&body, |r: AddBotRequest| {
            mutate(shared, |s| s.add_bot(&r.code, &r.token, r.style).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/action") => with_body(&body, |r: ActionRequest| {
            mutate(shared, |s| s.act(&r.code, &r.token, r.action).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/undo") => with_body(&body, |r: SessionRequest| {
            mutate(shared, |s| s.undo(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Post, "/handoff") => with_body(&body, |r: SessionRequest| {
            let handoff = {
                let mut store = shared.store.lock().expect("store lock");
                store.handoff(&r.code, &r.token, now_ms()).map_err(|e| (409, e))?
            };
            Ok(serde_json::to_string(&handoff).expect("json"))
        }),
        (Method::Post, "/claim") => with_body(&body, |r: ClaimRequest| {
            mutate(shared, |s| {
                let sess = s.claim(&r.code, now_ms())?;
                let ver = s.version(&sess.code).unwrap_or(1);
                Ok((sess.code.clone(), ver, sess))
            })
        }),
        (Method::Post, "/end") => with_body(&body, |r: SessionRequest| {
            mutate(shared, |s| s.end(&r.code, &r.token).map(|v| (v.code.clone(), v.version, v)))
        }),
        (Method::Get, "/poll") => poll(shared, query),
        (Method::Get, "/") => Ok("\"King's Cove\"".to_owned()),
        _ => Err((404, "Not found".to_owned())),
    };
    let json = Header::from_bytes("Content-Type", "application/json").expect("static header");
    let response = match result {
        Ok(text) => Response::from_string(text).with_header(json),
        Err((status, error)) => Response::from_string(serde_json::to_string(&ErrorBody { error }).expect("json"))
            .with_status_code(status)
            .with_header(json),
    };
    let _ = request.respond(with_cors(response));
}

/// Any origin may call: seats are authorised by the token in the body, never
/// by cookies.
fn with_cors<R: Read>(response: Response<R>) -> Response<R> {
    let header = |name: &str, value: &str| Header::from_bytes(name, value).expect("static header");
    response
        .with_header(header("Access-Control-Allow-Origin", "*"))
        .with_header(header("Access-Control-Allow-Methods", "GET, POST, OPTIONS"))
        .with_header(header("Access-Control-Allow-Headers", "Content-Type"))
        .with_header(header("Access-Control-Max-Age", "86400"))
}

type Answer = Result<String, (u16, String)>;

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
    Ok(serde_json::to_string(&value).expect("json"))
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
            return Ok(serde_json::to_string(&view).expect("json"));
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
    Ok(serde_json::to_string(&view).expect("json"))
}
