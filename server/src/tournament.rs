//! Multi-round tournaments: one shared room (4–16 seats), parallel pods per
//! round, live spectating, bot takeover on leave, and host-triggered round
//! advancement.

use kings_cove_engine::{
    Action, Event, Game, Phase, PlayerId, Rng, TileId,
    balance::Settings,
    bot::{self, Style},
    tournament::{self, TournamentConfig},
};
use kings_cove_protocol::{
    ActivityKind, MatchView, PodPlayerView, PodStatus, PodSummary, RECENT_REACTIONS, Reaction, RoundSummary,
    SentReaction, TournamentView, TurnActivity,
};
use serde::{Deserialize, Serialize};

use crate::{BOT_OFFER_MS, ENDED, MOVED, Seat, Undo};

/// Safety limit on consecutive bot turns inside one pod (prevents any
/// runaway loop in all-bot pods).
const MAX_BOT_STEPS: usize = 20_000;

/// One map/pod within a tournament round.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pod {
    pub id: u32,
    pub round: usize,
    pub index: usize,
    pub label: String,
    /// Tournament-wide seat IDs seated in this pod, in local `Game` order.
    pub entrants: Vec<PlayerId>,
    #[serde(default)]
    pub settings: Option<Settings>,
    pub game: Option<Game>,
    pub rng: Rng,
    #[serde(skip)]
    pub reactions: Vec<SentReaction>,
    #[serde(default)]
    pub reaction_seq: u64,
    #[serde(skip)]
    pub bot_offer: Option<(u64, u64)>,
    #[serde(skip)]
    pub(crate) undo: Option<Undo>,
    #[serde(skip)]
    pub activity: Option<TurnActivity>,
    #[serde(skip)]
    pub activity_seq: u64,
}

impl Pod {
    fn upcoming(id: u32, round: usize, index: usize, label: String, rng: Rng) -> Pod {
        Pod {
            id,
            round,
            index,
            label,
            entrants: Vec::new(),
            settings: None,
            game: None,
            rng,
            reactions: Vec::new(),
            reaction_seq: 0,
            bot_offer: None,
            undo: None,
            activity: None,
            activity_seq: 0,
        }
    }

    pub fn status(&self) -> PodStatus {
        match self.game.as_ref() {
            None => PodStatus::Upcoming,
            Some(g) if g.winner().is_some() => PodStatus::Finished,
            Some(_) => PodStatus::Playing,
        }
    }

    /// Maps a tournament seat to its local `PlayerId` inside this pod's `Game`.
    pub fn local_seat(&self, entrant: PlayerId) -> Option<PlayerId> {
        self.entrants.iter().position(|&e| e == entrant).map(|i| PlayerId(i as u8))
    }

    /// Tournament seat ID of this pod's winner, if finished.
    pub fn winner_entrant(&self) -> Option<PlayerId> {
        let local = self.game.as_ref()?.winner()?;
        self.entrants.get(local.index()).copied()
    }

    /// Tournament seat ID of whoever's turn it currently is, if playing.
    pub fn active_turn_entrant(&self) -> Option<PlayerId> {
        let g = self.game.as_ref()?;
        if g.winner().is_some() {
            return None;
        }
        self.entrants.get(g.current.index()).copied()
    }

    pub fn summary(&self, seats: &[Seat]) -> PodSummary {
        let winner = self.winner_entrant();
        let players = self
            .entrants
            .iter()
            .enumerate()
            .map(|(local_i, &entrant)| {
                let seat = &seats[entrant.index()];
                let local = PlayerId(local_i as u8);
                let (buildings, eliminated, forfeited) = match self.game.as_ref() {
                    Some(g) => (g.player_corner_buildings(local), g.is_eliminated(local), g.is_forfeited(local)),
                    None => (0, false, false),
                };
                PodPlayerView {
                    seat: entrant,
                    name: seat.name.clone(),
                    bot: (seat.bot && !seat.passive).then_some(seat.style),
                    buildings,
                    eliminated,
                    forfeited,
                    winner: winner == Some(entrant),
                }
            })
            .collect();
        PodSummary {
            id: self.id,
            round: self.round,
            index: self.index,
            label: self.label.clone(),
            status: self.status(),
            players,
            settings: self.settings,
            winner,
            active_turn: self.active_turn_entrant(),
        }
    }

