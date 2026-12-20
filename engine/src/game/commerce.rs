//! Commerce subsystem (Lane 3C owned): Market 2:1 / Bank 4:1 exchanges,
//! immediate player trading, and recurring player trade agreements.

use crate::{
    balance,
    contracts::{RecurringSkipReason, RecurringTradeProjection, ResourceDelta},
    game::{
        Answer, Event, Game, Phase, RecurringTrade, RecurringTradeProposal, RuleError, TileBuildingKind, TradeOffer,
    },
    types::{PlayerId, RecurringTradeId, Resource, Resources, TileId},
};

/// A player-trade suggestion when `have` is short of `cost` (tradeable resources only).
pub fn suggest_offer(have: &Resources, cost: &Resources) -> (Resources, Resources) {
    let mut want = have.shortfall(cost);
    want.mana = 0;
    let mut spare = have.beyond(cost);
    spare.mana = 0;
    let mut give = Resources::ZERO;
    for _ in 0..want.total() {
        let Some(r) = Resource::TRADEABLE.into_iter().filter(|&r| spare.get(r) > 0).max_by_key(|&r| spare.get(r))
        else {
            break;
        };
        *spare.get_mut(r) -= 1;
        *give.get_mut(r) += 1;
    }
    (give, want)
}

impl Game {
    /// True if `player` owns at least one Active Market or Tollhouse special building on a productive tile.
    pub fn has_active_market(&self, player: PlayerId) -> bool {
        self.tile_buildings.iter().enumerate().any(|(i, slot)| {
            slot.is_some_and(|tb| {
                tb.owner == player
                    && tb.kind.is_market_like()
                    && tb.inactive.is_none()
                    && self.board.tiles.get(i).is_some_and(|t| t.is_productive())
            })
        })
    }

    /// True if `player` owns at least one Active Undead Tollhouse.
    pub fn has_active_tollhouse(&self, player: PlayerId) -> bool {
        self.tile_buildings.iter().enumerate().any(|(i, slot)| {
            slot.is_some_and(|tb| {
                tb.owner == player
                    && tb.kind == TileBuildingKind::Tollhouse
                    && tb.inactive.is_none()
                    && self.board.tiles.get(i).is_some_and(|t| t.is_productive())
            })
        })
    }

    /// First active Market or Tollhouse tile owned by `player` on a productive tile yielding `give`.
    pub fn market_tile_for(&self, player: PlayerId, give: Resource) -> Option<TileId> {
        self.tile_buildings.iter().enumerate().find_map(|(i, slot)| {
            slot.filter(|tb| {
                tb.owner == player
                    && tb.kind.is_market_like()
                    && tb.inactive.is_none()
                    && self.board.tiles.get(i).is_some_and(|t| t.is_productive() && t.resource == give)
            })
            .map(|_| TileId(i as u16))
        })
    }

    /// Seasonal bank exchange rate (`give` units for `1` unit of `get`).
    /// Always `>= MIN_EXCHANGE_RATE (2)` to prevent profitable circular trading exploits.
    pub fn bank_exchange_rate(&self, _player: PlayerId, give: Resource, get: Resource) -> Result<u32, RuleError> {
        if !give.is_tradeable() || !get.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        if give == get {
            return Err(RuleError::InvalidTrade);
        }
        Ok(self.seasonal_modifiers().bank_exchange_rate(give, get))
    }

    /// Seasonal active-Market exchange rate (`give` units for `1` unit of `get`).
    /// Always `>= MIN_EXCHANGE_RATE (2)` to prevent profitable circular trading exploits.
    pub fn market_exchange_rate(&self, _player: PlayerId, give: Resource, get: Resource) -> Result<u32, RuleError> {
        if !give.is_tradeable() || !get.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        if give == get {
            return Err(RuleError::InvalidTrade);
        }
        Ok(self.seasonal_modifiers().market_exchange_rate(give, get))
    }

