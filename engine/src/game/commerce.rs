//! Commerce subsystem (Lane 3C owned): Market 2:1 / Bank 4:1 exchanges,
//! immediate player trading, and recurring player trade agreements.

use crate::{
    balance,
    contracts::RecurringTradeProjection,
    game::{Answer, Event, Game, Phase, RuleError, TileBuildingKind, TradeOffer},
    types::{PlayerId, RecurringTradeId, Resource, Resources},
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
    /// True if `player` owns at least one Active Market special building.
    pub fn has_active_market(&self, player: PlayerId) -> bool {
        self.tile_buildings
            .iter()
            .flatten()
            .any(|tb| tb.owner == player && tb.kind == TileBuildingKind::Market && tb.inactive.is_none())
    }

    /// Bank sell rate for `player` selling `give` (`2` with an active Market on
    /// a tile producing `give`, otherwise `4`). Rejects non-tradeable resources (Mana).
    pub fn bank_rate(&self, _player: PlayerId, give: Resource) -> Result<u32, RuleError> {
        if !give.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        Ok(balance::BANK_TRADE_RATE) // Implemented by Lane 3C
    }

    /// One bank trade step helping `player` afford `cost` from `have` (tradeable resources only).
    pub fn bank_step(&self, player: PlayerId, have: &Resources, cost: &Resources) -> Option<(Resource, Resource)> {
        let mut short = have.shortfall(cost);
        if short.mana > 0 {
            return None;
        }
        short.mana = 0;
        let mut spare = have.beyond(cost);
        spare.mana = 0;
        let rate = |r: Resource| self.bank_rate(player, r).unwrap_or(balance::BANK_TRADE_RATE);
        let trades = |r: Resource| spare.get(r) / rate(r);
        let tradable: u32 = Resource::TRADEABLE.iter().map(|&r| trades(r)).sum();
        if short.is_empty() || tradable < short.total() {
            return None;
        }
        let give = Resource::TRADEABLE
            .into_iter()
            .filter(|&r| trades(r) > 0)
            .min_by_key(|&r| (rate(r), std::cmp::Reverse(spare.get(r))))?;
        let get = Resource::TRADEABLE.into_iter().max_by_key(|&r| short.get(r))?;
        Some((give, get))
    }

    pub fn can_trade_with_bank(&self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !give.is_tradeable() || !get.is_tradeable() {
            return Err(RuleError::NonTradeableResource);
        }
        if give == get {
            return Err(RuleError::InvalidTrade);
        }
        let rate = self.bank_rate(player, give)?;
        let mut cost = Resources::ZERO;
        *cost.get_mut(give) = rate;
        self.require_funds(player, &cost)
    }

    pub(super) fn trade_with_bank(&mut self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.can_trade_with_bank(player, give, get)?;
        let rate = self.bank_rate(player, give)?;
        let r = &mut self.players[player.index()].resources;
        *r.get_mut(give) -= rate;
        *r.get_mut(get) += 1;
        self.log(Event::BankTraded { player, give, get, rate });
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

    // ----- Recurring trade agreements (implemented by Lane 3C) -----

    pub fn can_propose_recurring_trade(
        &self,
        _player: PlayerId,
        _to: PlayerId,
        _give: Resources,
        _want: Resources,
    ) -> Result<(), RuleError> {
        Err(RuleError::RequiresActiveMarket) // Implemented by Lane 3C
    }

    pub(super) fn propose_recurring_trade(
        &mut self,
        _player: PlayerId,
        _to: PlayerId,
        _give: Resources,
        _want: Resources,
    ) -> Result<(), RuleError> {
        Err(RuleError::RequiresActiveMarket) // Implemented by Lane 3C
    }

    pub(super) fn accept_recurring_trade(&mut self, _player: PlayerId) -> Result<(), RuleError> {
        Err(RuleError::NoPendingRecurringTrade) // Implemented by Lane 3C
    }

    pub(super) fn decline_recurring_trade(&mut self, _player: PlayerId) -> Result<(), RuleError> {
        Err(RuleError::NoPendingRecurringTrade) // Implemented by Lane 3C
    }

    pub(super) fn cancel_recurring_trade(&mut self, _player: PlayerId, _id: RecurringTradeId) -> Result<(), RuleError> {
        Err(RuleError::NoSuchRecurringTrade) // Implemented by Lane 3C
    }

    pub(super) fn cancel_all_recurring_for_player(&mut self, _player: PlayerId) {
        // Implemented by Lane 3C
    }

    pub(super) fn settle_recurring_trades(&mut self) {
        // Implemented by Lane 3C
    }

    pub fn project_recurring_trades(&self, _player: PlayerId) -> Vec<RecurringTradeProjection> {
        Vec::new() // Implemented by Lane 3C
    }
}