    /// Lets every bot in this pod answer open trades and take consecutive
    /// turns until a human must act, a bot waits on a human's trade answer,
    /// or the pod finishes.
    pub fn play_bots(&mut self, seats: &[Seat]) {
        let Pod { entrants, game, rng, .. } = self;
        let Some(game) = game.as_mut() else {
            return;
        };
        for _ in 0..MAX_BOT_STEPS {
            for (local_i, &entrant) in entrants.iter().enumerate() {
                let seat = &seats[entrant.index()];
                let p = PlayerId(local_i as u8);
                if seat.bot && !game.is_inactive_player(p) {
                    bot::answer_trade(game, p, seat.style, rng);
                }
            }
            if game.winner().is_some() {
                break;
            }
            let p = game.current;
            let Some(&entrant) = entrants.get(p.index()) else {
                break;
            };
            let seat = &seats[entrant.index()];
            if !seat.bot || game.is_inactive_player(p) {
                break;
            }
            let awaits_person = game.trade.as_ref().is_some_and(|t| {
                t.from == p
                    && game
                        .trade_recipients(t)
                        .into_iter()
                        .any(|r| t.answer(r).is_none() && !seats[entrants[r.index()].index()].bot)
            });
            if awaits_person {
                break;
            }
            if bot::play_turn(game, p, seat.style, rng).is_err() {
                break;
            }
        }
    }

    pub fn open_bot_offer(&self, seats: &[Seat]) -> Option<(PlayerId, u64)> {
        let game = self.game.as_ref()?;
        if game.winner().is_some() {
            return None;
        }
        let from = game.trade.as_ref()?.from;
        let entrant = *self.entrants.get(from.index())?;
        if !seats.get(entrant.index())?.bot {
            return None;
        }
        let proposed = game.events.iter().rev().find(|e| matches!(e.event, Event::TradeProposed { .. }))?;
        Some((from, proposed.seq))
    }

    pub fn start_game(&mut self, seats: &[Seat], entrants: Vec<PlayerId>, settings: Settings) {
        let names: Vec<String> = entrants.iter().map(|e| seats[e.index()].name.clone()).collect();
        let teams: Vec<kings_cove_engine::TeamId> = (0..names.len()).map(kings_cove_engine::TeamId::from_index).collect();
        let colors: Vec<kings_cove_engine::PlayerColor> =
            (0..names.len()).map(kings_cove_engine::PlayerColor::from_index).collect();
        let factions: Vec<kings_cove_engine::Faction> = entrants.iter().map(|e| seats[e.index()].faction).collect();
        self.entrants = entrants;
        self.settings = Some(settings);
        self.game = Some(Game::new_with_teams_colors_and_factions(
            &names,
            &teams,
            &colors,
            &factions,
            &settings,
            &mut self.rng,
        ));
        self.undo = None;
        self.reactions.clear();
        self.bot_offer = None;
        self.play_bots(seats);
    }
}

/// A multi-round tournament held in one room code.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tournament {
    pub code: String,
    pub seats: Vec<Seat>,
    #[serde(default)]
    pub config: TournamentConfig,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub current_round: usize,
    #[serde(default)]
    pub rounds: Vec<Vec<Pod>>,
    pub rng: Rng,
    pub version: u64,
    #[serde(default)]
    pub ended: bool,
    #[serde(default)]
    pub last_active_ms: u64,
}

impl Tournament {
    pub fn new(code: String, host: Seat, rng: Rng) -> Tournament {
        Tournament {
            code,
            seats: vec![host],
            config: TournamentConfig::default(),
            started: false,
            current_round: 0,
            rounds: Vec::new(),
            rng,
            version: 1,
            ended: false,
            last_active_ms: 0,
        }
    }

    pub fn seat_of(&self, token: &str) -> Result<PlayerId, String> {
        if let Some(i) = self.seats.iter().position(|s| s.token == token) {
            return Ok(PlayerId(i as u8));
        }
        if self.seats.iter().any(|s| s.previous_token.as_deref() == Some(token)) {
            return Err(MOVED.to_owned());
        }
        Err("You are not seated in this tournament".to_owned())
    }

    /// Current host seat: seat 0 normally, or the first remaining human if
    /// seat 0 left mid-tournament so the bracket never stalls.
    pub fn host_seat(&self) -> PlayerId {
        self.seats.iter().position(|s| !s.bot).map(|i| PlayerId(i as u8)).unwrap_or(PlayerId(0))
    }

    pub fn bump(&mut self) {
        self.version += 1;
        self.last_active_ms = 0;
    }

    pub fn champion(&self) -> Option<PlayerId> {
        if !self.started {
            return None;
        }
        self.rounds.last()?.first()?.winner_entrant()
    }

    pub fn is_over(&self) -> bool {
        self.ended || self.champion().is_some()
    }