    /// Best NPC exchange rate available to `player` when trading `give` for `1` of `get`:
    /// uses an active Market on a `give` tile if owned, otherwise the seasonal Bank rate.
    pub fn best_exchange_rate(&self, player: PlayerId, give: Resource, get: Resource) -> Result<u32, RuleError> {
        if self.market_tile_for(player, give).is_some() {
            self.market_exchange_rate(player, give, get)
        } else {
            self.bank_exchange_rate(player, give, get)
        }
    }

    /// Baseline bank sell rate for `give` (against a standard non-Food resource).
    /// Rejects Mana. Use [`Self::bank_exchange_rate`] when both `give` and `get` are known.
    pub fn bank_rate(&self, player: PlayerId, give: Resource) -> Result<u32, RuleError> {
        if !give.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        let reference = if give == Resource::Wood { Resource::Stone } else { Resource::Wood };
        self.bank_exchange_rate(player, give, reference)
    }

    /// Best baseline NPC sell rate available to `player` for `give`: active Market
    /// rate if they own an active Market on a `give` tile, otherwise the seasonal Bank rate.
    pub fn best_trade_rate(&self, player: PlayerId, give: Resource) -> Result<u32, RuleError> {
        if !give.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        let reference = if give == Resource::Wood { Resource::Stone } else { Resource::Wood };
        self.best_exchange_rate(player, give, reference)
    }

    /// One bank or market trade step helping `player` afford `cost` from `have`
    /// (tradeable resources only, accounting for exact seasonal `(give, get)` rates
    /// and preferring active Market tiles first).
    pub fn bank_step(&self, player: PlayerId, have: &Resources, cost: &Resources) -> Option<(Resource, Resource)> {
        if self.winter_bank_trades_remaining() == Some(0) {
            return None;
        }
        let mut short = have.shortfall(cost);
        if short.mana > 0 {
            return None;
        }
        short.mana = 0;
        let mut spare = have.beyond(cost);
        spare.mana = 0;
        if short.is_empty() {
            return None;
        }
        let get = Resource::TRADEABLE.into_iter().filter(|&r| short.get(r) > 0).max_by_key(|&r| short.get(r))?;
        let rate = |give: Resource| {
            self.best_exchange_rate(player, give, get).unwrap_or(balance::MAX_BANK_EXCHANGE_RATE)
        };
        let trades = |give: Resource| if give == get { 0 } else { spare.get(give) / rate(give) };
        let tradable: u32 = Resource::TRADEABLE.iter().map(|&r| trades(r)).sum();
        if tradable == 0 {
            return None;
        }
        let give = Resource::TRADEABLE
            .into_iter()
            .filter(|&r| trades(r) > 0)
            .min_by_key(|&r| (rate(r), std::cmp::Reverse(spare.get(r))))?;
        Some((give, get))
    }

    /// Remaining NPC Bank/Market trades this turn when Winter trade rationing is active (`None` outside Winter).
    pub fn winter_bank_trades_remaining(&self) -> Option<u32> {
        (self.season.current == crate::game::Season::Winter)
            .then(|| balance::WINTER_BANK_TRADE_LIMIT.saturating_sub(self.bank_trades_this_turn))
    }

    pub fn can_trade_with_bank(&self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if self.winter_bank_trades_remaining() == Some(0) {
            return Err(RuleError::WinterTradeLimitReached);
        }
        let rate = self.bank_exchange_rate(player, give, get)?;
        let mut cost = Resources::ZERO;
        *cost.get_mut(give) = rate;
        self.require_funds(player, &cost)
    }

    pub(super) fn trade_with_bank(&mut self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.can_trade_with_bank(player, give, get)?;
        let rate = self.bank_exchange_rate(player, give, get)?;
        let r = &mut self.players[player.index()].resources;
        *r.get_mut(give) -= rate;
        *r.get_mut(get) += 1;
        self.bank_trades_this_turn += 1;
        self.log(Event::BankTraded { player, give, get, rate });
        Ok(())
    }

