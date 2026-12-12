use kings_cove_engine::{
    Action, Board, Building, BuildingKind, Event, Game, InactiveReason, Phase, PlayerId, RecurringSkipReason,
    RecurringTradeId, Resource, ResourceDelta, Resources, Rng, RuleError, TileBuilding, TileBuildingKind, TileId,
    Unit, UnitId, UnitKind, VertexId,
    balance::{self, MapSize, Settings},
    suggest_offer,
};

const P0: PlayerId = PlayerId(0);
const P1: PlayerId = PlayerId(1);
const P2: PlayerId = PlayerId(2);

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("P{i}")).collect()
}

/// Builds a clean 19-tile (radius 2) Playing game with deterministic non-rich,
/// non-barren tiles cycling Wood, Stone, Food, Iron, zero starting reserves,
/// and no robbers/items/structures.
fn custom_game(player_count: usize) -> Game {
    let mut board = Board::hexagon(2);
    let cycle = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];
    for (i, t) in board.tiles.iter_mut().enumerate() {
        t.resource = cycle[i % cycle.len()];
        t.rich = false;
        t.barren = false;
    }
    let mut g = Game::with_board(&names(player_count), board);
    g.phase = Phase::Playing;
    g.round = 1;
    g.current = P0;
    g.victory_points = 50;
    g.robbers.clear();
    g.items.clear();
    g.structures.clear();
    for p in &mut g.players {
        p.resources = Resources::ZERO;
    }
    g
}

fn tile_of(g: &Game, resource: Resource, nth: usize) -> TileId {
    g.board
        .tiles
        .iter()
        .filter(|t| !t.barren && t.resource == resource)
        .nth(nth)
        .expect("matching tile exists")
        .id
}

fn place_market(g: &mut Game, owner: PlayerId, tile: TileId, inactive: Option<InactiveReason>) {
    let mut tb = TileBuilding::new(owner, TileBuildingKind::Market);
    tb.inactive = inactive;
    g.tile_buildings[tile.index()] = Some(tb);
}

fn place_town_for_tile(g: &mut Game, owner: PlayerId, tile: TileId) -> VertexId {
    let v = g
        .board
        .tile(tile)
        .vertices
        .iter()
        .copied()
        .find(|&v| g.building(v).is_none() && !g.settlement_nearby(v))
        .expect("free vertex for town");
    g.buildings[v.index()] = Some(Building::new(owner, BuildingKind::Town));
    v
}

fn events_since(g: &Game, seq_before: u64) -> Vec<Event> {
    g.events.iter().filter(|e| e.seq > seq_before).map(|e| e.event.clone()).collect()
}

fn establish_recurring(
    g: &mut Game,
    from: PlayerId,
    to: PlayerId,
    give: Resources,
    want: Resources,
    rng: &mut Rng,
) -> RecurringTradeId {
    let saved_current = g.current;
    g.current = from;
    g.apply(from, Action::ProposeRecurringTrade { to, give, want }, rng).expect("propose recurring");
    g.apply(to, Action::AcceptRecurringTrade, rng).expect("accept recurring");
    g.current = saved_current;
    g.recurring_trades.last().expect("established").id
}

#[test]
fn commerce_balance_constants_match_spec() {
    assert_eq!(balance::BANK_TRADE_RATE, 4);
    assert_eq!(balance::MARKET_TRADE_RATE, 2);
    assert_eq!(balance::MARKET_COST, balance::res(4, 4, 3, 0));
    assert_eq!(balance::tile_building_upkeep(TileBuildingKind::Market), balance::res(1, 0, 1, 0));
}

#[test]
fn standard_bank_trade_4_to_1_and_mana_rejection() {
    let mut rng = Rng::new(1);
    let mut g = custom_game(2);

    for r in Resource::TRADEABLE {
        assert_eq!(g.bank_rate(P0, r), Ok(balance::BANK_TRADE_RATE));
    }
    assert_eq!(g.bank_rate(P0, Resource::Mana), Err(RuleError::NonTradeableResource));

    // Trade each tradeable resource at 4:1.
    let pairs = [
        (Resource::Wood, Resource::Stone),
        (Resource::Stone, Resource::Food),
        (Resource::Food, Resource::Iron),
        (Resource::Iron, Resource::Wood),
    ];
    for (give, get) in pairs {
        g.players[0].resources = Resources::ZERO;
        *g.players[0].resources.get_mut(give) = 4;
        let seq = g.event_seq;
        g.apply(P0, Action::TradeWithBank { give, get }, &mut rng).expect("4:1 bank trade");
        assert_eq!(g.players[0].resources.get(give), 0);
        assert_eq!(g.players[0].resources.get(get), 1);
        assert_eq!(
            events_since(&g, seq),
            vec![Event::BankTraded { player: P0, give, get, rate: balance::BANK_TRADE_RATE }]
        );
    }

    // Reject Mana as give or get, same resource, insufficient funds, and off-turn.
    g.players[0].resources = balance::res_mana(3, 3, 3, 3, 10);
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Mana, get: Resource::Wood }, &mut rng),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Mana }, &mut rng),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Wood }, &mut rng),
        Err(RuleError::InvalidTrade)
    );
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron }, &mut rng),
        Err(RuleError::CannotAfford)
    );
    g.players[1].resources = balance::res(10, 0, 0, 0);
    assert_eq!(
        g.apply(P1, Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron }, &mut rng),
        Err(RuleError::NotYourTurn)
    );
}

