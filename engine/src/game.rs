//! The game as a deterministic state machine: [`Game::apply`] validates an
//! [`Action`] from a player and executes it, drawing any randomness from the
//! [`Rng`] its caller (the server) owns.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    balance::{self, Settings},
    board::Board,
    rng::Rng,
    types::{EdgeId, PlayerId, Resource, Resources, RobberId, TileId, UnitId, VertexId},
};

/// One building, upgraded in place: Outpost → Town → City.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildingKind {
    /// Every new building starts here: produces, worth nothing.
    Outpost,
    /// Produces, worth [`balance::TOWN_POINTS`], lets units deploy next to it.
    Town,
    /// Produces double, worth [`balance::CITY_POINTS`], lets units deploy next to it.
    City,
}

impl BuildingKind {
    pub fn points(self) -> u32 {
        match self {
            BuildingKind::Outpost => 0,
            BuildingKind::Town => balance::TOWN_POINTS,
            BuildingKind::City => balance::CITY_POINTS,
        }
    }

    /// Resources collected per matching adjacent tile.
    pub fn yield_per_tile(self) -> u32 {
        match self {
            BuildingKind::Outpost => balance::OUTPOST_YIELD,
            BuildingKind::Town => balance::TOWN_YIELD,
            BuildingKind::City => balance::CITY_YIELD,
        }
    }

    /// The level above, and what reaching it costs.
    pub fn upgrade(self) -> Option<(BuildingKind, Resources)> {
        match self {
            BuildingKind::Outpost => Some((BuildingKind::Town, balance::TOWN_UPGRADE_COST)),
            BuildingKind::Town => Some((BuildingKind::City, balance::CITY_UPGRADE_COST)),
            BuildingKind::City => None,
        }
    }

    /// Towns and cities: count toward robber capacity and deploy units.
    pub fn is_settlement(self) -> bool {
        self != BuildingKind::Outpost
    }

    pub fn name(self) -> &'static str {
        match self {
            BuildingKind::Outpost => "outpost",
            BuildingKind::Town => "town",
            BuildingKind::City => "castle",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Building {
    pub owner: PlayerId,
    pub kind: BuildingKind,
}

/// A spell a player casts on their turn. All share the caster's mana; each
/// has its own price, which a caster with a city does not pay.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Spell {
    /// A tile produces nothing for its next rolls.
    Frost,
    /// A tile produces double for its next rolls.
    Bounty,
    /// Moves a robber to any free tile.
    Lure,
    /// Two tiles trade numbers for their next rolls.
    Swap,
    /// The caster's next roll pays one of each resource their buildings touch.
    Windfall,
    /// The next roll, whoever makes it, comes up as a tile's number half the time.
    Luck,
    /// For its rounds, fells every bandit and every other player's knight on
    /// its tile and the tiles around, and keeps other knights out.
    Ward,
}

impl Spell {
    pub const ALL: [Spell; 7] =
        [Spell::Frost, Spell::Bounty, Spell::Lure, Spell::Swap, Spell::Windfall, Spell::Luck, Spell::Ward];

    pub fn cost(self) -> Resources {
        match self {
            Spell::Frost => balance::FROST_COST,
            Spell::Bounty => balance::BOUNTY_COST,
            Spell::Lure => balance::LURE_COST,
            Spell::Swap => balance::SWAP_COST,
            Spell::Windfall => balance::WINDFALL_COST,
            Spell::Luck => balance::LUCK_COST,
            Spell::Ward => balance::WARD_COST,
        }
    }

    /// How many tiles it is cast on: for Lure the robber's, then where it
    /// goes; for Swap the two that trade numbers.
    pub fn targets(self) -> usize {
        match self {
            Spell::Frost | Spell::Bounty | Spell::Luck | Spell::Ward => 1,
            Spell::Lure | Spell::Swap => 2,
            Spell::Windfall => 0,
        }
    }

    /// Stops its tile producing.
    pub fn stops(self) -> bool {
        self == Spell::Frost
    }

    /// Doubles its tile's production.
    pub fn doubles(self) -> bool {
        self == Spell::Bounty
    }

    /// The rolls of its tile's number it lingers there for, for those that do.
    pub fn lasting(self) -> Option<u32> {
        match self {
            Spell::Frost | Spell::Bounty | Spell::Swap => Some(balance::SPELL_CHARGES),
            Spell::Lure | Spell::Windfall | Spell::Luck | Spell::Ward => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Spell::Frost => "frost",
            Spell::Bounty => "bounty",
            Spell::Lure => "lure",
            Spell::Swap => "swap",
            Spell::Windfall => "windfall",
            Spell::Luck => "luck",
            Spell::Ward => "ward",
        }
    }
}

/// A spell lingering on a tile (and, for Swap, its `partner`) for its
/// remaining `charges`, or (a ward) until the end of round `last_round`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enchantment {
    pub tile: TileId,
    pub spell: Spell,
    pub caster: PlayerId,
    pub charges: u32,
    #[serde(default)]
    pub partner: Option<TileId>,
    #[serde(default)]
    pub last_round: Option<u32>,
}

impl Enchantment {
    pub fn touches(&self, tile: TileId) -> bool {
        self.tile == tile || self.partner == Some(tile)
    }
}

/// A building of the island's own, standing on a tile for the whole match:
/// it serves whoever's knight stands on it, and draws a bandit while empty.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    /// Worth [`balance::SHRINE_POINTS`] to its holder.
    Shrine,
    /// Pays its holder [`balance::MINE_YIELD`] of iron or stone, drawn, at
    /// the start of each of their turns.
    Mine,
    /// Pays its holder [`balance::MILL_YIELD`] wood at the start of each of
    /// their turns.
    LumberMill,
}

impl StructureKind {
    pub const ALL: [StructureKind; 3] = [StructureKind::Shrine, StructureKind::Mine, StructureKind::LumberMill];

    pub fn name(self) -> &'static str {
        match self {
            StructureKind::Shrine => "shrine",
            StructureKind::Mine => "mine",
            StructureKind::LumberMill => "lumber mill",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Structure {
    pub kind: StructureKind,
    pub tile: TileId,
}

/// Something that turns up on the island at the end of a round, for a
/// knight to walk onto.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    /// [`balance::IRON_ORE_FIND`] for the finder.
    IronOre,
    /// [`balance::SUPPLIES_FIND`] of one resource, drawn when found.
    Supplies,
    /// The finder's mana refills at once.
    ManaCrystal,
    /// One free cast of a spell, drawn when found.
    Scroll,
    /// A knight card for the finder.
    Recruit,
    /// Carried by the knight, worth [`balance::RELIC_POINTS`] to its owner;
    /// dropped where the knight falls.
    Relic,
    /// The knight that steps on it falls.
    Trap,
    /// [`balance::HOARD_FIND`], but a robber appears next to it.
    Hoard,
}

impl ItemKind {
    pub const ALL: [ItemKind; 8] = [
        ItemKind::IronOre,
        ItemKind::Supplies,
        ItemKind::ManaCrystal,
        ItemKind::Scroll,
        ItemKind::Recruit,
        ItemKind::Relic,
        ItemKind::Trap,
        ItemKind::Hoard,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ItemKind::IronOre => "iron ore",
            ItemKind::Supplies => "supplies",
            ItemKind::ManaCrystal => "mana crystal",
            ItemKind::Scroll => "spell scroll",
            ItemKind::Recruit => "recruit",
            ItemKind::Relic => "relic",
            ItemKind::Trap => "trap",
            ItemKind::Hoard => "bandit's hoard",
        }
    }
}

/// An item lying on a tile until a knight walks onto it, a robber lands on
/// it, or it vanishes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub tile: TileId,
    /// What it is; `None` in a player's view (see [`Game::hide_items`])
    /// until a knight finds it, unless `revealed`.
    pub kind: Option<ItemKind>,
    /// Everyone knows what it is: relics a fallen knight dropped.
    pub revealed: bool,
    /// How many: more than one only for relics a knight dropped together.
    pub count: u32,
    /// It vanishes at the end of this round.
    pub last_round: u32,
}

/// A knight's blockade of the tile it stands on: the tile produces nothing,
/// and the knight neither moves nor attacks.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blockade {
    Holding,
    /// Packing up: it holds until the end of round `free_after`.
    Lifting {
        free_after: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub id: UnitId,
    pub owner: PlayerId,
    pub tile: TileId,
    /// May move or attack this turn.
    pub ready: bool,
    /// Relics it carries for its owner.
    #[serde(default)]
    pub relics: u32,
    #[serde(default)]
    pub blockade: Option<Blockade>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Robber {
    pub id: RobberId,
    pub tile: TileId,
    /// Skips the end-of-round moves up to and including this round
    /// (set when a player relocates it on a 7).
    pub frozen_through_round: u32,
}

/// Knight tokens in a player's hand.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cards {
    pub knights: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub resources: Resources,
    pub cards: Cards,
    /// The round from which the player may cast a spell again.
    #[serde(default)]
    pub mana_ready_round: u32,
    /// Windfall pays out on the player's next roll.
    #[serde(default)]
    pub windfall: bool,
    /// Free casts from found scrolls, one per entry.
    #[serde(default)]
    pub scrolls: Vec<Spell>,
    /// The player forfeited this map: their turns are skipped and they cannot win.
    #[serde(default)]
    pub forfeited: bool,
}

/// How a player answered an open offer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// Takes it as offered; with others to choose from, the maker picks.
    Accept,
    /// Would trade on these terms instead, from the maker's side: the
    /// maker gives `give` for `want`.
    Counter { give: Resources, want: Resources },
    /// Out of this offer for good.
    Decline,
}

/// The active player's open offer: they give `give` for `want`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TradeOffer {
    pub from: PlayerId,
    /// One player, or anyone when `None`.
    pub to: Option<PlayerId>,
    pub give: Resources,
    pub want: Resources,
    /// One answer per player who answered, the latest kept.
    #[serde(default)]
    pub answers: Vec<(PlayerId, Answer)>,
}

impl TradeOffer {
    pub fn answer(&self, player: PlayerId) -> Option<Answer> {
        self.answers.iter().find(|(p, _)| *p == player).map(|&(_, a)| a)
    }

    /// The players it is offered to, in seat order, of `players` seated.
    pub fn recipients(&self, players: usize) -> impl Iterator<Item = PlayerId> + '_ {
        (0..players as u8).map(PlayerId).filter(move |&p| p != self.from && self.to.is_none_or(|to| to == p))
    }

    /// Only one player can take it: their accepting trades at once.
    pub fn single_recipient(&self, players: usize) -> bool {
        self.recipients(players).count() == 1
    }

    fn set_answer(&mut self, player: PlayerId, answer: Answer) {
        self.answers.retain(|(p, _)| *p != player);
        self.answers.push((player, answer));
    }
}

/// This round's bank rates: `hot` sells [`balance::MARKET_HOT_RATE`] for 1,
/// `warm` [`balance::MARKET_WARM_RATE`] for 1, the others
/// [`balance::BANK_TRADE_RATE`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Market {
    pub hot: Resource,
    pub warm: Resource,
}

