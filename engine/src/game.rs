//! The game as a deterministic state machine: [`Game::apply`] validates an
//! [`Action`] from a player and executes it, drawing any randomness from the
//! [`Rng`] its caller (the server) owns.

use std::collections::VecDeque;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{
    balance::{self, Settings},
    board::Board,
    rng::Rng,
    types::{EdgeId, PlayerId, Resource, Resources, RobberId, TileId, UnitId, VertexId},
};

/// One corner building, upgraded in place: Outpost → Town → City (Castle).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildingKind {
    /// Every new building starts here: produces, worth nothing.
    Outpost,
    /// Produces, worth [`balance::TOWN_POINTS`], lets villagers deploy next to it.
    Town,
    /// Produces double, worth [`balance::CITY_POINTS`], free global spells,
    /// unlocks tile buildings on its adjacent tiles.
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

    /// Base resources collected when this building harvests a tile.
    pub fn yield_per_tile(self) -> u32 {
        match self {
            BuildingKind::Outpost => balance::OUTPOST_YIELD,
            BuildingKind::Town => balance::TOWN_YIELD,
            BuildingKind::City => balance::CITY_YIELD,
        }
    }

    pub fn max_hp(self) -> u32 {
        match self {
            BuildingKind::Outpost => balance::OUTPOST_HP,
            BuildingKind::Town => balance::TOWN_HP,
            BuildingKind::City => balance::CITY_HP,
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

    /// Towns and castles: count toward robber capacity and deploy units.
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
    pub hp: u32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Road {
    pub owner: PlayerId,
    pub hp: u32,
}

/// A specialist building constructed ON a tile (adjacent to a castle or ringed
/// tile). Does not block movement; the tile underneath remains productive.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileBuildingKind {
    /// Converts a villager standing on it into a Knight.
    Armory,
    /// Converts a villager standing on it into a Mage.
    Arcanum,
    /// Converts a villager standing on it into a Battering Ram.
    Siegeworks,
    /// A villager bunkers inside permanently, turning it into a Defense Tower
    /// that automatically damages adjacent enemy units and bandits each turn.
    Tower,
}

impl TileBuildingKind {
    pub const ALL: [TileBuildingKind; 4] = [
        TileBuildingKind::Armory,
        TileBuildingKind::Arcanum,
        TileBuildingKind::Siegeworks,
        TileBuildingKind::Tower,
    ];

    pub fn cost(self) -> Resources {
        match self {
            TileBuildingKind::Armory => balance::ARMORY_COST,
            TileBuildingKind::Arcanum => balance::ARCANUM_COST,
            TileBuildingKind::Siegeworks => balance::SIEGEWORKS_COST,
            TileBuildingKind::Tower => balance::TOWER_COST,
        }
    }

    pub fn max_hp(self) -> u32 {
        balance::TILE_BUILDING_HP
    }

    pub fn convert_cost(self) -> Resources {
        match self {
            TileBuildingKind::Armory => balance::KNIGHT_CONVERT_COST,
            TileBuildingKind::Arcanum => balance::MAGE_CONVERT_COST,
            TileBuildingKind::Siegeworks => balance::RAM_CONVERT_COST,
            TileBuildingKind::Tower => Resources::ZERO,
        }
    }

    pub fn converts_to(self) -> Option<UnitKind> {
        match self {
            TileBuildingKind::Armory => Some(UnitKind::Knight),
            TileBuildingKind::Arcanum => Some(UnitKind::Mage),
            TileBuildingKind::Siegeworks => Some(UnitKind::BatteringRam),
            TileBuildingKind::Tower => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TileBuildingKind::Armory => "armory",
            TileBuildingKind::Arcanum => "arcanum",
            TileBuildingKind::Siegeworks => "siegeworks",
            TileBuildingKind::Tower => "tower",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileBuilding {
    pub owner: PlayerId,
    pub kind: TileBuildingKind,
    pub hp: u32,
    /// For [`TileBuildingKind::Tower`]: a villager bunkered inside permanently.
    #[serde(default)]
    pub garrisoned: bool,
}

/// Every kind of unit that can stand on a hex tile.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitKind {
    /// Non-combat worker: collects items, holds structures, repairs adjacent
    /// friendly buildings/roads, and converts at tile buildings.
    Villager,
    /// Versatile fighter: attacks units, bandits, roads, outposts and tile
    /// buildings, and can blockade tiles.
    Knight,
    /// Spellcaster with 2 AP: casts free spells on a personal 3-turn cooldown
    /// and upgrades along a spell tech tree using player XP.
    Mage,
    /// Siege engine: smashes outposts, towns, castles, roads and tile
    /// buildings, and raids a rival's last settlement to steal 2 resources.
    BatteringRam,
    /// Fast summoned creature: 2 AP, hunts units/bandits, cannot collect items.
    Wolf,
    /// Massive summoned creature: 5 HP, smashes units and buildings, cannot
    /// collect items.
    Giant,
}

impl UnitKind {
    pub fn max_hp(self) -> u32 {
        match self {
            UnitKind::Villager => balance::VILLAGER_HP,
            UnitKind::Knight => balance::KNIGHT_HP,
            UnitKind::Mage => balance::MAGE_HP,
            UnitKind::BatteringRam => balance::RAM_HP,
            UnitKind::Wolf => balance::WOLF_HP,
            UnitKind::Giant => balance::GIANT_HP,
        }
    }

    pub fn max_ap(self) -> u32 {
        match self {
            UnitKind::Villager => balance::VILLAGER_AP,
            UnitKind::Knight => balance::KNIGHT_AP,
            UnitKind::Mage => balance::MAGE_AP,
            UnitKind::BatteringRam => balance::RAM_AP,
            UnitKind::Wolf => balance::WOLF_AP,
            UnitKind::Giant => balance::GIANT_AP,
        }
    }

    pub fn is_summon(self) -> bool {
        matches!(self, UnitKind::Wolf | UnitKind::Giant)
    }

    pub fn can_collect_items(self) -> bool {
        !self.is_summon()
    }

    pub fn can_blockade(self) -> bool {
        self == UnitKind::Knight
    }

    pub fn can_repair(self) -> bool {
        self == UnitKind::Villager
    }

    /// Damage dealt when attacking an enemy unit or bandit (0 = cannot attack).
    pub fn unit_damage(self) -> u32 {
        match self {
            UnitKind::Knight => balance::KNIGHT_UNIT_DAMAGE,
            UnitKind::Wolf => balance::WOLF_UNIT_DAMAGE,
            UnitKind::Giant => balance::GIANT_DAMAGE,
            UnitKind::Villager | UnitKind::Mage | UnitKind::BatteringRam => 0,
        }
    }

    /// Damage dealt when attacking a corner building (0 = cannot attack).
    pub fn building_damage(self, kind: BuildingKind) -> u32 {
        match (self, kind) {
            (UnitKind::Knight, BuildingKind::Outpost) => balance::KNIGHT_BUILDING_DAMAGE,
            (UnitKind::BatteringRam, _) => balance::RAM_BUILDING_DAMAGE,
            (UnitKind::Giant, _) => balance::GIANT_DAMAGE,
            _ => 0,
        }
    }

    /// Damage dealt when attacking a road (0 = cannot attack).
    pub fn road_damage(self) -> u32 {
        match self {
            UnitKind::Knight => balance::KNIGHT_BUILDING_DAMAGE,
            UnitKind::BatteringRam => balance::RAM_BUILDING_DAMAGE,
            UnitKind::Giant => balance::GIANT_DAMAGE,
            _ => 0,
        }
    }

    /// Damage dealt when attacking a tile building (0 = cannot attack).
    pub fn tile_building_damage(self) -> u32 {
        match self {
            UnitKind::Knight => balance::KNIGHT_BUILDING_DAMAGE,
            UnitKind::BatteringRam => balance::RAM_BUILDING_DAMAGE,
            UnitKind::Giant => balance::GIANT_DAMAGE,
            _ => 0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            UnitKind::Villager => "villager",
            UnitKind::Knight => "knight",
            UnitKind::Mage => "mage",
            UnitKind::BatteringRam => "battering ram",
            UnitKind::Wolf => "wolf",
            UnitKind::Giant => "giant",
        }
    }
}

/// Specialization path chosen when upgrading a Mage from level 1 to level 2.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MageBranch {
    /// Support & area control: Mend (Lv 2) → Ward (Lv 3).
    Warden,
    /// Direct offense & siege: Bolt (Lv 2) → Shatter (Lv 3).
    Battlemage,
    /// Conjuration: Summon Wolf (Lv 2) → Summon Giant (Lv 3).
    Summoner,
}

impl MageBranch {
    pub const ALL: [MageBranch; 3] = [MageBranch::Warden, MageBranch::Battlemage, MageBranch::Summoner];

    pub fn lv2_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Mend,
            MageBranch::Battlemage => Spell::Bolt,
            MageBranch::Summoner => Spell::SummonWolf,
        }
    }

    pub fn lv3_spell(self) -> Spell {
        match self {
            MageBranch::Warden => Spell::Ward,
            MageBranch::Battlemage => Spell::Shatter,
            MageBranch::Summoner => Spell::SummonGiant,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            MageBranch::Warden => "Warden",
            MageBranch::Battlemage => "Battlemage",
            MageBranch::Summoner => "Summoner",
        }
    }
}

/// All spells: global spells cast from the spellbook, and mage spells cast by
/// a mage on the board.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Spell {
    // --- Global spells ---
    /// Every building immediately harvests all of its adjacent unblocked tiles.
    Windfall,
    /// Pick one tile touching your buildings: immediately harvest double from
    /// that tile for each of your buildings touching it.
    Luck,
    /// Moves any bandit to any free tile.
    Lure,
    // --- Mage base spells (Lv 1) ---
    /// Freezes a tile for [`balance::FROST_ROUNDS`] rounds.
    Frost,
    /// Doubles a tile's harvest yield for [`balance::BOUNTY_ROUNDS`] rounds.
    Bounty,
    // --- Mage Warden branch ---
    /// Restores [`balance::MEND_HEAL`] HP to a friendly unit, building, road
    /// or tile building.
    Mend,
    /// Creates a 7-tile ward for [`balance::WARD_ROUNDS`] rounds that deals
    /// [`balance::WARD_DAMAGE`] to enemy units and bandits.
    Ward,
    // --- Mage Battlemage branch ---
    /// Deals [`balance::BOLT_DAMAGE`] to an adjacent enemy unit or bandit.
    Bolt,
    /// Deals [`balance::SHATTER_DAMAGE`] to an adjacent enemy unit, bandit,
    /// building, road or tile building.
    Shatter,
    // --- Mage Summoner branch ---
    /// Summons a fast Wolf on an adjacent free tile (max 1 summon per mage).
    SummonWolf,
    /// Summons a Giant on an adjacent free tile (max 1 summon per mage).
    SummonGiant,
}

impl Spell {
    pub const GLOBAL: [Spell; 3] = [Spell::Windfall, Spell::Luck, Spell::Lure];
    pub const MAGE: [Spell; 8] = [
        Spell::Frost,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
    ];
    pub const ALL: [Spell; 11] = [
        Spell::Windfall,
        Spell::Luck,
        Spell::Lure,
        Spell::Frost,
        Spell::Bounty,
        Spell::Mend,
        Spell::Ward,
        Spell::Bolt,
        Spell::Shatter,
        Spell::SummonWolf,
        Spell::SummonGiant,
    ];

    pub fn is_global(self) -> bool {
        matches!(self, Spell::Windfall | Spell::Luck | Spell::Lure)
    }

    pub fn is_mage(self) -> bool {
        !self.is_global()
    }