#[test]
fn market_grants_2_to_1_rate_matching_underlying_tile_resource() {
    let mut rng = Rng::new(2);
    let mut g = custom_game(2);

    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_town_for_tile(&mut g, P0, wood_tile);
    g.players[0].resources = balance::MARKET_COST;
    g.apply(P0, Action::BuildTileBuilding { kind: TileBuildingKind::Market, tile: wood_tile }, &mut rng)
        .expect("build market on wood tile");

    assert!(g.has_active_market(P0));
    assert!(!g.has_active_market(P1));

    // Standard bank rate is ALWAYS 4:1 even with an active Market; Market 2:1 lives on the Market tile.
    assert_eq!(g.bank_rate(P0, Resource::Wood), Ok(balance::BANK_TRADE_RATE));
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(balance::MARKET_TRADE_RATE));
    assert_eq!(g.best_trade_rate(P0, Resource::Stone), Ok(balance::BANK_TRADE_RATE));
    assert_eq!(g.best_trade_rate(P0, Resource::Food), Ok(balance::BANK_TRADE_RATE));
    assert_eq!(g.best_trade_rate(P0, Resource::Iron), Ok(balance::BANK_TRADE_RATE));
    assert_eq!(g.bank_rate(P0, Resource::Mana), Err(RuleError::NonTradeableResource));

    // P1 does not benefit from P0's Market.
    assert_eq!(g.best_trade_rate(P1, Resource::Wood), Ok(balance::BANK_TRADE_RATE));

    // P0 cannot trade 2 Wood at the 4:1 bank, but CAN trade 2 Wood -> 1 Iron directly at the Wood Market tile.
    g.players[0].resources = balance::res(2, 2, 0, 0);
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Wood, get: Resource::Iron }, &mut rng),
        Err(RuleError::CannotAfford)
    );
    let seq = g.event_seq;
    g.apply(P0, Action::TradeAtMarket { tile: wood_tile, get: Resource::Iron }, &mut rng)
        .expect("2:1 market trade");
    assert_eq!(g.players[0].resources, balance::res(0, 2, 0, 1));
    assert_eq!(
        events_since(&g, seq),
        vec![Event::BankTraded {
            player: P0,
            give: Resource::Wood,
            get: Resource::Iron,
            rate: balance::MARKET_TRADE_RATE,
        }]
    );

    // 2 Stone is still insufficient at the 4:1 bank since P0 has no Stone Market.
    assert_eq!(
        g.apply(P0, Action::TradeWithBank { give: Resource::Stone, get: Resource::Iron }, &mut rng),
        Err(RuleError::CannotAfford)
    );
}

#[test]
fn duplicate_markets_do_not_stack_and_distinct_markets_unlock_each_resource() {
    let mut rng = Rng::new(3);
    let mut g = custom_game(2);

    let wood_a = tile_of(&g, Resource::Wood, 0);
    let wood_b = tile_of(&g, Resource::Wood, 1);
    let stone_a = tile_of(&g, Resource::Stone, 0);

    place_market(&mut g, P0, wood_a, None);
    place_market(&mut g, P0, wood_b, None);

    // Two Markets on Wood MUST remain 2:1 (never 1:1).
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(2));
    g.players[0].resources = balance::res(1, 0, 0, 0);
    assert_eq!(
        g.apply(P0, Action::TradeAtMarket { tile: wood_a, get: Resource::Food }, &mut rng),
        Err(RuleError::CannotAfford)
    );
    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.apply(P0, Action::TradeAtMarket { tile: wood_a, get: Resource::Food }, &mut rng)
        .expect("2:1 non-stacking trade");
    assert_eq!(g.players[0].resources, balance::res(0, 0, 1, 0));

    // Adding a Stone Market gives 2:1 on both Wood and Stone, while Food and Iron stay 4:1.
    place_market(&mut g, P0, stone_a, None);
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(2));
    assert_eq!(g.best_trade_rate(P0, Resource::Stone), Ok(2));
    assert_eq!(g.best_trade_rate(P0, Resource::Food), Ok(4));
    assert_eq!(g.best_trade_rate(P0, Resource::Iron), Ok(4));
}

#[test]
fn inactive_market_reverts_to_4_to_1_and_restoring_restores_2_to_1() {
    let mut rng = Rng::new(4);
    let mut g = custom_game(2);

    let wood_tile = tile_of(&g, Resource::Wood, 0);
    let v = g.board.tile(wood_tile).vertices[0];

    // Place Outpost + Market marked NoInfluence.
    g.buildings[v.index()] = Some(Building::new(P0, BuildingKind::Outpost));
    place_market(&mut g, P0, wood_tile, Some(InactiveReason::NoInfluence));
    assert!(!g.has_active_market(P0));
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(4));
    g.players[0].resources = balance::res(2, 0, 0, 0);
    assert_eq!(
        g.apply(P0, Action::TradeAtMarket { tile: wood_tile, get: Resource::Stone }, &mut rng),
        Err(RuleError::InvalidTarget)
    );

    // Unfunded Market also blocks 2:1 market trading.
    g.tile_buildings[wood_tile.index()].as_mut().unwrap().inactive = Some(InactiveReason::Unfunded);
    assert!(!g.has_active_market(P0));
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(4));

    // Upgrade Outpost -> Town reconciles influence and restores NoInfluence Market to Active (2:1).
    g.tile_buildings[wood_tile.index()].as_mut().unwrap().inactive = Some(InactiveReason::NoInfluence);
    g.players[0].resources = balance::TOWN_UPGRADE_COST;
    g.apply(P0, Action::UpgradeTown(v), &mut rng).expect("upgrade outpost to town");
    assert_eq!(g.tile_building(wood_tile).unwrap().inactive, None);
    assert!(g.has_active_market(P0));
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(2));

    // Barren tile safety: a Market on a barren tile does not count as active or grant 2:1.
    g.board.tiles[wood_tile.index()].barren = true;
    assert!(!g.has_active_market(P0));
    assert_eq!(g.best_trade_rate(P0, Resource::Wood), Ok(4));
}

