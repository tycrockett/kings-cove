//! Matches the server holds: lobbies, seats, games and their randomness.
//! Every client request comes through [`Store`], which checks the seat's
//! token and lets the engine validate the action.

pub mod accounts;
pub mod email;
pub mod iap;
pub mod practice;
pub mod stripe;
pub mod tournament;

use std::collections::BTreeMap;

use kings_cove_engine::{
    Action, Event, Faction, Game, Phase, PlayerColor, PlayerId, Rng, TeamId, TileId, balance,
    balance::Settings,
    bot::{self, Style},
    tournament as tourney,
};
use kings_cove_protocol::{
    ActivityKind, ConfigureRequest, HANDOFF_SECONDS, Handoff, MatchView, RECENT_REACTIONS, Reaction, SentReaction,
    Session, TurnActivity,
};
use serde::{Deserialize, Serialize};
use tournament::Tournament;

const CODE_LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const HANDOFF_CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub(crate) const ENDED: &str = "The host ended this match";
pub(crate) const MOVED: &str = "Moved to another device";
const CODE_LEN: usize = 5;
const HANDOFF_LEN: usize = 6;
const MAX_NAME: usize = 16;
/// How long a bot waits on a person to answer its trade offer before it
/// withdraws it and plays on.
pub const BOT_OFFER_MS: u64 = 30_000;
/// How long a device handoff code stays valid before expiring.
pub const HANDOFF_MS: u64 = HANDOFF_SECONDS * 1000;
/// How long an ended or finished match stays in memory and on disk before
/// being pruned (24 hours).
pub const MATCH_RETENTION_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Seat {
    pub name: String,
    pub token: String,
    /// The token this seat held before moving to another device, kept in
    /// memory so the old device sees why it was signed out.
    #[serde(skip)]
    pub(crate) previous_token: Option<String>,
    /// The server plays this seat: a bot the host added, or a practice
    /// match's rival.
    #[serde(default)]
    pub bot: bool,
    /// A practice rival: it only rolls and passes.
    #[serde(default)]
    pub passive: bool,
    /// How a bot plays.
    #[serde(default)]
    pub style: Style,
    /// Assigned team number (1–4) in a standard match lobby (`None` defaults by seat index).
    #[serde(default, alias = "team")]
    pub team_id: Option<TeamId>,
    /// Assigned unique visual player colour (`None` resolved to first available palette colour).
    #[serde(default)]
    pub color: Option<PlayerColor>,
    /// Assigned playable faction (`Human` by default).
    #[serde(default)]
    pub faction: Faction,
}

impl Seat {
    fn person(name: String, token: String) -> Seat {
        Seat {
            name,
            token,
            previous_token: None,
            bot: false,
            passive: false,
            style: Style::default(),
            team_id: None,
            color: None,
            faction: Faction::Human,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Match {
    pub code: String,
    pub seats: Vec<Seat>,
    pub game: Option<Game>,
    /// The match's own dice, robbers and board: never sent to clients.
    pub rng: Rng,
    pub version: u64,
    /// The host ended it: nothing more happens in it.
    #[serde(default)]
    pub ended: bool,
    /// Its goal, island size/shape and structures.
    #[serde(flatten)]
    pub settings: Settings,
    /// Its settings are drawn as it starts, to suit its players.
    #[serde(default)]
    pub random: bool,
    /// When the match was last active, in Unix ms; 0 means active since the
    /// last tick (stamped lazily so [`Store`] methods stay deterministic).
    #[serde(default)]
    last_active_ms: u64,
    /// The latest reactions, oldest first: not saved.
    #[serde(skip)]
    reactions: Vec<SentReaction>,
    /// The `seq` of the latest reaction; 0 before the first. Saved, unlike
    /// the reactions, so a restarted server keeps counting up and clients
    /// still tell the next reaction from ones they saw.
    #[serde(default)]
    reaction_seq: u64,
    /// The bot trade offer waiting on a person: the `seq` of its proposal
    /// and when the server first saw it, in Unix milliseconds. Not saved: a
    /// restarted server gives the offer its full time again.
    #[serde(skip)]
    bot_offer: Option<(u64, u64)>,
    /// The game and dice as they were before the last action, while its
    /// seat may still take it back. Not saved: a restart forgets it.
    #[serde(skip)]
    undo: Option<Undo>,
    /// Live tap/selection presence of the active player for spectator mode.
    #[serde(skip)]
    activity: Option<TurnActivity>,
    #[serde(skip)]
    activity_seq: u64,
}

/// What `POST /undo` puts back.
#[derive(Clone, Debug)]
pub(crate) struct Undo {
    pub(crate) seat: PlayerId,
    pub(crate) game: Game,
    pub(crate) rng: Rng,
}

impl Match {
    fn seat_of(&self, token: &str) -> Result<PlayerId, String> {
        if let Some(i) = self.seats.iter().position(|s| s.token == token) {
            return Ok(PlayerId(i as u8));
        }
        if self.seats.iter().any(|s| s.previous_token.as_deref() == Some(token)) {
            return Err(MOVED.to_owned());
        }
        Err("You are not seated in this match".to_owned())
    }

    fn bump(&mut self) {
        self.version += 1;
        self.last_active_ms = 0;
    }

    fn is_over(&self) -> bool {
        self.ended || self.game.as_ref().is_some_and(|g| g.winner().is_some())
    }

    fn seat_team(&self, index: usize) -> TeamId {
        self.seats
            .get(index)
            .and_then(|s| s.team_id)
            .filter(|t| t.is_valid())
            .unwrap_or_else(|| TeamId::from_index(index))
    }

    fn teams(&self) -> Vec<TeamId> {
        if let Some(g) = self.game.as_ref() {
            g.players.iter().map(|p| p.team_id).collect()
        } else {
            (0..self.seats.len()).map(|i| self.seat_team(i)).collect()
        }
    }

    fn colors(&self) -> Vec<PlayerColor> {
        if let Some(g) = self.game.as_ref() {
            return g.players.iter().map(|p| p.color).collect();
        }
        let mut used = Vec::with_capacity(self.seats.len());
        let mut out = Vec::with_capacity(self.seats.len());
        for (i, seat) in self.seats.iter().enumerate() {
            let preferred = seat.color.unwrap_or_else(|| {
                seat.team_id
                    .filter(|t| t.is_valid())
                    .map(|t| PlayerColor::from_index(t.index()))
                    .unwrap_or_else(|| PlayerColor::from_index(i))
            });
            let c = if !used.contains(&preferred) {
                preferred
            } else if !used.contains(&PlayerColor::from_index(i)) {
                PlayerColor::from_index(i)
            } else {
                PlayerColor::ALL
                    .into_iter()
                    .find(|c| !used.contains(c))
                    .unwrap_or_else(|| PlayerColor::from_index(i))
            };
            used.push(c);
            out.push(c);
        }
        out
    }

    /// Materializes every seat's `color` and `team_id` so subsequent removals
    /// or legacy loads never shift existing players' colors or teams.
    fn materialize_identities(&mut self) {
        let teams = self.teams();
        let colors = self.colors();
        for (i, seat) in self.seats.iter_mut().enumerate() {
            seat.team_id = Some(teams[i]);
            seat.color = Some(colors[i]);
        }
    }

    fn next_unused_team(&self) -> TeamId {
        let used = self.teams();
        TeamId::ALL.into_iter().find(|t| !used.contains(t)).unwrap_or_else(|| TeamId::from_index(self.seats.len()))
    }

    fn next_unused_color(&self) -> PlayerColor {
        let used = self.colors();
        PlayerColor::ALL
            .into_iter()
            .find(|c| !used.contains(c))
            .unwrap_or_else(|| PlayerColor::from_index(self.seats.len()))
    }

    fn factions(&self) -> Vec<Faction> {
        if let Some(g) = self.game.as_ref() {
            g.players.iter().map(|p| p.faction).collect()
        } else {
            self.seats.iter().map(|s| s.faction).collect()
        }
    }

    pub fn view(&self, seat: PlayerId) -> MatchView {
        let activity = self
            .activity
            .as_ref()
            .filter(|a| self.game.as_ref().is_some_and(|g| g.winner().is_none() && g.is_active(a.seat)))
            .cloned();
        MatchView {
            code: self.code.clone(),
            version: self.version,
            seat,
            players: self.seats.iter().map(|s| s.name.clone()).collect(),
            teams: self.teams(),
            colors: self.colors(),
            factions: self.factions(),
            // Unrevealed items and exact season duration stay secret on the server.
            game: self.game.clone().map(|mut g| {
                g.redact_for_client();
                g
            }),
            ended: self.ended,
            settings: self.settings,
            random: self.random,
            reactions: self.reactions.clone(),
            bots: self.seats.iter().map(|s| (s.bot && !s.passive).then_some(s.style)).collect(),
            can_undo: self.undo.as_ref().is_some_and(|u| u.seat == seat),
            tournament: None,
            activity,
        }
    }

    /// The seats the server plays answer the open trade offer, then take
    /// their turns, until it is a person's turn, the bot whose turn it is
    /// waits on a person's answer to its offer, or the game is over.
    fn play_bots(&mut self) {
        const MAX_BOT_STEPS: usize = 20_000;
        let Match { seats, game, rng, .. } = self;
        let Some(game) = game.as_mut() else {
            return;
        };
        for _ in 0..MAX_BOT_STEPS {
            for (i, seat) in seats.iter().enumerate().filter(|(_, s)| s.bot) {
                let p = PlayerId(i as u8);
                if game.is_inactive_player(p) {
                    continue;
                }
                if seat.passive {
                    let _ = game.apply(p, Action::DeclineTrade, rng);
                    let _ = game.apply(p, Action::DeclineRecurringTrade, rng);
                } else {
                    bot::answer_trade(game, p, seat.style, rng);
                }
            }
            let p = game.current;
            let Some(seat) = seats.get(p.index()).filter(|s| s.bot) else {
                break;
            };
            // Its own offer, until every person it was made to answers it.
            let awaits_person = game.trade.as_ref().is_some_and(|t| {
                t.from == p
                    && game.trade_recipients(t).into_iter().any(|r| t.answer(r).is_none() && !seats[r.index()].bot)
            });
            if game.winner().is_some() || awaits_person {
                break;
            }
            let played = if seat.passive {
                practice::pass_turn(game, p, rng)
            } else {
                bot::play_turn(game, p, seat.style, rng).map(|_| ())
            };
            if played.is_err() {
                break;
            }
        }
    }

    /// The open trade offer of a bot, and the `seq` of its proposal.
    fn open_bot_offer(&self) -> Option<(PlayerId, u64)> {
        let game = self.game.as_ref().filter(|_| !self.ended)?;
        let from = game.trade.as_ref()?.from;
        self.seats.get(from.index()).filter(|s| s.bot)?;
        let proposed = game.events.iter().rev().find(|e| matches!(e.event, Event::TradeProposed { .. }))?;
        Some((from, proposed.seq))
    }
}

/// A single-use code waiting to move `seat` in `match_code` to another device.
#[derive(Clone, Debug)]
struct PendingHandoff {
    match_code: String,
    seat: PlayerId,
    expires_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Store {
    pub matches: BTreeMap<String, Match>,
    #[serde(default)]
    pub tournaments: BTreeMap<String, Tournament>,
    rng: Rng,
    /// Short-lived device handoff codes: not saved to disk.
    #[serde(skip)]
    handoffs: BTreeMap<String, PendingHandoff>,
}

impl Store {
    pub fn new(seed: u64) -> Self {
        Store {
            matches: BTreeMap::new(),
            tournaments: BTreeMap::new(),
            rng: Rng::new(seed),
            handoffs: BTreeMap::new(),
        }
    }

    fn token(&mut self) -> String {
        format!("{:016x}{:016x}", self.rng.next_u64(), self.rng.next_u64())
    }

    fn new_code(&mut self) -> String {
        loop {
            let code: String =
                (0..CODE_LEN).map(|_| CODE_LETTERS[self.rng.below(CODE_LETTERS.len())] as char).collect();
            if !self.matches.contains_key(&code) && !self.tournaments.contains_key(&code) {
                return code;
            }
        }
    }

    fn new_handoff_code(&mut self) -> String {
        loop {
            let code: String =
                (0..HANDOFF_LEN).map(|_| HANDOFF_CHARS[self.rng.below(HANDOFF_CHARS.len())] as char).collect();
            if !self.handoffs.contains_key(&code) {
                return code;
            }
        }
    }

    fn prune_handoffs(&mut self, now_ms: u64) {
        self.handoffs.retain(|_, h| {
            h.expires_ms > now_ms
                && (self.matches.get(&h.match_code).is_some_and(|m| !m.ended)
                    || self.tournaments.get(&h.match_code).is_some_and(|t| !t.ended))
        });
    }

    pub fn create(&mut self, name: &str) -> Result<Session, String> {
        let name = clean_name(name)?;
        let token = self.token();
        let mut host = Seat::person(name, token.clone());
        host.team_id = Some(TeamId(1));
        host.color = Some(PlayerColor::Red);
        let code = self.open(vec![host], None);
        Ok(Session { code, token, seat: PlayerId(0) })
    }

    /// Creates a new multi-round tournament lobby (4–16 seats).
    pub fn create_tournament(&mut self, name: &str) -> Result<Session, String> {
        let name = clean_name(name)?;
        let token = self.token();
        let code = self.new_code();
        let rng = Rng::new(self.rng.next_u64());
        let host = Seat::person(name, token.clone());
        self.tournaments.insert(code.clone(), Tournament::new(code.clone(), host, rng));
        Ok(Session { code, token, seat: PlayerId(0) })
    }

    /// A started match against [`practice::RIVAL`], whom the server plays,
    /// dealt into the middle of a game: for trying the client alone.
    pub fn practice(&mut self, name: &str) -> Result<Session, String> {
        let name = clean_name(name)?;
        let token = self.token();
        let mut rng = Rng::new(self.rng.next_u64());
        let game = practice::game(&name, &mut rng);
        let rival = Seat {
            name: practice::RIVAL.to_owned(),
            token: self.token(),
            previous_token: None,
            bot: true,
            passive: true,
            style: Style::default(),
            team_id: Some(TeamId(2)),
            color: Some(PlayerColor::Blue),
            faction: Faction::Human,
        };
        let mut me = Seat::person(name, token.clone());
        me.team_id = Some(TeamId(1));
        me.color = Some(PlayerColor::Red);
        let code = self.open(vec![me, rival], Some((game, rng)));
        if let Some(m) = self.matches.get_mut(&code) {
            m.settings = practice::settings();
        }
        Ok(Session { code, token, seat: PlayerId(0) })
    }

    /// Ensures loaded games satisfy current schema version & length invariants;
    /// drops incompatible pre-refactor matches cleanly rather than panicking.
    pub fn sanitize_loaded(&mut self) {
        self.matches.retain(|_, m| {
            if let Some(g) = m.game.as_mut() {
                if g.schema_version < kings_cove_engine::GAME_SCHEMA_VERSION {
                    return false;
                }
                g.ensure_invariants();
            }
            m.materialize_identities();
            true
        });
        for t in self.tournaments.values_mut() {
            t.sanitize_loaded();
        }
    }

    /// A new match of `seats` under a fresh code, its game already dealt
    /// with the randomness it goes on with, or still in the lobby.
    fn open(&mut self, seats: Vec<Seat>, started: Option<(Game, Rng)>) -> String {
        let code = self.new_code();
        let (game, rng) = match started {
            Some((game, rng)) => (Some(game), rng),
            None => (None, Rng::new(self.rng.next_u64())),
        };
        self.matches.insert(
            code.clone(),
            Match {
                code: code.clone(),
                seats,
                game,
                rng,
                version: 1,
                ended: false,
                settings: Settings::default(),
                random: false,
                last_active_ms: 0,
                reactions: Vec::new(),
                reaction_seq: 0,
                bot_offer: None,
                undo: None,
                activity: None,
                activity_seq: 0,
            },
        );
        code
    }

    pub fn join(&mut self, code: &str, name: &str) -> Result<Session, String> {
        let name = clean_name(name)?;
        let code = code.trim().to_ascii_uppercase();
        let token = self.token();
        if let Some(t) = self.tournaments.get_mut(&code) {
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("That tournament has already started".to_owned());
            }
            if t.seats.len() >= tourney::MAX_PLAYERS {
                return Err("That tournament is full".to_owned());
            }
            if t.seats.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
                return Err("That name is taken in this tournament".to_owned());
            }
            t.seats.push(Seat::person(name, token.clone()));
            t.bump();
            return Ok(Session { code, token, seat: PlayerId(t.seats.len() as u8 - 1) });
        }
        let m = self.matches.get_mut(&code).ok_or("No match with that code")?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("That match has already started".to_owned());
        }
        if m.seats.len() >= balance::MAX_PLAYERS {
            return Err("That match is full".to_owned());
        }
        if m.seats.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
            return Err("That name is taken in this match".to_owned());
        }
        m.materialize_identities();
        let team_id = m.next_unused_team();
        let color = m.next_unused_color();
        let mut person = Seat::person(name, token.clone());
        person.team_id = Some(team_id);
        person.color = Some(color);
        m.seats.push(person);
        m.bump();
        Ok(Session { code, token, seat: PlayerId(m.seats.len() as u8 - 1) })
    }