    pub fn cost(self) -> Resources {
        match self {
            Spell::Windfall => balance::WINDFALL_COST,
            Spell::Luck => balance::LUCK_COST,
            Spell::Lure => balance::LURE_COST,
            _ => Resources::ZERO,
        }
    }

    /// How many tiles a global spell asks for.
    pub fn targets(self) -> usize {
        match self {
            Spell::Windfall => 0,
            Spell::Luck => 1,
            Spell::Lure => 2,
            _ => 1,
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

    /// Rounds a lingering board enchantment lasts (inclusive of cast round).
    pub fn duration_rounds(self) -> Option<u32> {
        match self {
            Spell::Frost => Some(balance::FROST_ROUNDS),
            Spell::Bounty => Some(balance::BOUNTY_ROUNDS),
            Spell::Ward => Some(balance::WARD_ROUNDS),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Spell::Windfall => "windfall",
            Spell::Luck => "luck",
            Spell::Lure => "lure",
            Spell::Frost => "frost",
            Spell::Bounty => "bounty",
            Spell::Mend => "mend",
            Spell::Ward => "ward",
            Spell::Bolt => "bolt",
            Spell::Shatter => "shatter",
            Spell::SummonWolf => "summon wolf",
            Spell::SummonGiant => "summon giant",
        }
    }
}

/// A spell lingering on a tile until the end of round `last_round`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enchantment {
    pub tile: TileId,
    pub spell: Spell,
    pub caster: PlayerId,
    pub last_round: u32,
}

impl Enchantment {
    pub fn touches(&self, tile: TileId) -> bool {
        self.tile == tile
    }
}

/// A neutral structure standing on a barren tile for the whole match:
/// it serves whoever's unit stands on it, and draws a bandit while empty.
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

/// Something that turns up on the island at the end of a round, for any
/// non-summoned unit to walk onto.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemKind {
    /// [`balance::IRON_ORE_FIND`] for the finder.
    IronOre,
    /// [`balance::SUPPLIES_FIND`] of one resource, drawn when found.
    Supplies,
    /// Refills global mana and all of the finder's mages' cooldowns at once.
    ManaCrystal,
    /// One free cast of a global spell, drawn when found.
    Scroll,
    /// A villager token for the finder.
    Recruit,
    /// Carried until the unit walks next to a friendly outpost/town/castle,
    /// where it banks immediately for [`balance::RELIC_POINTS`].
    Relic,
    /// Deals [`balance::TRAP_DAMAGE`] to the unit that steps on it.
    Trap,
    /// [`balance::HOARD_FIND`], but a bandit appears next to it.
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

/// An item lying on a tile until a non-summoned unit walks onto it, a bandit
/// lands on it, or it vanishes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub tile: TileId,
    /// What it is; `None` in a player's view (see [`Game::hide_items`])
    /// until found, unless `revealed`.
    pub kind: Option<ItemKind>,
    /// Everyone knows what it is: relics a fallen unit dropped.
    pub revealed: bool,
    /// How many: more than one only for relics dropped together.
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
    pub kind: UnitKind,
    pub tile: TileId,
    pub hp: u32,
    /// Remaining action points this turn (0 = exhausted).
    pub ap: u32,
    /// Unbanked relics carried by this unit (delivered when touching a
    /// friendly outpost, town or castle).
    #[serde(default)]
    pub relics: u32,
    #[serde(default)]
    pub blockade: Option<Blockade>,
    /// For mages: chosen branch at Lv 2+.
    #[serde(default)]
    pub mage_branch: Option<MageBranch>,
    /// For mages: 1, 2 or 3 (0 for non-mages).
    #[serde(default)]
    pub mage_level: u8,
    /// For mages: the round from which this mage may cast again.
    #[serde(default)]
    pub spell_ready_round: u32,
    /// For mages: already cast a spell this turn (max 1/turn).
    #[serde(default)]
    pub cast_this_turn: bool,
    /// For summoned creatures: the mage that conjured them.
    #[serde(default)]
    pub summoner: Option<UnitId>,
}

impl Unit {
    pub fn ready(&self) -> bool {
        self.ap > 0
    }

    pub fn new(id: UnitId, owner: PlayerId, kind: UnitKind, tile: TileId, round: u32) -> Unit {
        Unit {
            id,
            owner,
            kind,
            tile,
            hp: kind.max_hp(),
            ap: 0,
            relics: 0,
            blockade: None,
            mage_branch: None,
            mage_level: if kind == UnitKind::Mage { 1 } else { 0 },
            spell_ready_round: round,
            cast_this_turn: false,
            summoner: None,
        }
    }

    /// Spells this mage currently knows.
    pub fn known_spells(&self) -> Vec<Spell> {
        if self.kind != UnitKind::Mage {
            return Vec::new();
        }
        let mut spells = vec![Spell::Frost, Spell::Bounty];
        if let Some(branch) = self.mage_branch {
            if self.mage_level >= 2 {
                spells.push(branch.lv2_spell());
            }
            if self.mage_level >= 3 {
                spells.push(branch.lv3_spell());
            }
        }
        spells
    }

    pub fn knows_spell(&self, spell: Spell) -> bool {
        self.known_spells().contains(&spell)
    }