#[test]
fn bank_step_uses_market_rates_and_never_trades_mana() {
    let mut g = custom_game(2);
    let cost = balance::res(0, 1, 0, 0);

    // Without Market: 3 Wood is not enough; 4 Wood suffices.
    assert_eq!(g.bank_step(P0, &balance::res(3, 0, 0, 0), &cost), None);
    assert_eq!(g.bank_step(P0, &balance::res(4, 0, 0, 0), &cost), Some((Resource::Wood, Resource::Stone)));

    // With active Wood Market: 2 Wood suffices, and 2:1 Wood is preferred over 4:1 Food.
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_market(&mut g, P0, wood_tile, None);
    assert_eq!(g.bank_step(P0, &balance::res(2, 0, 0, 0), &cost), Some((Resource::Wood, Resource::Stone)));
    assert_eq!(g.bank_step(P0, &balance::res(2, 0, 8, 0), &cost), Some((Resource::Wood, Resource::Stone)));

    // Never attempts to bank-trade FOR Mana or SELL Mana.
    let mana_cost = balance::res_mana(0, 0, 0, 0, 2);
    assert_eq!(g.bank_step(P0, &balance::res_mana(10, 10, 10, 10, 0), &mana_cost), None);
    assert_eq!(g.bank_step(P0, &balance::res_mana(0, 0, 0, 0, 10), &cost), None);
}

#[test]
fn immediate_player_trades_preserved_and_mana_rejected() {
    let mut rng = Rng::new(5);
    let mut g = custom_game(3);
    g.players[0].resources = balance::res_mana(5, 0, 0, 0, 5);
    g.players[1].resources = balance::res_mana(0, 5, 0, 0, 5);
    g.players[2].resources = balance::res_mana(0, 0, 5, 0, 5);

    // Mana rejected in ProposeTrade (give or want).
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeTrade {
                to: Some(P1),
                give: balance::res_mana(0, 0, 0, 0, 1),
                want: balance::res(0, 1, 0, 0),
            },
            &mut rng
        ),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeTrade {
                to: Some(P1),
                give: balance::res(1, 0, 0, 0),
                want: balance::res_mana(0, 0, 0, 0, 1),
            },
            &mut rng
        ),
        Err(RuleError::NonTradeableResource)
    );

    // Direct 1-on-1 trade settles immediately on AcceptTrade.
    g.apply(
        P0,
        Action::ProposeTrade { to: Some(P1), give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .expect("propose direct");
    g.apply(P1, Action::AcceptTrade, &mut rng).expect("accept direct");
    assert!(g.trade.is_none());
    assert_eq!(g.players[0].resources, balance::res_mana(3, 1, 0, 0, 5));
    assert_eq!(g.players[1].resources, balance::res_mana(2, 4, 0, 0, 5));

    // Open broadcast trade: Counter (rejecting Mana), Decline, and Confirm.
    g.apply(
        P0,
        Action::ProposeTrade { to: None, give: balance::res(2, 0, 0, 0), want: balance::res(0, 0, 2, 0) },
        &mut rng,
    )
    .expect("propose broadcast");
    assert_eq!(
        g.apply(
            P2,
            Action::CounterTrade { give: balance::res_mana(1, 0, 0, 0, 1), want: balance::res(0, 0, 1, 0) },
            &mut rng
        ),
        Err(RuleError::NonTradeableResource)
    );
    g.apply(P2, Action::CounterTrade { give: balance::res(1, 0, 0, 0), want: balance::res(0, 0, 1, 0) }, &mut rng)
        .expect("counter");
    g.apply(P1, Action::DeclineTrade, &mut rng).expect("decline");
    g.apply(P0, Action::ConfirmTrade { with: P2 }, &mut rng).expect("confirm");
    assert!(g.trade.is_none());
    assert_eq!(g.players[0].resources, balance::res_mana(2, 1, 1, 0, 5));
    assert_eq!(g.players[2].resources, balance::res_mana(1, 0, 4, 0, 5));

    // Propose + Cancel works cleanly.
    g.apply(
        P0,
        Action::ProposeTrade { to: Some(P1), give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .expect("propose");
    g.apply(P0, Action::CancelTrade, &mut rng).expect("cancel");
    assert!(g.trade.is_none());

    // Inactive target rejected.
    g.players[2].eliminated = true;
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeTrade { to: Some(P2), give: balance::res(1, 0, 0, 0), want: balance::res(0, 0, 1, 0) },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );

    // suggest_offer ignores Mana.
    let (give, want) = suggest_offer(&balance::res_mana(3, 0, 0, 0, 10), &balance::res_mana(0, 2, 0, 0, 5));
    assert_eq!(give.mana, 0);
    assert_eq!(want.mana, 0);
    assert_eq!(want, balance::res(0, 2, 0, 0));
    assert_eq!(give, balance::res(2, 0, 0, 0));
}

#[test]
fn recurring_trade_unlock_gate_and_proposal_validation() {
    let mut rng = Rng::new(6);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);

    // Requires active Market.
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::RequiresActiveMarket)
    );

    // Inactive Market still fails.
    place_market(&mut g, P0, wood_tile, Some(InactiveReason::NoInfluence));
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::RequiresActiveMarket)
    );

    // Activate Market.
    g.tile_buildings[wood_tile.index()].as_mut().unwrap().inactive = None;

    // Setup phase rejected.
    let saved_phase = g.phase;
    g.phase = Phase::Setup { step: 0, placing: kings_cove_engine::SetupPlacing::Building };
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::SetupInProgress)
    );
    g.phase = saved_phase;

    // Off-turn rejected.
    assert_eq!(
        g.apply(
            P1,
            Action::ProposeRecurringTrade { to: P0, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::NotYourTurn)
    );

    // Invalid target: self, non-existent, forfeited, eliminated.
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P0, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade {
                to: PlayerId(9),
                give: balance::res(1, 0, 0, 0),
                want: balance::res(0, 1, 0, 0),
            },
            &mut rng
        ),
        Err(RuleError::NoSuchPlayer)
    );
    g.players[2].forfeited = true;
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P2, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );
    g.players[2].forfeited = false;
    g.players[2].eliminated = true;
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P2, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );
    g.players[2].eliminated = false;

    // Mana and empty bundles rejected.
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade {
                to: P1,
                give: balance::res_mana(0, 0, 0, 0, 1),
                want: balance::res(0, 1, 0, 0),
            },
            &mut rng
        ),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade {
                to: P1,
                give: balance::res(1, 0, 0, 0),
                want: balance::res_mana(0, 0, 0, 0, 1),
            },
            &mut rng
        ),
        Err(RuleError::NonTradeableResource)
    );
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: Resources::ZERO, want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: Resources::ZERO },
            &mut rng
        ),
        Err(RuleError::InvalidTrade)
    );

    // Valid proposal succeeds even with 0 current reserves (for future round-end settlement).
    assert_eq!(g.players[0].resources, Resources::ZERO);
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::ProposeRecurringTrade { to: P1, give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .expect("valid recurring proposal");
    assert_eq!(
        events_since(&g, seq),
        vec![Event::RecurringTradeProposed {
            from: P0,
            to: P1,
            give: balance::res(2, 0, 0, 0),
            want: balance::res(0, 1, 0, 0),
        }]
    );

    // Cannot propose a second while one is pending.
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P2, give: balance::res(1, 0, 0, 0), want: balance::res(0, 0, 1, 0) },
            &mut rng
        ),
        Err(RuleError::RecurringTradeAlreadyPending)
    );
}