    /// Validates a seasonal exchange directly at an active Market tile owned by `player`.
    pub fn can_trade_at_market(&self, player: PlayerId, tile: TileId, get: Resource) -> Result<Resource, RuleError> {
        self.require_turn(player)?;
        if self.winter_bank_trades_remaining() == Some(0) {
            return Err(RuleError::WinterTradeLimitReached);
        }
        if !get.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        let info = self.board.tile(tile);
        let Some(tb) = self.tile_building(tile) else {
            return Err(RuleError::InvalidTarget);
        };
        if tb.owner != player || !tb.kind.is_market_like() || tb.inactive.is_some() || !info.is_productive() {
            return Err(RuleError::InvalidTarget);
        }
        let give = info.resource;
        let rate = self.market_exchange_rate(player, give, get)?;
        let mut cost = Resources::ZERO;
        *cost.get_mut(give) = rate;
        self.require_funds(player, &cost)?;
        Ok(give)
    }

    pub(super) fn trade_at_market(&mut self, player: PlayerId, tile: TileId, get: Resource) -> Result<(), RuleError> {
        let give = self.can_trade_at_market(player, tile, get)?;
        let rate = self.market_exchange_rate(player, give, get)?;
        let r = &mut self.players[player.index()].resources;
        *r.get_mut(give) -= rate;
        *r.get_mut(get) += 1;
        self.bank_trades_this_turn += 1;
        self.log(Event::BankTraded { player, give, get, rate });
        Ok(())
    }

    /// Validates Undead Tollhouse Tide-Offering (once per turn: spend 3 Food -> gain 1 Mana).
    pub fn can_tide_offering(&self, player: PlayerId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !self.is_undead(player) {
            return Err(RuleError::WrongFaction);
        }
        if !self.has_active_tollhouse(player) {
            return Err(RuleError::RequiresActiveMarket);
        }
        if self.tide_offering_used_this_turn {
            return Err(RuleError::TideOfferingAlreadyUsed);
        }
        self.require_funds(player, &balance::res(0, 0, balance::TIDE_OFFERING_FOOD_COST, 0))
    }

    pub(super) fn tide_offering(&mut self, player: PlayerId) -> Result<(), RuleError> {
        self.can_tide_offering(player)?;
        let food = balance::TIDE_OFFERING_FOOD_COST;
        let mana = balance::TIDE_OFFERING_MANA_GAIN;
        self.players[player.index()].resources.food -= food;
        self.players[player.index()].resources.mana += mana;
        self.tide_offering_used_this_turn = true;
        self.log(Event::TideOfferingPaid { player, food, mana });
        Ok(())
    }