    /// The host seats a bot the server plays, of `style`, before the match
    /// starts. Bots are named by their style and numbered (`Bot 1`,
    /// `Friendly Bot 2`, …), by the first free name.
    pub fn add_bot(&mut self, code: &str, token: &str, style: Style) -> Result<MatchView, String> {
        self.add_bot_with_options(code, token, style, None, None)
    }

    /// The host seats a bot of `style` (optionally on `team`) before starting.
    pub fn add_bot_on_team(
        &mut self,
        code: &str,
        token: &str,
        style: Style,
        team: Option<TeamId>,
    ) -> Result<MatchView, String> {
        self.add_bot_with_options(code, token, style, team, None)
    }

    /// The host seats a bot of `style` (optionally on `team` and `faction`) before starting.
    pub fn add_bot_with_options(
        &mut self,
        code: &str,
        token: &str,
        style: Style,
        team: Option<TeamId>,
        faction: Option<Faction>,
    ) -> Result<MatchView, String> {
        if let Some(t) = team
            && !t.is_valid()
        {
            return Err("Invalid team number (must be 1–4)".to_owned());
        }
        let bot_token = self.token();
        let kind = match style {
            Style::Friendly => "Friendly Bot",
            Style::Balanced => "Bot",
            Style::Ruthless => "Ruthless Bot",
        };
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            if seat != t.host_seat() {
                return Err("Only the host can add a bot".to_owned());
            }
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("The tournament has already started".to_owned());
            }
            if t.seats.len() >= tourney::MAX_PLAYERS {
                return Err("The tournament is full".to_owned());
            }
            let name = (1..)
                .map(|i| format!("{kind} {i}"))
                .find(|n| !t.seats.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
                .expect("a free name among more names than seats");
            t.seats.push(Seat {
                name,
                token: bot_token,
                previous_token: None,
                bot: true,
                passive: false,
                style,
                team_id: None,
                color: None,
                faction: faction.unwrap_or(Faction::Human),
            });
            t.bump();
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if seat != PlayerId(0) {
            return Err("Only the host can add a bot".to_owned());
        }
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        if m.seats.len() >= balance::MAX_PLAYERS {
            return Err("The match is full".to_owned());
        }
        let name = (1..)
            .map(|i| format!("{kind} {i}"))
            .find(|n| !m.seats.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
            .expect("a free name among more names than seats");
        m.materialize_identities();
        let assigned_team = team.unwrap_or_else(|| m.next_unused_team());
        let assigned_color = m.next_unused_color();
        m.seats.push(Seat {
            name,
            token: bot_token,
            previous_token: None,
            bot: true,
            passive: false,
            style,
            team_id: Some(assigned_team),
            color: Some(assigned_color),
            faction: faction.unwrap_or(Faction::Human),
        });
        m.bump();
        Ok(m.view(seat))
    }

    /// The host removes a bot seat from the lobby before the match or tournament starts.
    /// Remaining players preserve their assigned colors and teams.
    pub fn remove_bot(&mut self, code: &str, token: &str, target: PlayerId) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let caller = t.seat_of(token)?;
            if caller != t.host_seat() {
                return Err("Only the host can remove a bot".to_owned());
            }
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("The tournament has already started".to_owned());
            }
            let seat = t.seats.get(target.index()).ok_or("No such seat")?;
            if !seat.bot || seat.passive {
                return Err("Only bots can be removed".to_owned());
            }
            t.seats.remove(target.index());
            t.bump();
            let new_caller = t.seat_of(token)?;
            let view = t.view(new_caller, None);
            for h in self.handoffs.values_mut() {
                if h.match_code == code && h.seat.index() > target.index() {
                    h.seat = PlayerId(h.seat.0 - 1);
                }
            }
            return Ok(view);
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let caller = m.seat_of(token)?;
        if caller != PlayerId(0) {
            return Err("Only the host can remove a bot".to_owned());
        }
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        let seat = m.seats.get(target.index()).ok_or("No such seat")?;
        if !seat.bot || seat.passive {
            return Err("Only bots can be removed".to_owned());
        }
        m.materialize_identities();
        m.seats.remove(target.index());
        m.bump();
        let new_caller = m.seat_of(token)?;
        let view = m.view(new_caller);
        for h in self.handoffs.values_mut() {
            if h.match_code == code && h.seat.index() > target.index() {
                h.seat = PlayerId(h.seat.0 - 1);
            }
        }
        Ok(view)
    }

    /// The host updates a seated bot's difficulty (`Style`) before the match or tournament starts.
    pub fn set_bot_style(
        &mut self,
        code: &str,
        token: &str,
        target: PlayerId,
        style: Style,
    ) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let caller = t.seat_of(token)?;
            if caller != t.host_seat() {
                return Err("Only the host can change bot difficulty".to_owned());
            }
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("The tournament has already started".to_owned());
            }
            let seat = t.seats.get_mut(target.index()).ok_or("No such seat")?;
            if !seat.bot || seat.passive {
                return Err("That seat is not a bot".to_owned());
            }
            seat.style = style;
            t.bump();
            return Ok(t.view(caller, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let caller = m.seat_of(token)?;
        if caller != PlayerId(0) {
            return Err("Only the host can change bot difficulty".to_owned());
        }
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        let seat = m.seats.get_mut(target.index()).ok_or("No such seat")?;
        if !seat.bot || seat.passive {
            return Err("That seat is not a bot".to_owned());
        }
        seat.style = style;
        m.bump();
        Ok(m.view(caller))
    }

    /// Assigns `team` (1–4) to `target_seat` (defaulting to the caller's own seat) before a match starts.
    /// Players may pick their own team; the host may assign any seat, including bots.
    /// Never changes any player's assigned color.
    pub fn set_team(
        &mut self,
        code: &str,
        token: &str,
        target_seat: Option<PlayerId>,
        team: TeamId,
    ) -> Result<MatchView, String> {
        if !team.is_valid() {
            return Err("Invalid team number (must be 1–4)".to_owned());
        }
        if self.tournaments.contains_key(code) {
            return Err("Teams are not used in tournaments".to_owned());
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let caller = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        let target = target_seat.unwrap_or(caller);
        if target.index() >= m.seats.len() {
            return Err("No such seat".to_owned());
        }
        if target != caller && caller != PlayerId(0) {
            return Err("Only the host can assign another player's team".to_owned());
        }
        m.materialize_identities();
        m.seats[target.index()].team_id = Some(team);
        m.bump();
        Ok(m.view(caller))
    }

    /// Assigns `faction` (`Human` or `Undead`) to `target_seat` (defaulting to caller) before a match starts.
    /// Players may pick their own faction; the host may assign any seat, including bots.
    pub fn set_faction(
        &mut self,
        code: &str,
        token: &str,
        target_seat: Option<PlayerId>,
        faction: Faction,
    ) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let caller = t.seat_of(token)?;
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("The tournament has already started".to_owned());
            }
            let target = target_seat.unwrap_or(caller);
            if target.index() >= t.seats.len() {
                return Err("No such seat".to_owned());
            }
            if target != caller && caller != t.host_seat() {
                return Err("Only the host can assign another player's faction".to_owned());
            }
            t.seats[target.index()].faction = faction;
            t.bump();
            return Ok(t.view(caller, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let caller = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        let target = target_seat.unwrap_or(caller);
        if target.index() >= m.seats.len() {
            return Err("No such seat".to_owned());
        }
        if target != caller && caller != PlayerId(0) {
            return Err("Only the host can assign another player's faction".to_owned());
        }
        m.materialize_identities();
        m.seats[target.index()].faction = faction;
        m.bump();
        Ok(m.view(caller))
    }

    pub fn start(&mut self, code: &str, token: &str) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            if seat != t.host_seat() {
                return Err("Only the host can start the tournament".to_owned());
            }
            t.start()?;
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if seat != PlayerId(0) {
            return Err("Only the host can start the match".to_owned());
        }
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        if m.seats.len() < balance::MIN_PLAYERS {
            return Err(format!("At least {} players are needed", balance::MIN_PLAYERS));
        }
        m.materialize_identities();
        let teams = m.teams();
        let colors = m.colors();
        let factions = m.factions();
        let distinct_teams: std::collections::BTreeSet<TeamId> = teams.iter().copied().collect();
        if distinct_teams.len() < 2 {
            return Err("At least 2 opposing teams are needed to start".to_owned());
        }
        let names: Vec<String> = m.seats.iter().map(|s| s.name.clone()).collect();
        if m.random {
            let win_condition = m.settings.win_condition;
            m.settings = Settings::random(names.len(), &mut m.rng);
            m.settings.win_condition = win_condition;
        }
        m.settings = m.settings.sanitized();
        m.game = Some(Game::new_with_teams_colors_and_factions(
            &names,
            &teams,
            &colors,
            &factions,
            &m.settings,
            &mut m.rng,
        ));
        m.undo = None;
        m.bump();
        Ok(m.view(seat))
    }

    /// The tournament host advances everyone to the next round once every map
    /// in the current round has finished.
    pub fn next_round(&mut self, code: &str, token: &str) -> Result<MatchView, String> {
        let t = self.tournaments.get_mut(code).ok_or("No tournament with that code")?;
        let seat = t.seat_of(token)?;
        if seat != t.host_seat() {
            return Err("Only the host can start the next round".to_owned());
        }
        t.start_next_round()?;
        Ok(t.view(seat, None))
    }

    /// A seat leaves a room. In a started tournament, a Balanced bot takes
    /// over so the map and bracket keep moving.
    pub fn leave(&mut self, code: &str, token: &str) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            t.leave(seat)?;
            let view_seat = if seat.index() < t.seats.len() { seat } else { PlayerId(0) };
            return Ok(t.view(view_seat, Some(0)));
        }
        let m = self.matches.get(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        Ok(m.view(seat))
    }

    pub fn act(&mut self, code: &str, token: &str, action: Action) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            t.act(seat, action)?;
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        let game = m.game.as_mut().ok_or("The match has not started")?;
        let before_seq = game.event_seq;
        let maybe_undo = action.is_undoable_kind().then(|| (game.clone(), m.rng.clone()));
        let taken = action.clone();
        game.apply(seat, action, &mut m.rng).map_err(|e| e.to_string())?;
        let after_apply = game.event_seq;
        let undo_ok = maybe_undo.is_some() && {
            let events: Vec<Event> =
                game.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            taken.undoable(&events)
        };
        m.play_bots();
        let game = m.game.as_ref().expect("a game was just played");
        let quiet = game.event_seq == after_apply;
        let mine = matches!(game.phase, Phase::Playing) && game.current == seat;
        m.undo = if undo_ok && quiet && mine { maybe_undo.map(|(game, rng)| Undo { seat, game, rng }) } else { None };
        m.activity = None;
        m.bump();
        Ok(m.view(seat))
    }

    /// A seat takes back its own last action, while nothing else has happened.
    /// The event counter keeps climbing so clients animate what follows.
    pub fn undo(&mut self, code: &str, token: &str) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            t.undo(seat)?;
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        let undo = match m.undo.take() {
            Some(u) if u.seat == seat => u,
            other => {
                m.undo = other;
                return Err("Nothing to undo".to_owned());
            }
        };
        let seq = m.game.as_ref().map_or(0, |g| g.event_seq);
        let Undo { game, rng, .. } = undo;
        m.game = Some(Game { event_seq: seq, ..game });
        m.rng = rng;
        m.activity = None;
        m.bump();
        Ok(m.view(seat))
    }

    /// The active player broadcasts their current tap focus and targeting/selection
    /// state so other seats with Spectator mode enabled can follow along live.
    pub fn set_activity(
        &mut self,
        code: &str,
        token: &str,
        focus: Option<TileId>,
        kind: ActivityKind,
    ) -> Result<(String, u64), String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            let ver = t.set_activity(seat, focus, kind)?;
            return Ok((t.code.clone(), ver));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        let game = m.game.as_ref().ok_or("The match has not started")?;
        if game.winner().is_some() || !game.is_active(seat) {
            return Ok((m.code.clone(), m.version));
        }
        m.activity_seq += 1;
        m.activity = Some(TurnActivity { seat, seq: m.activity_seq, focus, kind });
        m.bump();
        Ok((m.code.clone(), m.version))
    }

    /// The host changes the settings before the game starts; absent fields stay.
    pub fn configure(&mut self, change: &ConfigureRequest) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(&change.code) {
            let seat = t.seat_of(&change.token)?;
            if seat != t.host_seat() {
                return Err("Only the host can change the settings".to_owned());
            }
            if t.ended {
                return Err(ENDED.to_owned());
            }
            if t.started {
                return Err("The tournament has already started".to_owned());
            }
            if let Some(shape) = change.map_shape {
                t.config.map_shape = shape;
            }
            if let Some(shrines) = change.shrines {
                t.config.shrines = shrines;
            }
            if let Some(mines) = change.mines {
                t.config.mines = mines;
            }
            if let Some(mills) = change.mills {
                t.config.mills = mills;
            }
            if let Some(random) = change.random {
                t.config.random = random;
            }
            if let Some(ref name) = change.host_name {
                t.seats[seat.index()].name = clean_name(name)?;
            }
            t.bump();
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(&change.code).ok_or("No match with that code")?;
        let seat = m.seat_of(&change.token)?;
        if seat != PlayerId(0) {
            return Err("Only the host can change the settings".to_owned());
        }
        if m.ended {
            return Err(ENDED.to_owned());
        }
        if m.game.is_some() {
            return Err("The match has already started".to_owned());
        }
        if let Some(size) = change.map_size {
            m.settings.map_size = size;
        }
        if let Some(shape) = change.map_shape {
            m.settings.map_shape = shape;
        }
        if let Some(shrines) = change.shrines {
            m.settings.shrines = shrines;
        }
        if let Some(mines) = change.mines {
            m.settings.mines = mines;
        }
        if let Some(mills) = change.mills {
            m.settings.mills = mills;
        }
        if let Some(win_condition) = change.win_condition {
            m.settings.win_condition = win_condition;
        }
        m.settings = m.settings.sanitized();
        if let Some(random) = change.random {
            m.random = random;
        }
        if let Some(ref name) = change.host_name {
            m.seats[seat.index()].name = clean_name(name)?;
        }
        m.undo = None;
        m.bump();
        Ok(m.view(seat))
    }

    /// A seat sends a quick reaction, lobby or game.
    pub fn react(&mut self, code: &str, token: &str, reaction: Reaction) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            t.react(seat, reaction)?;
            return Ok(t.view(seat, None));
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        m.reaction_seq += 1;
        m.reactions.push(SentReaction { seq: m.reaction_seq, seat, reaction });
        if m.reactions.len() > RECENT_REACTIONS {
            m.reactions.remove(0);
        }
        m.bump();
        Ok(m.view(seat))
    }

    /// Issues a single-use, expiring code that moves `token`'s seat to another
    /// device. Generating a fresh code replaces any pending code for that seat.
    pub fn handoff(&mut self, code: &str, token: &str, now_ms: u64) -> Result<Handoff, String> {
        self.prune_handoffs(now_ms);
        let (match_code, seat) = if let Some(t) = self.tournaments.get(code) {
            let seat = t.seat_of(token)?;
            if t.ended {
                return Err(ENDED.to_owned());
            }
            (t.code.clone(), seat)
        } else {
            let m = self.matches.get(code).ok_or("No match with that code")?;
            let seat = m.seat_of(token)?;
            if m.ended {
                return Err(ENDED.to_owned());
            }
            (m.code.clone(), seat)
        };
        self.handoffs.retain(|_, h| !(h.match_code == match_code && h.seat == seat));
        let handoff_code = self.new_handoff_code();
        self.handoffs.insert(
            handoff_code.clone(),
            PendingHandoff { match_code, seat, expires_ms: now_ms.saturating_add(HANDOFF_MS) },
        );
        Ok(Handoff { code: handoff_code, expires_in: HANDOFF_SECONDS })
    }

    /// Claims a seat using a single-use handoff code, rotating the seat's token
    /// so the previous device signs out cleanly on its next poll.
    pub fn claim(&mut self, code: &str, now_ms: u64) -> Result<Session, String> {
        self.prune_handoffs(now_ms);
        let key: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
        let pending = self.handoffs.remove(&key).ok_or("That switch code is invalid or expired")?;
        let new_token = self.token();
        if let Some(t) = self.tournaments.get_mut(&pending.match_code) {
            if t.ended {
                return Err(ENDED.to_owned());
            }
            let seat_entry =
                t.seats.get_mut(pending.seat.index()).filter(|s| !s.bot).ok_or("That seat is no longer available")?;
            let old = std::mem::replace(&mut seat_entry.token, new_token.clone());
            seat_entry.previous_token = Some(old);
            t.bump();
            return Ok(Session { code: t.code.clone(), token: new_token, seat: pending.seat });
        }
        let m = self.matches.get_mut(&pending.match_code).ok_or("No match with that code")?;
        if m.ended {
            return Err(ENDED.to_owned());
        }
        let seat_entry =
            m.seats.get_mut(pending.seat.index()).filter(|s| !s.bot).ok_or("That seat is no longer available")?;
        let old = std::mem::replace(&mut seat_entry.token, new_token.clone());
        seat_entry.previous_token = Some(old);
        m.bump();
        Ok(Session { code: m.code.clone(), token: new_token, seat: pending.seat })
    }

    /// The host ends the match for everyone, in the lobby or mid-game.
    pub fn end(&mut self, code: &str, token: &str) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get_mut(code) {
            let seat = t.seat_of(token)?;
            if seat != t.host_seat() {
                return Err("Only the host can end the tournament".to_owned());
            }
            if !t.ended {
                t.ended = true;
                t.bump();
            }
            let view = t.view(seat, None);
            self.handoffs.retain(|_, h| h.match_code != code);
            return Ok(view);
        }
        let m = self.matches.get_mut(code).ok_or("No match with that code")?;
        let seat = m.seat_of(token)?;
        if seat != PlayerId(0) {
            return Err("Only the host can end the match".to_owned());
        }
        if !m.ended {
            m.ended = true;
            m.undo = None;
            m.bump();
        }
        let view = m.view(seat);
        self.handoffs.retain(|_, h| h.match_code != code);
        Ok(view)
    }

    /// Withdraws bot trade offers left unanswered for [`BOT_OFFER_MS`],
    /// and lets those bots play on. `now_ms` is Unix time in milliseconds;
    /// returns the codes and new versions of matches that changed.
    pub fn expire_bot_offers(&mut self, now_ms: u64) -> Vec<(String, u64)> {
        let mut changed = Vec::new();
        for (code, m) in self.matches.iter_mut() {
            if m.is_over() || m.game.is_none() {
                m.bot_offer = None;
                continue;
            }
            let Some((from, seq)) = m.open_bot_offer() else {
                m.bot_offer = None;
                continue;
            };
            match m.bot_offer {
                Some((seen, since)) if seen == seq => {
                    if now_ms.saturating_sub(since) < BOT_OFFER_MS {
                        continue;
                    }
                    let game = m.game.as_mut().expect("an open offer is in a game");
                    let _ = game.apply(from, Action::CancelTrade, &mut m.rng);
                    m.bot_offer = None;
                    m.undo = None;
                    m.play_bots();
                    m.bump();
                    changed.push((code.clone(), m.version));
                }
                _ => m.bot_offer = Some((seq, now_ms)),
            }
        }
        for (code, t) in self.tournaments.iter_mut() {
            if t.expire_bot_offers(now_ms) {
                changed.push((code.clone(), t.version));
            }
        }
        changed
    }

    /// Stamps newly-active matches and prunes ended or finished matches idle
    /// for [`MATCH_RETENTION_MS`]. Returns codes removed.
    pub fn prune_stale(&mut self, now_ms: u64) -> Vec<String> {
        let mut stale = Vec::new();
        for (code, m) in self.matches.iter_mut() {
            if m.last_active_ms == 0 {
                m.last_active_ms = now_ms;
            } else if m.is_over() && now_ms.saturating_sub(m.last_active_ms) >= MATCH_RETENTION_MS {
                stale.push(code.clone());
            }
        }
        for code in &stale {
            self.matches.remove(code);
        }
        let mut stale_t = Vec::new();
        for (code, t) in self.tournaments.iter_mut() {
            if t.last_active_ms == 0 {
                t.last_active_ms = now_ms;
            } else if t.is_over() && now_ms.saturating_sub(t.last_active_ms) >= MATCH_RETENTION_MS {
                stale_t.push(code.clone());
            }
        }
        for code in &stale_t {
            self.tournaments.remove(code);
        }
        stale.extend(stale_t);
        self.prune_handoffs(now_ms);
        stale
    }

    /// Checks that `token` is seated in `code` and returns the match's
    /// current version without cloning [`Game`].
    pub fn poll_check(&self, code: &str, token: &str) -> Result<u64, String> {
        if let Some(t) = self.tournaments.get(code) {
            t.seat_of(token)?;
            return Ok(t.version);
        }
        let m = self.matches.get(code).ok_or("No match with that code")?;
        m.seat_of(token)?;
        Ok(m.version)
    }

    pub fn view(&self, code: &str, token: &str) -> Result<MatchView, String> {
        self.view_with_watch(code, token, None)
    }

    pub fn view_with_watch(&self, code: &str, token: &str, watch: Option<u32>) -> Result<MatchView, String> {
        if let Some(t) = self.tournaments.get(code) {
            return Ok(t.view(t.seat_of(token)?, watch));
        }
        let m = self.matches.get(code).ok_or("No match with that code")?;
        Ok(m.view(m.seat_of(token)?))
    }

    pub fn version(&self, code: &str) -> Option<u64> {
        self.matches.get(code).map(|m| m.version).or_else(|| self.tournaments.get(code).map(|t| t.version))
    }
}