/// A table offer toward `cost` from `have`: what it lacks, for as many of
/// what it holds beyond the cost, the most plentiful first (fewer when it
/// has fewer to spare).
pub fn suggest_offer(have: &Resources, cost: &Resources) -> (Resources, Resources) {
    let want = have.shortfall(cost);
    let mut spare = have.beyond(cost);
    let mut give = Resources::ZERO;
    for _ in 0..want.total() {
        let Some(r) = Resource::ALL.into_iter().filter(|&r| spare.get(r) > 0).max_by_key(|&r| spare.get(r)) else {
            break;
        };
        *spare.get_mut(r) -= 1;
        *give.get_mut(r) += 1;
    }
    (give, want)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SetupPlacing {
    /// The player places their building (a town in the first pass, an
    /// outpost in the second).
    Building,
    /// The player places a road touching the building just placed.
    Road { from: VertexId },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    /// Snake-order initial placement: `step` indexes [`Game::setup_order`].
    Setup {
        step: usize,
        placing: SetupPlacing,
    },
    Playing,
    Finished {
        winner: PlayerId,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Unit(UnitId),
    Robber(RobberId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    SetupBuilding(VertexId),
    SetupRoad(EdgeId),
    Roll,
    BuildRoad(EdgeId),
    BuildOutpost(VertexId),
    /// Outpost → town.
    UpgradeTown(VertexId),
    /// Town → city.
    UpgradeCity(VertexId),
    BuyKnight,
    Deploy {
        tile: TileId,
    },
    MoveUnit {
        unit: UnitId,
        to: TileId,
    },
    Attack {
        unit: UnitId,
        target: Target,
    },
    RelocateRobber {
        robber: RobberId,
        to: TileId,
    },
    /// After a 7 with no robber on the board: put a new one on a free tile.
    PlaceRobber {
        to: TileId,
    },
    ProposeTrade {
        to: Option<PlayerId>,
        give: Resources,
        want: Resources,
    },
    CancelTrade,
    /// Takes the open offer: at once when only one player can take it,
    /// else the maker picks among those who accepted or countered.
    AcceptTrade,
    DeclineTrade,
    /// A recipient would trade on other terms, from the maker's side.
    CounterTrade {
        give: Resources,
        want: Resources,
    },
    /// The maker trades with a player who accepted or countered, on that
    /// player's terms.
    ConfirmTrade {
        with: PlayerId,
    },
    /// One of a resource for one of another with the bank, at the market's
    /// rate for what is given, with no other player involved.
    TradeWithBank {
        give: Resource,
        get: Resource,
    },
    /// `tiles` as the spell's `targets()` asks.
    CastSpell {
        spell: Spell,
        tiles: Vec<TileId>,
    },
    /// The knight blockades the tile it stands on.
    LayBlockade {
        unit: UnitId,
    },
    /// The knight starts packing up its blockade.
    LiftBlockade {
        unit: UnitId,
    },
    EndTurn,
    /// Withdraw from this map: turns are skipped; last non-forfeited player wins.
    Forfeit,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleError {
    GameOver,
    NotYourTurn,
    NotSetup,
    SetupInProgress,
    MustRollFirst,
    AlreadyRolled,
    CannotAfford,
    VertexTaken,
    EdgeTaken,
    TileOccupied,
    NotConnected,
    NotUpgradable,
    NoCard,
    NotNextToYourTown,
    NoSuchUnit,
    NotYourUnit,
    UnitExhausted,
    NotAdjacent,
    InvalidTarget,
    NoRobberRelocation,
    RobberToMove,
    NoSuchRobber,
    NoTrade,
    TradeAlreadyOpen,
    InvalidTrade,
    NotTradeRecipient,
    TraderCannotPay,
    NotAnswered,
    NoSuchPlayer,
    ManaEmpty,
    SpellTarget,
    WindfallPending,
    SettlementTooClose,
    Blockading,
    NotBlockading,
    AlreadyForfeited,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleError::GameOver => "The game is over",
            RuleError::NotYourTurn => "It is not your turn",
            RuleError::NotSetup => "Initial placement is over",
            RuleError::SetupInProgress => "Finish initial placement first",
            RuleError::MustRollFirst => "Roll the dice first",
            RuleError::AlreadyRolled => "You already rolled this turn",
            RuleError::CannotAfford => "Not enough resources",
            RuleError::VertexTaken => "That spot already has a building",
            RuleError::EdgeTaken => "That edge already has a road",
            RuleError::TileOccupied => "That tile is occupied",
            RuleError::NotConnected => "Must connect to your road network",
            RuleError::NotUpgradable => "Only your own outposts and towns can be upgraded",
            RuleError::NoCard => "You have no such unit token",
            RuleError::NotNextToYourTown => "Units deploy next to your towns or castles",
            RuleError::NoSuchUnit => "No such unit",
            RuleError::NotYourUnit => "That unit is not yours",
            RuleError::UnitExhausted => "That unit cannot act until your next turn",
            RuleError::NotAdjacent => "Units only reach adjacent tiles",
            RuleError::InvalidTarget => "That unit cannot attack that",
            RuleError::NoRobberRelocation => "No bandit to relocate",
            RuleError::RobberToMove => "Move a bandit already on the board",
            RuleError::NoSuchRobber => "No such bandit",
            RuleError::NoTrade => "No open trade",
            RuleError::TradeAlreadyOpen => "A trade is already open",
            RuleError::InvalidTrade => "A trade must give and ask for something",
            RuleError::NotTradeRecipient => "That trade is not offered to you",
            RuleError::TraderCannotPay => "They no longer have those resources",
            RuleError::NotAnswered => "They haven't accepted or countered",
            RuleError::NoSuchPlayer => "No such player",
            RuleError::ManaEmpty => "Your mana is still recharging",
            RuleError::SpellTarget => "That spell cannot be cast there",
            RuleError::WindfallPending => "Windfall already waits for your next roll",
            RuleError::SettlementTooClose => "Towns and castles can't stand next to another town or castle",
            RuleError::Blockading => "That knight is holding a blockade",
            RuleError::NotBlockading => "That knight has no blockade to lift",
            RuleError::AlreadyForfeited => "You already forfeited this map",
        })
    }
}

impl std::error::Error for RuleError {}

/// Something that happened: the history players read, and what clients animate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Event {
    TurnStarted {
        player: PlayerId,
        round: u32,
    },
    Rolled {
        player: PlayerId,
        dice: (u8, u8),
    },
    Produced {
        player: PlayerId,
        tile: TileId,
        resource: Resource,
        amount: u32,
    },
    ProductionBlocked {
        tile: TileId,
    },
    SpellCast {
        player: PlayerId,
        spell: Spell,
        tiles: Vec<TileId>,
    },
    /// A tile's number came up under frost: it produced nothing.
    ProductionStopped {
        tile: TileId,
        spell: Spell,
    },
    /// A lingering spell used its last roll or round.
    SpellFaded {
        tile: TileId,
        spell: Spell,
    },
    WindfallPaid {
        player: PlayerId,
        gained: Resources,
    },
    /// Something appeared on a tile; what, nobody knows until a knight finds it.
    ItemAppeared {
        tile: TileId,
    },
    /// A knight walked onto an item: `gained` resources, the scroll's
    /// spell, or `count` relics.
    ItemFound {
        player: PlayerId,
        tile: TileId,
        kind: ItemKind,
        count: u32,
        gained: Resources,
        scroll: Option<Spell>,
    },
    /// An item lay unclaimed too long.
    ItemVanished {
        tile: TileId,
    },
    /// A robber landed on an item and took it.
    ItemStolen {
        tile: TileId,
    },
    /// A fallen knight's relics lie where it fell.
    RelicDropped {
        player: PlayerId,
        tile: TileId,
        count: u32,
    },
    /// A knight blockades its tile: it produces nothing.
    BlockadeLaid {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
    },
    /// The knight packs up; the blockade holds until the end of round
    /// `free_after`.
    BlockadeLifting {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        free_after: u32,
    },
    /// The blockade is gone: the knight is free and the tile produces again.
    BlockadeEnded {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
    },
    /// A tile's number came up under a knight's blockade: it produced nothing.
    ProductionBlockaded {
        player: PlayerId,
        tile: TileId,
    },
    /// A tile the player rings with roads and buildings paid them its resource.
    RingPaid {
        player: PlayerId,
        tile: TileId,
        resource: Resource,
        amount: u32,
    },
    BuiltRoad {
        player: PlayerId,
        edge: EdgeId,
    },
    /// A new building (always an outpost, except the starting town).
    Built {
        player: PlayerId,
        vertex: VertexId,
        kind: BuildingKind,
    },
    Upgraded {
        player: PlayerId,
        vertex: VertexId,
        to: BuildingKind,
    },
    CardBought {
        player: PlayerId,
    },
    Deployed {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
    },
    UnitMoved {
        player: PlayerId,
        unit: UnitId,
        from: TileId,
        to: TileId,
    },
    KnightKilledRobber {
        player: PlayerId,
        unit: UnitId,
        robber: RobberId,
        tile: TileId,
    },
    KnightsClashed {
        attacker: PlayerId,
        defender: PlayerId,
        tiles: (TileId, TileId),
    },
    RobberRelocated {
        player: PlayerId,
        robber: RobberId,
        from: TileId,
        to: TileId,
    },
    RobberWandered {
        robber: RobberId,
        from: TileId,
        to: TileId,
    },
    RobberSpawned {
        robber: RobberId,
        tile: TileId,
    },
    /// The roller of a 7 put a new robber on the board.
    RobberPlaced {
        player: PlayerId,
        robber: RobberId,
        tile: TileId,
    },
    /// A knight stepped onto an empty structure: it serves the knight's
    /// owner while the knight stands there.
    StructureTaken {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        kind: StructureKind,
    },
    /// A bandit came to a structure: it holds it until a knight brings it down.
    StructureSeized {
        robber: RobberId,
        tile: TileId,
        kind: StructureKind,
    },
    /// A mine or a lumber mill paid the player whose knight stands on it.
    StructurePaid {
        player: PlayerId,
        tile: TileId,
        kind: StructureKind,
        resource: Resource,
        amount: u32,
    },
    /// A ward felled a bandit (`knight` `None`) or the knight of `knight`
    /// on `tile`.
    WardStruck {
        caster: PlayerId,
        tile: TileId,
        knight: Option<PlayerId>,
    },
    TradeProposed {
        from: PlayerId,
        to: Option<PlayerId>,
        give: Resources,
        want: Resources,
    },
    TradeCancelled {
        from: PlayerId,
    },
    TradeDeclined {
        player: PlayerId,
    },
    /// A player took an offer others could take too: the maker picks.
    TradeAccepted {
        player: PlayerId,
    },
    /// A player would trade on these terms instead, from the maker's side.
    TradeCountered {
        player: PlayerId,
        give: Resources,
        want: Resources,
    },
    Traded {
        from: PlayerId,
        to: PlayerId,
        give: Resources,
        want: Resources,
    },
    /// `rate` of `give` for one `get`.
    BankTraded {
        player: PlayerId,
        give: Resource,
        get: Resource,
        #[serde(default = "classic_bank_rate")]
        rate: u32,
    },
    /// The bank's rates for the round starting.
    MarketOpened {
        round: u32,
        hot: Resource,
        warm: Resource,
    },
    RoundEnded {
        round: u32,
    },
    PlayerForfeited {
        player: PlayerId,
    },
    Won {
        player: PlayerId,
        points: u32,
    },
}