    pub(crate) fn trade_for(&self, player: PlayerId) -> Result<&TradeOffer, RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_inactive_player(player) {
            return Err(RuleError::NotTradeRecipient);
        }
        let offer = self.trade.as_ref().ok_or(RuleError::NoTrade)?;
        if offer.from == player
            || offer.to.is_some_and(|p| p != player)
            || offer.answer(player) == Some(Answer::Decline)
        {
            return Err(RuleError::NotTradeRecipient);
        }
        Ok(offer)
    }

    pub(super) fn propose_trade(
        &mut self,
        player: PlayerId,
        to: Option<PlayerId>,
        give: Resources,
        want: Resources,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if self.trade.is_some() {
            return Err(RuleError::TradeAlreadyOpen);
        }
        if !give.is_tradeable_bundle() || !want.is_tradeable_bundle() {
            return Err(RuleError::NonTradeableResource);
        }
        if give.is_empty() || want.is_empty() || to == Some(player) {
            return Err(RuleError::InvalidTrade);
        }
        if to.is_some_and(|p| p.index() >= self.players.len()) {
            return Err(RuleError::NoSuchPlayer);
        }
        if to.is_some_and(|p| self.is_inactive_player(p)) {
            return Err(RuleError::InvalidTrade);
        }
        let draft = TradeOffer { from: player, to, give, want, answers: Vec::new() };
        if self.trade_recipients(&draft).is_empty() {
            return Err(RuleError::InvalidTrade);
        }
        self.require_funds(player, &give)?;
        self.trade = Some(draft);
        self.log(Event::TradeProposed { from: player, to, give, want });
        Ok(())
    }

    pub(super) fn cancel_trade(&mut self, player: PlayerId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if self.trade.take().is_none() {
            return Err(RuleError::NoTrade);
        }
        self.log(Event::TradeCancelled { from: player });
        Ok(())
    }

    pub(super) fn accept_trade(&mut self, player: PlayerId) -> Result<(), RuleError> {
        let offer = self.trade_for(player)?;
        let (from, give, want) = (offer.from, offer.give, offer.want);
        let single = self.trade_recipients(offer).len() == 1;
        if !self.players[from.index()].resources.covers(&give) {
            return Err(RuleError::TraderCannotPay);
        }
        self.require_funds(player, &want)?;
        if single {
            self.settle_trade(from, player, give, want);
        } else {
            self.trade.as_mut().expect("checked").set_answer(player, Answer::Accept);
            self.log(Event::TradeAccepted { player });
        }
        Ok(())
    }

    pub(super) fn counter_trade(
        &mut self,
        player: PlayerId,
        give: Resources,
        want: Resources,
    ) -> Result<(), RuleError> {
        let offer = self.trade_for(player)?;
        if !give.is_tradeable_bundle() || !want.is_tradeable_bundle() {
            return Err(RuleError::NonTradeableResource);
        }
        if give.is_empty() || want.is_empty() || (give == offer.give && want == offer.want) {
            return Err(RuleError::InvalidTrade);
        }
        if !self.players[offer.from.index()].resources.covers(&give) {
            return Err(RuleError::TraderCannotPay);
        }
        self.require_funds(player, &want)?;
        self.trade.as_mut().expect("checked").set_answer(player, Answer::Counter { give, want });
        self.log(Event::TradeCountered { player, give, want });
        Ok(())
    }

    pub(super) fn confirm_trade(&mut self, player: PlayerId, with: PlayerId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        let offer = self.trade.as_ref().filter(|t| t.from == player).ok_or(RuleError::NoTrade)?;
        let (give, want) = match offer.answer(with) {
            Some(Answer::Accept) => (offer.give, offer.want),
            Some(Answer::Counter { give, want }) => (give, want),
            _ => return Err(RuleError::NotAnswered),
        };
        if self.is_inactive_player(with) {
            return Err(RuleError::InvalidTrade);
        }
        self.require_funds(player, &give)?;
        if !self.players[with.index()].resources.covers(&want) {
            return Err(RuleError::TraderCannotPay);
        }
        self.settle_trade(player, with, give, want);
        Ok(())
    }

    pub(super) fn decline_trade(&mut self, player: PlayerId) -> Result<(), RuleError> {
        self.trade_for(player)?;
        let offer = self.trade.as_mut().expect("checked");
        offer.set_answer(player, Answer::Decline);
        let all_declined = {
            let offer = self.trade.as_ref().expect("checked");
            self.trade_recipients(offer).iter().all(|&p| offer.answer(p) == Some(Answer::Decline))
        };
        if all_declined {
            self.trade = None;
        }
        self.log(Event::TradeDeclined { player });
        Ok(())
    }

    pub(super) fn settle_trade(&mut self, from: PlayerId, to: PlayerId, give: Resources, want: Resources) {
        self.players[from.index()].resources.remove(&give);
        self.players[to.index()].resources.add(&give);
        self.players[to.index()].resources.remove(&want);
        self.players[from.index()].resources.add(&want);
        self.trade = None;
        self.log(Event::Traded { from, to, give, want });
    }

    // ----- Recurring trade agreements (Lane 3C) -----

    pub fn can_propose_recurring_trade(
        &self,
        player: PlayerId,
        to: PlayerId,
        give: Resources,
        want: Resources,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !self.has_active_market(player) {
            return Err(RuleError::RequiresActiveMarket);
        }
        if self.pending_recurring_trade.is_some() {
            return Err(RuleError::RecurringTradeAlreadyPending);
        }
        if to.index() >= self.players.len() {
            return Err(RuleError::NoSuchPlayer);
        }
        if to == player || self.is_inactive_player(to) {
            return Err(RuleError::InvalidTrade);
        }
        if !give.is_tradeable_bundle() || !want.is_tradeable_bundle() {
            return Err(RuleError::NonTradeableResource);
        }
        if give.is_empty() || want.is_empty() {
            return Err(RuleError::InvalidTrade);
        }
        Ok(())
    }

    pub(super) fn propose_recurring_trade(
        &mut self,
        player: PlayerId,
        to: PlayerId,
        give: Resources,
        want: Resources,
    ) -> Result<(), RuleError> {
        self.can_propose_recurring_trade(player, to, give, want)?;
        self.pending_recurring_trade = Some(RecurringTradeProposal { from: player, to, give, want });
        self.log(Event::RecurringTradeProposed { from: player, to, give, want });
        Ok(())
    }

    pub(super) fn accept_recurring_trade(&mut self, player: PlayerId) -> Result<(), RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_inactive_player(player) {
            return Err(RuleError::NoPendingRecurringTrade);
        }
        let valid = self
            .pending_recurring_trade
            .as_ref()
            .is_some_and(|p| p.to == player && !self.is_inactive_player(p.from));
        if !valid {
            return Err(RuleError::NoPendingRecurringTrade);
        }
        let proposal = self.pending_recurring_trade.take().expect("checked");
        let id = RecurringTradeId(self.next_recurring_trade_id);
        self.next_recurring_trade_id += 1;
        self.recurring_trades.push(RecurringTrade {
            id,
            party_a: proposal.from,
            party_b: proposal.to,
            a_gives: proposal.give,
            b_gives: proposal.want,
            created_round: self.round,
        });
        self.log(Event::RecurringTradeEstablished {
            id,
            party_a: proposal.from,
            party_b: proposal.to,
            a_gives: proposal.give,
            b_gives: proposal.want,
        });
        Ok(())
    }

    pub(super) fn decline_recurring_trade(&mut self, player: PlayerId) -> Result<(), RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_inactive_player(player) {
            return Err(RuleError::NoPendingRecurringTrade);
        }
        let valid = self
            .pending_recurring_trade
            .as_ref()
            .is_some_and(|p| p.to == player || p.from == player);
        if !valid {
            return Err(RuleError::NoPendingRecurringTrade);
        }
        let proposal = self.pending_recurring_trade.take().expect("checked");
        self.log(Event::RecurringTradeDeclined { from: proposal.from, to: proposal.to });
        Ok(())
    }

    pub(super) fn cancel_recurring_trade(&mut self, player: PlayerId, id: RecurringTradeId) -> Result<(), RuleError> {
        match self.phase {
            Phase::Finished { .. } => return Err(RuleError::GameOver),
            Phase::Setup { .. } => return Err(RuleError::SetupInProgress),
            Phase::Playing => {}
        }
        if self.is_eliminated(player) {
            return Err(RuleError::PlayerEliminated);
        }
        if self.is_forfeited(player) {
            return Err(RuleError::AlreadyForfeited);
        }
        let pos = self
            .recurring_trades
            .iter()
            .position(|rt| rt.id == id && (rt.party_a == player || rt.party_b == player))
            .ok_or(RuleError::NoSuchRecurringTrade)?;
        self.recurring_trades.remove(pos);
        self.log(Event::RecurringTradeCancelled { id, by: Some(player) });
        Ok(())
    }

    pub(super) fn cancel_all_recurring_for_player(&mut self, player: PlayerId) {
        if self.pending_recurring_trade.as_ref().is_some_and(|p| p.from == player || p.to == player) {
            self.pending_recurring_trade = None;
        }
        let mut cancelled_ids: Vec<RecurringTradeId> = self
            .recurring_trades
            .iter()
            .filter(|rt| rt.party_a == player || rt.party_b == player)
            .map(|rt| rt.id)
            .collect();
        cancelled_ids.sort();
        self.recurring_trades.retain(|rt| rt.party_a != player && rt.party_b != player);
        for id in cancelled_ids {
            self.log(Event::RecurringTradeCancelled { id, by: None });
        }
    }

    /// Atomically settles all active recurring trade agreements in ascending
    /// `RecurringTradeId` order at End-of-Round.
    pub(super) fn settle_recurring_trades(&mut self) {
        let mut trades = self.recurring_trades.clone();
        trades.sort_by_key(|rt| rt.id);
        for rt in trades {
            let a = rt.party_a.index();
            let b = rt.party_b.index();
            if a >= self.players.len()
                || b >= self.players.len()
                || self.is_inactive_player(rt.party_a)
                || self.is_inactive_player(rt.party_b)
            {
                self.log(Event::RecurringTradeSkipped { id: rt.id, reason: RecurringSkipReason::PartyInactive });
                continue;
            }
            if !self.has_active_market(rt.party_a) && !self.has_active_market(rt.party_b) {
                self.log(Event::RecurringTradeSkipped { id: rt.id, reason: RecurringSkipReason::NoActiveMarket });
                continue;
            }
            if !self.players[a].resources.covers(&rt.a_gives) || !self.players[b].resources.covers(&rt.b_gives) {
                self.log(Event::RecurringTradeSkipped {
                    id: rt.id,
                    reason: RecurringSkipReason::InsufficientResources,
                });
                continue;
            }
            self.players[a].resources.remove(&rt.a_gives);
            self.players[b].resources.add(&rt.a_gives);
            self.players[b].resources.remove(&rt.b_gives);
            self.players[a].resources.add(&rt.b_gives);
            self.log(Event::RecurringTradeSettled {
                id: rt.id,
                party_a: rt.party_a,
                party_b: rt.party_b,
                a_gives: rt.a_gives,
                b_gives: rt.b_gives,
            });
        }
    }

    /// Simulates exact ascending-`id` atomic settlement across all players'
    /// current stockpiles and returns projected recurring trades involving `player`.
    pub fn project_recurring_trades(&self, player: PlayerId) -> Vec<RecurringTradeProjection> {
        let mut sim_stocks: Vec<Resources> = self.players.iter().map(|p| p.resources).collect();
        let mut indices: Vec<usize> = (0..self.recurring_trades.len()).collect();
        indices.sort_by_key(|&i| self.recurring_trades[i].id);

        let mut projections = Vec::new();
        for idx in indices {
            let rt = &self.recurring_trades[idx];
            let a = rt.party_a.index();
            let b = rt.party_b.index();

            let skip_reason = if a >= sim_stocks.len()
                || b >= sim_stocks.len()
                || self.is_inactive_player(rt.party_a)
                || self.is_inactive_player(rt.party_b)
            {
                Some(RecurringSkipReason::PartyInactive)
            } else if !self.has_active_market(rt.party_a) && !self.has_active_market(rt.party_b) {
                Some(RecurringSkipReason::NoActiveMarket)
            } else if !sim_stocks[a].covers(&rt.a_gives) || !sim_stocks[b].covers(&rt.b_gives) {
                Some(RecurringSkipReason::InsufficientResources)
            } else {
                sim_stocks[a].remove(&rt.a_gives);
                sim_stocks[b].add(&rt.a_gives);
                sim_stocks[b].remove(&rt.b_gives);
                sim_stocks[a].add(&rt.b_gives);
                None
            };

            if rt.party_a == player || rt.party_b == player {
                let (partner, give, receive) = if rt.party_a == player {
                    (rt.party_b, rt.a_gives, rt.b_gives)
                } else {
                    (rt.party_a, rt.b_gives, rt.a_gives)
                };
                let mut delta = ResourceDelta::from_resources(&receive);
                delta.sub_resources(&give);
                projections.push(RecurringTradeProjection {
                    id: rt.id,
                    partner,
                    give,
                    receive,
                    delta,
                    expected_to_settle: skip_reason.is_none(),
                    skip_reason,
                });
            }
        }
        projections
    }
}