    pub fn sanitize_loaded(&mut self) {
        for round in &mut self.rounds {
            for pod in round {
                if let Some(g) = pod.game.as_mut() {
                    g.ensure_invariants();
                }
            }
        }
    }

    pub fn can_start_next_round(&self) -> bool {
        self.started
            && !self.ended
            && self.current_round + 1 < self.rounds.len()
            && self
                .rounds
                .get(self.current_round)
                .is_some_and(|pods| !pods.is_empty() && pods.iter().all(|p| p.winner_entrant().is_some()))
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        if self.started {
            return Err("The tournament has already started".to_owned());
        }
        if self.seats.len() < tournament::MIN_PLAYERS {
            return Err(format!("At least {} players are needed for a tournament", tournament::MIN_PLAYERS));
        }
        let plan = tournament::plan_rounds(self.seats.len());
        let total_rounds = plan.len();
        let mut order: Vec<PlayerId> = (0..self.seats.len() as u8).map(PlayerId).collect();
        self.rng.shuffle(&mut order);

        let mut next_pod_id: u32 = 1;
        let mut rounds = Vec::with_capacity(total_rounds);
        for (r, sizes) in plan.iter().enumerate() {
            let is_final = r + 1 == total_rounds;
            let mut pods = Vec::with_capacity(sizes.len());
            for (i, _) in sizes.iter().enumerate() {
                let label = if is_final { "Final".to_owned() } else { format!("Map {}", i + 1) };
                let pod_rng = Rng::new(self.rng.next_u64());
                pods.push(Pod::upcoming(next_pod_id, r, i, label, pod_rng));
                next_pod_id += 1;
            }
            rounds.push(pods);
        }

        // Seat and start Round 1 pods.
        let mut cursor = 0;
        let is_final = total_rounds == 1;
        for (i, &size) in plan[0].iter().enumerate() {
            let entrants = order[cursor..cursor + size].to_vec();
            cursor += size;
            let settings = self.config.settings_for(size, is_final, &mut self.rng);
            rounds[0][i].start_game(&self.seats, entrants, settings);
        }

        self.rounds = rounds;
        self.started = true;
        self.current_round = 0;
        self.bump();
        Ok(())
    }