    /// XP cost to advance this mage to the next level, if not max level.
    pub fn next_upgrade_xp(&self) -> Option<u32> {
        if self.kind != UnitKind::Mage {
            return None;
        }
        match self.mage_level {
            1 => Some(balance::MAGE_LV2_XP),
            2 => Some(balance::MAGE_LV3_XP),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Robber {
    pub id: RobberId,
    pub tile: TileId,
    pub hp: u32,
    /// Skips end-of-round moves up to and including this round (set when lured).
    pub frozen_through_round: u32,
}

/// Villager tokens in a player's hand.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cards {
    pub villagers: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub resources: Resources,
    pub cards: Cards,
    /// Player-wide experience pool spent to upgrade mages (and future perks).
    #[serde(default)]
    pub xp: u32,
    /// Relics delivered to a friendly building (permanent VP).
    #[serde(default)]
    pub banked_relics: u32,
    /// Permanent VP earned by destroying enemy castles.
    #[serde(default)]
    pub conquest_vp: u32,
    /// The round from which the player may cast a global spell again.
    #[serde(default)]
    pub mana_ready_round: u32,
    /// Free casts of global spells from found scrolls, one per entry.
    #[serde(default)]
    pub scrolls: Vec<Spell>,
    /// The player forfeited this map: their turns are skipped and they cannot win.
    #[serde(default)]
    pub forfeited: bool,
}

/// How a player answered an open offer.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Accept,
    Counter { give: Resources, want: Resources },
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

    pub fn recipients(&self, players: usize) -> impl Iterator<Item = PlayerId> + '_ {
        (0..players as u8).map(PlayerId).filter(move |&p| p != self.from && self.to.is_none_or(|to| to == p))
    }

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
/// what it holds beyond the cost, the most plentiful first.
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
    Building,
    Road { from: VertexId },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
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
    Building(VertexId),
    Road(EdgeId),
    TileBuilding(TileId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairTarget {
    Building(VertexId),
    Road(EdgeId),
    TileBuilding(TileId),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MageSpellTarget {
    Tile(TileId),
    Building(VertexId),
    Road(EdgeId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    SetupBuilding(VertexId),
    SetupRoad(EdgeId),
    BuildRoad(EdgeId),
    BuildOutpost(VertexId),
    /// Outpost → town.
    UpgradeTown(VertexId),
    /// Town → castle.
    UpgradeCity(VertexId),
    /// Build an Armory, Arcanum, Siegeworks or Tower on a tile adjacent to a
    /// castle or a ringed tile.
    BuildTileBuilding {
        kind: TileBuildingKind,
        tile: TileId,
    },
    /// Buy a villager token into hand.
    BuyVillager,
    /// Deploy a villager token onto a free tile next to your town or castle.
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
    /// Battering ram raids an enemy's last remaining town or castle to steal
    /// up to [`balance::RAM_RAID_STEAL`] chosen resources.
    RaidSettlement {
        unit: UnitId,
        vertex: VertexId,
        steal: Resources,
    },
    /// Villager spends its turn to repair an adjacent friendly building, road
    /// or tile building by [`balance::REPAIR_AMOUNT`] HP.
    Repair {
        unit: UnitId,
        target: RepairTarget,
    },
    /// Villager standing on your own Armory, Arcanum, Siegeworks or empty
    /// Tower converts into the matching specialist or garrisons the tower.
    ConvertUnit {
        unit: UnitId,
    },
    /// Spend player XP to level up a specific mage (`branch` required for
    /// Lv 1 → Lv 2, ignored/None for Lv 2 → Lv 3).
    UpgradeMage {
        unit: UnitId,
        branch: Option<MageBranch>,
    },
    /// Cast a global spell from the spellbook (`tiles` per `spell.targets()`).
    CastSpell {
        spell: Spell,
        tiles: Vec<TileId>,
    },
    /// Cast one of a mage's known spells (free, 3-turn mage cooldown, 1 AP).
    CastMageSpell {
        unit: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    },
    ProposeTrade {
        to: Option<PlayerId>,
        give: Resources,
        want: Resources,
    },
    CancelTrade,
    AcceptTrade,
    DeclineTrade,
    CounterTrade {
        give: Resources,
        want: Resources,
    },
    ConfirmTrade {
        with: PlayerId,
    },
    TradeWithBank {
        give: Resource,
        get: Resource,
    },
    LayBlockade {
        unit: UnitId,
    },
    LiftBlockade {
        unit: UnitId,
    },
    EndTurn,
    Forfeit,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleError {
    GameOver,
    NotYourTurn,
    NotSetup,
    SetupInProgress,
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
    SettlementTooClose,
    Blockading,
    NotBlockading,
    AlreadyForfeited,
    RequiresCastle,
    InvalidTileBuildingSpot,
    LastSettlementProtected,
    NotDamaged,
    CannotConvert,
    NotEnoughXp,
    MageMaxLevel,
    SpellNotKnown,
    AlreadyCastThisTurn,
    ClearUnitFirst,
}

impl fmt::Display for RuleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RuleError::GameOver => "The game is over",
            RuleError::NotYourTurn => "It is not your turn",
            RuleError::NotSetup => "Initial placement is over",
            RuleError::SetupInProgress => "Finish initial placement first",
            RuleError::CannotAfford => "Not enough resources",
            RuleError::VertexTaken => "That spot already has a building",
            RuleError::EdgeTaken => "That edge already has a road",
            RuleError::TileOccupied => "That tile is occupied",
            RuleError::NotConnected => "Must connect to your road network",
            RuleError::NotUpgradable => "Only your own outposts and towns can be upgraded",
            RuleError::NoCard => "You have no villager token",
            RuleError::NotNextToYourTown => "Villagers deploy next to your towns or castles",
            RuleError::NoSuchUnit => "No such unit",
            RuleError::NotYourUnit => "That unit is not yours",
            RuleError::UnitExhausted => "That unit has no actions left this turn",
            RuleError::NotAdjacent => "That target is out of reach",
            RuleError::InvalidTarget => "That unit cannot target that",
            RuleError::NoSuchRobber => "No such bandit",
            RuleError::NoTrade => "No open trade",
            RuleError::TradeAlreadyOpen => "A trade is already open",
            RuleError::InvalidTrade => "A trade must give and ask for something",
            RuleError::NotTradeRecipient => "That trade is not offered to you",
            RuleError::TraderCannotPay => "They no longer have those resources",
            RuleError::NotAnswered => "They haven't accepted or countered",
            RuleError::NoSuchPlayer => "No such player",
            RuleError::ManaEmpty => "Mana is still recharging",
            RuleError::SpellTarget => "That spell cannot be cast there",
            RuleError::SettlementTooClose => "Towns and castles can't stand next to another town or castle",
            RuleError::Blockading => "That knight is holding a blockade",
            RuleError::NotBlockading => "That knight has no blockade to lift",
            RuleError::AlreadyForfeited => "You already forfeited this map",
            RuleError::RequiresCastle => "Build a castle first to unlock specialist buildings",
            RuleError::InvalidTileBuildingSpot => "Build on a free tile next to your castle or ringed tile",
            RuleError::LastSettlementProtected => "A rival's last settlement cannot be destroyed; raid it with a ram",
            RuleError::NotDamaged => "That structure is already at full health",
            RuleError::CannotConvert => "Move a villager onto your own armory, arcanum, siegeworks or empty tower",
            RuleError::NotEnoughXp => "Not enough experience points",
            RuleError::MageMaxLevel => "That mage is already at maximum level",
            RuleError::SpellNotKnown => "That mage has not learned that spell",
            RuleError::AlreadyCastThisTurn => "That mage already cast a spell this turn",
            RuleError::ClearUnitFirst => "Defeat the enemy unit standing on that building first",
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
    MageSpellCast {
        player: PlayerId,
        unit: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    },
    ProductionStopped {
        tile: TileId,
        spell: Spell,
    },
    SpellFaded {
        tile: TileId,
        spell: Spell,
    },
    WindfallPaid {
        player: PlayerId,
        gained: Resources,
    },
    ItemAppeared {
        tile: TileId,
    },
    ItemFound {
        player: PlayerId,
        tile: TileId,
        kind: ItemKind,
        count: u32,
        gained: Resources,
        scroll: Option<Spell>,
    },
    ItemVanished {
        tile: TileId,
    },
    ItemStolen {
        tile: TileId,
    },
    RelicDropped {
        player: PlayerId,
        tile: TileId,
        count: u32,
    },
    /// A unit delivered carried relic(s) to a friendly building for permanent VP.
    RelicBanked {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        vertex: VertexId,
        count: u32,
    },
    BlockadeLaid {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
    },
    BlockadeLifting {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        free_after: u32,
    },
    BlockadeEnded {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
    },
    ProductionBlockaded {
        player: PlayerId,
        tile: TileId,
    },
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
    TileBuildingBuilt {
        player: PlayerId,
        tile: TileId,
        kind: TileBuildingKind,
    },
    CardBought {
        player: PlayerId,
    },
    Deployed {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        kind: UnitKind,
    },
    UnitConverted {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        to: UnitKind,
    },
    TowerGarrisoned {
        player: PlayerId,
        tile: TileId,
    },
    TowerFired {
        player: PlayerId,
        from: TileId,
        to: TileId,
        damage: u32,
    },
    MageUpgraded {
        player: PlayerId,
        unit: UnitId,
        branch: MageBranch,
        level: u8,
    },
    Summoned {
        player: PlayerId,
        mage: UnitId,
        unit: UnitId,
        kind: UnitKind,
        tile: TileId,
    },
    SummonDismissed {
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
    UnitAttacked {
        attacker: PlayerId,
        unit: UnitId,
        from: TileId,
        to: TileId,
        damage: u32,
    },
    UnitDamaged {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        damage: u32,
        hp_left: u32,
    },
    UnitDied {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        kind: UnitKind,
    },
    RobberDamaged {
        robber: RobberId,
        tile: TileId,
        damage: u32,
        hp_left: u32,
    },
    RobberKilled {
        by: PlayerId,
        robber: RobberId,
        tile: TileId,
    },
    BuildingDamaged {
        owner: PlayerId,
        vertex: VertexId,
        kind: BuildingKind,
        damage: u32,
        hp_left: u32,
    },
    BuildingDestroyed {
        attacker: PlayerId,
        owner: PlayerId,
        vertex: VertexId,
        kind: BuildingKind,
        conquest_vp: u32,
    },
    RoadDamaged {
        owner: PlayerId,
        edge: EdgeId,
        damage: u32,
        hp_left: u32,
    },
    RoadDestroyed {
        attacker: PlayerId,
        owner: PlayerId,
        edge: EdgeId,
    },
    RoadCollapsed {
        owner: PlayerId,
        edge: EdgeId,
    },
    TileBuildingDamaged {
        owner: PlayerId,
        tile: TileId,
        kind: TileBuildingKind,
        damage: u32,
        hp_left: u32,
    },
    TileBuildingDestroyed {
        attacker: PlayerId,
        owner: PlayerId,
        tile: TileId,
        kind: TileBuildingKind,
    },
    SettlementRaided {
        attacker: PlayerId,
        defender: PlayerId,
        unit: UnitId,
        vertex: VertexId,
        stolen: Resources,
    },
    Repaired {
        player: PlayerId,
        target: RepairTarget,
        hp: u32,
    },
    UnitHealed {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        hp: u32,
    },
    XpGained {
        player: PlayerId,
        amount: u32,
        total: u32,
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
    StructureTaken {
        player: PlayerId,
        unit: UnitId,
        tile: TileId,
        kind: StructureKind,
    },
    StructureSeized {
        robber: RobberId,
        tile: TileId,
        kind: StructureKind,
    },
    StructurePaid {
        player: PlayerId,
        tile: TileId,
        kind: StructureKind,
        resource: Resource,
        amount: u32,
    },
    WardStruck {
        caster: PlayerId,
        tile: TileId,
        victim: Option<PlayerId>,
        damage: u32,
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
    TradeAccepted {
        player: PlayerId,
    },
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
    BankTraded {
        player: PlayerId,
        give: Resource,
        get: Resource,
        #[serde(default = "classic_bank_rate")]
        rate: u32,
    },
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
    pub fn is_undoable_kind(&self) -> bool {
        match self {
            Action::BuildRoad(_)
            | Action::BuildOutpost(_)
            | Action::UpgradeTown(_)
            | Action::UpgradeCity(_)
            | Action::BuildTileBuilding { .. }
            | Action::BuyVillager
            | Action::ConvertUnit { .. }
            | Action::UpgradeMage { .. }
            | Action::Repair { .. }
            | Action::TradeWithBank { .. }
            | Action::LayBlockade { .. }
            | Action::LiftBlockade { .. }
            | Action::Deploy { .. }
            | Action::MoveUnit { .. } => true,
            Action::CastSpell { spell, .. } => *spell != Spell::Lure,
            Action::CastMageSpell { spell, .. } => {
                matches!(spell, Spell::Frost | Spell::Bounty | Spell::Mend)
            }
            _ => false,
        }
    }

    pub fn undoable(&self, events: &[Event]) -> bool {
        self.is_undoable_kind()
            && events.iter().all(|e| {
                matches!(
                    e,
                    Event::SpellCast { .. }
                        | Event::MageSpellCast { .. }
                        | Event::SpellFaded { .. }
                        | Event::Produced { .. }
                        | Event::WindfallPaid { .. }
                        | Event::BuiltRoad { .. }
                        | Event::Built { .. }
                        | Event::Upgraded { .. }
                        | Event::TileBuildingBuilt { .. }
                        | Event::CardBought { .. }
                        | Event::Deployed { .. }
                        | Event::UnitConverted { .. }
                        | Event::TowerGarrisoned { .. }
                        | Event::MageUpgraded { .. }
                        | Event::UnitMoved { .. }
                        | Event::Repaired { .. }
                        | Event::UnitHealed { .. }
                        | Event::XpGained { .. }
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
    pub roads: Vec<Option<Road>>,
    /// Indexed by tile (specialist buildings: armory, arcanum, siegeworks, tower).
    #[serde(default)]
    pub tile_buildings: Vec<Option<TileBuilding>>,
    pub units: Vec<Unit>,
    pub robbers: Vec<Robber>,
    pub phase: Phase,
    pub current: PlayerId,
    /// Rounds of play, from 1; 0 during setup.
    pub round: u32,
    /// No robber appears at the end of a round before this one.
    #[serde(default)]
    pub robbers_quiet_until: u32,
    /// Lingering spells on tiles (Frost, Bounty, Ward).
    #[serde(default)]
    pub enchantments: Vec<Enchantment>,
    /// Items lying on tiles, at most one per tile.
    #[serde(default)]
    pub items: Vec<Item>,
    /// Neutral structures standing on barren tiles for good.
    #[serde(default)]
    pub structures: Vec<Structure>,
    /// Victory points that win this match.
    #[serde(default = "balance::classic_goal")]
    pub victory_points: u32,
    pub trade: Option<TradeOffer>,
    #[serde(default)]
    pub market: Option<Market>,
    pub next_piece_id: u32,
    /// The latest events, oldest first.
    pub events: Vec<LoggedEvent>,
    pub event_seq: u64,
}

impl Game {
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
        let free: Vec<TileId> = game.board.tile_ids().filter(|&t| game.structure_at(t).is_none()).collect();
        if let Some(tile) = rng.pick(&free) {
            let id = RobberId(game.next_id());
            game.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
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
                cards: Cards { villagers: balance::STARTING_VILLAGERS },
                xp: 0,
                banked_relics: 0,
                conquest_vp: 0,
                mana_ready_round: 0,
                scrolls: Vec::new(),
                forfeited: false,
            })
            .collect();
        Game {
            buildings: vec![None; board.vertices.len()],
            roads: vec![None; board.edges.len()],
            tile_buildings: vec![None; board.tiles.len()],
            board,
            players,
            units: Vec::new(),
            robbers: Vec::new(),
            phase: Phase::Setup { step: 0, placing: SetupPlacing::Building },
            current: PlayerId(0),
            round: 0,
            robbers_quiet_until: 0,
            enchantments: Vec::new(),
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

    pub fn setup_order(&self) -> Vec<PlayerId> {
        let n = self.players.len() as u8;
        (0..n).chain((0..n).rev()).map(PlayerId).collect()
    }

    pub fn setup_building_kind(&self, step: usize) -> BuildingKind {
        if step < self.players.len() { BuildingKind::Town } else { BuildingKind::Outpost }
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(id.index())
    }

    pub fn is_forfeited(&self, player: PlayerId) -> bool {
        self.players.get(player.index()).is_some_and(|p| p.forfeited)
    }

    pub fn active_players(&self) -> Vec<PlayerId> {
        self.players.iter().filter(|p| !p.forfeited).map(|p| p.id).collect()
    }

    pub fn trade_recipients(&self, offer: &TradeOffer) -> Vec<PlayerId> {
        offer.recipients(self.players.len()).filter(|&p| !self.is_forfeited(p)).collect()
    }

    pub fn building(&self, v: VertexId) -> Option<Building> {
        self.buildings.get(v.index()).copied().flatten()
    }

    pub fn road(&self, e: EdgeId) -> Option<Road> {
        self.roads.get(e.index()).copied().flatten()
    }

    pub fn road_owner(&self, e: EdgeId) -> Option<PlayerId> {
        self.road(e).map(|r| r.owner)
    }

    pub fn tile_building(&self, tile: TileId) -> Option<TileBuilding> {
        self.tile_buildings.get(tile.index()).copied().flatten()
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

    pub fn enchantment_at(&self, tile: TileId) -> Option<&Enchantment> {
        self.enchantments.iter().find(|e| e.touches(tile))
    }

    pub fn spells_on_board(&self) -> bool {
        !self.enchantments.is_empty()
    }

    pub fn robber_may_enter(&self, tile: TileId) -> bool {
        tile.index() < self.board.tiles.len() && !self.occupied(tile)
    }

    pub fn has_city(&self, player: PlayerId) -> bool {
        self.buildings.iter().flatten().any(|b| b.owner == player && b.kind == BuildingKind::City)
    }

    pub fn spell_price(&self, player: PlayerId, spell: Spell) -> Resources {
        if spell.is_mage() || self.has_city(player) { Resources::ZERO } else { spell.cost() }
    }

    /// A unit, a garrisoned defense tower, or a bandit stands on this tile.
    pub fn occupied(&self, tile: TileId) -> bool {
        self.unit_at(tile).is_some()
            || self.robber_at(tile).is_some()
            || self.tile_building(tile).is_some_and(|tb| tb.garrisoned)
    }

    pub fn item_at(&self, tile: TileId) -> Option<&Item> {
        self.items.iter().find(|i| i.tile == tile)
    }

    pub fn item_may_appear(&self, tile: TileId) -> bool {
        !self.occupied(tile) && self.item_at(tile).is_none()
    }

    pub fn hide_items(&mut self) {
        for item in self.items.iter_mut().filter(|i| !i.revealed) {
            item.kind = None;
        }
    }

    pub fn structure_at(&self, tile: TileId) -> Option<StructureKind> {
        self.structures.iter().find(|s| s.tile == tile).map(|s| s.kind)
    }

    pub fn structure_holder(&self, tile: TileId) -> Option<PlayerId> {
        self.structure_at(tile)?;
        self.unit_at(tile).map(|u| u.owner)
    }

    pub fn is_shrine(&self, tile: TileId) -> bool {
        self.structure_at(tile) == Some(StructureKind::Shrine)
    }

    pub fn wards_over(&self, tile: TileId) -> impl Iterator<Item = &Enchantment> + '_ {
        self.enchantments
            .iter()
            .filter(move |e| e.spell == Spell::Ward && (e.tile == tile || self.board.are_adjacent(e.tile, tile)))
    }

    pub fn warded_against(&self, tile: TileId, player: PlayerId) -> bool {
        self.wards_over(tile).any(|e| e.caster != player)
    }

    /// Victory points: towns & castles, held shrines, ringed tiles (with a
    /// castle), delivered relics, and permanent conquest VP from razed castles.
    pub fn points(&self, player: PlayerId) -> u32 {
        let buildings: u32 =
            self.buildings.iter().flatten().filter(|b| b.owner == player).map(|b| b.kind.points()).sum();
        let shrines = self
            .structures
            .iter()
            .filter(|s| s.kind == StructureKind::Shrine && self.unit_at(s.tile).is_some_and(|u| u.owner == player))
            .count() as u32;
        let rings = self.ringed_tiles(player).into_iter().filter(|&t| self.city_on(t)).count() as u32;
        let p = &self.players[player.index()];
        buildings
            + shrines * balance::SHRINE_POINTS
            + rings * balance::RING_POINTS
            + p.banked_relics * balance::RELIC_POINTS
            + p.conquest_vp
    }

    pub fn total_settlements(&self) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.kind.is_settlement()).count() as u32
    }

    pub fn player_settlements(&self, player: PlayerId) -> u32 {
        self.buildings.iter().flatten().filter(|b| b.owner == player && b.kind.is_settlement()).count() as u32
    }

    /// True if `v` holds `owner`'s last remaining town or castle (protected
    /// from destruction; a ram may raid it instead).
    pub fn is_last_settlement(&self, v: VertexId) -> bool {
        let Some(b) = self.building(v) else { return false };
        b.kind.is_settlement() && self.player_settlements(b.owner) <= 1
    }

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

    pub fn is_active(&self, player: PlayerId) -> bool {
        !matches!(self.phase, Phase::Finished { .. }) && self.current == player
    }

    fn touches_own_road(&self, player: PlayerId, v: VertexId) -> bool {
        self.board.vertex(v).edges.iter().any(|&e| self.road_owner(e) == Some(player))
    }

    pub fn road_connects(&self, player: PlayerId, e: EdgeId) -> bool {
        self.board
            .edge(e)
            .vertices
            .iter()
            .any(|&v| self.building(v).is_some_and(|b| b.owner == player) || self.touches_own_road(player, v))
    }

    pub fn can_build_road(&self, player: PlayerId, e: EdgeId) -> Result<(), RuleError> {
        self.require_turn(player)?;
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

    pub fn can_build_outpost(&self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.require_turn(player)?;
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

    pub fn can_upgrade(&self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.require_turn(player)?;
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

    pub fn settlement_nearby(&self, v: VertexId) -> bool {
        self.board.vertex_neighbors(v).any(|n| self.building(n).is_some_and(|b| b.kind.is_settlement()))
    }

    /// Tiles where `player` may construct specialist tile buildings: the 3
    /// tiles touching any of their castles, plus any tile they ring (with a
    /// castle) and its 6 neighbours.
    pub fn tile_building_zone(&self, player: PlayerId) -> Vec<TileId> {
        let mut tiles: Vec<TileId> = Vec::new();
        for v in &self.board.vertices {
            if self.building(v.id).is_some_and(|b| b.owner == player && b.kind == BuildingKind::City) {
                tiles.extend_from_slice(&v.tiles);
            }
        }
        for ringed in self.ringed_tiles(player) {
            if self.city_on(ringed) {
                tiles.push(ringed);
                tiles.extend_from_slice(&self.board.tile(ringed).neighbors);
            }
        }
        tiles.sort();
        tiles.dedup();
        tiles
    }

    pub fn can_build_tile_building(
        &self,
        player: PlayerId,
        kind: TileBuildingKind,
        tile: TileId,
    ) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !self.has_city(player) {
            return Err(RuleError::RequiresCastle);
        }
        if tile.index() >= self.board.tiles.len() {
            return Err(RuleError::InvalidTarget);
        }
        if self.board.tile(tile).barren || self.structure_at(tile).is_some() {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        if self.tile_building(tile).is_some() {
            return Err(RuleError::TileOccupied);
        }
        if self.robber_at(tile).is_some() || self.unit_at(tile).is_some_and(|u| u.owner != player) {
            return Err(RuleError::TileOccupied);
        }
        if !self.tile_building_zone(player).contains(&tile) {
            return Err(RuleError::InvalidTileBuildingSpot);
        }
        self.require_funds(player, &kind.cost())
    }

    pub fn tile_building_spots(&self, player: PlayerId, kind: TileBuildingKind) -> Vec<TileId> {
        self.tile_building_zone(player)
            .into_iter()
            .filter(|&t| self.can_build_tile_building(player, kind, t).is_ok())
            .collect()
    }

    pub fn has_tile_building_spot(&self, player: PlayerId, kind: TileBuildingKind) -> bool {
        self.tile_building_zone(player).into_iter().any(|t| self.can_build_tile_building(player, kind, t).is_ok())
    }

    pub fn can_buy_villager(&self, player: PlayerId) -> Result<(), RuleError> {
        self.require_turn(player)?;
        self.require_funds(player, &balance::VILLAGER_CARD_COST)
    }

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
        self.require_turn(player)?;
        if self.players[player.index()].cards.villagers == 0 {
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
        if self.require_turn(player).is_err() || self.players[player.index()].cards.villagers == 0 {
            return false;
        }
        self.board
            .vertices
            .iter()
            .filter(|v| self.building(v.id).is_some_and(|b| b.owner == player && b.kind.is_settlement()))
            .flat_map(|v| v.tiles.iter().copied())
            .any(|t| !self.occupied(t) && self.item_at(t).is_none())
    }

    /// Whether `player` has at least one legal target for global `spell`.
    pub fn has_spell_target(&self, player: PlayerId, spell: Spell) -> bool {
        if !spell.is_global() || self.require_turn(player).is_err() {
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
            Spell::Windfall => self.buildings.iter().flatten().any(|b| b.owner == player),
            Spell::Luck => self.board.tile_ids().any(|t| self.is_luck_tile(player, t)),
            Spell::Lure => !self.robbers.is_empty() && self.board.tile_ids().any(|t| !self.occupied(t)),
            _ => false,
        }
    }

    /// A non-barren, non-blocked tile touched by at least one of `player`'s
    /// buildings (legal target for Global `Luck`).
    pub fn is_luck_tile(&self, player: PlayerId, tile: TileId) -> bool {
        if tile.index() >= self.board.tiles.len() || self.board.tile(tile).barren {
            return false;
        }
        if self.tile_harvest_blocked(tile).is_some() {
            return false;
        }
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.owner == player))
    }

    fn ready_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.ap == 0 {
            return Err(RuleError::UnitExhausted);
        }
        Ok(unit)
    }

    fn free_unit(&self, player: PlayerId, id: UnitId) -> Result<&Unit, RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade.is_some() {
            return Err(RuleError::Blockading);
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

    pub fn can_lay_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if !unit.kind.can_blockade() {
            return Err(RuleError::InvalidTarget);
        }
        Ok(())
    }

    pub fn can_lift_blockade(&self, player: PlayerId, id: UnitId) -> Result<(), RuleError> {
        let unit = self.ready_unit(player, id)?;
        if unit.blockade != Some(Blockade::Holding) {
            return Err(RuleError::NotBlockading);
        }
        Ok(())
    }

    pub fn blockaded(&self, tile: TileId) -> bool {
        self.unit_at(tile).is_some_and(|u| u.blockade.is_some())
    }

    pub fn ring_owner(&self, tile: TileId) -> Option<PlayerId> {
        let t = self.board.tile(tile);
        let owner = self.road_owner(t.edges[0])?;
        (t.edges[1..].iter().all(|&e| self.road_owner(e) == Some(owner))
            && t.vertices.iter().all(|&v| self.building(v).is_some_and(|b| b.owner == owner)))
        .then_some(owner)
    }

    pub fn ringed_tiles(&self, player: PlayerId) -> Vec<TileId> {
        self.board.tile_ids().filter(|&t| self.ring_owner(t) == Some(player)).collect()
    }

    pub fn city_on(&self, tile: TileId) -> bool {
        self.board.tile(tile).vertices.iter().any(|&v| self.building(v).is_some_and(|b| b.kind == BuildingKind::City))
    }

    pub fn move_targets(&self, player: PlayerId, id: UnitId) -> Vec<TileId> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        self.board.tile(unit.tile).neighbors.iter().copied().filter(|&t| self.can_move(player, id, t).is_ok()).collect()
    }

    pub fn can_convert_unit(&self, player: PlayerId, id: UnitId) -> Result<TileBuildingKind, RuleError> {
        let unit = self.free_unit(player, id)?;
        if unit.kind != UnitKind::Villager {
            return Err(RuleError::CannotConvert);
        }
        let tb = self.tile_building(unit.tile).ok_or(RuleError::CannotConvert)?;
        if tb.owner != player {
            return Err(RuleError::CannotConvert);
        }
        if tb.kind == TileBuildingKind::Tower && tb.garrisoned {
            return Err(RuleError::CannotConvert);
        }
        self.require_funds(player, &tb.kind.convert_cost())?;
        Ok(tb.kind)
    }

    pub fn can_repair(&self, player: PlayerId, id: UnitId, target: RepairTarget) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if !unit.kind.can_repair() {
            return Err(RuleError::InvalidTarget);
        }
        match target {
            RepairTarget::Building(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                if b.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                if b.hp >= b.kind.max_hp() {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            RepairTarget::Road(e) => {
                let r = self.road(e).ok_or(RuleError::InvalidTarget)?;
                if r.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                if r.hp >= balance::ROAD_HP {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            RepairTarget::TileBuilding(t) => {
                let tb = self.tile_building(t).ok_or(RuleError::InvalidTarget)?;
                if tb.owner != player {
                    return Err(RuleError::InvalidTarget);
                }
                if t != unit.tile && !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                if tb.hp >= tb.kind.max_hp() {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
        }
    }

    pub fn repair_targets(&self, player: PlayerId, id: UnitId) -> Vec<RepairTarget> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        if !unit.kind.can_repair() {
            return Vec::new();
        }
        let tile = self.board.tile(unit.tile);
        let mut out = Vec::new();
        for &v in &tile.vertices {
            let t = RepairTarget::Building(v);
            if self.can_repair(player, id, t).is_ok() {
                out.push(t);
            }
        }
        for &e in &tile.edges {
            let t = RepairTarget::Road(e);
            if self.can_repair(player, id, t).is_ok() {
                out.push(t);
            }
        }
        for t in std::iter::once(unit.tile).chain(tile.neighbors.iter().copied()) {
            let rt = RepairTarget::TileBuilding(t);
            if self.can_repair(player, id, rt).is_ok() {
                out.push(rt);
            }
        }
        out
    }

    pub fn can_attack(&self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        match target {
            Target::Robber(r) => {
                if unit.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let robber = self.robber(r).ok_or(RuleError::NoSuchRobber)?;
                if !self.board.are_adjacent(unit.tile, robber.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            Target::Unit(u) => {
                if unit.kind.unit_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                let other = self.unit(u).ok_or(RuleError::NoSuchUnit)?;
                if other.owner == player {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.are_adjacent(unit.tile, other.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            Target::Building(v) => {
                let b = self.building(v).ok_or(RuleError::InvalidTarget)?;
                if b.owner == player || unit.kind.building_damage(b.kind) == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                if self.is_last_settlement(v) {
                    return Err(RuleError::LastSettlementProtected);
                }
                Ok(())
            }
            Target::Road(e) => {
                let r = self.road(e).ok_or(RuleError::InvalidTarget)?;
                if r.owner == player || unit.kind.road_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                if !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            Target::TileBuilding(t) => {
                let tb = self.tile_building(t).ok_or(RuleError::InvalidTarget)?;
                if tb.owner == player || unit.kind.tile_building_damage() == 0 {
                    return Err(RuleError::InvalidTarget);
                }
                if t != unit.tile && !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                if self.unit_at(t).is_some_and(|u| u.owner != player) {
                    return Err(RuleError::ClearUnitFirst);
                }
                Ok(())
            }
        }
    }

    pub fn can_raid_settlement(
        &self,
        player: PlayerId,
        id: UnitId,
        vertex: VertexId,
        steal: &Resources,
    ) -> Result<(), RuleError> {
        let unit = self.free_unit(player, id)?;
        if unit.kind != UnitKind::BatteringRam {
            return Err(RuleError::InvalidTarget);
        }
        let b = self.building(vertex).ok_or(RuleError::InvalidTarget)?;
        if b.owner == player || !self.is_last_settlement(vertex) {
            return Err(RuleError::InvalidTarget);
        }
        if !self.board.vertex(vertex).tiles.contains(&unit.tile) {
            return Err(RuleError::NotAdjacent);
        }
        let victim = &self.players[b.owner.index()].resources;
        let expected = victim.total().min(balance::RAM_RAID_STEAL);
        if steal.total() != expected || !victim.covers(steal) {
            return Err(RuleError::InvalidTarget);
        }
        Ok(())
    }

    /// Protected enemy settlements that this battering ram can raid right now.
    pub fn raid_targets(&self, player: PlayerId, id: UnitId) -> Vec<VertexId> {
        let Ok(unit) = self.free_unit(player, id) else { return Vec::new() };
        if unit.kind != UnitKind::BatteringRam {
            return Vec::new();
        }
        self.board
            .tile(unit.tile)
            .vertices
            .iter()
            .copied()
            .filter(|&v| self.building(v).is_some_and(|b| b.owner != player) && self.is_last_settlement(v))
            .collect()
    }

    pub fn attack_targets(&self, player: PlayerId, id: UnitId) -> Vec<Target> {
        let Some(unit) = self.unit(id) else {
            return Vec::new();
        };
        let tile = self.board.tile(unit.tile);
        let near = &tile.neighbors;
        let mut candidates: Vec<Target> = Vec::new();
        candidates.extend(self.robbers.iter().filter(|r| near.contains(&r.tile)).map(|r| Target::Robber(r.id)));
        candidates.extend(self.units.iter().filter(|u| near.contains(&u.tile)).map(|u| Target::Unit(u.id)));
        candidates.extend(tile.vertices.iter().copied().map(Target::Building));
        candidates.extend(tile.edges.iter().copied().map(Target::Road));
        candidates.extend(
            std::iter::once(unit.tile).chain(near.iter().copied()).map(Target::TileBuilding),
        );
        candidates.into_iter().filter(|&t| self.can_attack(player, id, t).is_ok()).collect()
    }

    pub fn can_upgrade_mage(
        &self,
        player: PlayerId,
        id: UnitId,
        branch: Option<MageBranch>,
    ) -> Result<(MageBranch, u8, u32), RuleError> {
        self.require_turn(player)?;
        let unit = self.unit(id).ok_or(RuleError::NoSuchUnit)?;
        if unit.owner != player {
            return Err(RuleError::NotYourUnit);
        }
        if unit.kind != UnitKind::Mage {
            return Err(RuleError::InvalidTarget);
        }
        match unit.mage_level {
            1 => {
                let b = branch.ok_or(RuleError::InvalidTarget)?;
                let cost = balance::MAGE_LV2_XP;
                if self.players[player.index()].xp < cost {
                    return Err(RuleError::NotEnoughXp);
                }
                Ok((b, 2, cost))
            }
            2 => {
                let b = unit.mage_branch.ok_or(RuleError::InvalidTarget)?;
                let cost = balance::MAGE_LV3_XP;
                if self.players[player.index()].xp < cost {
                    return Err(RuleError::NotEnoughXp);
                }
                Ok((b, 3, cost))
            }
            _ => Err(RuleError::MageMaxLevel),
        }
    }

    pub fn can_cast_mage_spell(
        &self,
        player: PlayerId,
        id: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        if !spell.is_mage() {
            return Err(RuleError::SpellNotKnown);
        }
        let unit = self.free_unit(player, id)?;
        if unit.kind != UnitKind::Mage {
            return Err(RuleError::InvalidTarget);
        }
        if !unit.knows_spell(spell) {
            return Err(RuleError::SpellNotKnown);
        }
        if unit.cast_this_turn {
            return Err(RuleError::AlreadyCastThisTurn);
        }
        if self.round < unit.spell_ready_round {
            return Err(RuleError::ManaEmpty);
        }
        let in_tile_range = |t: TileId| t == unit.tile || self.board.are_adjacent(unit.tile, t);
        match (spell, target) {
            (Spell::Frost | Spell::Bounty, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                if self.board.tile(t).barren || self.structure_at(t).is_some() {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::Ward, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                Ok(())
            }
            (Spell::Mend, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !in_tile_range(t) {
                    return Err(RuleError::NotAdjacent);
                }
                let unit_hurt = self.unit_at(t).is_some_and(|u| u.owner == player && u.hp < u.kind.max_hp());
                let tb_hurt = self.tile_building(t).is_some_and(|tb| tb.owner == player && tb.hp < tb.kind.max_hp());
                if unit_hurt || tb_hurt { Ok(()) } else { Err(RuleError::NotDamaged) }
            }
            (Spell::Mend, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if b.owner != player || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if b.hp >= b.kind.max_hp() {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Mend, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if r.owner != player || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if r.hp >= balance::ROAD_HP {
                    return Err(RuleError::NotDamaged);
                }
                Ok(())
            }
            (Spell::Bolt, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.unit_at(t).is_some_and(|u| u.owner != player) || self.robber_at(t).is_some();
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                let has_enemy = self.unit_at(t).is_some_and(|u| u.owner != player)
                    || self.robber_at(t).is_some()
                    || self.tile_building(t).is_some_and(|tb| tb.owner != player);
                if has_enemy { Ok(()) } else { Err(RuleError::SpellTarget) }
            }
            (Spell::Shatter, MageSpellTarget::Building(v)) => {
                let b = self.building(v).ok_or(RuleError::SpellTarget)?;
                if b.owner == player || !self.board.vertex(v).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                if self.is_last_settlement(v) {
                    return Err(RuleError::LastSettlementProtected);
                }
                Ok(())
            }
            (Spell::Shatter, MageSpellTarget::Road(e)) => {
                let r = self.road(e).ok_or(RuleError::SpellTarget)?;
                if r.owner == player || !self.board.edge(e).tiles.contains(&unit.tile) {
                    return Err(RuleError::SpellTarget);
                }
                Ok(())
            }
            (Spell::SummonWolf | Spell::SummonGiant, MageSpellTarget::Tile(t)) => {
                if t.index() >= self.board.tiles.len() || !self.board.are_adjacent(unit.tile, t) {
                    return Err(RuleError::NotAdjacent);
                }
                if self.occupied(t) {
                    return Err(RuleError::TileOccupied);
                }
                Ok(())
            }
            _ => Err(RuleError::SpellTarget),
        }
    }

    pub fn mage_spell_targets(&self, player: PlayerId, id: UnitId, spell: Spell) -> Vec<MageSpellTarget> {
        let Some(unit) = self.unit(id) else { return Vec::new() };
        let tile = self.board.tile(unit.tile);
        let mut out = Vec::new();
        for t in std::iter::once(unit.tile).chain(tile.neighbors.iter().copied()) {
            let mt = MageSpellTarget::Tile(t);
            if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                out.push(mt);
            }
        }
        if matches!(spell, Spell::Mend | Spell::Shatter) {
            for &v in &tile.vertices {
                let mt = MageSpellTarget::Building(v);
                if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                    out.push(mt);
                }
            }
            for &e in &tile.edges {
                let mt = MageSpellTarget::Road(e);
                if self.can_cast_mage_spell(player, id, spell, mt).is_ok() {
                    out.push(mt);
                }
            }
        }
        out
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

    pub fn can_cast(&self, player: PlayerId, spell: Spell, tiles: &[TileId]) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if !spell.is_global() {
            return Err(RuleError::SpellNotKnown);
        }
        let scroll = self.players[player.index()].scrolls.contains(&spell);
        if !scroll && self.round < self.players[player.index()].mana_ready_round {
            return Err(RuleError::ManaEmpty);
        }
        if tiles.len() != spell.targets() || tiles.iter().any(|t| t.index() >= self.board.tiles.len()) {
            return Err(RuleError::InvalidTarget);
        }
        match spell {
            Spell::Windfall => {
                if !self.buildings.iter().flatten().any(|b| b.owner == player) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Luck => {
                if !self.is_luck_tile(player, tiles[0]) {
                    return Err(RuleError::SpellTarget);
                }
            }
            Spell::Lure => {
                self.robber_at(tiles[0]).ok_or(RuleError::NoSuchRobber)?;
                if self.occupied(tiles[1]) {
                    return Err(RuleError::TileOccupied);
                }
            }
            _ => return Err(RuleError::SpellNotKnown),
        }
        if scroll { Ok(()) } else { self.require_funds(player, &self.spell_price(player, spell)) }
    }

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
        self.award_xp(player, balance::XP_PER_ACTION);
        match spell {
            Spell::Windfall => {
                let mut gained = Resources::ZERO;
                let mut per_tile: Vec<(TileId, u32)> = Vec::new();
                for (v, b) in self.buildings.iter().enumerate() {
                    let Some(b) = b else { continue };
                    if b.owner != player {
                        continue;
                    }
                    let adj: Vec<TileId> = self.board.vertices[v].tiles.clone();
                    for t in adj {
                        if self.board.tile(t).barren || self.tile_harvest_blocked(t).is_some() {
                            continue;
                        }
                        let amt = self.tile_yield(t, b.kind);
                        if let Some(entry) = per_tile.iter_mut().find(|(id, _)| *id == t) {
                            entry.1 += amt;
                        } else {
                            per_tile.push((t, amt));
                        }
                    }
                }
                for (tile, amount) in per_tile {
                    let resource = self.board.tile(tile).resource;
                    *gained.get_mut(resource) += amount;
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
                self.log(Event::WindfallPaid { player, gained });
            }
            Spell::Luck => {
                let tile = tiles[0];
                let resource = self.board.tile(tile).resource;
                let mut amount = 0u32;
                for &v in &self.board.tile(tile).vertices {
                    if let Some(b) = self.building(v)
                        && b.owner == player
                    {
                        amount += self.tile_yield(tile, b.kind) * 2;
                    }
                }
                if amount > 0 {
                    *self.players[player.index()].resources.get_mut(resource) += amount;
                    self.log(Event::Produced { player, tile, resource, amount });
                }
            }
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
            _ => {}
        }
        Ok(())
    }

    fn cast_mage_spell(
        &mut self,
        player: PlayerId,
        unit: UnitId,
        spell: Spell,
        target: MageSpellTarget,
    ) -> Result<(), RuleError> {
        self.can_cast_mage_spell(player, unit, spell, target)?;
        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
        u.ap -= 1;
        u.cast_this_turn = true;
        u.spell_ready_round = self.round + balance::MAGE_SPELL_COOLDOWN;
        self.log(Event::MageSpellCast { player, unit, spell, target });
        self.award_xp(player, balance::XP_PER_ACTION);

        if let Some(dur) = spell.duration_rounds()
            && let MageSpellTarget::Tile(t) = target
        {
            while let Some(i) = self.enchantments.iter().position(|e| e.touches(t)) {
                self.lift(i);
            }
            let last_round = self.round + dur - 1;
            self.enchantments.push(Enchantment { tile: t, spell, caster: player, last_round });
            if spell == Spell::Ward {
                self.ward_strike(t, player);
            }
            return Ok(());
        }

        match (spell, target) {
            (Spell::Mend, MageSpellTarget::Tile(t)) => {
                if let Some(target_id) =
                    self.unit_at(t).filter(|u| u.owner == player && u.hp < u.kind.max_hp()).map(|u| u.id)
                {
                    let u = self.units.iter_mut().find(|u| u.id == target_id).expect("exists");
                    u.hp = (u.hp + balance::MEND_HEAL).min(u.kind.max_hp());
                    let hp = u.hp;
                    self.log(Event::UnitHealed { player, unit: target_id, tile: t, hp });
                } else if let Some(tb) = self.tile_buildings[t.index()].as_mut()
                    && tb.owner == player
                    && tb.hp < tb.kind.max_hp()
                {
                    tb.hp = (tb.hp + balance::MEND_HEAL).min(tb.kind.max_hp());
                    let hp = tb.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::TileBuilding(t), hp });
                }
            }
            (Spell::Mend, MageSpellTarget::Building(v)) => {
                if let Some(b) = self.buildings[v.index()].as_mut() {
                    b.hp = (b.hp + balance::MEND_HEAL).min(b.kind.max_hp());
                    let hp = b.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Building(v), hp });
                }
            }
            (Spell::Mend, MageSpellTarget::Road(e)) => {
                if let Some(r) = self.roads[e.index()].as_mut() {
                    r.hp = (r.hp + balance::MEND_HEAL).min(balance::ROAD_HP);
                    let hp = r.hp;
                    self.log(Event::Repaired { player, target: RepairTarget::Road(e), hp });
                }
            }
            (Spell::Bolt, MageSpellTarget::Tile(t)) => {
                self.damage_tile_occupant(player, t, balance::BOLT_DAMAGE);
            }
            (Spell::Shatter, MageSpellTarget::Tile(t)) => {
                if self.unit_at(t).is_some_and(|u| u.owner != player) || self.robber_at(t).is_some() {
                    self.damage_tile_occupant(player, t, balance::SHATTER_DAMAGE);
                } else if self.tile_building(t).is_some_and(|tb| tb.owner != player) {
                    self.damage_tile_building(player, t, balance::SHATTER_DAMAGE);
                }
            }
            (Spell::Shatter, MageSpellTarget::Building(v)) => {
                self.damage_building(player, v, balance::SHATTER_DAMAGE);
            }
            (Spell::Shatter, MageSpellTarget::Road(e)) => {
                self.damage_road(player, e, balance::SHATTER_DAMAGE);
            }
            (Spell::SummonWolf | Spell::SummonGiant, MageSpellTarget::Tile(t)) => {
                let kind = if spell == Spell::SummonWolf { UnitKind::Wolf } else { UnitKind::Giant };
                // Dismiss any existing summon belonging to this mage (max 1 per mage).
                if let Some(old_idx) = self.units.iter().position(|u| u.summoner == Some(unit)) {
                    let old = self.units.remove(old_idx);
                    self.log(Event::SummonDismissed { player, unit: old.id, tile: old.tile });
                }
                let id = UnitId(self.next_id());
                let mut summoned = Unit::new(id, player, kind, t, self.round);
                summoned.summoner = Some(unit);
                self.units.push(summoned);
                self.log(Event::Summoned { player, mage: unit, unit: id, kind, tile: t });
                if self.ward_hits_unit(player, id, t) {
                    self.arrived(player, id, t);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn lift(&mut self, index: usize) {
        let e = self.enchantments.remove(index);
        self.log(Event::SpellFaded { tile: e.tile, spell: e.spell });
    }

    pub fn bank_rate(&self, give: Resource) -> u32 {
        match self.market {
            Some(m) if m.hot == give => balance::MARKET_HOT_RATE,
            Some(m) if m.warm == give => balance::MARKET_WARM_RATE,
            _ => balance::BANK_TRADE_RATE,
        }
    }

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

    pub fn can_trade_with_bank(&self, player: PlayerId, give: Resource, get: Resource) -> Result<(), RuleError> {
        self.require_turn(player)?;
        if give == get {
            return Err(RuleError::InvalidTrade);
        }
        let mut cost = Resources::ZERO;
        *cost.get_mut(give) = self.bank_rate(give);
        self.require_funds(player, &cost)
    }

    // ----- Actions -----

    pub fn apply(&mut self, player: PlayerId, action: Action, rng: &mut Rng) -> Result<(), RuleError> {
        if player.index() >= self.players.len() {
            return Err(RuleError::NoSuchPlayer);
        }
        match action {
            Action::SetupBuilding(v) => self.setup_building(player, v),
            Action::SetupRoad(e) => self.setup_road(player, e, rng),
            Action::BuildRoad(e) => {
                self.can_build_road(player, e)?;
                self.pay(player, &balance::ROAD_COST);
                self.roads[e.index()] = Some(Road { owner: player, hp: balance::ROAD_HP });
                self.log(Event::BuiltRoad { player, edge: e });
                self.check_victory(player);
                Ok(())
            }
            Action::BuildOutpost(v) => self.build_outpost(player, v),
            Action::UpgradeTown(v) => self.upgrade(player, v, BuildingKind::Town),
            Action::UpgradeCity(v) => self.upgrade(player, v, BuildingKind::City),
            Action::BuildTileBuilding { kind, tile } => {
                self.can_build_tile_building(player, kind, tile)?;
                self.pay(player, &kind.cost());
                self.tile_buildings[tile.index()] =
                    Some(TileBuilding { owner: player, kind, hp: kind.max_hp(), garrisoned: false });
                self.log(Event::TileBuildingBuilt { player, tile, kind });
                Ok(())
            }
            Action::BuyVillager => {
                self.can_buy_villager(player)?;
                self.pay(player, &balance::VILLAGER_CARD_COST);
                self.players[player.index()].cards.villagers += 1;
                self.log(Event::CardBought { player });
                Ok(())
            }
            Action::Deploy { tile } => {
                self.can_deploy(player, tile)?;
                self.players[player.index()].cards.villagers -= 1;
                let id = UnitId(self.next_id());
                self.units.push(Unit::new(id, player, UnitKind::Villager, tile, self.round));
                self.log(Event::Deployed { player, unit: id, tile, kind: UnitKind::Villager });
                if self.ward_hits_unit(player, id, tile) {
                    self.arrived(player, id, tile);
                }
                Ok(())
            }
            Action::MoveUnit { unit, to } => {
                self.can_move(player, unit, to)?;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                let from = u.tile;
                u.tile = to;
                u.ap -= 1;
                self.log(Event::UnitMoved { player, unit, from, to });
                if !self.ward_hits_unit(player, unit, to) {
                    return Ok(());
                }
                self.pick_up(player, unit, to, rng);
                if self.unit(unit).is_some() {
                    self.try_bank_relics(unit);
                    self.arrived(player, unit, to);
                }
                Ok(())
            }
            Action::Attack { unit, target } => self.attack(player, unit, target),
            Action::RaidSettlement { unit, vertex, steal } => {
                self.can_raid_settlement(player, unit, vertex, &steal)?;
                let defender = self.building(vertex).expect("checked").owner;
                self.players[defender.index()].resources.remove(&steal);
                self.players[player.index()].resources.add(&steal);
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.ap = 0;
                self.log(Event::SettlementRaided { attacker: player, defender, unit, vertex, stolen: steal });
                Ok(())
            }
            Action::Repair { unit, target } => {
                self.can_repair(player, unit, target)?;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.ap = 0;
                let hp = match target {
                    RepairTarget::Building(v) => {
                        let b = self.buildings[v.index()].as_mut().expect("checked");
                        b.hp = (b.hp + balance::REPAIR_AMOUNT).min(b.kind.max_hp());
                        b.hp
                    }
                    RepairTarget::Road(e) => {
                        let r = self.roads[e.index()].as_mut().expect("checked");
                        r.hp = (r.hp + balance::REPAIR_AMOUNT).min(balance::ROAD_HP);
                        r.hp
                    }
                    RepairTarget::TileBuilding(t) => {
                        let tb = self.tile_buildings[t.index()].as_mut().expect("checked");
                        tb.hp = (tb.hp + balance::REPAIR_AMOUNT).min(tb.kind.max_hp());
                        tb.hp
                    }
                };
                self.log(Event::Repaired { player, target, hp });
                Ok(())
            }
            Action::ConvertUnit { unit } => {
                let tb_kind = self.can_convert_unit(player, unit)?;
                let cost = tb_kind.convert_cost();
                if !cost.is_empty() {
                    self.pay(player, &cost);
                }
                let tile = self.unit(unit).expect("checked").tile;
                match tb_kind.converts_to() {
                    Some(to) => {
                        let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                        u.kind = to;
                        u.hp = to.max_hp();
                        u.ap = 0;
                        if to == UnitKind::Mage {
                            u.mage_level = 1;
                            u.mage_branch = None;
                            u.spell_ready_round = self.round;
                            u.cast_this_turn = false;
                        }
                        self.log(Event::UnitConverted { player, unit, tile, to });
                    }
                    None => {
                        // Tower: villager bunkers permanently.
                        if let Some(idx) = self.units.iter().position(|u| u.id == unit) {
                            let removed = self.units.remove(idx);
                            if removed.relics > 0 {
                                self.players[player.index()].banked_relics += removed.relics;
                            }
                        }
                        if let Some(tb) = self.tile_buildings[tile.index()].as_mut() {
                            tb.garrisoned = true;
                        }
                        self.log(Event::TowerGarrisoned { player, tile });
                        self.check_victory(player);
                    }
                }
                Ok(())
            }
            Action::UpgradeMage { unit, branch } => {
                let (chosen_branch, level, cost) = self.can_upgrade_mage(player, unit, branch)?;
                self.players[player.index()].xp -= cost;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.mage_branch = Some(chosen_branch);
                u.mage_level = level;
                self.log(Event::MageUpgraded { player, unit, branch: chosen_branch, level });
                Ok(())
            }
            Action::CastSpell { spell, tiles } => self.cast(player, spell, &tiles),
            Action::CastMageSpell { unit, spell, target } => self.cast_mage_spell(player, unit, spell, target),
            Action::ProposeTrade { to, give, want } => {
                self.require_turn(player)?;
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
                u.ap = 0;
                let tile = u.tile;
                self.log(Event::BlockadeLaid { player, unit, tile });
                Ok(())
            }
            Action::LiftBlockade { unit } => {
                self.can_lift_blockade(player, unit)?;
                let free_after = self.round + balance::BLOCKADE_LIFT_ROUNDS;
                let u = self.units.iter_mut().find(|u| u.id == unit).expect("checked");
                u.blockade = Some(Blockade::Lifting { free_after });
                u.ap = 0;
                let tile = u.tile;
                self.log(Event::BlockadeLifting { player, unit, tile, free_after });
                Ok(())
            }
            Action::EndTurn => {
                self.require_turn(player)?;
                self.end_turn(rng);
                Ok(())
            }
            Action::Forfeit => self.forfeit(player, rng),
        }
    }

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
        self.buildings[v.index()] = Some(Building { owner: player, kind, hp: kind.max_hp() });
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
        self.roads[e.index()] = Some(Road { owner: player, hp: balance::ROAD_HP });
        self.log(Event::BuiltRoad { player, edge: e });
        self.advance_setup(step + 1, rng);
        Ok(())
    }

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
            self.top_up_items(0, rng);
            self.phase = Phase::Playing;
            self.round = 1;
            self.open_market(rng);
            let first = self.active_players().into_iter().next().unwrap_or(PlayerId(0));
            self.begin_turn(first, rng);
        }
    }

    /// Why `tile` cannot produce right now, if blocked.
    fn tile_harvest_blocked(&self, tile: TileId) -> Option<HarvestBlock> {
        if self.robber_at(tile).is_some() {
            Some(HarvestBlock::Robber)
        } else if let Some(u) = self.unit_at(tile).filter(|u| u.blockade.is_some()) {
            Some(HarvestBlock::Blockade(u.owner))
        } else if let Some(e) = self.enchantment_at(tile).filter(|e| e.spell.stops()) {
            Some(HarvestBlock::Spell(e.spell))
        } else {
            None
        }
    }

    /// Resources harvested from `tile` by a building of `kind` (accounting for
    /// Rich tile — Towns & Castles only — and Bounty multipliers).
    pub fn tile_yield(&self, tile: TileId, kind: BuildingKind) -> u32 {
        let rich = if kind != BuildingKind::Outpost && self.board.tile(tile).rich {
            balance::RICH_TILE_MULTIPLIER
        } else {
            1
        };
        let bounty = if self.enchantment_at(tile).is_some_and(|e| e.spell.doubles()) { 2 } else { 1 };
        kind.yield_per_tile() * rich * bounty
    }

    fn build_outpost(&mut self, player: PlayerId, v: VertexId) -> Result<(), RuleError> {
        self.can_build_outpost(player, v)?;
        self.pay(player, &balance::OUTPOST_COST);
        self.buildings[v.index()] = Some(Building { owner: player, kind: BuildingKind::Outpost, hp: balance::OUTPOST_HP });
        self.log(Event::Built { player, vertex: v, kind: BuildingKind::Outpost });
        self.check_victory(player);
        Ok(())
    }

    fn upgrade(&mut self, player: PlayerId, v: VertexId, to: BuildingKind) -> Result<(), RuleError> {
        self.can_upgrade(player, v, to)?;
        let (_, cost) = self.building(v).and_then(|b| b.kind.upgrade()).expect("checked");
        self.pay(player, &cost);
        self.buildings[v.index()] = Some(Building { owner: player, kind: to, hp: to.max_hp() });
        self.log(Event::Upgraded { player, vertex: v, to });
        self.check_victory(player);
        Ok(())
    }

    fn attack(&mut self, player: PlayerId, id: UnitId, target: Target) -> Result<(), RuleError> {
        self.can_attack(player, id, target)?;
        let attacker = self.unit(id).expect("checked").clone();
        // Attack costs 1 AP (Wolf can move + attack; 1-AP units finish their turn).
        if let Some(u) = self.units.iter_mut().find(|u| u.id == id) {
            u.ap = u.ap.saturating_sub(1);
        }
        match target {
            Target::Robber(r) => {
                let tile = self.robber(r).expect("checked").tile;
                let dmg = attacker.kind.unit_damage();
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker.tile, to: tile, damage: dmg });
                self.damage_robber(player, r, dmg);
            }
            Target::Unit(u) => {
                let defender = self.unit(u).expect("checked").clone();
                let dmg = attacker.kind.unit_damage();
                self.log(Event::UnitAttacked {
                    attacker: player,
                    unit: id,
                    from: attacker.tile,
                    to: defender.tile,
                    damage: dmg,
                });
                self.damage_unit(Some(player), u, dmg);
            }
            Target::Building(v) => {
                let b = self.building(v).expect("checked");
                let dmg = attacker.kind.building_damage(b.kind);
                self.damage_building(player, v, dmg);
            }
            Target::Road(e) => {
                let dmg = attacker.kind.road_damage();
                self.damage_road(player, e, dmg);
            }
            Target::TileBuilding(t) => {
                let dmg = attacker.kind.tile_building_damage();
                self.log(Event::UnitAttacked { attacker: player, unit: id, from: attacker.tile, to: t, damage: dmg });
                self.damage_tile_building(player, t, dmg);
            }
        }
        Ok(())
    }

    /// Deals `damage` to an enemy unit or bandit on `tile`.
    fn damage_tile_occupant(&mut self, attacker: PlayerId, tile: TileId, damage: u32) {
        if let Some(uid) = self.unit_at(tile).filter(|u| u.owner != attacker).map(|u| u.id) {
            self.damage_unit(Some(attacker), uid, damage);
        } else if let Some(rid) = self.robber_at(tile).map(|r| r.id) {
            self.damage_robber(attacker, rid, damage);
        }
    }

    /// Deals `damage` to `unit_id`. Returns true if the unit survived.
    fn damage_unit(&mut self, attacker: Option<PlayerId>, unit_id: UnitId, damage: u32) -> bool {
        let Some(i) = self.units.iter().position(|u| u.id == unit_id) else { return false };
        let owner = self.units[i].owner;
        let tile = self.units[i].tile;
        let hp_left = self.units[i].hp.saturating_sub(damage);
        self.units[i].hp = hp_left;
        self.log(Event::UnitDamaged { player: owner, unit: unit_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.fall(unit_id);
            if let Some(by) = attacker
                && by != owner
            {
                self.award_xp(by, balance::XP_PER_ACTION);
            }
            false
        } else {
            true
        }
    }

    fn damage_robber(&mut self, attacker: PlayerId, robber_id: RobberId, damage: u32) {
        let Some(i) = self.robbers.iter().position(|r| r.id == robber_id) else { return };
        let tile = self.robbers[i].tile;
        let hp_left = self.robbers[i].hp.saturating_sub(damage);
        self.robbers[i].hp = hp_left;
        self.log(Event::RobberDamaged { robber: robber_id, tile, damage, hp_left });
        if hp_left == 0 {
            self.robbers.remove(i);
            self.robbers_quiet_until = self.round + balance::ROBBER_RESPAWN_ROUNDS;
            self.log(Event::RobberKilled { by: attacker, robber: robber_id, tile });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        }
    }

    fn damage_building(&mut self, attacker: PlayerId, v: VertexId, damage: u32) {
        let Some(mut b) = self.building(v) else { return };
        b.hp = b.hp.saturating_sub(damage);
        self.log(Event::BuildingDamaged { owner: b.owner, vertex: v, kind: b.kind, damage, hp_left: b.hp });
        if b.hp == 0 {
            self.buildings[v.index()] = None;
            let conquest_vp = if b.kind == BuildingKind::City { balance::CONQUEST_POINTS } else { 0 };
            if conquest_vp > 0 {
                self.players[attacker.index()].conquest_vp += conquest_vp;
            }
            self.log(Event::BuildingDestroyed { attacker, owner: b.owner, vertex: v, kind: b.kind, conquest_vp });
            self.award_xp(attacker, balance::XP_PER_ACTION);
            self.collapse_orphaned_roads(b.owner);
            self.check_victory(attacker);
        } else {
            self.buildings[v.index()] = Some(b);
        }
    }

    fn damage_road(&mut self, attacker: PlayerId, e: EdgeId, damage: u32) {
        let Some(mut r) = self.road(e) else { return };
        r.hp = r.hp.saturating_sub(damage);
        self.log(Event::RoadDamaged { owner: r.owner, edge: e, damage, hp_left: r.hp });
        if r.hp == 0 {
            self.roads[e.index()] = None;
            self.log(Event::RoadDestroyed { attacker, owner: r.owner, edge: e });
            self.award_xp(attacker, balance::XP_PER_ACTION);
            self.collapse_orphaned_roads(r.owner);
        } else {
            self.roads[e.index()] = Some(r);
        }
    }

    fn damage_tile_building(&mut self, attacker: PlayerId, tile: TileId, damage: u32) {
        let Some(mut tb) = self.tile_building(tile) else { return };
        tb.hp = tb.hp.saturating_sub(damage);
        self.log(Event::TileBuildingDamaged { owner: tb.owner, tile, kind: tb.kind, damage, hp_left: tb.hp });
        if tb.hp == 0 {
            self.tile_buildings[tile.index()] = None;
            self.log(Event::TileBuildingDestroyed { attacker, owner: tb.owner, tile, kind: tb.kind });
            self.award_xp(attacker, balance::XP_PER_ACTION);
        } else {
            self.tile_buildings[tile.index()] = Some(tb);
        }
    }

    /// Supply-line rule: any road belonging to `owner` that is no longer
    /// connected through `owner`'s roads to at least one of `owner`'s corner
    /// buildings collapses immediately.
    fn collapse_orphaned_roads(&mut self, owner: PlayerId) {
        let mut visited_v = vec![false; self.board.vertices.len()];
        let mut reachable_e = vec![false; self.board.edges.len()];
        let mut queue = VecDeque::new();
        for (i, b) in self.buildings.iter().enumerate() {
            if b.is_some_and(|b| b.owner == owner) {
                visited_v[i] = true;
                queue.push_back(VertexId(i as u16));
            }
        }
        while let Some(v) = queue.pop_front() {
            for &e in &self.board.vertex(v).edges {
                if self.road_owner(e) == Some(owner) {
                    reachable_e[e.index()] = true;
                    for &next_v in &self.board.edge(e).vertices {
                        if !visited_v[next_v.index()] {
                            visited_v[next_v.index()] = true;
                            queue.push_back(next_v);
                        }
                    }
                }
            }
        }
        let orphaned: Vec<EdgeId> = (0..self.roads.len())
            .filter(|&i| self.roads[i].is_some_and(|r| r.owner == owner) && !reachable_e[i])
            .map(|i| EdgeId(i as u16))
            .collect();
        for edge in orphaned {
            self.roads[edge.index()] = None;
            self.log(Event::RoadCollapsed { owner, edge });
        }
    }

    fn fall(&mut self, id: UnitId) {
        let Some(i) = self.units.iter().position(|u| u.id == id) else { return };
        let unit = self.units.remove(i);
        self.log(Event::UnitDied { player: unit.owner, unit: unit.id, tile: unit.tile, kind: unit.kind });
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

    fn award_xp(&mut self, player: PlayerId, amount: u32) {
        if amount == 0 {
            return;
        }
        self.players[player.index()].xp += amount;
        let total = self.players[player.index()].xp;
        self.log(Event::XpGained { player, amount, total });
    }

    /// A non-summoned unit walked onto `tile`: takes any item there.
    fn pick_up(&mut self, player: PlayerId, unit: UnitId, tile: TileId, rng: &mut Rng) {
        let Some(can_collect) = self.unit(unit).map(|u| u.kind.can_collect_items()) else { return };
        if !can_collect {
            return;
        }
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
            ItemKind::ManaCrystal => {
                self.players[p].mana_ready_round = self.round;
                let round = self.round;
                for u in self.units.iter_mut().filter(|u| u.owner == player && u.kind == UnitKind::Mage) {
                    u.spell_ready_round = round;
                }
            }
            ItemKind::Scroll => {
                let spell = rng.pick(&Spell::GLOBAL).expect("global spells");
                self.players[p].scrolls.push(spell);
                scroll = Some(spell);
            }
            ItemKind::Recruit => self.players[p].cards.villagers += 1,
            ItemKind::Relic => self.units.iter_mut().find(|u| u.id == unit).expect("walked here").relics += item.count,
            ItemKind::Trap => {}
        }
        self.players[p].resources.add(&gained);
        self.log(Event::ItemFound { player, tile, kind, count: item.count, gained, scroll });
        self.award_xp(player, balance::XP_PER_ACTION);
        match kind {
            ItemKind::Trap => {
                self.damage_unit(None, unit, balance::TRAP_DAMAGE);
            }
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
                    self.robbers.push(Robber { id: robber, tile: at, hp: balance::ROBBER_HP, frozen_through_round: 0 });
                    self.log(Event::RobberSpawned { robber, tile: at });
                    self.robber_landed(at);
                }
            }
            _ => {}
        }
    }

    /// If `unit_id` carries relics and stands on a tile touching one of its
    /// owner's buildings (outpost, town or castle), bank them immediately.
    fn try_bank_relics(&mut self, unit_id: UnitId) {
        let Some(u) = self.unit(unit_id) else { return };
        if u.relics == 0 {
            return;
        }
        let (owner, tile, count) = (u.owner, u.tile, u.relics);
        let home = self
            .board
            .tile(tile)
            .vertices
            .iter()
            .copied()
            .find(|&v| self.building(v).is_some_and(|b| b.owner == owner));
        let Some(vertex) = home else { return };
        if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
            u.relics = 0;
        }
        self.players[owner.index()].banked_relics += count;
        self.log(Event::RelicBanked { player: owner, unit: unit_id, tile, vertex, count });
        self.check_victory(owner);
    }

    fn robber_landed(&mut self, tile: TileId) {
        let ward = self.wards_over(tile).next().map(|e| e.caster);
        if let Some(caster) = ward {
            if let Some(rid) = self.robber_at(tile).map(|r| r.id) {
                self.log(Event::WardStruck { caster, tile, victim: None, damage: balance::WARD_DAMAGE });
                self.damage_robber(caster, rid, balance::WARD_DAMAGE);
            }
            if self.robber_at(tile).is_none() {
                return;
            }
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

    fn ward_strike(&mut self, tile: TileId, caster: PlayerId) {
        let zone: Vec<TileId> = std::iter::once(tile).chain(self.board.tile(tile).neighbors.iter().copied()).collect();
        for t in zone {
            if let Some(rid) = self.robber_at(t).map(|r| r.id) {
                self.log(Event::WardStruck { caster, tile: t, victim: None, damage: balance::WARD_DAMAGE });
                self.damage_robber(caster, rid, balance::WARD_DAMAGE);
            }
            if let Some((unit, owner)) = self.unit_at(t).filter(|u| u.owner != caster).map(|u| (u.id, u.owner)) {
                self.log(Event::WardStruck { caster, tile: t, victim: Some(owner), damage: balance::WARD_DAMAGE });
                self.damage_unit(Some(caster), unit, balance::WARD_DAMAGE);
            }
        }
    }

    /// Another player's ward over `tile` strikes `unit`. Returns `true` if the
    /// unit survived and stays on `tile`.
    fn ward_hits_unit(&mut self, player: PlayerId, unit: UnitId, tile: TileId) -> bool {
        let ward = self.wards_over(tile).find(|e| e.caster != player).map(|e| e.caster);
        let Some(caster) = ward else { return true };
        self.log(Event::WardStruck { caster, tile, victim: Some(player), damage: balance::WARD_DAMAGE });
        self.damage_unit(Some(caster), unit, balance::WARD_DAMAGE)
    }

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

    fn open_market(&mut self, rng: &mut Rng) {
        let hot = rng.pick(&Resource::ALL).expect("four resources");
        let rest: Vec<Resource> = Resource::ALL.into_iter().filter(|&r| r != hot).collect();
        let warm = rng.pick(&rest).expect("three left");
        self.market = Some(Market { hot, warm });
        self.log(Event::MarketOpened { round: self.round, hot, warm });
    }

    /// Starts `player`'s turn: refreshes unit AP, fires garrisoned defense
    /// towers, and (from round 2 onward) collects resources from 1 random
    /// surrounding tile per building plus rings and held mines/lumber mills.
    fn begin_turn(&mut self, player: PlayerId, rng: &mut Rng) {
        self.current = player;
        self.trade = None;
        for unit in self.units.iter_mut().filter(|u| u.owner == player) {
            unit.ap = unit.kind.max_ap();
            unit.cast_this_turn = false;
        }
        self.log(Event::TurnStarted { player, round: self.round });

        // Skip harvest collection on round 1 (players spend starting stock first).
        if self.round >= 2 {
            // Each of `player`'s corner buildings picks 1 random adjacent non-barren tile.
            let mut produced: Vec<(TileId, u32)> = Vec::new();
            let mut blocked_tiles: Vec<(TileId, HarvestBlock)> = Vec::new();
            let my_buildings: Vec<(VertexId, BuildingKind)> = self
                .buildings
                .iter()
                .enumerate()
                .filter_map(|(i, b)| b.filter(|b| b.owner == player).map(|b| (VertexId(i as u16), b.kind)))
                .collect();
            for (v, kind) in my_buildings {
                let adj: Vec<TileId> =
                    self.board.vertex(v).tiles.iter().copied().filter(|&t| !self.board.tile(t).barren).collect();
                let Some(tile) = rng.pick(&adj) else { continue };
                if let Some(block) = self.tile_harvest_blocked(tile) {
                    if !blocked_tiles.iter().any(|(t, _)| *t == tile) {
                        blocked_tiles.push((tile, block));
                    }
                    continue;
                }
                let amount = self.tile_yield(tile, kind);
                if let Some(entry) = produced.iter_mut().find(|(t, _)| *t == tile) {
                    entry.1 += amount;
                } else {
                    produced.push((tile, amount));
                }
            }
            for (tile, block) in blocked_tiles {
                match block {
                    HarvestBlock::Robber => self.log(Event::ProductionBlocked { tile }),
                    HarvestBlock::Blockade(owner) => self.log(Event::ProductionBlockaded { player: owner, tile }),
                    HarvestBlock::Spell(spell) => self.log(Event::ProductionStopped { tile, spell }),
                }
            }
            for (tile, amount) in produced {
                let resource = self.board.tile(tile).resource;
                *self.players[player.index()].resources.get_mut(resource) += amount;
                self.log(Event::Produced { player, tile, resource, amount });
            }

            // Ring income.
            for tile in self.ringed_tiles(player) {
                if self.board.tile(tile).barren
                    || !self.city_on(tile)
                    || self.tile_harvest_blocked(tile).is_some()
                {
                    continue;
                }
                let resource = self.board.tile(tile).resource;
                let amount = balance::RING_INCOME;
                *self.players[player.index()].resources.get_mut(resource) += amount;
                self.log(Event::RingPaid { player, tile, resource, amount });
            }

            // Held mines and lumber mills.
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

        // Garrisoned defense towers auto-fire at every adjacent enemy unit & bandit.
        let towers: Vec<TileId> = self
            .tile_buildings
            .iter()
            .enumerate()
            .filter_map(|(i, tb)| {
                tb.filter(|tb| tb.owner == player && tb.kind == TileBuildingKind::Tower && tb.garrisoned)
                    .map(|_| TileId(i as u16))
            })
            .collect();
        for from in towers {
            let neighbors = self.board.tile(from).neighbors.clone();
            for to in neighbors {
                let has_enemy = self.unit_at(to).is_some_and(|u| u.owner != player) || self.robber_at(to).is_some();
                if has_enemy {
                    self.log(Event::TowerFired { player, from, to, damage: balance::TOWER_DAMAGE });
                    self.damage_tile_occupant(player, to, balance::TOWER_DAMAGE);
                }
            }
        }
    }

    pub fn end_round(&mut self, rng: &mut Rng) {
        let round = self.round;
        let drawn = self.structure_draws();
        let ids: Vec<RobberId> = self.robbers.iter().map(|r| r.id).collect();
        for robber in ids {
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
        let count = self.robbers.len() as u32;
        let (num, den) = balance::ROBBER_SPAWN_CHANCE;
        let spawn = round >= self.robbers_quiet_until
            && (count < balance::MIN_ROBBERS || (count < self.robber_capacity() && rng.chance(num, den)));
        if spawn {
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
                self.robbers.push(Robber { id, tile, hp: balance::ROBBER_HP, frozen_through_round: 0 });
                self.log(Event::RobberSpawned { robber: id, tile });
                self.robber_landed(tile);
            }
        }
        while let Some(i) = self.enchantments.iter().position(|e| e.last_round <= round) {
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
        self.top_up_items(1, rng);
        self.log(Event::RoundEnded { round });
    }

    fn hidden_items(&self) -> u32 {
        self.items.iter().filter(|i| !i.revealed).count() as u32
    }

    fn top_up_items(&mut self, at_least: u32, rng: &mut Rng) {
        let target = balance::ITEMS_PER_PLAYER * self.players.len() as u32;
        let spawn = target.saturating_sub(self.hidden_items()).max(at_least);
        let weights = self.item_weights();
        for _ in 0..spawn {
            let last_deploy_spots: Vec<TileId> = self
                .players
                .iter()
                .filter(|p| p.cards.villagers > 0)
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

    fn item_weights(&self) -> Vec<usize> {
        if self.units.is_empty() {
            return vec![1; self.board.tiles.len()];
        }
        let units: Vec<TileId> = self.units.iter().map(|u| u.tile).collect();
        let cap = balance::ITEM_ROUNDS as usize;
        self.tile_distances(&units).into_iter().map(|d| d.min(cap)).collect()
    }

    fn tile_distances(&self, sources: &[TileId]) -> Vec<usize> {
        let mut dist = vec![usize::MAX; self.board.tiles.len()];
        let mut queue = VecDeque::new();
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
            self.events.drain(..self.events.len() - balance::EVENT_HISTORY);
        }
    }
}

#[derive(Copy, Clone)]
enum HarvestBlock {
    Robber,
    Blockade(PlayerId),
    Spell(Spell),
}

const STRUCTURE_LAYOUTS: usize = 8;

const fn classic_bank_rate() -> u32 {
    balance::BANK_TRADE_RATE
}

fn draw_item(rng: &mut Rng) -> ItemKind {
    let total: u32 = balance::ITEM_WEIGHTS.iter().map(|&(_, w)| w).sum();
    let mut roll = rng.below(total as usize) as u32;
    for &(kind, weight) in &balance::ITEM_WEIGHTS {
        if roll < weight {
            return kind;
        }
        roll -= weight;
    }
    unreachable!()
}

fn pick_weighted(items: &[(TileId, usize)], rng: &mut Rng) -> Option<TileId> {
    let total: usize = items.iter().map(|&(_, w)| w).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for &(tile, weight) in items {
        if roll < weight {
            return Some(tile);
        }
        roll -= weight;
    }
    unreachable!()
}