#[test]
fn recurring_trade_accept_decline_and_off_turn_cancel() {
    let mut rng = Rng::new(7);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_market(&mut g, P0, wood_tile, None);

    // No pending proposal yet.
    assert_eq!(g.apply(P1, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P1, Action::DeclineRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));

    // Propose P0 -> P1.
    g.apply(
        P0,
        Action::ProposeRecurringTrade { to: P1, give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .expect("propose");

    // Proposer and 3rd party cannot accept or decline.
    assert_eq!(g.apply(P0, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P2, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P2, Action::DeclineRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));

    // P1 declines.
    let seq = g.event_seq;
    g.apply(P1, Action::DeclineRecurringTrade, &mut rng).expect("decline");
    assert!(g.pending_recurring_trade.is_none());
    assert!(g.recurring_trades.is_empty());
    assert_eq!(events_since(&g, seq), vec![Event::RecurringTradeDeclined { from: P0, to: P1 }]);

    // Propose again and P1 accepts.
    let seq = g.event_seq;
    g.apply(
        P0,
        Action::ProposeRecurringTrade { to: P1, give: balance::res(2, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
        &mut rng,
    )
    .expect("re-propose");
    g.apply(P1, Action::AcceptRecurringTrade, &mut rng).expect("accept");
    assert!(g.pending_recurring_trade.is_none());
    assert_eq!(g.recurring_trades.len(), 1);
    let rt = &g.recurring_trades[0];
    assert_eq!(rt.id, RecurringTradeId(1));
    assert_eq!(rt.party_a, P0);
    assert_eq!(rt.party_b, P1);
    assert_eq!(rt.a_gives, balance::res(2, 0, 0, 0));
    assert_eq!(rt.b_gives, balance::res(0, 1, 0, 0));
    assert_eq!(rt.created_round, 1);
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeEstablished {
        id: RecurringTradeId(1),
        party_a: P0,
        party_b: P1,
        a_gives: balance::res(2, 0, 0, 0),
        b_gives: balance::res(0, 1, 0, 0),
    }));

    // Third party P2 cannot cancel P0-P1's trade.
    assert_eq!(
        g.apply(P2, Action::CancelRecurringTrade { id: RecurringTradeId(1) }, &mut rng),
        Err(RuleError::NoSuchRecurringTrade)
    );

    // Party B (P1) cancels while it is still Party A's (P0's) turn!
    assert_eq!(g.current, P0);
    let seq = g.event_seq;
    g.apply(P1, Action::CancelRecurringTrade { id: RecurringTradeId(1) }, &mut rng).expect("off-turn cancel by B");
    assert!(g.recurring_trades.is_empty());
    assert_eq!(
        events_since(&g, seq),
        vec![Event::RecurringTradeCancelled { id: RecurringTradeId(1), by: Some(P1) }]
    );
    assert_eq!(
        g.apply(P0, Action::CancelRecurringTrade { id: RecurringTradeId(1) }, &mut rng),
        Err(RuleError::NoSuchRecurringTrade)
    );

    // Establish a second trade (gets monotonic ID 2), then Party A cancels during Party B's turn!
    let id2 = establish_recurring(&mut g, P0, P1, balance::res(1, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);
    assert_eq!(id2, RecurringTradeId(2));
    g.apply(P0, Action::EndTurn, &mut rng).expect("end P0 turn");
    assert_eq!(g.current, P1);
    let seq = g.event_seq;
    g.apply(P0, Action::CancelRecurringTrade { id: id2 }, &mut rng).expect("off-turn cancel by A");
    assert!(g.recurring_trades.is_empty());
    assert_eq!(events_since(&g, seq), vec![Event::RecurringTradeCancelled { id: id2, by: Some(P0) }]);
}

#[test]
fn recurring_trade_atomic_round_end_settlement_and_skip_without_partial_transfer() {
    let mut rng = Rng::new(8);
    let mut g = custom_game(2);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_market(&mut g, P0, wood_tile, None);

    let id = establish_recurring(&mut g, P0, P1, balance::res(2, 0, 0, 0), balance::res(0, 0, 0, 1), &mut rng);

    // Round 1 end: both funded -> exact atomic swap.
    // Give P0 Wood + Food buffer to keep Market (1W, 1F) funded across rounds.
    g.players[0].resources = balance::res(4, 0, 10, 0);
    g.players[1].resources = balance::res(0, 0, 0, 2);
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end triggers end_round");
    assert_eq!(g.round, 2);
    assert_eq!(g.players[0].resources, balance::res_mana(1, 0, 9, 1, 1));
    assert_eq!(g.players[1].resources, balance::res_mana(2, 0, 0, 1, 1));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSettled {
        id,
        party_a: P0,
        party_b: P1,
        a_gives: balance::res(2, 0, 0, 0),
        b_gives: balance::res(0, 0, 0, 1),
    }));
    assert_eq!(g.recurring_trades.len(), 1);

    // Round 2 end: P0 short (1 Wood < 2 Wood), P1 funded (1 Iron) -> ZERO partial transfer!
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    assert_eq!(g.round, 3);
    assert_eq!(g.players[0].resources, balance::res_mana(0, 0, 8, 1, 2));
    assert_eq!(g.players[1].resources, balance::res_mana(2, 0, 0, 1, 2));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSkipped {
        id,
        reason: RecurringSkipReason::InsufficientResources,
    }));
    assert_eq!(g.recurring_trades.len(), 1, "skipped agreement must remain active");

    // Round 3 end: P0 funded (4 Wood -> 3 Wood after Round 4 Market upkeep), P1 short (0 Iron) -> ZERO partial transfer!
    g.players[0].resources = balance::res(4, 0, 5, 0);
    g.players[1].resources = balance::res(0, 0, 0, 0);
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    assert_eq!(g.players[0].resources, balance::res_mana(3, 0, 4, 0, 1));
    assert_eq!(g.players[1].resources, balance::res_mana(0, 0, 0, 0, 1));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSkipped {
        id,
        reason: RecurringSkipReason::InsufficientResources,
    }));

    // Round 4 end: P1 now has Iron -> trade settles again automatically!
    g.players[1].resources = balance::res(0, 0, 0, 1);
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    assert_eq!(g.players[0].resources, balance::res_mana(0, 0, 3, 1, 2));
    assert_eq!(g.players[1].resources, balance::res_mana(2, 0, 0, 0, 1));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSettled {
        id,
        party_a: P0,
        party_b: P1,
        a_gives: balance::res(2, 0, 0, 0),
        b_gives: balance::res(0, 0, 0, 1),
    }));
}