fn clean_name(name: &str) -> Result<String, String> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    if name.is_empty() { Err("Enter a name".to_owned()) } else { Ok(name) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kings_cove_engine::{
        Phase, SetupPlacing, VertexId,
        balance::{Amount, MapShape, MapSize},
    };

    #[test]
    fn saved_island_sizes_keep_their_tiles_across_the_rename() {
        let read = |tag: &str| serde_json::from_str::<MapSize>(&format!("\"{tag}\"")).unwrap();
        let old: Vec<usize> = ["small", "medium", "large"].map(|t| read(t).tiles()).into();
        assert_eq!(old, [19, 37, 61], "names saved before the rename");
        for size in MapSize::ALL {
            assert_eq!(read(serde_json::to_string(&size).unwrap().trim_matches('"')), size);
        }
    }

    #[test]
    fn create_join_start_and_act_with_seat_tokens() {
        let mut store = Store::new(7);
        let host = store.create("Ada").unwrap();
        let lobby = store.view(&host.code, &host.token).unwrap();
        assert_eq!(lobby.settings.map_size, MapSize::default());
        let guest = store.join(&host.code.to_lowercase(), "Bo").unwrap();
        assert_eq!(guest.seat, PlayerId(1));
        assert!(store.start(&host.code, &guest.token).is_err(), "only the host starts");
        assert!(store.act(&host.code, &host.token, Action::EndTurn).is_err(), "no game before start");
        let view = store.start(&host.code, &host.token).unwrap();
        let game = view.game.unwrap();
        assert!(matches!(game.phase, Phase::Setup { .. }));
        assert_eq!(game.board.tiles.len(), MapSize::default().tiles());
        assert!(store.join(&host.code, "Cy").is_err(), "no joining a started match");

        // The guest may not act on the host's turn; a forged token is refused.
        assert!(store.act(&host.code, &guest.token, Action::SetupBuilding(VertexId(0))).is_err());
        assert!(store.act(&host.code, "forged", Action::SetupBuilding(VertexId(0))).is_err());
        let before = store.version(&host.code).unwrap();
        store.act(&host.code, &host.token, Action::SetupBuilding(VertexId(0))).unwrap();
        assert_eq!(store.version(&host.code).unwrap(), before + 1);

        // Reconnecting with the token gives the same seat and state.
        let resumed = store.view(&host.code, &guest.token).unwrap();
        assert_eq!(resumed.seat, PlayerId(1));
        assert_eq!(resumed.players, vec!["Ada".to_owned(), "Bo".to_owned()]);
    }

    #[test]
    fn only_the_host_ends_a_match_and_it_stays_ended() {
        let mut store = Store::new(3);
        let host = store.create("Ada").unwrap();
        let guest = store.join(&host.code, "Bo").unwrap();
        store.start(&host.code, &host.token).unwrap();
        assert!(store.end(&host.code, &guest.token).is_err(), "only the host ends it");
        let before = store.version(&host.code).unwrap();
        assert!(store.end(&host.code, &host.token).unwrap().ended);
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");
        assert!(store.view(&host.code, &guest.token).unwrap().ended);
        assert!(store.act(&host.code, &host.token, Action::SetupBuilding(VertexId(0))).is_err());
        assert!(store.join(&host.code, "Cy").is_err());
    }

    /// A configure request of `token`'s seat in `code` changing what `edit` sets.
    fn change(code: &str, token: &str, edit: impl FnOnce(&mut ConfigureRequest)) -> ConfigureRequest {
        let mut request = ConfigureRequest::new(code.to_owned(), token.to_owned());
        edit(&mut request);
        request
    }

    #[test]
    fn only_the_host_configures_an_unstarted_match() {
        let mut store = Store::new(5);
        let host = store.create("Ada").unwrap();
        let guest = store.join(&host.code, "Bo").unwrap();
        let set_size = |token: &str, size: MapSize| change(&host.code, token, |c| c.map_size = Some(size));
        assert!(store.configure(&set_size(&guest.token, MapSize::Large)).is_err(), "only the host");
        let before = store.version(&host.code).unwrap();
        let view = store.configure(&set_size(&host.token, MapSize::Small)).unwrap();
        assert_eq!(
            (view.settings.map_size, view.settings.map_shape),
            (MapSize::Small, MapShape::default()),
            "absent fields stay"
        );
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");
        let view = store
            .configure(&change(&host.code, &host.token, |c| {
                c.map_size = Some(MapSize::Large);
                c.map_shape = Some(MapShape::Hex);
                c.shrines = Some(Amount::Many);
                c.mines = Some(Amount::Few);
            }))
            .unwrap();
        assert_eq!(view.settings.map_size, MapSize::Large);
        let seen = store.view(&host.code, &guest.token).unwrap();
        assert_eq!(
            (
                seen.settings.map_size,
                seen.settings.map_shape,
                seen.settings.shrines,
                seen.settings.mines,
                seen.settings.mills,
                seen.random
            ),
            (MapSize::Large, MapShape::Hex, Amount::Many, Amount::Few, Amount::Off, false)
        );
        let started = store.start(&host.code, &host.token).unwrap().game.unwrap();
        assert_eq!(started.board.tiles.len(), MapSize::Large.tiles());
        let tiles = MapSize::Large.tiles();
        assert_eq!(started.structures.len(), Amount::Many.count(tiles) + Amount::Few.count(tiles));
        assert!(store.configure(&set_size(&host.token, MapSize::ExtraSmall)).is_err(), "not after the start");

        let other = store.create("Cy").unwrap();
        store.end(&other.code, &other.token).unwrap();
        let late = change(&other.code, &other.token, |c| c.map_size = Some(MapSize::ExtraSmall));
        assert!(store.configure(&late).is_err(), "not once ended");
    }

    #[test]
    fn random_settings_are_drawn_at_the_start_to_suit_the_players() {
        for players in balance::MIN_PLAYERS..=balance::MAX_PLAYERS {
            for seed in 0..12 {
                let mut store = Store::new(seed);
                let host = store.create("Ada").unwrap();
                for _ in 1..players {
                    store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
                }
                store.configure(&change(&host.code, &host.token, |c| c.random = Some(true))).unwrap();
                let view = store.start(&host.code, &host.token).unwrap();
                let game = view.game.as_ref().unwrap();
                assert!(view.random);
                assert!(MapSize::for_players(players).contains(&view.settings.map_size), "{players} players");
                match view.settings.map_shape {
                    MapShape::Wild | MapShape::Hex => {
                        assert_eq!(game.board.tiles.len(), view.settings.map_size.tiles());
                    }
                    MapShape::Isles => {
                        assert_eq!(game.home_islands.len(), players);
                        assert!(game.board.tiles.len() >= balance::MIN_PRODUCTIVE_TILES);
                    }
                }
                let tiles = game.board.tiles.len();
                let structures = view.settings.shrines.count(tiles)
                    + view.settings.mines.count(tiles)
                    + view.settings.mills.count(tiles);
                assert_eq!(game.structures.len(), structures);
            }
        }
    }

    #[test]
    fn reactions_are_numbered_and_trimmed() {
        let mut store = Store::new(9);
        let host = store.create("Ada").unwrap();
        let guest = store.join(&host.code, "Bo").unwrap();
        let first = store.react(&host.code, &host.token, Reaction::ALL[0]).unwrap();
        assert_eq!(first.reactions, vec![SentReaction { seq: 1, seat: PlayerId(0), reaction: Reaction::ALL[0] }]);
        assert!(store.react(&host.code, "forged", Reaction::ALL[1]).is_err());
        let before = store.version(&host.code).unwrap();
        let seen = store.react(&host.code, &guest.token, Reaction::ALL[1]).unwrap();
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");
        assert_eq!(
            seen.reactions.iter().map(|r| (r.seq, r.seat)).collect::<Vec<_>>(),
            [(1, PlayerId(0)), (2, PlayerId(1))]
        );
        assert_eq!(store.view(&host.code, &host.token).unwrap().reactions, seen.reactions);
        // A seat may react again at once; only the latest are kept.
        for _ in 0..RECENT_REACTIONS + 2 {
            store.react(&host.code, &host.token, Reaction::ALL[2]).unwrap();
        }
        let kept = store.view(&host.code, &guest.token).unwrap().reactions;
        assert_eq!(kept.len(), RECENT_REACTIONS);
        assert_eq!(kept.last().unwrap().seq, RECENT_REACTIONS as u64 + 4);
        assert!(kept.windows(2).all(|w| w[1].seq == w[0].seq + 1), "oldest first");
        store.end(&host.code, &host.token).unwrap();
        assert!(store.react(&host.code, &guest.token, Reaction::ALL[0]).is_err(), "not once ended");
    }

    #[test]
    fn store_round_trips_through_json() {
        let mut store = Store::new(1);
        let host = store.create("Ada").unwrap();
        store
            .configure(&change(&host.code, &host.token, |c| {
                c.map_size = Some(MapSize::Small);
                c.map_shape = Some(MapShape::Hex);
                c.shrines = Some(Amount::Few);
                c.mines = Some(Amount::Many);
                c.mills = Some(Amount::Few);
            }))
            .unwrap();
        store.join(&host.code, "Bo").unwrap();
        store.start(&host.code, &host.token).unwrap();
        let saved = serde_json::to_string(&store).unwrap();
        let restored: Store = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.view(&host.code, &host.token).unwrap(), store.view(&host.code, &host.token).unwrap());
    }

    #[test]
    fn the_host_adds_bots_of_any_style_that_play_their_own_setup() {
        let mut store = Store::new(11);
        let host = store.create("Ada").unwrap();
        let guest = store.join(&host.code, "Bot 1").unwrap();
        assert!(store.add_bot(&host.code, &guest.token, Style::Balanced).is_err(), "only the host");
        let before = store.version(&host.code).unwrap();
        let view = store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        assert_eq!(view.players, ["Ada", "Bot 1", "Bot 2"], "the first free name");
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");
        let view = store.add_bot(&host.code, &host.token, Style::Ruthless).unwrap();
        assert_eq!(view.players[3], "Ruthless Bot 1");
        assert!(store.add_bot(&host.code, &host.token, Style::Friendly).is_err(), "no more than four seats");

        let other = store.create("Cy").unwrap();
        store.add_bot(&other.code, &other.token, Style::Friendly).unwrap();
        let setup = store.start(&other.code, &other.token).unwrap().game.unwrap();
        let v = setup.setup_vertices(PlayerId(0))[0];
        store.act(&other.code, &other.token, Action::SetupBuilding(v)).unwrap();
        let e = setup.board.vertex(v).edges[0];
        let after = store.act(&other.code, &other.token, Action::SetupRoad(e)).unwrap().game.unwrap();
        // Snake order 0, 1, 1, 0: the bot placed both its buildings at once.
        assert_eq!(after.phase, Phase::Setup { step: 3, placing: SetupPlacing::Building });
        assert_eq!(after.current, PlayerId(0));
        assert_eq!(after.buildings.iter().flatten().filter(|b| b.owner == PlayerId(1)).count(), 2);
        assert!(store.add_bot(&other.code, &other.token, Style::Balanced).is_err(), "not after the start");
    }

    /// A match of a person and a bot, set up, on the bot's turn, rolled:
    /// the bot has only wood, short of everything it would build, and has
    /// just offered the person some for what it lacks.
    fn bot_offers_the_host(seed: u64) -> (Store, Session) {
        let mut store = Store::new(seed);
        let host = store.create("Ada").unwrap();
        store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        let mut game = store.start(&host.code, &host.token).unwrap().game.unwrap();
        while matches!(game.phase, Phase::Setup { .. }) {
            let v = game.setup_vertices(PlayerId(0))[0];
            game = store.act(&host.code, &host.token, Action::SetupBuilding(v)).unwrap().game.unwrap();
            let e = game.setup_edges(PlayerId(0))[0];
            game = store.act(&host.code, &host.token, Action::SetupRoad(e)).unwrap().game.unwrap();
        }
        let m = store.matches.get_mut(&host.code).unwrap();
        let g = m.game.as_mut().unwrap();
        g.current = PlayerId(1);
        g.players[0].resources = balance::res(5, 5, 5, 5);
        g.players[1].resources = balance::res(3, 0, 0, 0);
        m.play_bots();
        let offer = m.game.as_ref().unwrap().trade.clone().expect("the bot offers a trade");
        assert_eq!((offer.from, offer.to), (PlayerId(1), Some(PlayerId(0))));
        (store, host)
    }

    #[test]
    fn a_bot_waits_on_its_offer_and_plays_on_once_it_is_answered() {
        let (mut store, host) = bot_offers_the_host(4);
        assert_eq!(store.view(&host.code, &host.token).unwrap().game.unwrap().current, PlayerId(1), "it waits");
        let after = store.act(&host.code, &host.token, Action::AcceptTrade).unwrap().game.unwrap();
        assert!(after.events.iter().any(|e| matches!(e.event, Event::Traded { from: PlayerId(1), .. })), "traded");
        assert_eq!((after.current, after.trade), (PlayerId(0), None), "the bot finished its turn");
    }

    #[test]
    fn a_bot_takes_a_counter_to_its_offer_it_finds_worth_it_and_plays_on() {
        let (mut store, host) = bot_offers_the_host(4);
        let offer = store.view(&host.code, &host.token).unwrap().game.unwrap().trade.unwrap();
        assert_eq!(offer.give, balance::res(1, 0, 0, 0), "it offers one wood");
        let (give, want) = (balance::res(2, 0, 0, 0), offer.want);
        let after = store.act(&host.code, &host.token, Action::CounterTrade { give, want }).unwrap().game.unwrap();
        let traded = Event::Traded { from: PlayerId(1), to: PlayerId(0), give, want };
        assert!(after.events.iter().any(|e| e.event == traded), "traded on the counter");
        assert_eq!((after.current, after.trade), (PlayerId(0), None), "the bot finished its turn");
    }

    #[test]
    fn a_bot_withdraws_an_offer_left_unanswered_and_plays_on() {
        let (mut store, host) = bot_offers_the_host(4);
        let before = store.version(&host.code).unwrap();
        assert!(store.expire_bot_offers(1_000).is_empty(), "the server first sees the offer");
        assert!(store.expire_bot_offers(1_000 + BOT_OFFER_MS - 1).is_empty());
        assert_eq!(store.version(&host.code).unwrap(), before);
        assert!(!store.expire_bot_offers(1_000 + BOT_OFFER_MS).is_empty());
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");
        let after = store.view(&host.code, &host.token).unwrap().game.unwrap();
        assert_eq!((after.current, after.trade), (PlayerId(0), None), "withdrawn, and the bot finished its turn");
        assert_eq!(after.players[1].resources.wood, 3);
        assert!(store.expire_bot_offers(10 * BOT_OFFER_MS).is_empty(), "nothing left to withdraw");
    }

    #[test]
    fn stale_ended_matches_are_pruned_after_retention() {
        let mut store = Store::new(19);
        let active = store.create("Ada").unwrap();
        let ended = store.create("Bo").unwrap();
        store.end(&ended.code, &ended.token).unwrap();
        assert!(store.prune_stale(1_000).is_empty(), "stamps last_active_ms first");
        assert!(store.prune_stale(1_000 + MATCH_RETENTION_MS - 1).is_empty());
        let removed = store.prune_stale(1_000 + MATCH_RETENTION_MS);
        assert_eq!(removed, vec![ended.code.clone()]);
        assert!(!store.matches.contains_key(&ended.code));
        assert!(store.matches.contains_key(&active.code), "active match stays");
    }

    #[test]
    fn a_practice_match_starts_mid_game_and_its_rival_passes_straight_back() {
        for seed in 0..20 {
            let mut store = Store::new(seed);
            let me = store.practice("Ada").unwrap();
            let game = store.view(&me.code, &me.token).unwrap().game.unwrap();
            assert_eq!((game.phase, game.current), (Phase::Playing, PlayerId(0)));
            assert!(game.has_city(PlayerId(0)));
            for (p, expected) in [(PlayerId(0), 3), (PlayerId(1), 2)] {
                let units: Vec<_> = game.units.iter().filter(|u| u.owner == p).collect();
                assert_eq!(units.len(), expected, "seed {seed}");
                assert!(units.iter().all(|u| u.ready() == (p == PlayerId(0))));
            }
            let mine = game
                .units
                .iter()
                .find(|u| u.owner == PlayerId(0) && u.kind == kings_cove_engine::UnitKind::Knight)
                .unwrap()
                .tile;
            let theirs = game
                .units
                .iter()
                .find(|u| u.owner == PlayerId(1) && u.kind == kings_cove_engine::UnitKind::Knight)
                .unwrap()
                .tile;
            assert!(game.board.are_adjacent(mine, theirs), "seed {seed}: a rival knight to attack");

            let passed = store.act(&me.code, &me.token, Action::EndTurn).unwrap().game.unwrap();
            assert_eq!((passed.current, passed.round), (PlayerId(0), 2), "seed {seed}");
        }
    }

    /// A practice match with a road the host can build.
    fn ready_practice(seed: u64) -> (Store, Session, kings_cove_engine::EdgeId) {
        let mut store = Store::new(seed);
        let me = store.practice("Ada").unwrap();
        let game = store.view(&me.code, &me.token).unwrap().game.unwrap();
        let edge = (0..game.roads.len())
            .map(|i| kings_cove_engine::EdgeId(i as _))
            .find(|&e| game.can_build_road(PlayerId(0), e).is_ok())
            .expect("a road to build");
        (store, me, edge)
    }

    #[test]
    fn a_built_road_can_be_taken_back_once() {
        let (mut store, me, edge) = ready_practice(1);
        let before = store.view(&me.code, &me.token).unwrap();
        assert!(!before.can_undo, "nothing taken yet");
        let built = store.act(&me.code, &me.token, Action::BuildRoad(edge)).unwrap();
        assert!(built.can_undo);
        assert_ne!(
            built.game.as_ref().unwrap().players[0].resources,
            before.game.as_ref().unwrap().players[0].resources
        );
        let back = store.undo(&me.code, &me.token).unwrap();
        assert!(!back.can_undo);
        let (g, b) = (back.game.unwrap(), before.game.unwrap());
        assert_eq!(g.players[0].resources, b.players[0].resources);
        assert_eq!(g.roads, b.roads);
        assert!(g.event_seq >= built.game.unwrap().event_seq, "the counter never runs backwards");
        assert!(store.undo(&me.code, &me.token).is_err(), "only once");
        let again = store.act(&me.code, &me.token, Action::BuildRoad(edge)).unwrap().game.unwrap();
        assert!(again.events.last().unwrap().seq > g.event_seq, "fresh events get fresh numbers");
    }

    #[test]
    fn only_the_latest_plain_action_is_undoable() {
        let (mut store, me, edge) = ready_practice(1);
        store.act(&me.code, &me.token, Action::BuildRoad(edge)).unwrap();
        let traded = store
            .act(
                &me.code,
                &me.token,
                Action::TradeWithBank {
                    give: kings_cove_engine::Resource::Food,
                    get: kings_cove_engine::Resource::Iron,
                },
            )
            .unwrap();
        assert!(traded.can_undo);
        let back = store.undo(&me.code, &me.token).unwrap().game.unwrap();
        assert!(back.roads[edge.index()].is_some(), "the road before it stays");
        assert!(!store.view(&me.code, &me.token).unwrap().can_undo);
        let ended = store.act(&me.code, &me.token, Action::EndTurn).unwrap();
        assert!(!ended.can_undo);
        assert!(store.undo(&me.code, &me.token).is_err());
    }

    #[test]
    fn match_view_redacts_unrevealed_items() {
        let (store, me, _) = ready_practice(7);
        let internal = store.matches[&me.code].game.as_ref().unwrap();
        assert!(internal.items.iter().any(|i| !i.revealed && i.kind.is_some()), "server knows hidden item kinds");
        let view = store.view(&me.code, &me.token).unwrap().game.unwrap();
        assert!(
            view.items.iter().filter(|i| !i.revealed).all(|i| i.kind.is_none()),
            "client MatchView redacts hidden item kinds"
        );
    }

    #[test]
    fn another_seat_cannot_undo() {
        let (mut store, me, edge) = ready_practice(1);
        let rival = store.matches[&me.code].seats[1].token.clone();
        store.act(&me.code, &me.token, Action::BuildRoad(edge)).unwrap();
        assert!(!store.view(&me.code, &rival).unwrap().can_undo);
        assert!(store.undo(&me.code, &rival).is_err());
        assert!(store.undo(&me.code, "forged").is_err());
        assert!(store.undo(&me.code, &me.token).is_ok(), "still the host's to take back");
    }

    #[test]
    fn undo_after_group_move_restores_all_moved_units() {
        use kings_cove_engine::{Unit, UnitId, UnitKind};

        let (mut store, me, _) = ready_practice(5);
        let (origin, dest, u1, u2, u3) = {
            let g = store.matches.get_mut(&me.code).unwrap().game.as_mut().unwrap();
            g.items.clear();
            g.robbers.clear();
            let origin = g.board.tiles.iter().find(|t| t.neighbors.len() == 6).unwrap().id;
            let dest = g.board.tile(origin).neighbors[0];
            g.units.retain(|u| u.tile != origin && u.tile != dest);

            let mut a1 = Unit::new(UnitId(901), PlayerId(0), UnitKind::Archer, origin);
            a1.ap = 2;
            let mut a2 = Unit::new(UnitId(902), PlayerId(0), UnitKind::Archer, origin);
            a2.ap = 2;
            let mut k1 = Unit::new(UnitId(903), PlayerId(0), UnitKind::Knight, origin);
            k1.ap = 2;
            g.units.push(a1);
            g.units.push(a2);
            g.units.push(k1);
            (origin, dest, UnitId(901), UnitId(902), UnitId(903))
        };

        // Move 2 archers together, then undo: BOTH archers must return to `origin` with original AP.
        let moved_archers =
            store.act(&me.code, &me.token, Action::MoveUnits { units: vec![u1, u2], to: dest }).unwrap();
        assert!(moved_archers.can_undo);
        let g_after = moved_archers.game.unwrap();
        assert_eq!(g_after.unit(u1).unwrap().tile, dest);
        assert_eq!(g_after.unit(u2).unwrap().tile, dest);
        assert_eq!(g_after.unit(u3).unwrap().tile, origin);

        let undone = store.undo(&me.code, &me.token).unwrap();
        assert!(!undone.can_undo);
        let g_back = undone.game.unwrap();
        assert_eq!(g_back.unit(u1).unwrap().tile, origin);
        assert_eq!(g_back.unit(u2).unwrap().tile, origin);
        assert_eq!(g_back.unit(u1).unwrap().ap, 2);
        assert_eq!(g_back.unit(u2).unwrap().ap, 2);
        assert_eq!(g_back.unit(u1).unwrap().move_anchor, None);
        assert_eq!(g_back.unit(u2).unwrap().move_anchor, None);

        // Also works for a 3-unit mixed stack (2 Archers + 1 Knight) -> all 3 undo together.
        let moved_all =
            store.act(&me.code, &me.token, Action::MoveUnits { units: vec![u1, u2, u3], to: dest }).unwrap();
        assert!(moved_all.can_undo);
        let undone_all = store.undo(&me.code, &me.token).unwrap().game.unwrap();
        assert_eq!(undone_all.unit(u1).unwrap().tile, origin);
        assert_eq!(undone_all.unit(u2).unwrap().tile, origin);
        assert_eq!(undone_all.unit(u3).unwrap().tile, origin);
        assert_eq!(undone_all.unit(u3).unwrap().ap, 2);
    }

    #[test]
    fn handoff_moves_a_seat_rotates_its_token_and_is_single_use() {
        let mut store = Store::new(23);
        let host = store.create("Ada").unwrap();
        let guest = store.join(&host.code, "Bo").unwrap();
        store.start(&host.code, &host.token).unwrap();

        assert!(store.handoff(&host.code, "forged", 1_000).is_err());
        let handoff = store.handoff(&host.code, &guest.token, 1_000).unwrap();
        assert_eq!(handoff.code.len(), HANDOFF_LEN);
        assert_eq!(handoff.expires_in, HANDOFF_SECONDS);

        let before = store.version(&host.code).unwrap();
        let spaced = format!(" {} ", handoff.code.to_lowercase());
        let moved = store.claim(&spaced, 2_000).unwrap();
        assert_eq!(moved.code, guest.code);
        assert_eq!(moved.seat, guest.seat);
        assert_ne!(moved.token, guest.token, "token rotates on claim");
        assert_eq!(store.version(&host.code).unwrap(), before + 1, "waiting polls wake");

        // Old device learns it moved; new device holds the seat; code cannot be reused.
        assert_eq!(store.poll_check(&host.code, &guest.token).unwrap_err(), MOVED);
        assert_eq!(store.view(&host.code, &guest.token).unwrap_err(), MOVED);
        assert_eq!(store.view(&host.code, &moved.token).unwrap().seat, PlayerId(1));
        assert!(store.claim(&handoff.code, 2_500).is_err(), "single-use");
        // Host seat is untouched.
        assert_eq!(store.view(&host.code, &host.token).unwrap().seat, PlayerId(0));
    }

    #[test]
    fn handoff_code_expires_replaces_earlier_one_and_clears_on_end() {
        let mut store = Store::new(29);
        let host = store.create("Ada").unwrap();
        store.join(&host.code, "Bo").unwrap();
        store.start(&host.code, &host.token).unwrap();

        let first = store.handoff(&host.code, &host.token, 1_000).unwrap();
        let second = store.handoff(&host.code, &host.token, 2_000).unwrap();
        assert!(store.claim(&first.code, 2_500).is_err(), "replaced by newer code");
        assert!(store.claim(&second.code, 2_000 + HANDOFF_MS).is_err(), "expired");

        let third = store.handoff(&host.code, &host.token, 500_000).unwrap();
        store.end(&host.code, &host.token).unwrap();
        assert!(store.claim(&third.code, 500_500).is_err(), "match ended");
        assert!(store.handoff(&host.code, &host.token, 500_500).is_err(), "no handoff once ended");
    }

    #[test]
    fn six_player_tournament_runs_three_qualifiers_into_three_player_final() {
        let mut store = Store::new(41);
        let host = store.create_tournament("Ada").unwrap();
        let mut sessions = vec![host.clone()];
        for name in ["Bo", "Cy", "Di", "Ed", "Fi"] {
            sessions.push(store.join(&host.code, name).unwrap());
        }
        // Host configures map shape.
        let mut cfg = ConfigureRequest::new(host.code.clone(), host.token.clone());
        cfg.map_shape = Some(MapShape::Hex);
        let lobby = store.configure(&cfg).unwrap();
        let tv = lobby.tournament.as_ref().unwrap();
        assert_eq!(tv.config.map_shape, MapShape::Hex);

        let started = store.start(&host.code, &host.token).unwrap();
        let tv = started.tournament.as_ref().unwrap();
        assert!(tv.started);
        assert_eq!(tv.rounds.len(), 2);
        assert_eq!(tv.rounds[0].pods.len(), 3);
        assert_eq!(tv.rounds[1].pods.len(), 1);
        assert!(!tv.can_start_next_round);
        // Each Round 1 pod is 2 players on ExtraSmall.
        for pod in &tv.rounds[0].pods {
            assert_eq!(pod.players.len(), 2);
            let s = pod.settings.unwrap();
            assert_eq!(s.map_size, MapSize::ExtraSmall);
        }

        // Cannot start next round before all 3 maps finish.
        assert!(store.next_round(&host.code, &host.token).is_err());

        // Spectate another pod.
        let other_pod_id = tv.rounds[0].pods.iter().find(|p| Some(p.id) != tv.my_pod).unwrap().id;
        let spec = store.view_with_watch(&host.code, &host.token, Some(other_pod_id)).unwrap();
        assert!(spec.tournament.as_ref().unwrap().spectating);
        assert_eq!(spec.tournament.as_ref().unwrap().watching_pod, Some(other_pod_id));
        assert!(spec.game.is_some());

        // Forfeit one player in each Round 1 pod so all 3 pods finish.
        let round1_pods = tv.rounds[0].pods.clone();
        let mut expected_finalists = Vec::new();
        for pod in &round1_pods {
            let loser = pod.players[0].seat;
            let winner = pod.players[1].seat;
            expected_finalists.push(winner);
            let s = &sessions[loser.index()];
            store.act(&host.code, &s.token, Action::Forfeit).unwrap();
        }

        // All Round 1 pods finished: host can now start the Final.
        let ready = store.view(&host.code, &host.token).unwrap();
        assert!(ready.tournament.as_ref().unwrap().can_start_next_round);
        // Non-host cannot advance.
        assert!(store.next_round(&host.code, &sessions[1].token).is_err());

        let final_view = store.next_round(&host.code, &host.token).unwrap();
        let ftv = final_view.tournament.as_ref().unwrap();
        assert_eq!(ftv.current_round, 1);
        let final_pod = &ftv.rounds[1].pods[0];
        assert_eq!(final_pod.players.len(), 3);
        let fs = final_pod.settings.unwrap();
        assert_eq!(fs.map_size, MapSize::Medium);
        let actual_finalists: Vec<PlayerId> = final_pod.players.iter().map(|p| p.seat).collect();
        assert_eq!(actual_finalists, expected_finalists);

        // First finalist forfeits in 3p final -> game continues with 2 remaining!
        store.act(&host.code, &sessions[expected_finalists[0].index()].token, Action::Forfeit).unwrap();
        let mid_final = store.view(&host.code, &host.token).unwrap();
        assert_eq!(mid_final.tournament.as_ref().unwrap().champion, None);

        // Second finalist forfeits -> third finalist is champion!
        store.act(&host.code, &sessions[expected_finalists[1].index()].token, Action::Forfeit).unwrap();
        let done = store.view(&host.code, &host.token).unwrap();
        assert_eq!(done.tournament.as_ref().unwrap().champion, Some(expected_finalists[2]));
    }

    #[test]
    fn tournament_leave_hands_seat_to_bot_and_odd_counts_use_three_player_pod() {
        let mut store = Store::new(53);
        let host = store.create_tournament("Ada").unwrap();
        let p1 = store.join(&host.code, "Bo").unwrap();
        for _ in 0..3 {
            store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        }
        // 5 players -> Round 1: [3, 2], Final: [2].
        let started = store.start(&host.code, &host.token).unwrap();
        let tv = started.tournament.as_ref().unwrap();
        assert_eq!(tv.rounds[0].pods.len(), 2);
        assert_eq!(tv.rounds[0].pods[0].players.len(), 3);
        assert_eq!(tv.rounds[0].pods[1].players.len(), 2);

        // Both humans leave: bots take over their seats and finish Round 1 on their own!
        store.leave(&host.code, &p1.token).unwrap();
        store.leave(&host.code, &host.token).unwrap();
        let after = store.view(&host.code, &host.token).unwrap();
        let tv = after.tournament.as_ref().unwrap();
        assert!(tv.entrant_bots[0].is_some());
        assert!(tv.entrant_bots[1].is_some());
        assert!(tv.can_start_next_round, "all-bot pods finished automatically");
    }

    #[test]
    fn host_can_rename_self_in_match_and_tournament_lobbies() {
        let mut store = Store::new(99);
        let match_sess = store.create("Host").unwrap();
        let guest = store.join(&match_sess.code, "Bo").unwrap();

        let mut req = ConfigureRequest::new(match_sess.code.clone(), match_sess.token.clone());
        req.host_name = Some("Ada".to_owned());
        let view = store.configure(&req).unwrap();
        assert_eq!(view.players[0], "Ada");

        // Non-host cannot use configure to rename.
        let mut bad_req = ConfigureRequest::new(match_sess.code.clone(), guest.token);
        bad_req.host_name = Some("Intruder".to_owned());
        assert!(store.configure(&bad_req).is_err());

        // Blank name is rejected.
        let mut empty_req = ConfigureRequest::new(match_sess.code, match_sess.token);
        empty_req.host_name = Some("   ".to_owned());
        assert!(store.configure(&empty_req).is_err());

        // Works for tournament lobbies too.
        let tourney_sess = store.create_tournament("Host").unwrap();
        let mut treq = ConfigureRequest::new(tourney_sess.code, tourney_sess.token);
        treq.host_name = Some("Cap".to_owned());
        let tview = store.configure(&treq).unwrap();
        assert_eq!(tview.players[0], "Cap");
    }

    #[test]
    fn multiplayer_clients_stay_synchronized_on_seasons_and_events_with_hidden_duration() {
        let mut store = Store::new(2026);
        let p0 = store.create("Alice").unwrap();
        let p1 = store.join(&p0.code, "Bob").unwrap();
        let p2 = store.join(&p0.code, "Cara").unwrap();
        store.start(&p0.code, &p0.token).unwrap();

        let tokens = [&p0.token, &p1.token, &p2.token];
        // Complete setup phase via authoritative server actions.
        loop {
            let v0 = store.view(&p0.code, &p0.token).unwrap();
            let g = v0.game.as_ref().unwrap();
            match g.phase {
                Phase::Setup { placing, .. } => {
                    let cur = g.current;
                    let tok = tokens[cur.index()];
                    let act = match placing {
                        kings_cove_engine::SetupPlacing::Building => Action::SetupBuilding(g.setup_vertices(cur)[0]),
                        kings_cove_engine::SetupPlacing::Road { .. } => Action::SetupRoad(g.setup_edges(cur)[0]),
                    };
                    store.act(&p0.code, tok, act).unwrap();
                }
                Phase::Playing => break,
                Phase::Finished { .. } => panic!("unexpected finish during setup"),
            }
        }

        // Server owns exact authoritative duration (4..=8), while every client MatchView redacts it to None.
        let server_dur = store.matches.get(&p0.code).unwrap().game.as_ref().unwrap().season.duration;
        assert!(server_dur.is_some_and(|d| (balance::SEASON_MIN_ROUNDS..=balance::SEASON_MAX_ROUNDS).contains(&d)));

        let mut saw_transition = false;
        let mut saw_approaching = false;
        for _ in 0..14 {
            for seat in 0..3 {
                let v0 = store.view(&p0.code, &p0.token).unwrap();
                let v1 = store.view(&p0.code, &p1.token).unwrap();
                let v2 = store.view(&p0.code, &p2.token).unwrap();
                let g0 = v0.game.as_ref().unwrap();
                let g1 = v1.game.as_ref().unwrap();
                let g2 = v2.game.as_ref().unwrap();

                assert_eq!(g0.season.duration, None, "seat 0 must not receive hidden duration");
                assert_eq!(g1.season.duration, None, "seat 1 must not receive hidden duration");
                assert_eq!(g2.season.duration, None, "seat 2 must not receive hidden duration");
                assert_eq!(g0.season, g1.season, "seat 0 & 1 seasonal state must stay synchronized");
                assert_eq!(g1.season, g2.season, "seat 1 & 2 seasonal state must stay synchronized");
                assert_eq!(g0.seasonal_modifiers(), g1.seasonal_modifiers());
                assert_eq!(g1.seasonal_modifiers(), g2.seasonal_modifiers());

                if g0.season.approaching {
                    saw_approaching = true;
                }
                if g0.season.current != kings_cove_engine::Season::Spring {
                    saw_transition = true;
                }
                if g0.winner().is_some() {
                    break;
                }
                let cur = g0.current;
                assert_eq!(cur.index(), seat);
                store.act(&p0.code, tokens[cur.index()], Action::EndTurn).unwrap();
            }
        }
        assert!(saw_approaching, "clients should see synchronized approaching warning");
        assert!(saw_transition, "clients should synchronize across seasonal transitions");
    }

    #[test]
    fn lobby_team_assignment_for_players_and_bots_enforces_permissions_and_two_team_minimum() {
        let mut store = Store::new(77);
        let host = store.create("Alice").unwrap();
        let guest = store.join(&host.code, "Bob").unwrap();

        // Default teams are distinct (1, 2) and bots get the next unoccupied teams (3, 4) and unique colors.
        let v = store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        assert_eq!(v.teams, vec![TeamId(1), TeamId(2), TeamId(3)]);
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White]);
        let v = store.add_bot(&host.code, &host.token, Style::Ruthless).unwrap();
        assert_eq!(v.teams, vec![TeamId(1), TeamId(2), TeamId(3), TeamId(4)]);
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White, PlayerColor::Purple]);

        // Guest can pick their own team (e.g. join Host on Team 1), without changing their color!
        let v = store.set_team(&host.code, &guest.token, None, TeamId(1)).unwrap();
        assert_eq!(v.teams[1], TeamId(1));
        assert_eq!(v.colors[1], PlayerColor::Blue, "changing team must never change player color");
        assert!(
            store.set_team(&host.code, &guest.token, Some(PlayerId(2)), TeamId(2)).is_err(),
            "non-host cannot change a bot's team"
        );

        // Host can assign bots (and any seat) to teams! Put everyone on Team 1 -> start must be rejected.
        store.set_team(&host.code, &host.token, Some(PlayerId(2)), TeamId(1)).unwrap();
        store.set_team(&host.code, &host.token, Some(PlayerId(3)), TeamId(1)).unwrap();
        assert!(
            store.start(&host.code, &host.token).is_err(),
            "cannot start when every player is on the same team"
        );

        // Assign bots to Team 2 for a 2v2 (Humans Team 1 vs Bots Team 2) and start!
        store.set_team(&host.code, &host.token, Some(PlayerId(2)), TeamId(2)).unwrap();
        let v = store.set_team(&host.code, &host.token, Some(PlayerId(3)), TeamId(2)).unwrap();
        assert_eq!(v.teams, vec![TeamId(1), TeamId(1), TeamId(2), TeamId(2)]);
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White, PlayerColor::Purple]);

        let started = store.start(&host.code, &host.token).unwrap();
        let g = started.game.as_ref().expect("game started");
        assert!(g.is_team_game());
        assert!(g.are_allies(PlayerId(0), PlayerId(1)));
        assert!(g.are_allies(PlayerId(2), PlayerId(3)));
        assert!(g.are_enemies(PlayerId(0), PlayerId(2)));
        assert_eq!(g.color_of(PlayerId(0)), PlayerColor::Red);
        assert_eq!(g.color_of(PlayerId(1)), PlayerColor::Blue);
        assert_eq!(g.color_of(PlayerId(2)), PlayerColor::White);
        assert_eq!(g.color_of(PlayerId(3)), PlayerColor::Purple);

        // Cannot change teams once the match has started.
        assert!(store.set_team(&host.code, &host.token, Some(PlayerId(0)), TeamId(4)).is_err());
    }

    #[test]
    fn host_can_change_bot_difficulty_inline_in_match_and_tournament_lobbies() {
        let mut store = Store::new(83);
        let host = store.create("Alice").unwrap();
        let guest = store.join(&host.code, "Bob").unwrap();

        let v = store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        assert_eq!(v.bots[2], Some(Style::Balanced));

        // Non-host cannot change bot difficulty, and host cannot change a human seat.
        assert!(store.set_bot_style(&host.code, &guest.token, PlayerId(2), Style::Ruthless).is_err());
        assert!(store.set_bot_style(&host.code, &host.token, PlayerId(1), Style::Ruthless).is_err());

        // Host updates Bot 1 to Ruthless, then Friendly.
        let v = store.set_bot_style(&host.code, &host.token, PlayerId(2), Style::Ruthless).unwrap();
        assert_eq!(v.bots[2], Some(Style::Ruthless));
        let v = store.set_bot_style(&host.code, &host.token, PlayerId(2), Style::Friendly).unwrap();
        assert_eq!(v.bots[2], Some(Style::Friendly));

        // Cannot change difficulty after starting.
        store.start(&host.code, &host.token).unwrap();
        assert!(store.set_bot_style(&host.code, &host.token, PlayerId(2), Style::Balanced).is_err());

        // Also works in tournament lobbies.
        let thost = store.create_tournament("Ada").unwrap();
        let tv = store.add_bot(&thost.code, &thost.token, Style::Balanced).unwrap();
        assert_eq!(tv.bots[1], Some(Style::Balanced));
        let tv = store.set_bot_style(&thost.code, &thost.token, PlayerId(1), Style::Ruthless).unwrap();
        assert_eq!(tv.bots[1], Some(Style::Ruthless));
    }

    #[test]
    fn active_player_broadcasts_ephemeral_activity_for_spectators() {
        let mut store = Store::new(91);
        let host = store.create("Alice").unwrap();
        let guest = store.join(&host.code, "Bob").unwrap();
        store.start(&host.code, &host.token).unwrap();

        let v_before = store.view(&host.code, &guest.token).unwrap();
        assert_eq!(v_before.activity, None);

        // Active seat (Alice = PlayerId(0)) broadcasts tapping tile 0 in Road mode.
        let (_, ver) = store
            .set_activity(&host.code, &host.token, Some(TileId(0)), ActivityKind::Road)
            .unwrap();
        assert!(ver > v_before.version);

        // Guest (Bob) receives Alice's live activity immediately on poll/view.
        let v_guest = store.view(&host.code, &guest.token).unwrap();
        let act = v_guest.activity.expect("guest should see active player's activity");
        assert_eq!(act.seat, PlayerId(0));
        assert_eq!(act.seq, 1);
        assert_eq!(act.focus, Some(TileId(0)));
        assert_eq!(act.kind, ActivityKind::Road);

        // Non-active seat (Bob) calling set_activity is ignored without bumping version.
        let (_, ver_noop) = store
            .set_activity(&host.code, &guest.token, Some(TileId(1)), ActivityKind::Outpost)
            .unwrap();
        assert_eq!(ver_noop, ver);
        assert_eq!(store.view(&host.code, &host.token).unwrap().activity.unwrap().seat, PlayerId(0));

        // Taking an action clears stale activity.
        let setup_v = store.view(&host.code, &host.token).unwrap().game.unwrap().setup_vertices(PlayerId(0))[0];
        let v_after = store.act(&host.code, &host.token, Action::SetupBuilding(setup_v)).unwrap();
        assert_eq!(v_after.activity, None);
    }

    #[test]
    fn remove_bot_enforces_host_permissions_preserves_colors_and_reuses_freed_slots() {
        let mut store = Store::new(99);
        let host = store.create("Alice").unwrap();
        let v = store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::Blue]);
        assert_eq!(v.teams, vec![TeamId(1), TeamId(2)]);

        // Guest joins after Bot 1 -> gets White and Team 3.
        let guest = store.join(&host.code, "Bob").unwrap();
        let v = store.view(&host.code, &host.token).unwrap();
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White]);
        assert_eq!(v.teams, vec![TeamId(1), TeamId(2), TeamId(3)]);

        // Non-host cannot remove a bot; host cannot remove a human.
        assert!(store.remove_bot(&host.code, &guest.token, PlayerId(1)).is_err());
        assert!(store.remove_bot(&host.code, &host.token, PlayerId(0)).is_err());
        assert!(store.remove_bot(&host.code, &host.token, PlayerId(2)).is_err());

        // Pending handoff for Bob (seat 2) shifts cleanly when Bot 1 (seat 1) is removed!
        let handoff = store.handoff(&host.code, &guest.token, 1_000).unwrap();

        // Host removes Bot 1 (Blue, Team 2). Bob keeps White and Team 3!
        let v = store.remove_bot(&host.code, &host.token, PlayerId(1)).unwrap();
        assert_eq!(v.players, vec!["Alice".to_owned(), "Bob".to_owned()]);
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::White]);
        assert_eq!(v.teams, vec![TeamId(1), TeamId(3)]);

        // Claiming Bob's handoff after the bot removal still lands on Bob's seat (now seat 1) with White!
        let claimed = store.claim(&handoff.code, 2_000).unwrap();
        assert_eq!(claimed.seat, PlayerId(1));
        let bv = store.view(&host.code, &claimed.token).unwrap();
        assert_eq!(bv.seat, PlayerId(1));
        assert_eq!(bv.colors[1], PlayerColor::White);
        assert_eq!(bv.teams[1], TeamId(3));

        // Next newly joined player gets the freed color (Blue) and unoccupied team (Team 2)!
        let carol = store.join(&host.code, "Carol").unwrap();
        let v = store.view(&host.code, &carol.token).unwrap();
        assert_eq!(v.colors, vec![PlayerColor::Red, PlayerColor::White, PlayerColor::Blue]);
        assert_eq!(v.teams, vec![TeamId(1), TeamId(3), TeamId(2)]);

        // Invalid team numbers are rejected.
        assert!(store.set_team(&host.code, &host.token, Some(PlayerId(0)), TeamId(0)).is_err());
        assert!(store.set_team(&host.code, &host.token, Some(PlayerId(0)), TeamId(5)).is_err());

        // Starting the match preserves every seat's distinct color and team, and blocks further bot removal.
        let v = store.add_bot(&host.code, &host.token, Style::Ruthless).unwrap();
        assert_eq!(v.colors[3], PlayerColor::Purple);
        assert_eq!(v.teams[3], TeamId(4));
        let started = store.start(&host.code, &host.token).unwrap();
        let g = started.game.as_ref().unwrap();
        assert_eq!(g.color_of(PlayerId(0)), PlayerColor::Red);
        assert_eq!(g.color_of(PlayerId(1)), PlayerColor::White);
        assert_eq!(g.color_of(PlayerId(2)), PlayerColor::Blue);
        assert_eq!(g.color_of(PlayerId(3)), PlayerColor::Purple);
        assert!(store.remove_bot(&host.code, &host.token, PlayerId(3)).is_err());
    }

    #[test]
    fn reconnecting_and_switching_devices_preserve_player_colors_and_teams() {
        let mut store = Store::new(105);
        let host = store.create("Alice").unwrap();
        let guest = store.join(&host.code, "Bob").unwrap();
        store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();

        // Bob joins Alice on Team 1 while keeping his unique Blue color.
        store.set_team(&host.code, &guest.token, None, TeamId(1)).unwrap();
        let started = store.start(&host.code, &host.token).unwrap();
        assert_eq!(started.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White]);
        assert_eq!(started.teams, vec![TeamId(1), TeamId(1), TeamId(3)]);

        // Reconnect Bob with existing token -> identical color & team.
        let reconnected = store.view(&host.code, &guest.token).unwrap();
        assert_eq!(reconnected.colors[1], PlayerColor::Blue);
        assert_eq!(reconnected.teams[1], TeamId(1));

        // Switch Bob to another device via handoff + claim -> identical color & team, old token rejected.
        let h = store.handoff(&host.code, &guest.token, 5_000).unwrap();
        let moved = store.claim(&h.code, 6_000).unwrap();
        assert_eq!(moved.seat, PlayerId(1));
        let moved_view = store.view(&host.code, &moved.token).unwrap();
        assert_eq!(moved_view.colors, vec![PlayerColor::Red, PlayerColor::Blue, PlayerColor::White]);
        assert_eq!(moved_view.teams, vec![TeamId(1), TeamId(1), TeamId(3)]);
        let g = moved_view.game.as_ref().unwrap();
        assert_eq!(g.color_of(PlayerId(1)), PlayerColor::Blue);
        assert_eq!(g.team_of(PlayerId(1)), TeamId(1));
    }

    #[test]
    fn legacy_saved_store_with_color_based_teams_loads_safely_and_deduplicates_colors() {
        let mut store = Store::new(111);
        let host = store.create("Alice").unwrap();
        store.join(&host.code, "Bob").unwrap();
        store.add_bot(&host.code, &host.token, Style::Balanced).unwrap();
        store.add_bot(&host.code, &host.token, Style::Ruthless).unwrap();
        store.set_team(&host.code, &host.token, Some(PlayerId(1)), TeamId(1)).unwrap();
        store.set_team(&host.code, &host.token, Some(PlayerId(2)), TeamId(2)).unwrap();
        store.set_team(&host.code, &host.token, Some(PlayerId(3)), TeamId(2)).unwrap();
        store.start(&host.code, &host.token).unwrap();

        // Rewrite serialized Store into legacy format (color strings in `"team"`, no `"color"` or `"team_id"`).
        let mut val = serde_json::to_value(&store).unwrap();
        let m = val["matches"][&host.code].as_object_mut().unwrap();
        let legacy = ["red", "red", "blue", "blue"];
        for (seat, &lt) in m["seats"].as_array_mut().unwrap().iter_mut().zip(&legacy) {
            let obj = seat.as_object_mut().unwrap();
            obj.remove("team_id");
            obj.remove("color");
            obj.insert("team".into(), serde_json::Value::String(lt.into()));
        }
        for (player, &lt) in m["game"]["players"].as_array_mut().unwrap().iter_mut().zip(&legacy) {
            let obj = player.as_object_mut().unwrap();
            obj.remove("team_id");
            obj.remove("color");
            obj.insert("team".into(), serde_json::Value::String(lt.into()));
        }
        let legacy_json = serde_json::to_string(&val).unwrap();

        let mut loaded: Store = serde_json::from_str(&legacy_json).expect("legacy store JSON should deserialize");
        loaded.sanitize_loaded();
        let v = loaded.view(&host.code, &host.token).unwrap();
        assert_eq!(v.teams, vec![TeamId(1), TeamId(1), TeamId(2), TeamId(2)]);
        let distinct_colors: std::collections::BTreeSet<PlayerColor> = v.colors.iter().copied().collect();
        assert_eq!(distinct_colors.len(), 4, "legacy saved match must give every player a unique color");
        let g = v.game.as_ref().unwrap();
        assert!(g.are_allies(PlayerId(0), PlayerId(1)));
        assert!(g.are_allies(PlayerId(2), PlayerId(3)));
        assert!(g.are_enemies(PlayerId(0), PlayerId(2)));
    }

    #[test]
    fn lobby_faction_selection_enforces_permissions_and_propagates_to_game() {
        use kings_cove_engine::Faction;

        let mut store = Store::new(131);
        let host = store.create("Alice").unwrap();
        let guest = store.join(&host.code, "Bob").unwrap();
        store.add_bot_with_options(&host.code, &host.token, Style::Balanced, None, Some(Faction::Undead)).unwrap();

        // Default factions: Human for players, explicit Undead for the bot.
        let v = store.view(&host.code, &host.token).unwrap();
        assert_eq!(v.factions, vec![Faction::Human, Faction::Human, Faction::Undead]);

        // Guest can change their own faction, but cannot change the host's faction.
        store.set_faction(&host.code, &guest.token, None, Faction::Undead).unwrap();
        assert!(store.set_faction(&host.code, &guest.token, Some(PlayerId(0)), Faction::Undead).is_err());

        // Host can change any seat's faction (including their own and bots).
        store.set_faction(&host.code, &host.token, Some(PlayerId(0)), Faction::Undead).unwrap();
        store.set_faction(&host.code, &host.token, Some(PlayerId(2)), Faction::Human).unwrap();

        let started = store.start(&host.code, &host.token).unwrap();
        assert_eq!(started.factions, vec![Faction::Undead, Faction::Undead, Faction::Human]);
        let g = started.game.expect("started match should have a game");
        assert_eq!(g.faction_of(PlayerId(0)), Faction::Undead);
        assert_eq!(g.faction_of(PlayerId(1)), Faction::Undead);
        assert_eq!(g.faction_of(PlayerId(2)), Faction::Human);
    }
}