    pub fn start_next_round(&mut self) -> Result<(), String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        if !self.started {
            return Err("The tournament has not started".to_owned());
        }
        if self.current_round + 1 >= self.rounds.len() {
            return Err("The final round is already underway".to_owned());
        }
        let winners: Vec<PlayerId> = self.rounds[self.current_round]
            .iter()
            .map(|p| p.winner_entrant())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| "Finish every map in this round first".to_owned())?;

        self.current_round += 1;
        let sizes = tournament::pod_sizes(winners.len());
        let is_final = self.current_round + 1 == self.rounds.len();
        let mut cursor = 0;
        for (i, &size) in sizes.iter().enumerate() {
            let entrants = winners[cursor..cursor + size].to_vec();
            cursor += size;
            let settings = self.config.settings_for(size, is_final, &mut self.rng);
            self.rounds[self.current_round][i].start_game(&self.seats, entrants, settings);
        }
        self.bump();
        Ok(())
    }

    pub fn pod_by_id(&self, id: u32) -> Option<&Pod> {
        self.rounds.iter().flatten().find(|p| p.id == id)
    }

    pub fn my_current_pod(&self, entrant: PlayerId) -> Option<&Pod> {
        self.rounds.get(self.current_round)?.iter().find(|p| p.entrants.contains(&entrant))
    }

    pub fn my_current_pod_mut(&mut self, entrant: PlayerId) -> Option<&mut Pod> {
        self.rounds.get_mut(self.current_round)?.iter_mut().find(|p| p.entrants.contains(&entrant))
    }

    pub fn act(&mut self, entrant: PlayerId, action: Action) -> Result<(), String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        if !self.started {
            return Err("The tournament has not started".to_owned());
        }
        let seats = self.seats.clone();
        let pod = self.my_current_pod_mut(entrant).ok_or("You are not playing in the current round")?;
        let local_seat = pod.local_seat(entrant).ok_or("You are not seated in this map")?;
        let game = pod.game.as_mut().ok_or("This map has not started")?;
        let before_seq = game.event_seq;
        let maybe_undo = action.is_undoable_kind().then(|| (game.clone(), pod.rng.clone()));
        let taken = action.clone();
        game.apply(local_seat, action, &mut pod.rng).map_err(|e| e.to_string())?;
        let after_apply = game.event_seq;
        let undo_ok = maybe_undo.is_some() && {
            let events: Vec<Event> =
                game.events.iter().filter(|e| e.seq > before_seq).map(|e| e.event.clone()).collect();
            taken.undoable(&events)
        };
        pod.play_bots(&seats);
        let game = pod.game.as_ref().expect("a game was just played");
        let quiet = game.event_seq == after_apply;
        let mine = matches!(game.phase, Phase::Playing) && game.current == local_seat;
        pod.undo =
            if undo_ok && quiet && mine { maybe_undo.map(|(game, rng)| Undo { seat: local_seat, game, rng }) } else { None };
        pod.activity = None;
        self.bump();
        Ok(())
    }

    pub fn undo(&mut self, entrant: PlayerId) -> Result<(), String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        let pod = self.my_current_pod_mut(entrant).ok_or("You are not playing in the current round")?;
        let local_seat = pod.local_seat(entrant).ok_or("You are not seated in this map")?;
        let undo = match pod.undo.take() {
            Some(u) if u.seat == local_seat => u,
            other => {
                pod.undo = other;
                return Err("Nothing to undo".to_owned());
            }
        };
        let seq = pod.game.as_ref().map_or(0, |g| g.event_seq);
        let Undo { game, rng, .. } = undo;
        pod.game = Some(Game { event_seq: seq, ..game });
        pod.rng = rng;
        pod.activity = None;
        self.bump();
        Ok(())
    }

    pub fn react(&mut self, entrant: PlayerId, reaction: Reaction) -> Result<(), String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        let pod = self.my_current_pod_mut(entrant).ok_or("You are not playing in the current round")?;
        let local_seat = pod.local_seat(entrant).ok_or("You are not seated in this map")?;
        pod.reaction_seq += 1;
        pod.reactions.push(SentReaction { seq: pod.reaction_seq, seat: local_seat, reaction });
        if pod.reactions.len() > RECENT_REACTIONS {
            pod.reactions.remove(0);
        }
        self.bump();
        Ok(())
    }

    pub fn set_activity(&mut self, entrant: PlayerId, focus: Option<TileId>, kind: ActivityKind) -> Result<u64, String> {
        if self.ended {
            return Err(ENDED.to_owned());
        }
        let pod = self.my_current_pod_mut(entrant).ok_or("You are not playing in the current round")?;
        let local_seat = pod.local_seat(entrant).ok_or("You are not seated in this map")?;
        let Some(game) = pod.game.as_ref() else {
            return Err("This map has not started".to_owned());
        };
        if game.winner().is_some() || !game.is_active(local_seat) {
            return Ok(self.version);
        }
        pod.activity_seq += 1;
        pod.activity = Some(TurnActivity { seat: local_seat, seq: pod.activity_seq, focus, kind });
        self.bump();
        Ok(self.version)
    }

    /// A player leaves the tournament. In the lobby: removes a non-host seat,
    /// or ends the lobby if the host leaves. Once started: converts the seat
    /// into a Balanced bot and immediately plays any pending bot turns so the
    /// tournament keeps moving.
    pub fn leave(&mut self, entrant: PlayerId) -> Result<(), String> {
        if self.ended {
            return Ok(());
        }
        if !self.started {
            if entrant == self.host_seat() {
                self.ended = true;
            } else {
                self.seats.remove(entrant.index());
            }
            self.bump();
            return Ok(());
        }
        let seat = self.seats.get_mut(entrant.index()).ok_or("No such seat")?;
        if !seat.bot {
            seat.bot = true;
            seat.style = Style::Balanced;
        }
        let seats = self.seats.clone();
        if let Some(pod) = self.my_current_pod_mut(entrant) {
            pod.undo = None;
            pod.play_bots(&seats);
        }
        self.bump();
        Ok(())
    }

    /// Withdraws unanswered bot trade offers across all active pods in the
    /// current round. Returns true if anything changed.
    pub fn expire_bot_offers(&mut self, now_ms: u64) -> bool {
        if self.is_over() || !self.started {
            return false;
        }
        let seats = self.seats.clone();
        let Some(pods) = self.rounds.get_mut(self.current_round) else {
            return false;
        };
        let mut any_changed = false;
        for pod in pods.iter_mut() {
            let Some((from, seq)) = pod.open_bot_offer(&seats) else {
                pod.bot_offer = None;
                continue;
            };
            match pod.bot_offer {
                Some((seen, since)) if seen == seq => {
                    if now_ms.saturating_sub(since) < BOT_OFFER_MS {
                        continue;
                    }
                    if let Some(game) = pod.game.as_mut() {
                        let _ = game.apply(from, Action::CancelTrade, &mut pod.rng);
                    }
                    pod.bot_offer = None;
                    pod.undo = None;
                    pod.play_bots(&seats);
                    any_changed = true;
                }
                _ => pod.bot_offer = Some((seq, now_ms)),
            }
        }
        if any_changed {
            self.bump();
        }
        any_changed
    }

    pub fn view(&self, entrant: PlayerId, watch: Option<u32>) -> MatchView {
        let total_rounds = self.rounds.len();
        let rounds: Vec<RoundSummary> = self
            .rounds
            .iter()
            .enumerate()
            .map(|(r, pods)| RoundSummary {
                index: r,
                name: tournament::round_name(r, total_rounds),
                pods: pods.iter().map(|p| p.summary(&self.seats)).collect(),
            })
            .collect();

        let my_pod = self.my_current_pod(entrant).map(|p| p.id);

        // Select which pod's `Game` to include in `MatchView::game`:
        // - Before start: none (lobby)
        // - `watch == Some(0)`: none (explicitly bracket view)
        // - `watch == Some(id)`: that pod if started
        // - `watch == None`: the player's own active pod in the current round,
        //   if they have one.
        let selected: Option<&Pod> = if !self.started {
            None
        } else {
            match watch {
                Some(0) => None,
                Some(id) => self.pod_by_id(id).filter(|p| p.game.is_some()),
                None => my_pod.and_then(|id| self.pod_by_id(id)).filter(|p| p.game.is_some()),
            }
        };

        let host = self.host_seat();
        let entrants: Vec<String> = self.seats.iter().map(|s| s.name.clone()).collect();
        let entrant_bots: Vec<Option<Style>> = self.seats.iter().map(|s| (s.bot && !s.passive).then_some(s.style)).collect();

        let (seat, players, bots, game, settings, reactions, can_undo, watching_pod, spectating, activity) =
            if let Some(pod) = selected {
                let local = pod.local_seat(entrant);
                let is_spectator = local.is_none() || pod.round != self.current_round;
                let view_seat = local.unwrap_or(PlayerId(0));
                let pod_players: Vec<String> =
                    pod.entrants.iter().map(|e| self.seats[e.index()].name.clone()).collect();
                let pod_bots: Vec<Option<Style>> = pod
                    .entrants
                    .iter()
                    .map(|e| {
                        let s = &self.seats[e.index()];
                        (s.bot && !s.passive).then_some(s.style)
                    })
                    .collect();
                let pod_activity = pod
                    .activity
                    .as_ref()
                    .filter(|a| pod.game.as_ref().is_some_and(|g| g.winner().is_none() && g.is_active(a.seat)))
                    .cloned();
                let pod_game = pod.game.clone().map(|mut g| {
                    g.redact_for_client();
                    g
                });
                let pod_settings = pod.settings.unwrap_or_default();
                let undo = !is_spectator && pod.undo.as_ref().is_some_and(|u| Some(u.seat) == local);
                (
                    view_seat,
                    pod_players,
                    pod_bots,
                    pod_game,
                    pod_settings,
                    pod.reactions.clone(),
                    undo,
                    Some(pod.id),
                    is_spectator,
                    pod_activity,
                )
            } else {
                (
                    entrant,
                    entrants.clone(),
                    entrant_bots.clone(),
                    None,
                    Settings::default(),
                    Vec::new(),
                    false,
                    None,
                    false,
                    None,
                )
            };

        let tv = TournamentView {
            config: self.config,
            started: self.started,
            current_round: self.current_round,
            rounds,
            host,
            my_seat: entrant,
            my_pod,
            watching_pod,
            spectating,
            can_start_next_round: self.can_start_next_round(),
            champion: self.champion(),
            entrants,
            entrant_bots,
        };

        let teams = match game.as_ref() {
            Some(g) => g.players.iter().map(|p| p.team_id).collect(),
            None => (0..players.len()).map(kings_cove_engine::TeamId::from_index).collect(),
        };
        let colors = match game.as_ref() {
            Some(g) => g.players.iter().map(|p| p.color).collect(),
            None => (0..players.len()).map(kings_cove_engine::PlayerColor::from_index).collect(),
        };
        let factions = match game.as_ref() {
            Some(g) => g.players.iter().map(|p| p.faction).collect(),
            None => self.seats.iter().map(|s| s.faction).collect(),
        };
        MatchView {
            code: self.code.clone(),
            version: self.version,
            seat,
            players,
            teams,
            colors,
            factions,
            game,
            ended: self.ended,
            settings,
            random: self.config.random,
            reactions,
            bots,
            can_undo,
            tournament: Some(tv),
            activity,
        }
    }
}