#[test]
fn recurring_trade_suspends_on_no_active_market_and_resumes_when_restored() {
    let mut rng = Rng::new(9);
    let mut g = custom_game(2);
    let m0 = tile_of(&g, Resource::Wood, 0);
    let m1 = tile_of(&g, Resource::Stone, 0);
    place_market(&mut g, P0, m0, None);

    let id = establish_recurring(&mut g, P0, P1, balance::res(1, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);

    // P0's Market becomes inactive -> neither party has an active Market -> suspended (NoActiveMarket).
    g.tile_buildings[m0.index()].as_mut().unwrap().inactive = Some(InactiveReason::NoInfluence);
    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[1].resources = balance::res(0, 2, 0, 0);

    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    assert_eq!(g.players[0].resources, balance::res_mana(2, 0, 0, 0, 1));
    assert_eq!(g.players[1].resources, balance::res_mana(0, 2, 0, 0, 1));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSkipped {
        id,
        reason: RecurringSkipReason::NoActiveMarket,
    }));
    assert_eq!(g.recurring_trades.len(), 1, "suspended agreement stays active");

    // P1 gets an active Market (funded with Wood + Food) while P0's is still inactive -> settlement resumes!
    place_market(&mut g, P1, m1, None);
    g.players[1].resources.wood = 2;
    g.players[1].resources.food = 2;
    let seq = g.event_seq;
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    assert_eq!(g.players[0].resources, balance::res_mana(1, 1, 0, 0, 2));
    assert_eq!(g.players[1].resources, balance::res_mana(2, 1, 1, 0, 2));
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSettled {
        id,
        party_a: P0,
        party_b: P1,
        a_gives: balance::res(1, 0, 0, 0),
        b_gives: balance::res(0, 1, 0, 0),
    }));
}