impl Action {
    /// Whether this kind of action may ever be undone (before checking what
    /// events it produced). Lets callers skip snapshotting non-undoable moves.
    pub fn is_undoable_kind(&self) -> bool {
        match self {
            Action::BuildRoad(_)
            | Action::BuildOutpost(_)
            | Action::UpgradeTown(_)
            | Action::UpgradeCity(_)
            | Action::BuyKnight
            | Action::TradeWithBank { .. }
            | Action::LayBlockade { .. }
            | Action::LiftBlockade { .. }
            | Action::Deploy { .. }
            | Action::MoveUnit { .. } => true,
            Action::CastSpell { spell, .. } => !matches!(spell, Spell::Ward | Spell::Lure),
            _ => false,
        }
    }

    /// Whether a player may take this action back, given the `events` it
    /// produced. Only plain turn actions qualify: building, buying, bank
    /// trades, blockades, deploying, moving, and any spell but Ward and
    /// Lure (it moves a bandit, which may take an item where it lands).
    ///
    /// Everything else is refused: setup, rolls, attacks, robber moves and
    /// trade offers change what others see or hold, and ending a turn
    /// starts someone else's. Any event outside a short list of
    /// self-contained ones also blocks it, in particular:
    /// - `ItemFound`: the item is drawn from the dice and now gone;
    /// - `ItemStolen`, `RobberSpawned`, `RobberPlaced`, `StructureSeized`:
    ///   a bandit appeared or acted;
    /// - `WardStruck`, `RelicDropped`, `KnightsClashed`, `KnightKilledRobber`:
    ///   a piece fell, perhaps another player's;
    /// - `Won`: the game is over.
    pub fn undoable(&self, events: &[Event]) -> bool {
        self.is_undoable_kind()
            && events.iter().all(|e| {
                matches!(
                    e,
                    Event::SpellCast { .. }
                        | Event::BuiltRoad { .. }
                        | Event::Built { .. }
                        | Event::Upgraded { .. }
                        | Event::CardBought { .. }
                        | Event::Deployed { .. }
                        | Event::UnitMoved { .. }
                        | Event::StructureTaken { .. }
                        | Event::BlockadeLaid { .. }
                        | Event::BlockadeLifting { .. }
                        | Event::BankTraded { .. }
                )
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoggedEvent {
    pub seq: u64,
    pub event: Event,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub board: Board,
    pub players: Vec<Player>,
    /// Indexed by vertex.
    pub buildings: Vec<Option<Building>>,
    /// Indexed by edge.
    pub roads: Vec<Option<PlayerId>>,
    pub units: Vec<Unit>,
    pub robbers: Vec<Robber>,
    pub phase: Phase,
    pub current: PlayerId,
    /// Rounds of play, from 1; 0 during setup.
    pub round: u32,
    /// This turn's roll, once rolled.
    pub dice: Option<(u8, u8)>,
    /// The active player rolled a 7 and may still relocate a robber.
    pub robber_relocation: bool,
    /// No robber appears at the end of a round before this one: a knight
    /// cleared one and the island gets a breather.
    #[serde(default)]
    pub robbers_quiet_until: u32,
    /// Spells on tiles, at most one per tile.
    #[serde(default)]
    pub enchantments: Vec<Enchantment>,
    /// A cast Luck's tile, waiting for the next roll.
    #[serde(default)]
    pub luck: Option<TileId>,
    /// Items lying on tiles, at most one per tile.
    #[serde(default)]
    pub items: Vec<Item>,
    /// Structures standing on tiles for good, at most one a tile.
    #[serde(default)]
    pub structures: Vec<Structure>,
    /// Victory points that win this match.
    #[serde(default = "balance::classic_goal")]
    pub victory_points: u32,
    pub trade: Option<TradeOffer>,
    /// This round's bank rates; `None` (matches saved before markets) is
    /// [`balance::BANK_TRADE_RATE`] for everything.
    #[serde(default)]
    pub market: Option<Market>,
    pub next_piece_id: u32,
    /// The latest events, oldest first.
    pub events: Vec<LoggedEvent>,
    pub event_seq: u64,
}

impl Game {
    /// A new game for `names` with `settings`: a generated island of their
    /// size and shape, their structures spread over it on tiles of their own
    /// (no resource, no number), played to their goal.
    pub fn new(names: &[String], settings: &Settings, rng: &mut Rng) -> Game {
        let board = Board::layout(settings.map_size, settings.map_shape, rng);
        let mut game = Game::with_board(names, board);
        game.victory_points = settings.victory_points;
        let tiles = game.board.tiles.len();
        let kinds: Vec<StructureKind> = [
            (StructureKind::Shrine, settings.shrines),
            (StructureKind::Mine, settings.mines),
            (StructureKind::LumberMill, settings.mills),
        ]
        .iter()
        .flat_map(|&(kind, amount)| std::iter::repeat_n(kind, amount.count(tiles)))
        .collect();
        game.raise_structures(kinds, rng);
        let barren: Vec<TileId> = game.structures.iter().map(|s| s.tile).collect();
        game.board.deal_out(&barren, rng);
        // The island always has a robber, from the first turn on, off the structures.
        let free: Vec<TileId> = game.board.tile_ids().filter(|&t| game.structure_at(t).is_none()).collect();
        if let Some(tile) = rng.pick(&free) {
            let id = RobberId(game.next_id());
            game.robbers.push(Robber { id, tile, frozen_through_round: 0 });
        }
        game
    }

    pub fn with_board(names: &[String], board: Board) -> Game {
        assert!((balance::MIN_PLAYERS..=balance::MAX_PLAYERS).contains(&names.len()), "2–4 players");
        let players = names
            .iter()
            .enumerate()
            .map(|(i, name)| Player {
                id: PlayerId(i as u8),
                name: name.clone(),
                resources: balance::STARTING_RESOURCES,
                cards: Cards { knights: balance::STARTING_KNIGHTS },
                mana_ready_round: 0,
                windfall: false,
                scrolls: Vec::new(),
                forfeited: false,
            })
            .collect();
        Game {
            buildings: vec![None; board.vertices.len()],
            roads: vec![None; board.edges.len()],
            board,
            players,
            units: Vec::new(),
            robbers: Vec::new(),
            phase: Phase::Setup { step: 0, placing: SetupPlacing::Building },
            current: PlayerId(0),
            round: 0,
            dice: None,
            robber_relocation: false,
            robbers_quiet_until: 0,
            enchantments: Vec::new(),
            luck: None,
            items: Vec::new(),
            structures: Vec::new(),
            victory_points: balance::classic_goal(),
            trade: None,
            market: None,
            next_piece_id: 1,
            events: Vec::new(),
            event_seq: 0,
        }
    }

    // ----- Queries -----

    /// Turn order of initial placement: forward placing towns, then back
    /// placing outposts, so the last to place a town is first to place an outpost.
    pub fn setup_order(&self) -> Vec<PlayerId> {
        let n = self.players.len() as u8;
        (0..n).chain((0..n).rev()).map(PlayerId).collect()
    }

    /// What the player places at this setup step.
    pub fn setup_building_kind(&self, step: usize) -> BuildingKind {
        if step < self.players.len() { BuildingKind::Town } else { BuildingKind::Outpost }
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(id.index())
    }

    pub fn is_forfeited(&self, player: PlayerId) -> bool {
        self.players.get(player.index()).is_some_and(|p| p.forfeited)
    }

    /// Players who have not forfeited this map.
    pub fn active_players(&self) -> Vec<PlayerId> {
        self.players.iter().filter(|p| !p.forfeited).map(|p| p.id).collect()
    }

    /// Non-forfeited players who may answer `offer`.
    pub fn trade_recipients(&self, offer: &TradeOffer) -> Vec<PlayerId> {
        offer.recipients(self.players.len()).filter(|&p| !self.is_forfeited(p)).collect()
    }

    pub fn building(&self, v: VertexId) -> Option<Building> {
        self.buildings.get(v.index()).copied().flatten()
    }

    pub fn road(&self, e: EdgeId) -> Option<PlayerId> {
        self.roads.get(e.index()).copied().flatten()
    }

    pub fn unit(&self, id: UnitId) -> Option<&Unit> {
        self.units.iter().find(|u| u.id == id)
    }

    pub fn unit_at(&self, tile: TileId) -> Option<&Unit> {
        self.units.iter().find(|u| u.tile == tile)
    }

    pub fn robber(&self, id: RobberId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.id == id)
    }

    pub fn robber_at(&self, tile: TileId) -> Option<&Robber> {
        self.robbers.iter().find(|r| r.tile == tile)
    }

    /// The spell on `tile`, including a swap with it as the partner.
    pub fn enchantment_at(&self, tile: TileId) -> Option<&Enchantment> {
        self.enchantments.iter().find(|e| e.touches(tile))
    }

    /// A spell lingers somewhere on the board.
    pub fn spells_on_board(&self) -> bool {
        !self.enchantments.is_empty() || self.luck.is_some()
    }

    /// A robber may move onto it: a free tile.
    pub fn robber_may_enter(&self, tile: TileId) -> bool {
        tile.index() < self.board.tiles.len() && !self.occupied(tile)
    }

    /// A player with a city casts spells free.
    pub fn has_city(&self, player: PlayerId) -> bool {
        self.buildings.iter().flatten().any(|b| b.owner == player && b.kind == BuildingKind::City)
    }

    /// What casting `spell` costs `player` (a scroll aside): its price, or
    /// nothing once they have a city.
    pub fn spell_price(&self, player: PlayerId, spell: Spell) -> Resources {
        if self.has_city(player) { Resources::ZERO } else { spell.cost() }
    }

    /// A unit or a robber stands on it.
    pub fn occupied(&self, tile: TileId) -> bool {
        self.unit_at(tile).is_some() || self.robber_at(tile).is_some()
    }

    pub fn item_at(&self, tile: TileId) -> Option<&Item> {
        self.items.iter().find(|i| i.tile == tile)
    }

    /// An item may appear here: a tile with no unit, robber or item.
    pub fn item_may_appear(&self, tile: TileId) -> bool {
        !self.occupied(tile) && self.item_at(tile).is_none()
    }

    /// What players may see: items not yet found keep what they are secret.
    pub fn hide_items(&mut self) {
        for item in self.items.iter_mut().filter(|i| !i.revealed) {
            item.kind = None;
        }
    }

    /// The kind of structure standing on `tile`.
    pub fn structure_at(&self, tile: TileId) -> Option<StructureKind> {
        self.structures.iter().find(|s| s.tile == tile).map(|s| s.kind)
    }

    /// The player whose knight stands on the structure at `tile`.
    pub fn structure_holder(&self, tile: TileId) -> Option<PlayerId> {
        self.structure_at(tile)?;
        self.unit_at(tile).map(|u| u.owner)
    }

    pub fn is_shrine(&self, tile: TileId) -> bool {
        self.structure_at(tile) == Some(StructureKind::Shrine)
    }

    /// The wards over `tile`: cast on it or on a tile next to it.
    pub fn wards_over(&self, tile: TileId) -> impl Iterator<Item = &Enchantment> + '_ {
        self.enchantments
            .iter()
            .filter(move |e| e.spell == Spell::Ward && (e.tile == tile || self.board.are_adjacent(e.tile, tile)))
    }

    /// Another player's ward holds `tile`: a knight of `player`'s going
    /// there falls.
    pub fn warded_against(&self, tile: TileId, player: PlayerId) -> bool {
        self.wards_over(tile).any(|e| e.caster != player)
    }

    /// Buildings, the relics the player's knights carry and the shrines
    /// they stand on.
    pub fn points(&self, player: PlayerId) -> u32 {
        let buildings: u32 =
            self.buildings.iter().flatten().filter(|b| b.owner == player).map(|b| b.kind.points()).sum();
        let relics: u32 = self.units.iter().filter(|u| u.owner == player).map(|u| u.relics).sum();
        let shrines = self
            .structures
            .iter()
            .filter(|s| s.kind == StructureKind::Shrine && self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .count() as u32;
        buildings + relics * balance::RELIC_POINTS + shrines * balance::SHRINE_POINTS
    }

    /// Towns and cities of every player.
    pub fn total_settlements(&self) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.kind.is_settlement()).count() as u32
    }

    /// Robbers the island may hold: one per `SETTLEMENTS_PER_ROBBER` towns
    /// and castles, and one more per `TILES_PER_EXTRA_ROBBER` tiles.
    pub fn robber_capacity(&self) -> u32 {
        self.total_settlements() / balance::SETTLEMENTS_PER_ROBBER
            + self.board.tiles.len() as u32 / balance::TILES_PER_EXTRA_ROBBER
    }

    pub fn winner(&self) -> Option<PlayerId> {
        match self.phase {
            Phase::Finished { winner } => Some(winner),
            _ => None,
        }
    }

    /// The player whose input the game waits for (the active player).
    pub fn is_active(&self, player: PlayerId) -> bool {
        !matches!(self.phase, Phase::Finished { .. }) && self.current == player
    }

    fn touches_own_road(&self, player: PlayerId, v: VertexId) -> bool {
        self.board.vertex(v).edges.iter().any(|&e| self.road(e) == Some(player))
    }

    /// A road here would join the player's network.
    pub fn road_connects(&self, player: PlayerId, e: EdgeId) -> bool {
        self.board
            .edge(e)
            .vertices
            .iter()
            .any(|&v| self.building(v).is_some_and(|b| b.owner == player) || self.touches_own_road(player, v))
    }

    pub fn can_build_road(&self, player: PlayerId, e: EdgeId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if e.index() >= self.roads.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.road(e).is_some() {
            return Err(RuleError::EdgeTaken);
        }
        if !self.road_connects(player, e) {
            return Err(RuleError::NotConnected);
        }
        self.require_funds(player, &balance::ROAD_COST)
    }

    /// A new building: always an outpost, on an empty vertex at the player's roads.
    pub fn can_build_outpost(&self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if v.index() >= self.buildings.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.building(v).is_some() {
            return Err(RuleError::VertexTaken);
        }
        if !self.touches_own_road(player, v) {
            return Err(RuleError::NotConnected);
        }
        self.require_funds(player, &balance::OUTPOST_COST)
    }

    /// Raising the player's building on `v` from the level below `to` to `to`.
    pub fn can_upgrade(&self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        let building = self.building(v).ok_or(RuleError::NotUpgradable)?;
        if building.owner != player {
            return Err(RuleError::NotUpgradable);
        }
        match building.kind.upgrade() {
            Some((next, cost)) if next == to => {
                if self.settlement_nearby(v) {
                    return Err(RuleError::SettlementTooClose);
                }
                self.require_funds(player, &cost)
            }
            _ => Err(RuleError::NotUpgradable),
        }
    }

    /// A town or city stands one side away from `v`: no town or city may
    /// stand on `v` then.
    pub fn settlement_nearby(&self, v: VertexId) -> bool {
        self.board.vertex_neighbors(v).any(|n| self.building(n).is_some_and(|b| b.kind.is_settlement()))
    }

    pub fn can_buy_knight(&self, player: PlayerId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        self.require_funds(player, &balance::KNIGHT_CARD_COST)
    }

    /// Unoccupied tiles without an item touching one of the player's towns
    /// or cities.
    pub fn deploy_tiles(&self, player: PlayerId) -> Vec<TileId> {
        let mut tiles: Vec<TileId> = self
            .board
            .vertices
            .iter()
            .filter(|v| self.building(v.id).is_some_and(|b| b.owner == player && b.kind.is_settlement()))
            .flat_map(|v| v.tiles.iter().copied())
            .filter(|&t| !self.occupied(t) && self.item_at(t).is_none())
            .collect();
        tiles.sort();
        tiles.dedup();
        tiles
    }

    pub fn can_deploy(&self, player: PlayerId, tile: TileId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if self.players[player.index()].cards.knights == 0 {
            return Err(RuleError::NoCard);
        }
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.occupied(tile) || self.item_at(tile).is_some() {
            return Err(RuleError::TileOccupied);
        }
        let next_to_settlement = self
            .board
            .tile(tile)
            .vertices
            .iter()
            .any(|&v| self.building(v).is_some_and(|b| b.owner == player && b.kind.is_settlement()));
        if !next_to_settlement {
            return Err(RuleError::NotNextToYourTown);
        }
        Ok(())
    }

    /// Fast short-circuiting existence checks for UI and nudge gating.
    pub fn has_road_spot(&self, player: PlayerId) -> bool {
        self.board.edges.iter().any(|e| self.can_build_road(player, e.id).is_ok())
    }

    pub fn has_outpost_spot(&self, player: PlayerId) -> bool {
        self.board.vertices.iter().any(|v| self.can_build_outpost(player, v.id).is_ok())
    }

    pub fn has_upgrade_spot(&self, player: PlayerId, to: BuildingKind) -> bool {
        self.board.vertices.iter().any(|v| self.can_upgrade(player, v.id, to).is_ok())
    }

    pub fn has_deploy_spot(&self, player: PlayerId) -> bool {
        if self.require_main_action(player).is_err() || self.players[player.index()].cards.knights == 0 {
            return false;
        }
        self.board
            .vertices
            .iter()
            .filter(|v| self.building(v.id).is_some_and(|b| b.owner == player && b.kind.is_settlement()))
            .flat_map(|v| v.tiles.iter().copied())
            .any(|t| !self.occupied(t) && self.item_at(t).is_none())
    }

    /// Whether `player` has at least one legal target for `spell` (after
    /// checking turn, mana/scroll, and funds). O(T) even for two-tile spells.
    pub fn has_spell_target(&self, player: PlayerId, spell: Spell) -> bool {
        if self.require_main_action(player).is_err() {
            return false;
        }
        let me = &self.players[player.index()];
        let scroll = me.scrolls.contains(&spell);
        if !scroll
            && (self.round < me.mana_ready_round
                || self.require_funds(player, &self.spell_price(player, spell)).is_err())
        {
            return false;
        }
        match spell {
            Spell::Windfall => !me.windfall,
            Spell::Ward => !self.board.tiles.is_empty(),
            Spell::Frost | Spell::Bounty | Spell::Luck => self.board.tile_ids().any(|t| self.structure_at(t).is_none()),
            Spell::Lure => !self.robbers.is_empty() && self.board.tile_ids().any(|t| !self.occupied(t)),
            Spell::Swap => {
                let mut first: Option<u8> = None;
                for t in &self.board.tiles {
                    if self.structure_at(t.id).is_some() {
                        continue;
                    }
                    match first {
                        None => first = Some(t.number),
                        Some(n) if n != t.number => return true,
                        _ => {}
                    }
                }
                false
            }
        }
    }

    fn ready_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        self.require_main_action(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if !unit.ready {
            return Err(RuleError::UnitExhausted);
        }
        Ok(unit)
    }

    pub fn can_move(&self, player: PlayerId, id: UnitId, to: TileId) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if to.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, to) {
            return Err(RuleError::NotAdjacent);
        }
        if self.occupied(to) {
            return Err(RuleError::TileOccupied);
        }
        Ok(())
    }

    /// A ready unit of the player's that holds no blockade.
    fn free_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
        }
        Ok(unit)
    }

    pub fn can_lay_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        self.free_unit(player, id).map(|_| ())
    }

    pub fn can_lift_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade != Some(Blockade::Holding) {
            return Err(RuleError::NotBlockading);
        }
        Ok(())
    }

    /// A knight's blockade stops the tile producing.
    pub fn blockaded(&self, tile: TileId) -> bool {
        self.unit_at(tile).is_some_and(|u| u.blockade.is_some())
    }

    /// The player who rings `tile` (roads on all six sides and buildings on
    /// all six corners), if anyone.
    pub fn ring_owner(&self, tile: TileId) -> Option<PlayerId> {
        let t = self.board.tile(tile);
        let owner = self.road(t.edges[0])?;
        (t.edges[1..].iter().all(|&e| self.road(e) == Some(owner))
            && t.vertices.iter().all(|&v| self.building(v).is_some_and(|b| b.owner == owner)))
        .then_some(owner)
    }

    /// Tiles the player rings: their roads on all six sides and their
    /// buildings on all six corners.
    pub fn ringed_tiles(&self, player: PlayerId) -> Vec<TileId> {
        self.board.tile_ids().filter(|&t| self.ring_owner(t) == Some(player)).collect()
    }

    /// A city stands on one of the tile's corners: a ring around it pays.
    pub fn city_on(&self, tile: TileId) -> bool {
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.kind == BuildingKind::City))
    }

    /// Tiles the unit may move to now.
    pub fn move_targets(&self, player: PlayerId, id: UnitId) -> Vec<TileId> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        self.board.tile(unit.tile).neighbors.iter().copied().filter(|&t| self.can_move(player, id, t).is_ok()).collect()
    }

    pub fn can_attack(&self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        match target {
            Target::Robber(r) => {
                let robber = self.robber(r).ok_or(RuleError::NoSuchRobber)?;
                if !self.board.are_adjacent(unit.tile, robber.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            Target::Unit(u) => {
                let other = self.unit(u).ok_or(RuleError::NoSuchUnit)?;
                if other.owner == player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.are_adjacent(unit.tile, other.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
        }
    }

    /// Everything the unit may attack now.
    pub fn attack_targets(&self, player: PlayerId, id: UnitId) -> Vec<Target> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        let near = &self.board.tile(unit.tile).neighbors;
        let candidates: Vec<Target> = self
            .robbers
            .iter()
            .filter(|r| near.contains(&r.tile))
            .map(|r| Target::Robber(r.id))
            .chain(self.units.iter().filter(|u| near.contains(&u.tile)).map(|u| Target::Unit(u.id)))
            .collect();
        candidates.into_iter().filter(|&t| self.can_attack(player, id, t).is_ok()).collect()
    }

    pub fn can_relocate_robber(&self, player: PlayerId, robber: RobberId, to: TileId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if !self.robber_relocation {
            return Err(RuleError::NoRobberRelocation);
        }
        self.robber(robber).ok_or(RuleError::NoSuchRobber)?;
        if to.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.occupied(to) {
            return Err(RuleError::TileOccupied);
        }
        Ok(())
    }

    /// After a 7 with no robber on the board, the roller places a new one.
    pub fn can_place_robber(&self, player: PlayerId, to: TileId) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if !self.robber_relocation {
            return Err(RuleError::NoRobberRelocation);
        }
        if !self.robbers.is_empty() {
            return Err(RuleError::RobberToMove);
        }
        if to.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.occupied(to) {
            return Err(RuleError::TileOccupied);
        }
        Ok(())
    }

    /// Setup: where the player may place now.
    pub fn setup_vertices(&self, player: PlayerId) -> Vec<VertexId> {
        match self.phase {
            Phase::Setup { step, placing: SetupPlacing::Building } if self.current == player => {
                let town = self.setup_building_kind(step).is_settlement();
                self.board
                    .vertices
                    .iter()
                    .map(|v| v.id)
                    .filter(|&v| self.building(v).is_none() && !(town && self.settlement_nearby(v)))
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn setup_edges(&self, player: PlayerId) -> Vec<EdgeId> {
        match self.phase {
            Phase::Setup { placing: SetupPlacing::Road { from }, .. } if self.current == player => {
                self.board.vertex(from).edges.iter().copied().filter(|&e| self.road(e).is_none()).collect()
            }
            _ => Vec::new(),
        }
    }

    fn require_main_action(&self, player: PlayerId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if self.dice.is_none() {
            return Err(RuleError::MustRollFirst);
        }
        Ok(())
    }

    fn require_turn(&self, player: PlayerId) -> Result<(), RuleError> {
        match self.phase {
            Phase::Finished { .. } => Err(RuleError::GameOver),
            Phase::Setup { .. } => Err(RuleError::SetupInProgress),
            Phase::Playing if self.current != player => Err(RuleError::NotYourTurn),
            Phase::Playing => Ok(()),
        }
    }

    fn require_funds(&self, player: PlayerId, cost: &Resources) -> Result<(), RuleError> {
        if self.players[player.index()].resources.covers(cost) { Ok(()) } else { Err(RuleError::CannotAfford) }
    }

    /// Casting `spell` on `tiles` (as many as it targets): needs full mana,
    /// the spell's price (nothing with a city) and fitting targets, or else
    /// a scroll of it and fitting targets. A lingering spell replaces any
    /// already on its tiles.
    pub fn can_cast(&self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        let scroll = self.players[player.index()].scrolls.contains(&spell);
        if !scroll && self.round < self.players[player.index()].mana_ready_round {
            return Err(RuleError::ManaEmpty);
        }
        if tiles.len() != spell.targets() || tiles.iter().any(|t| t.index() >= self.board.tiles.len()) {
            return Err(RuleError::InvalidTarget);
        }
        // Structures' tiles have no number to freeze, bless, swap or favour.
        if matches!(spell, Spell::Frost | Spell::Bounty | Spell::Swap | Spell::Luck)
            && tiles.iter().any(|&t| self.structure_at(t).is_some())
        {
            return Err(RuleError::SpellTarget);
        }
        match spell {
            Spell::Lure => {
                self.robber_at(tiles[0]).ok_or(RuleError::NoSuchRobber)?;
                if self.occupied(tiles[1]) {
                    return Err(RuleError::TileOccupied);
                }
            }
            Spell::Swap => {
                if self.board.tile(tiles[0]).number == self.board.tile(tiles[1]).number {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Windfall if self.players[player.index()].windfall => return Err(RuleError::WindfallPending),
            _ => {}
        }
        if scroll { Ok(()) } else { self.require_funds(player, &self.spell_price(player, spell)) }
    }

    /// A scroll of the spell is used up first: free, and the mana stays.
    fn cast(&mut self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.can_cast(player, spell, tiles)?;
        let scrolls = &mut self.players[player.index()].scrolls;
        if let Some(i) = scrolls.iter().position(|&s| s == spell) {
            scrolls.remove(i);
        } else {
            self.pay(player, &self.spell_price(player, spell));
            self.players[player.index()].mana_ready_round = self.round + balance::MANA_RECHARGE_ROUNDS;
        }
        self.log(Event::SpellCast { player, spell, tiles: tiles.to_vec() });
        let charges = spell.lasting();
        let last_round = (spell == Spell::Ward).then(|| self.round + balance::WARD_ROUNDS - 1);
        if charges.is_some() || last_round.is_some() {
            for &t in tiles {
                while let Some(i) = self.enchantments.iter().position(|e| e.touches(t)) {
                    self.lift(i);
                }
            }
            let partner = (spell == Spell::Swap).then(|| tiles[1]);
            if let Some(b) = partner {
                let a = tiles[0];
                let (na, nb) = (self.board.tile(a).number, self.board.tile(b).number);
                self.board.tiles[a.index()].number = nb;
                self.board.tiles[b.index()].number = na;
            }
            let charges = charges.unwrap_or(0);
            self.enchantments.push(Enchantment { tile: tiles[0], spell, caster: player, charges, partner, last_round });
        }
        if spell == Spell::Ward {
            self.ward_strike(tiles[0], player);
        }
        match spell {
            Spell::Lure => {
                let (from, to) = (tiles[0], tiles[1]);
                let round = self.round;
                let r = self.robbers.iter_mut().find(|r| r.tile == from).expect("checked");
                r.tile = to;
                r.frozen_through_round = round;
                let robber = r.id;
                self.log(Event::RobberRelocated { player, robber, from, to });
                self.robber_landed(to);
            }
            Spell::Windfall => self.players[player.index()].windfall = true,
            Spell::Luck => self.luck = Some(tiles[0]),
            _ => {}
        }
        Ok(())
    }

    /// Ends the spell at `index`: a swap gives the tiles their numbers back.
    fn lift(&mut self, index: usize) {
        let e = self.enchantments.remove(index);
        if let Some(b) = e.partner {
            let (na, nb) = (self.board.tile(e.tile).number, self.board.tile(b).number);
            self.board.tiles[e.tile.index()].number = nb;
            self.board.tiles[b.index()].number = na;
        }
        self.log(Event::SpellFaded { tile: e.tile, spell: e.spell });
    }

    /// How many of `give` the bank takes for one of another this round.
    pub fn bank_rate(&self, give: Resource) -> u32 {
        match self.market {
            Some(m) if m.hot == give => balance::MARKET_HOT_RATE,
            Some(m) if m.warm == give => balance::MARKET_WARM_RATE,
            _ => balance::BANK_TRADE_RATE,
        }
    }

    /// One bank trade toward `cost`, when bank trades from what `have`
    /// holds beyond it can make up all of it: the cheapest resource to sell
    /// (the most plentiful among equals) for the one most short.
    pub fn bank_step(&self, have: &Resources, cost: &Resources) -> Option<(Resource, Resource)> {
        let short = have.shortfall(cost);
        let spare = have.beyond(cost);
        let trades = |r: Resource| spare.get(r) / self.bank_rate(r);
        let tradable: u32 = Resource::ALL.iter().map(|&r| trades(r)).sum();
        if short.is_empty() || tradable < short.total() {
            return None;
        }
        let give = Resource::ALL
            .into_iter()
            .filter(|&r| trades(r) > 0)
            .min_by_key(|&r| (self.bank_rate(r), std::cmp::Reverse(spare.get(r))))?;
        let get = Resource::ALL.into_iter().max_by_key(|&r| short.get(r))?;
        Some((give, get))
    }

    /// Trading [`Self::bank_rate`] of `give` for one `get` with the bank.
    pub fn can_trade_with_bank(&self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.require_main_action(player)?;
        if give == get {
            return Err(RuleError::InvalidTrade);
        }
        let mut cost = Resources::ZERO;
        *cost.get_mut(give) = self.bank_rate(give);
        self.require_funds(player, &cost)
    }

    // ----- Actions -----

    /// Validates `action` from `player` and executes it, or leaves the game
    /// untouched and says why not.
    pub fn apply(&mut self, player: PlayerId, action: Action, rng: &mut Rng) -> Result<(), RuleError> {
        if player.index() >= self.players.len() {
            return Err(RuleError::NoSuchPlayer);
        }
        match action {
            Action::SetupBuilding(v) => self.setup_building(player, v),
            Action::SetupRoad(e) => self.setup_road(player, e, rng),
            Action::Roll => self.roll(player, rng),
            Action::BuildRoad(e) => {
                self.can_build_road(player, e)?;
                self.pay(player, &balance::ROAD_COST);
                self.roads[e.index()] = Some(player);
                self.log(Event::BuiltRoad { player, edge: e });
                Ok(())
            }
            Action::BuildOutpost(v) => self.build_outpost(player, v),
            Action::UpgradeTown(v) => self.upgrade(player, v, BuildingKind::Town),
            Action::UpgradeCity(v) => self.upgrade(player, v, BuildingKind::City),
            Action::CastSpell { spell, tiles } => self.cast(player, spell, &tiles),
            Action::BuyKnight => {
                self.can_buy_knight(player)?;
                self.pay(player, &balance::KNIGHT_CARD_COST);
                self.players[player.index()].cards.knights += 1;
                self.log(Event::CardBought { player });
                Ok(())
            }
            Action::Deploy { tile } => {
                self.can_deploy(player, tile)?;
                self.players[player.index()].cards.knights -= 1;
                let id = UnitId(self.next_id());
                self.units.push(Unit { id, owner: player, tile, ready: false, relics: 0, blockade: None });
                self.log(Event::Deployed { player, unit: id, tile });
                if !self.ward_fells_knight(player, id, tile) {
                    self.arrived(player, id, tile);
                }
                Ok(())
            }
            Action::MoveUnit { unit, to } => {
                self.can_move(player, unit, to)?;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                let from = u.tile;
                u.tile = to;
                u.ready = false;
                self.log(Event::UnitMoved { player, unit, from, to });
                if self.ward_fells_knight(player, unit, to) {
                    return Ok(());
                }
                self.pick_up(player, unit, to, rng);
                self.arrived(player, unit, to);
                Ok(())
            }
            Action::Attack { unit, target } => self.attack(player, unit, target),
            Action::RelocateRobber { robber, to } => {
                self.can_relocate_robber(player, robber, to)?;
                let round = self.round;
                let r = self.robbers.iter_mut().find(|r| r.id == robber).expect("checked");
                let from = r.tile;
                r.tile = to;
                r.frozen_through_round = round;
                self.robber_relocation = false;
                self.log(Event::RobberRelocated { player, robber, from, to });
                self.robber_landed(to);
                Ok(())
            }
            Action::PlaceRobber { to } => {
                self.can_place_robber(player, to)?;
                let robber = RobberId(self.next_id());
                self.robbers.push(Robber { id: robber, tile: to, frozen_through_round: self.round });
                self.robber_relocation = false;
                self.log(Event::RobberPlaced { player, robber, tile: to });
                self.robber_landed(to);
                Ok(())
            }
            Action::ProposeTrade { to, give, want } => {
                self.require_main_action(player)?;
                if self.trade.is_some() {
                    return Err(RuleError::TradeAlreadyOpen);
                }
                if give.is_empty() || want.is_empty() || to == Some(player) {
                    return Err(RuleError::InvalidTrade);
                }
                if to.is_some_and(|p| p.index() >= self.players.len()) {
                    return Err(RuleError::NoSuchPlayer);
                }
                if to.is_some_and(|p| self.is_forfeited(p)) {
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
            Action::TradeWithBank { give, get } => {
                self.can_trade_with_bank(player, give, get)?;
                let rate = self.bank_rate(give);
                let r = &mut self.players[player.index()].resources;
                *r.get_mut(give) -= rate;
                *r.get_mut(get) += 1;
                self.log(Event::BankTraded { player, give, get, rate });
                Ok(())
            }
            Action::CancelTrade => {
                self.require_turn(player)?;
                if self.trade.take().is_none() {
                    return Err(RuleError::NoTrade);
                }
                self.log(Event::TradeCancelled { from: player });
                Ok(())
            }
            Action::AcceptTrade => {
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
            Action::CounterTrade { give, want } => {
                let offer = self.trade_for(player)?;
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
            Action::ConfirmTrade { with } => {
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
            Action::DeclineTrade => {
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
            Action::LayBlockade { unit } => {
                self.can_lay_blockade(player, unit)?;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.blockade = Some(Blockade::Holding);
                u.ready = false;
                let tile = u.tile;
                self.log(Event::BlockadeLaid { player, unit, tile });
                Ok(())
            }
            Action::LiftBlockade { unit } => {
                self.can_lift_blockade(player, unit)?;
                let free_after = self.round + balance::BLOCKADE_LIFT_ROUNDS;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.blockade = Some(Blockade::Lifting { free_after });
                u.ready = false;
                let tile = u.tile;
                self.log(Event::BlockadeLifting { player, unit, tile, free_after });
                Ok(())
            }
            Action::EndTurn => {
                self.require_main_action(player)?;
                self.end_turn(rng);
                Ok(())
            }
            Action::Forfeit => self.forfeit(player, rng),
        }
    }

    /// The open offer `player` may answer: offered to them, not declined.
    pub(crate) fn trade_for(&self, player: PlayerId) -> Result<&TradeOffer, RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_forfeited(player) {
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

    /// Withdraws `player` from this map: their turns are skipped and if only
    /// one non-forfeited player remains, that player wins immediately.
    fn forfeit(&mut self, player: PlayerId, rng: &mut Rng) -> Result<(), RuleError> {
        if matches!(self.phase, Phase::Finished { .. }) {
            return Err(RuleError::GameOver);
        }
        if self.is_forfeited(player) {
            return Err(RuleError::AlreadyForfeited);
        }
        self.players[player.index()].forfeited = true;
        self.log(Event::PlayerForfeited { player });
        if let Some(offer) = self.trade.as_ref() {
            if offer.from == player {
                self.trade = None;
            } else if offer.to.is_none_or(|to| to == player) {
                if let Some(offer) = self.trade.as_mut() {
                    offer.set_answer(player, Answer::Decline);
                }
                let done = self.trade.as_ref().is_some_and(|offer| {
                    let recips = self.trade_recipients(offer);
                    recips.is_empty() || recips.iter().all(|&p| offer.answer(p) == Some(Answer::Decline))
                });
                if done {
                    self.trade = None;
                }
            }
        }
        let survivors = self.active_players();
        if survivors.len() == 1 {
            let winner = survivors[0];
            let points = self.points(winner);
            self.phase = Phase::Finished { winner };
            self.trade = None;
            self.log(Event::Won { player: winner, points });
            return Ok(());
        }
        if self.current == player {
            match self.phase {
                Phase::Setup { step, .. } => self.advance_setup(step + 1, rng),
                Phase::Playing => self.end_turn(rng),
                Phase::Finished { .. } => {}
            }
        }
        Ok(())
    }

    /// `from` gives `give` to `to` for `want`, and the offer closes.
    fn settle_trade(&mut self, from: PlayerId, to: PlayerId, give: Resources, want: Resources) {
        self.players[from.index()].resources.remove(&give);
        self.players[to.index()].resources.add(&give);
        self.players[to.index()].resources.remove(&want);
        self.players[from.index()].resources.add(&want);
        self.trade = None;
        self.log(Event::Traded { from, to, give, want });
    }

    fn setup_building(&mut self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        let Phase::Setup { step, placing } = self.phase else {
            return Err(RuleError::NotSetup);
        };
        if self.current != player {
            return Err(RuleError::NotYourTurn);
        }
        if placing != SetupPlacing::Building {
            return Err(RuleError::InvalidTarget);
        }
        if v.index() >= self.buildings.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.building(v).is_some() {
            return Err(RuleError::VertexTaken);
        }
        let kind = self.setup_building_kind(step);
        if kind.is_settlement() && self.settlement_nearby(v) {
            return Err(RuleError::SettlementTooClose);
        }
        self.buildings[v.index()] = Some(Building { owner: player, kind });
        self.phase = Phase::Setup { step, placing: SetupPlacing::Road { from: v } };
        self.log(Event::Built { player, vertex: v, kind });
        Ok(())
    }

    fn setup_road(&mut self, player: PlayerId, e: EdgeId, rng: &mut Rng) -> Result<(), RuleError> {
        let Phase::Setup { step, placing } = self.phase else {
            return Err(RuleError::NotSetup);
        };
        if self.current != player {
            return Err(RuleError::NotYourTurn);
        }
        let SetupPlacing::Road { from } = placing else {
            return Err(RuleError::InvalidTarget);
        };
        if e.index() >= self.roads.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.road(e).is_some() {
            return Err(RuleError::EdgeTaken);
        }
        if !self.board.edge(e).vertices.contains(&from) {
            return Err(RuleError::NotConnected);
        }
        self.roads[e.index()] = Some(player);
        self.log(Event::BuiltRoad { player, edge: e });
        self.advance_setup(step + 1, rng);
        Ok(())
    }

    /// Advances setup to the next step owned by a non-forfeited player, or
    /// starts round 1 if setup is complete.
    fn advance_setup(&mut self, from_step: usize, rng: &mut Rng) {
        let order = self.setup_order();
        let mut next = from_step;
        while next < order.len() && self.is_forfeited(order[next]) {
            next += 1;
        }
        if next < order.len() {
            self.phase = Phase::Setup { step: next, placing: SetupPlacing::Building };
            self.current = order[next];
        } else {
            // Before round 1 starts, so they last `ITEM_ROUNDS` rounds like
            // those left at the end of a round.
            self.top_up_items(0, rng);
            self.phase = Phase::Playing;
            self.round = 1;
            self.open_market(rng);
            let first = self.active_players().into_iter().next().unwrap_or(PlayerId(0));
            self.begin_turn(first, rng);
        }
    }

    fn roll(&mut self, player: PlayerId, rng: &mut Rng) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if self.dice.is_some() {
            return Err(RuleError::AlreadyRolled);
        }
        let dice = self.dice_for_roll(rng);
        self.dice = Some(dice);
        self.log(Event::Rolled { player, dice });
        if let Some(tile) = self.luck.take() {
            self.log(Event::SpellFaded { tile, spell: Spell::Luck });
        }
        let total = dice.0 + dice.1;
        if total == balance::ROBBER_ROLL {
            // Move a robber, or place one when the board has none.
            self.robber_relocation = true;
            self.pay_windfall(player);
            return Ok(());
        }
        self.produce(total);
        self.pay_windfall(player);
        Ok(())
    }

    /// Two dice, unless a Luck waits: then its tile's number comes up with
    /// exactly `balance::LUCK_CHANCE`, and otherwise any other total.
    fn dice_for_roll(&self, rng: &mut Rng) -> (u8, u8) {
        let roll = |rng: &mut Rng| (rng.die(), rng.die());
        let Some(tile) = self.luck else { return roll(rng) };
        let number = self.board.tile(tile).number;
        let (num, den) = balance::LUCK_CHANCE;
        if rng.chance(num, den) {
            let pairs: Vec<(u8, u8)> =
                (1..=6).flat_map(|a| (1..=6).map(move |b| (a, b))).filter(|&(a, b)| a + b == number).collect();
            if let Some(dice) = rng.pick(&pairs) {
                return dice;
            }
        }
        loop {
            let dice = roll(rng);
            if dice.0 + dice.1 != number {
                return dice;
            }
        }
    }

    /// A pending windfall: one of each resource the player's buildings touch.
    fn pay_windfall(&mut self, player: PlayerId) {
        if !std::mem::take(&mut self.players[player.index()].windfall) {
            return;
        }
        let mut gained = Resources::ZERO;
        for (v, b) in self.buildings.iter().enumerate() {
            if b.is_some_and(|b| b.owner == player) {
                for &t in self.board.vertices[v].tiles.iter().filter(|&&t| self.structure_at(t).is_none()) {
                    *gained.get_mut(self.board.tile(t).resource) = 1;
                }
            }
        }
        let r = &mut self.players[player.index()].resources;
        for res in Resource::ALL {
            *r.get_mut(res) += gained.get(res);
        }
        self.log(Event::WindfallPaid { player, gained });
    }

    /// Every building on a tile showing `number` collects its resource,
    /// unless a bandit or a knight's blockade stands there. Frost stops it;
    /// bounty doubles it. Each roll of the number uses one of the tile's
    /// spell charges.
    pub fn produce(&mut self, number: u8) {
        let tiles: Vec<TileId> = self.board.tiles.iter().filter(|t| t.number == number).map(|t| t.id).collect();
        for tile in tiles {
            let spell = self.enchantment_at(tile).map(|e| e.spell);
            if self.robber_at(tile).is_some() {
                self.log(Event::ProductionBlocked { tile });
            } else if let Some(u) = self.unit_at(tile).filter(|u| u.blockade.is_some()) {
                let player = u.owner;
                self.log(Event::ProductionBlockaded { player, tile });
            } else if let Some(spell) = spell.filter(|s| s.stops()) {
                self.log(Event::ProductionStopped { tile, spell });
            } else {
                let factor = if spell.is_some_and(Spell::doubles) { 2 } else { 1 };
                let resource = self.board.tile(tile).resource;
                let mut gains = vec![0u32; self.players.len()];
                for &v in &self.board.tile(tile).vertices {
                    if let Some(b) = self.building(v) {
                        gains[b.owner.index()] += b.kind.yield_per_tile() * factor;
                    }
                }
                for (i, amount) in gains.into_iter().enumerate() {
                    if amount > 0 {
                        *self.players[i].resources.get_mut(resource) += amount;
                        self.log(Event::Produced { player: PlayerId(i as u8), tile, resource, amount });
                    }
                }
            }
            self.spend_charge(tile);
        }
    }

    /// The spell on `tile` used a charge; on its last it fades. Wards count
    /// rounds, not rolls.
    fn spend_charge(&mut self, tile: TileId) {
        let found = self.enchantments.iter().position(|e| e.touches(tile) && e.last_round.is_none());
        let Some(i) = found else { return };
        self.enchantments[i].charges -= 1;
        if self.enchantments[i].charges == 0 {
            self.lift(i);
        }
    }

    fn build_outpost(&mut self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.can_build_outpost(player, v)?;
        self.pay(player, &balance::OUTPOST_COST);
        self.buildings[v.index()] = Some(Building { owner: player, kind: BuildingKind::Outpost });
        self.log(Event::Built { player, vertex: v, kind: BuildingKind::Outpost });
        Ok(())
    }

    fn upgrade(&mut self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.can_upgrade(player, v, to)?;
        let (_, cost) = self.building(v).and_then(|b| b.kind.upgrade()).expect("checked");
        self.pay(player, &cost);
        self.buildings[v.index()] = Some(Building { owner: player, kind: to });
        self.log(Event::Upgraded { player, vertex: v, to });
        self.check_victory(player);
        Ok(())
    }

    fn attack(&mut self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        self.can_attack(player, id, target)?;
        let attacker = self.unit(id).expect("checked").clone();
        match target {
            Target::Robber(r) => {
                // The knight falls with the robber it brings down.
                let tile = self.robber(r).expect("checked").tile;
                self.robbers.retain(|x| x.id != r);
                self.robbers_quiet_until = self.round + balance::ROBBER_RESPAWN_ROUNDS;
                self.log(Event::KnightKilledRobber { player, unit: id, robber: r, tile });
                self.fall(id);
            }
            Target::Unit(u) => {
                let defender = self.unit(u).expect("checked").clone();
                self.log(Event::KnightsClashed {
                    attacker: player,
                    defender: defender.owner,
                    tiles: (attacker.tile, defender.tile),
                });
                self.fall(u);
                self.fall(id);
            }
        }
        Ok(())
    }

    /// A knight falls: relics it carried drop on its tile; nothing else it
    /// held survives it.
    fn fall(&mut self, id: UnitId) {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return };
        let unit = self.units.remove(i);
        if unit.relics > 0 {
            self.items.push(Item {
                tile: unit.tile,
                kind: Some(ItemKind::Relic),
                revealed: true,
                count: unit.relics,
                last_round: self.round + balance::ITEM_ROUNDS,
            });
            self.log(Event::RelicDropped { player: unit.owner, tile: unit.tile, count: unit.relics });
        }
    }

    /// A knight walked onto `tile`: its owner takes the item there.
    fn pick_up(&mut self, player: PlayerId, unit: UnitId, tile: TileId, rng: &mut Rng) {
        let Some(i) = self.items.iter().position(|it| it.tile == tile) else { return };
        let item = self.items.remove(i);
        let kind = item.kind.expect("the game itself knows every item");
        let p = player.index();
        let (mut gained, mut scroll) = (Resources::ZERO, None);
        match kind {
            ItemKind::IronOre => gained = balance::IRON_ORE_FIND,
            ItemKind::Supplies => {
                let resource = rng.pick(&Resource::ALL).expect("resources");
                *gained.get_mut(resource) = balance::SUPPLIES_FIND;
            }
            ItemKind::Hoard => gained = balance::HOARD_FIND,
            ItemKind::ManaCrystal => self.players[p].mana_ready_round = self.round,
            ItemKind::Scroll => {
                let spell = rng.pick(&Spell::ALL).expect("spells");
                self.players[p].scrolls.push(spell);
                scroll = Some(spell);
            }
            ItemKind::Recruit => self.players[p].cards.knights += 1,
            ItemKind::Relic => self.units.iter_mut().find(|u| u.id == unit).expect("walked here").relics += item.count,
            ItemKind::Trap => {}
        }
        self.players[p].resources.add(&gained);
        self.log(Event::ItemFound { player, tile, kind, count: item.count, gained, scroll });
        match kind {
            ItemKind::Trap => self.fall(unit),
            ItemKind::Hoard => {
                let near: Vec<TileId> = self
                    .board
                    .tile(tile)
                    .neighbors
                    .iter()
                    .copied()
                    .filter(|&t| self.robber_may_enter(t) && self.wards_over(t).next().is_none())
                    .collect();
                if let Some(at) = rng.pick(&near) {
                    let robber = RobberId(self.next_id());
                    self.robbers.push(Robber { id: robber, tile: at, frozen_through_round: 0 });
                    self.log(Event::RobberSpawned { robber, tile: at });
                    self.robber_landed(at);
                }
            }
            ItemKind::Relic => self.check_victory(player),
            _ => {}
        }
    }

    /// A robber came to `tile`: a ward there fells it; else it takes any
    /// item there and holds a structure.
    fn robber_landed(&mut self, tile: TileId) {
        let ward = self.wards_over(tile).next().map(|e| e.caster);
        if let Some(caster) = ward {
            self.ward_fells_robber(tile, caster);
            return;
        }
        if let Some(i) = self.items.iter().position(|it| it.tile == tile) {
            self.items.remove(i);
            self.log(Event::ItemStolen { tile });
        }
        if let Some(kind) = self.structure_at(tile)
            && let Some(robber) = self.robber_at(tile).map(|r| r.id)
        {
            self.log(Event::StructureSeized { robber, tile, kind });
        }
    }

    /// A ward cast on `tile` by `caster`: every bandit and every knight not
    /// the caster's on it and the tiles around falls.
    fn ward_strike(&mut self, tile: TileId, caster: PlayerId) {
        let zone: Vec<TileId> = std::iter::once(tile).chain(self.board.tile(tile).neighbors.iter().copied()).collect();
        for t in zone {
            if self.robber_at(t).is_some() {
                self.ward_fells_robber(t, caster);
            }
            if let Some((unit, owner)) = self.unit_at(t).filter(|u| u.owner != caster).map(|u| (u.id, u.owner)) {
                self.log(Event::WardStruck { caster, tile: t, knight: Some(owner) });
                self.fall(unit);
            }
        }
    }

    /// `caster`'s ward fells the robber on `tile`. As after a knight's kill,
    /// none appears for a breather.
    fn ward_fells_robber(&mut self, tile: TileId, caster: PlayerId) {
        self.robbers.retain(|r| r.tile != tile);
        self.robbers_quiet_until = self.round + balance::ROBBER_RESPAWN_ROUNDS;
        self.log(Event::WardStruck { caster, tile, knight: None });
    }

    /// `player`'s knight `unit` came to `tile`: another player's ward there
    /// fells it. True when it fell.
    fn ward_fells_knight(&mut self, player: PlayerId, unit: UnitId, tile: TileId) -> bool {
        let ward = self.wards_over(tile).find(|e| e.caster != player).map(|e| e.caster);
        let Some(caster) = ward else { return false };
        self.log(Event::WardStruck { caster, tile, knight: Some(player) });
        self.fall(unit);
        true
    }

    /// The player's knight is on `tile` (unless an item there felled it):
    /// a structure there serves them, a shrine maybe winning the game.
    fn arrived(&mut self, player: PlayerId, unit: UnitId, tile: TileId) {
        if let Some(kind) = self.structure_at(tile).filter(|_| self.structure_holder(tile) == Some(player)) {
            self.log(Event::StructureTaken { player, unit, tile, kind });
        }
        self.check_victory(player);
    }

    fn end_turn(&mut self, rng: &mut Rng) {
        let n = self.players.len();
        let mut idx = self.current.index();
        let mut wrapped = false;
        for _ in 0..n {
            idx = (idx + 1) % n;
            if idx == 0 {
                wrapped = true;
            }
            if !self.players[idx].forfeited {
                break;
            }
        }
        if wrapped {
            self.end_round(rng);
            self.round += 1;
            self.open_market(rng);
        }
        self.begin_turn(PlayerId(idx as u8), rng);
    }

    /// The bank's rates for the round starting: one resource drawn to sell
    /// cheapest, another next cheapest.
    fn open_market(&mut self, rng: &mut Rng) {
        let hot = rng.pick(&Resource::ALL).expect("four resources");
        let rest: Vec<Resource> = Resource::ALL.into_iter().filter(|&r| r != hot).collect();
        let warm = rng.pick(&rest).expect("three left");
        self.market = Some(Market { hot, warm });
        self.log(Event::MarketOpened { round: self.round, hot, warm });
    }

    /// The player's knights stand ready; every tile they ring with a city
    /// among its corners pays them, unless a bandit or a blockade stands on
    /// it; and every mine and lumber mill their knights stand on pays them.
    fn begin_turn(&mut self, player: PlayerId, rng: &mut Rng) {
        self.current = player;
        self.dice = None;
        self.robber_relocation = false;
        self.trade = None;
        for unit in self.units.iter_mut().filter(|u| u.owner == player) {
            unit.ready = true;
        }
        self.log(Event::TurnStarted { player, round: self.round });
        for tile in self.ringed_tiles(player) {
            let barren = self.structure_at(tile).is_some();
            if barren || !self.city_on(tile) || self.robber_at(tile).is_some() || self.blockaded(tile) {
                continue;
            }
            let resource = self.board.tile(tile).resource;
            let amount = balance::RING_INCOME;
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::RingPaid { player, tile, resource, amount });
        }
        let held: Vec<Structure> = self
            .structures
            .iter()
            .copied()
            .filter(|s| self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .collect();
        for Structure { kind, tile } in held {
            let (resource, amount) = match kind {
                StructureKind::Shrine => continue,
                StructureKind::Mine => {
                    (rng.pick(&[Resource::Iron, Resource::Stone]).expect("two ores"), balance::MINE_YIELD)
                }
                StructureKind::LumberMill => (Resource::Wood, balance::MILL_YIELD),
            };
            *self.players[player.index()].resources.get_mut(resource) += amount;
            self.log(Event::StructurePaid { player, tile, kind, resource, amount });
        }
    }

    /// Robbers move: each empty structure draws the nearest robber toward
    /// it, one robber a structure; a robber on a structure holds it; the
    /// rest wander (into a ward, to fall). Then one may spawn, off the
    /// wards, if the board is below capacity; wards in their last round
    /// fade; knights packing up long enough are free; old items vanish, then
    /// the island is topped up with hidden items (at least one new one).
    pub fn end_round(&mut self, rng: &mut Rng) {
        let round = self.round;
        let drawn = self.structure_draws();
        let ids: Vec<RobberId> = self.robbers.iter().map(|r| r.id).collect();
        for robber in ids {
            // A ward may have felled it on the way.
            let Some(&Robber { tile: from, frozen_through_round, .. }) = self.robber(robber) else { continue };
            if frozen_through_round >= round || self.structure_at(from).is_some() {
                continue;
            }
            let to = match drawn.iter().find(|&&(r, _)| r == robber) {
                Some(&(_, structure)) => self.toward_structure(from, structure, rng),
                None => {
                    let free: Vec<TileId> =
                        self.board.tile(from).neighbors.iter().copied().filter(|&t| self.robber_may_enter(t)).collect();
                    rng.pick(&free)
                }
            };
            if let Some(to) = to {
                self.robbers.iter_mut().find(|r| r.id == robber).expect("standing").tile = to;
                self.log(Event::RobberWandered { robber, from, to });
                self.robber_landed(to);
            }
        }
        // The island keeps its minimum of robbers, and may gain more while
        // below capacity; none appear during the breather after a kill.
        let count = self.robbers.len() as u32;
        let (num, den) = balance::ROBBER_SPAWN_CHANCE;
        let spawn = round >= self.robbers_quiet_until
            && (count < balance::MIN_ROBBERS || (count < self.robber_capacity() && rng.chance(num, den)));
        if spawn {
            // Far from the other robbers: weighted by the square of the
            // distance to the nearest one.
            let robbers: Vec<TileId> = self.robbers.iter().map(|r| r.tile).collect();
            let distances = self.tile_distances(&robbers);
            let spots: Vec<(TileId, usize)> = self
                .board
                .tile_ids()
                .filter(|&t| self.robber_may_enter(t) && self.wards_over(t).next().is_none())
                .map(|t| (t, if robbers.is_empty() { 1 } else { distances[t.index()].pow(2) }))
                .collect();
            if let Some(tile) = pick_weighted(&spots, rng) {
                let id = RobberId(self.next_id());
                self.robbers.push(Robber { id, tile, frozen_through_round: 0 });
                self.log(Event::RobberSpawned { robber: id, tile });
                self.robber_landed(tile);
            }
        }
        while let Some(i) = self.enchantments.iter().position(|e| e.last_round.is_some_and(|last| last <= round)) {
            self.lift(i);
        }
        for i in 0..self.units.len() {
            if let Some(Blockade::Lifting { free_after }) = self.units[i].blockade
                && free_after <= round
            {
                self.units[i].blockade = None;
                let Unit { owner: player, id: unit, tile, .. } = self.units[i];
                self.log(Event::BlockadeEnded { player, unit, tile });
            }
        }
        let (gone, kept): (Vec<Item>, Vec<Item>) =
            std::mem::take(&mut self.items).into_iter().partition(|i| i.last_round <= round);
        self.items = kept;
        for item in gone {
            self.log(Event::ItemVanished { tile: item.tile });
        }
        // At least one item turns up every round, up to the per-player target.
        self.top_up_items(1, rng);
        self.log(Event::RoundEnded { round });
    }

    /// Hidden items on the island: found and dropped ones do not count.
    fn hidden_items(&self) -> u32 {
        self.items.iter().filter(|i| !i.revealed).count() as u32
    }

    /// Spawns hidden items up to `ITEMS_PER_PLAYER` per player, but at least
    /// `at_least`, each on a distinct eligible tile; stops when none are left.
    /// A tile that is the last one a knight token's holder could deploy
    /// onto stays clear.
    fn top_up_items(&mut self, at_least: u32, rng: &mut Rng) {
        let target = balance::ITEMS_PER_PLAYER * self.players.len() as u32;
        let spawn = target.saturating_sub(self.hidden_items()).max(at_least);
        let weights = self.item_weights();
        for _ in 0..spawn {
            let last_deploy_spots: Vec<TileId> = self
                .players
                .iter()
                .filter(|p| p.cards.knights > 0)
                .filter_map(|p| match self.deploy_tiles(p.id)[..] {
                    [only] => Some(only),
                    _ => None,
                })
                .collect();
            let spots: Vec<(TileId, usize)> = self
                .board
                .tile_ids()
                .filter(|&t| self.item_may_appear(t) && !last_deploy_spots.contains(&t))
                .map(|t| (t, weights[t.index()]))
                .collect();
            let Some(tile) = pick_weighted(&spots, rng) else { break };
            let kind = draw_item(rng);
            let last_round = self.round + balance::ITEM_ROUNDS;
            self.items.push(Item { tile, kind: Some(kind), revealed: false, count: 1, last_round });
            self.log(Event::ItemAppeared { tile });
        }
    }

    /// Per tile, the item placement weight: the distance in tiles to the
    /// nearest knight of any owner, capped at `ITEM_ROUNDS` (every tile
    /// weighs 1 when no knights stand on the island).
    fn item_weights(&self) -> Vec<usize> {
        if self.units.is_empty() {
            return vec![1; self.board.tiles.len()];
        }
        let knights: Vec<TileId> = self.units.iter().map(|u| u.tile).collect();
        let cap = balance::ITEM_ROUNDS as usize;
        self.tile_distances(&knights).into_iter().map(|d| d.min(cap)).collect()
    }

    /// Per tile, the distance in tiles to the nearest of `sources`.
    fn tile_distances(&self, sources: &[TileId]) -> Vec<usize> {
        let mut dist = vec![usize::MAX; self.board.tiles.len()];
        let mut queue = std::collections::VecDeque::new();
        for &t in sources {
            if dist[t.index()] == usize::MAX {
                dist[t.index()] = 0;
                queue.push_back(t);
            }
        }
        while let Some(t) = queue.pop_front() {
            for &nb in &self.board.tile(t).neighbors {
                if dist[nb.index()] == usize::MAX {
                    dist[nb.index()] = dist[t.index()] + 1;
                    queue.push_back(nb);
                }
            }
        }
        dist
    }

    /// Puts a structure of each of `kinds` on the island, spread out: each
    /// layout starts anywhere and puts every next structure on a tile
    /// farthest from those before it (drawn among equals); of
    /// [`STRUCTURE_LAYOUTS`] layouts, the one whose closest two stand
    /// farthest apart. The kinds are dealt onto its tiles at random.
    fn raise_structures(&mut self, mut kinds: Vec<StructureKind>, rng: &mut Rng) {
        let count = kinds.len().min(self.board.tiles.len());
        if count == 0 {
            return;
        }
        let tiles: Vec<TileId> = self.board.tile_ids().collect();
        let mut best: Option<(usize, Vec<TileId>)> = None;
        for _ in 0..STRUCTURE_LAYOUTS {
            let mut layout = vec![rng.pick(&tiles).expect("an island has tiles")];
            let mut closest = usize::MAX;
            while layout.len() < count {
                let distances = self.tile_distances(&layout);
                let most = tiles.iter().map(|t| distances[t.index()]).max().unwrap_or(0);
                // Farthest-point insertion is monotonically non-increasing in
                // distance, so the final step's `most` is the closest pair.
                closest = most;
                let far: Vec<TileId> = tiles.iter().copied().filter(|t| distances[t.index()] == most).collect();
                layout.push(rng.pick(&far).expect("a farthest tile"));
            }
            if best.as_ref().is_none_or(|(spread, _)| closest > *spread) {
                best = Some((closest, layout));
            }
        }
        rng.shuffle(&mut kinds);
        let layout = best.expect("at least one layout").1;
        self.structures = layout.into_iter().zip(kinds).map(|(tile, kind)| Structure { kind, tile }).collect();
    }

    /// Which robber each empty structure (no knight, no robber on it) draws:
    /// the nearest free to move, one structure a robber, nearest pairs first.
    fn structure_draws(&self) -> Vec<(RobberId, TileId)> {
        let movable: Vec<&Robber> = self
            .robbers
            .iter()
            .filter(|r| r.frozen_through_round < self.round && self.structure_at(r.tile).is_none())
            .collect();
        if movable.is_empty() {
            return Vec::new();
        }
        let mut pairs: Vec<(usize, TileId, RobberId)> = Vec::new();
        for target in self.structures.iter().map(|s| s.tile).filter(|&t| !self.occupied(t)) {
            let distances = self.tile_distances(&[target]);
            pairs.extend(movable.iter().map(|r| (distances[r.tile.index()], target, r.id)));
        }
        pairs.sort();
        let mut drawn: Vec<(RobberId, TileId)> = Vec::new();
        for (_, target, robber) in pairs {
            if !drawn.iter().any(|&(r, t)| r == robber || t == target) {
                drawn.push((robber, target));
            }
        }
        drawn
    }

    /// Where a robber on `from` drawn to the structure on `target` ends the
    /// round: up to `balance::STRUCTURE_BANDIT_STEPS` free tiles nearer it
    /// (or, when the way is blocked, one aside), stopping on it. `None` when
    /// it cannot move.
    fn toward_structure(&self, from: TileId, target: TileId, rng: &mut Rng) -> Option<TileId> {
        let distances = self.tile_distances(&[target]);
        let mut at = from;
        for _ in 0..balance::STRUCTURE_BANDIT_STEPS {
            if at == target {
                break;
            }
            let here = distances[at.index()];
            let free: Vec<TileId> = self
                .board
                .tile(at)
                .neighbors
                .iter()
                .copied()
                .filter(|&t| t != from && self.robber_may_enter(t))
                .collect();
            let nearer: Vec<TileId> = free.iter().copied().filter(|t| distances[t.index()] < here).collect();
            let aside: Vec<TileId> = free.iter().copied().filter(|t| distances[t.index()] == here).collect();
            match rng.pick(&nearer).or_else(|| (at == from).then(|| rng.pick(&aside)).flatten()) {
                Some(next) => at = next,
                None => break,
            }
        }
        (at != from).then_some(at)
    }

    fn check_victory(&mut self, player: PlayerId) {
        if matches!(self.phase, Phase::Finished { .. }) || self.is_forfeited(player) {
            return;
        }
        let points = self.points(player);
        if points >= self.victory_points {
            self.phase = Phase::Finished { winner: player };
            self.trade = None;
            self.log(Event::Won { player, points });
        }
    }

    fn pay(&mut self, player: PlayerId, cost: &Resources) {
        self.players[player.index()].resources.remove(cost);
    }

    fn next_id(&mut self) -> u32 {
        let id = self.next_piece_id;
        self.next_piece_id += 1;
        id
    }

    fn log(&mut self, event: Event) {
        self.event_seq += 1;
        self.events.push(LoggedEvent { seq: self.event_seq, event });
        if self.events.len() > balance::EVENT_HISTORY {
            let excess = self.events.len() - balance::EVENT_HISTORY;
            self.events.drain(..excess);
        }
    }
}

/// How many structure layouts are drawn for the best spread of them.
const STRUCTURE_LAYOUTS: usize = 8;

/// The bank's rate in events saved before markets.
fn classic_bank_rate() -> u32 {
    balance::BANK_TRADE_RATE
}

/// An item kind, as often as `balance::ITEM_WEIGHTS` says.
fn draw_item(rng: &mut Rng) -> ItemKind {
    let total: u32 = balance::ITEM_WEIGHTS.iter().map(|&(_, w)| w).sum();
    let mut n = rng.below(total as usize) as u32;
    for (kind, weight) in balance::ITEM_WEIGHTS {
        if n < weight {
            return kind;
        }
        n -= weight;
    }
    unreachable!("drawn below the total weight")
}

/// A tile drawn with chance proportional to its weight; `None` when every
/// weight is 0 or there are no tiles.
fn pick_weighted(spots: &[(TileId, usize)], rng: &mut Rng) -> Option<TileId> {
    let total: usize = spots.iter().map(|&(_, w)| w).sum();
    if total == 0 {
        return None;
    }
    let mut n = rng.below(total);
    for &(tile, weight) in spots {
        if n < weight {
            return Some(tile);
        }
        n -= weight;
    }
    unreachable!("drawn below the total weight")
}