#[test]
fn multi_agreement_deterministic_ascending_id_order_contention_and_chaining() {
    // Part A: Resource contention resolves strictly in ascending RecurringTradeId order.
    let mut rng = Rng::new(10);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_market(&mut g, P0, wood_tile, None);

    let id1 = establish_recurring(&mut g, P0, P1, balance::res(2, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);
    let id2 = establish_recurring(&mut g, P0, P2, balance::res(2, 0, 0, 0), balance::res(0, 0, 1, 0), &mut rng);
    assert!(id1 < id2);

    // Reverse internal storage order to prove sorting by ascending `id` is enforced.
    g.recurring_trades.reverse();

    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[1].resources = balance::res(0, 3, 0, 0);
    g.players[2].resources = balance::res(0, 0, 3, 0);

    let seq = g.event_seq;
    g.end_round(&mut rng);
    let evs = events_since(&g, seq);
    let pos1 = evs
        .iter()
        .position(|e| {
            matches!(
                e,
                Event::RecurringTradeSettled { id, .. } if *id == id1
            )
        })
        .expect("trade 1 settled");
    let pos2 = evs
        .iter()
        .position(|e| {
            matches!(
                e,
                Event::RecurringTradeSkipped { id, reason: RecurringSkipReason::InsufficientResources } if *id == id2
            )
        })
        .expect("trade 2 skipped due to trade 1 consuming P0 wood");
    assert!(pos1 < pos2, "trades must resolve in ascending RecurringTradeId order");
    assert_eq!(g.players[0].resources, balance::res(0, 1, 0, 0));
    assert_eq!(g.players[1].resources, balance::res(2, 2, 0, 0));
    assert_eq!(g.players[2].resources, balance::res(0, 0, 3, 0));

    // Part B: Chaining — Trade 1 funds P1 with Food so Trade 2 between P0 and P1 can also settle.
    let mut g2 = custom_game(3);
    let wood_tile_2 = tile_of(&g2, Resource::Wood, 0);
    let stone_tile_2 = tile_of(&g2, Resource::Stone, 0);
    place_market(&mut g2, P0, wood_tile_2, None);
    place_market(&mut g2, P1, stone_tile_2, None);

    let chain_1 = establish_recurring(&mut g2, P1, P2, balance::res(0, 2, 0, 0), balance::res(0, 0, 2, 0), &mut rng);
    let chain_2 = establish_recurring(&mut g2, P0, P1, balance::res(2, 0, 0, 0), balance::res(0, 0, 2, 0), &mut rng);
    assert!(chain_1 < chain_2);

    g2.players[0].resources = balance::res(2, 0, 0, 0);
    g2.players[1].resources = balance::res(0, 2, 0, 0); // 0 Food initially!
    g2.players[2].resources = balance::res(0, 0, 2, 0);

    // Projection predicts both trades settle thanks to chaining.
    let proj_p0 = g2.project_recurring_trades(P0);
    assert_eq!(proj_p0.len(), 1);
    assert_eq!(proj_p0[0].id, chain_2);
    assert!(proj_p0[0].expected_to_settle);
    assert_eq!(proj_p0[0].skip_reason, None);

    g2.end_round(&mut rng);
    assert_eq!(g2.players[0].resources, balance::res(0, 0, 2, 0));
    assert_eq!(g2.players[1].resources, balance::res(2, 0, 0, 0));
    assert_eq!(g2.players[2].resources, balance::res(0, 2, 0, 0));
}

#[test]
fn forfeit_cancels_all_recurring_trades_for_player_and_eliminated_party_skips() {
    let mut rng = Rng::new(11);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    let stone_tile = tile_of(&g, Resource::Stone, 0);
    place_market(&mut g, P0, wood_tile, None);
    place_market(&mut g, P1, stone_tile, None);

    let id_01 = establish_recurring(&mut g, P0, P1, balance::res(1, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);
    let id_12 = establish_recurring(&mut g, P1, P2, balance::res(0, 1, 0, 0), balance::res(0, 0, 1, 0), &mut rng);
    let id_02 = establish_recurring(&mut g, P0, P2, balance::res(1, 0, 0, 0), balance::res(0, 0, 1, 0), &mut rng);

    // Also create a pending proposal involving P1.
    g.current = P0;
    g.apply(
        P0,
        Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: balance::res(0, 0, 0, 1) },
        &mut rng,
    )
    .expect("pending proposal");
    assert!(g.pending_recurring_trade.is_some());

    // P1 forfeits -> cancels pending proposal + trades involving P1 in ascending ID order, leaves P0-P2 intact.
    let seq = g.event_seq;
    g.apply(P1, Action::Forfeit, &mut rng).expect("P1 forfeits");
    assert!(g.pending_recurring_trade.is_none());
    assert_eq!(g.recurring_trades.len(), 1);
    assert_eq!(g.recurring_trades[0].id, id_02);
    let evs = events_since(&g, seq);
    let pos_01 = evs
        .iter()
        .position(|e| *e == Event::RecurringTradeCancelled { id: id_01, by: None })
        .expect("id_01 cancelled");
    let pos_12 = evs
        .iter()
        .position(|e| *e == Event::RecurringTradeCancelled { id: id_12, by: None })
        .expect("id_12 cancelled");
    assert!(pos_01 < pos_12);

    // P0-P2 trade still settles at round end.
    g.players[0].resources = balance::res(1, 0, 0, 0);
    g.players[2].resources = balance::res(0, 0, 1, 0);
    g.end_round(&mut rng);
    assert_eq!(g.players[0].resources, balance::res(0, 0, 1, 0));
    assert_eq!(g.players[2].resources, balance::res(1, 0, 0, 0));

    // Defensive check: if a party in recurring_trades is marked eliminated, settlement & projection skip with PartyInactive.
    g.players[2].eliminated = true;
    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[2].resources = balance::res(0, 0, 2, 0);
    let proj = g.project_recurring_trades(P0);
    assert_eq!(proj.len(), 1);
    assert!(!proj[0].expected_to_settle);
    assert_eq!(proj[0].skip_reason, Some(RecurringSkipReason::PartyInactive));

    let seq = g.event_seq;
    g.end_round(&mut rng);
    assert!(events_since(&g, seq).contains(&Event::RecurringTradeSkipped {
        id: id_02,
        reason: RecurringSkipReason::PartyInactive,
    }));
    assert_eq!(g.players[0].resources, balance::res(2, 0, 0, 0));
    assert_eq!(g.players[2].resources, balance::res(0, 0, 2, 0));
}

#[test]
fn economy_projection_reflects_recurring_trades_and_matches_actual_round_transition() {
    let mut rng = Rng::new(12);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    let stone_tile = tile_of(&g, Resource::Stone, 0);

    // Give P0 a Town touching wood_tile (and whatever 2 other tiles share that vertex) + active Market on wood_tile.
    let v0 = place_town_for_tile(&mut g, P0, wood_tile);
    place_market(&mut g, P0, wood_tile, None);

    // Give P0 a Villager (1 Food upkeep/turn) on a tile not touching any neutral structure.
    let unit_tile = tile_of(&g, Resource::Iron, 0);
    g.units.push(Unit::new(UnitId(1), P0, UnitKind::Villager, unit_tile));

    // Trade 1: P0 gives 2 Wood, receives 2 Food from P1 (will settle!).
    let id1 = establish_recurring(&mut g, P0, P1, balance::res(2, 0, 0, 0), balance::res(0, 0, 2, 0), &mut rng);
    // Trade 2: P0 gives 3 Wood, receives 1 Stone from P2 (will skip because Trade 1 drains P0's Wood!).
    let id2 = establish_recurring(&mut g, P0, P2, balance::res(3, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);

    // Ensure P0 starts with 2 Wood, 0 Food; P1 has 2 Food; P2 has 2 Stone (and P1/P2 have no settlements so their stockpiles won't change during their turns).
    // Clear any Food tiles touching v0 so P0 relies on Trade 1's Food to feed the Villager without starving!
    let v0_tiles: Vec<TileId> = g.board.vertex(v0).tiles.clone();
    for t in v0_tiles {
        if g.board.tiles[t.index()].resource == Resource::Food {
            g.board.tiles[t.index()].resource = Resource::Wood;
        }
    }
    let _ = stone_tile;
    g.players[0].resources = balance::res(2, 0, 0, 0);
    g.players[1].resources = balance::res(0, 0, 2, 0);
    g.players[2].resources = balance::res(0, 2, 0, 0);

    let proj = g.economy_projection(P0);
    assert_eq!(proj.recurring_trades.len(), 2);

    assert_eq!(proj.recurring_trades[0].id, id1);
    assert_eq!(proj.recurring_trades[0].partner, P1);
    assert_eq!(proj.recurring_trades[0].give, balance::res(2, 0, 0, 0));
    assert_eq!(proj.recurring_trades[0].receive, balance::res(0, 0, 2, 0));
    assert_eq!(proj.recurring_trades[0].delta, ResourceDelta { wood: -2, stone: 0, food: 2, iron: 0, mana: 0 });
    assert!(proj.recurring_trades[0].expected_to_settle);
    assert_eq!(proj.recurring_trades[0].skip_reason, None);

    assert_eq!(proj.recurring_trades[1].id, id2);
    assert_eq!(proj.recurring_trades[1].partner, P2);
    assert_eq!(proj.recurring_trades[1].delta, ResourceDelta { wood: -3, stone: 1, food: 0, iron: 0, mana: 0 });
    assert!(!proj.recurring_trades[1].expected_to_settle);
    assert_eq!(proj.recurring_trades[1].skip_reason, Some(RecurringSkipReason::InsufficientResources));

    // Villager should NOT starve because Trade 1 brings +2 Food before upkeep!
    assert!(proj.projected_unit_deficits.is_empty());

    // Verify net_income = production + settling_trade_deltas - upkeep.
    let mut expected_net = ResourceDelta::from_resources(&proj.production.total);
    expected_net.add_delta(&proj.recurring_trades[0].delta);
    expected_net.sub_resources(&proj.upkeep.total);
    assert_eq!(proj.net_income, expected_net);

    // Now actually finish Round 1 (P0 -> P1 -> P2 -> end_round -> P0 Round 2 begin_turn) and verify exact equality!
    g.apply(P0, Action::EndTurn, &mut rng).expect("P0 end");
    g.apply(P1, Action::EndTurn, &mut rng).expect("P1 end");
    g.apply(P2, Action::EndTurn, &mut rng).expect("P2 end triggers end_round + P0 turn 2");
    assert_eq!(g.round, 2);
    assert_eq!(g.current, P0);
    assert_eq!(g.players[0].resources, proj.projected_stockpile);
    assert_eq!(g.unit(UnitId(1)).unwrap().hp, UnitKind::Villager.max_hp());

    // Sanity check Game::new setup flow initializes commerce fields cleanly.
    let settings = Settings { map_size: MapSize::ExtraSmall, victory_points: 10, ..Settings::default() };
    let fresh = Game::new(&names(2), &settings, &mut rng);
    assert!(fresh.recurring_trades.is_empty());
    assert!(fresh.pending_recurring_trade.is_none());
    assert_eq!(fresh.next_recurring_trade_id, 1);
}

#[test]
fn recurring_trade_phase_inactive_guards_and_turn_change_clears_pending() {
    let mut rng = Rng::new(13);
    let mut g = custom_game(3);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    let stone_tile = tile_of(&g, Resource::Stone, 0);
    place_market(&mut g, P0, wood_tile, None);
    place_market(&mut g, P1, stone_tile, None);

    let id = establish_recurring(&mut g, P0, P1, balance::res(1, 0, 0, 0), balance::res(0, 1, 0, 0), &mut rng);

    // Pending proposal is cleared on EndTurn so next player (with funded Market) can propose freely.
    g.players[1].resources.wood = 2;
    g.players[1].resources.food = 2;
    g.apply(
        P0,
        Action::ProposeRecurringTrade { to: P2, give: balance::res(1, 0, 0, 0), want: balance::res(0, 0, 1, 0) },
        &mut rng,
    )
    .expect("P0 proposes");
    assert!(g.pending_recurring_trade.is_some());
    g.apply(P0, Action::EndTurn, &mut rng).expect("end P0 turn clears pending");
    assert!(g.pending_recurring_trade.is_none());
    assert_eq!(g.current, P1);
    g.apply(
        P1,
        Action::ProposeRecurringTrade { to: P2, give: balance::res(0, 1, 0, 0), want: balance::res(0, 0, 1, 0) },
        &mut rng,
    )
    .expect("P1 proposes without Pending conflict");

    // Inactive players cannot accept, decline, or cancel.
    g.players[2].forfeited = true;
    assert_eq!(g.apply(P2, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P2, Action::DeclineRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P2, Action::CancelRecurringTrade { id }, &mut rng), Err(RuleError::AlreadyForfeited));
    g.players[2].forfeited = false;
    g.players[2].eliminated = true;
    assert_eq!(g.apply(P2, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::NoPendingRecurringTrade));
    assert_eq!(g.apply(P2, Action::CancelRecurringTrade { id }, &mut rng), Err(RuleError::PlayerEliminated));
    g.players[2].eliminated = false;

    // Setup phase rejects CancelRecurringTrade.
    g.phase = Phase::Setup { step: 0, placing: kings_cove_engine::SetupPlacing::Building };
    assert_eq!(g.apply(P0, Action::CancelRecurringTrade { id }, &mut rng), Err(RuleError::SetupInProgress));

    // Finished phase rejects Accept, Decline, Cancel, and Propose.
    g.phase = Phase::Finished { winner: P0, reason: kings_cove_engine::VictoryReason::VictoryPoints };
    assert_eq!(g.apply(P2, Action::AcceptRecurringTrade, &mut rng), Err(RuleError::GameOver));
    assert_eq!(g.apply(P2, Action::DeclineRecurringTrade, &mut rng), Err(RuleError::GameOver));
    assert_eq!(g.apply(P0, Action::CancelRecurringTrade { id }, &mut rng), Err(RuleError::GameOver));
    assert_eq!(
        g.apply(
            P0,
            Action::ProposeRecurringTrade { to: P1, give: balance::res(1, 0, 0, 0), want: balance::res(0, 1, 0, 0) },
            &mut rng
        ),
        Err(RuleError::GameOver)
    );
}

#[test]
fn recurring_trade_overlapping_multi_resource_bundles_and_signed_deltas() {
    let mut rng = Rng::new(14);
    let mut g = custom_game(2);
    let wood_tile = tile_of(&g, Resource::Wood, 0);
    place_market(&mut g, P0, wood_tile, None);

    // P0 gives 2 Wood + 1 Stone; P1 gives 1 Wood + 2 Food (overlapping Wood!).
    let a_gives = balance::res(2, 1, 0, 0);
    let b_gives = balance::res(1, 0, 2, 0);
    let id = establish_recurring(&mut g, P0, P1, a_gives, b_gives, &mut rng);

    g.players[0].resources = balance::res(2, 1, 0, 0);
    g.players[1].resources = balance::res(1, 0, 2, 0);

    let proj0 = g.project_recurring_trades(P0);
    assert_eq!(proj0.len(), 1);
    assert_eq!(proj0[0].id, id);
    assert_eq!(proj0[0].partner, P1);
    assert!(proj0[0].expected_to_settle);
    assert_eq!(proj0[0].delta, ResourceDelta { wood: -1, stone: -1, food: 2, iron: 0, mana: 0 });

    let proj1 = g.project_recurring_trades(P1);
    assert_eq!(proj1.len(), 1);
    assert_eq!(proj1[0].id, id);
    assert_eq!(proj1[0].partner, P0);
    assert!(proj1[0].expected_to_settle);
    assert_eq!(proj1[0].delta, ResourceDelta { wood: 1, stone: 1, food: -2, iron: 0, mana: 0 });

    g.end_round(&mut rng);
    assert_eq!(g.players[0].resources, balance::res(1, 0, 2, 0));
    assert_eq!(g.players[1].resources, balance::res(2, 1, 0, 0));
}
