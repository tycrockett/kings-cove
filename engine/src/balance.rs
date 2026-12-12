//! Every balancing constant of the game, in one place.

use serde::{Deserialize, Serialize};

use crate::{
    game::ItemKind,
    rng::Rng,
    types::{Resource, Resources},
};

/// The victory points a match may be played to, chosen in the lobby.
pub const VICTORY_POINT_GOALS: [u32; 7] = [5, 10, 15, 20, 30, 40, 50];
pub const DEFAULT_VICTORY_POINTS: u32 = 20;
/// Victory points of a town.
pub const TOWN_POINTS: u32 = 1;
/// Victory points of a city (castle).
pub const CITY_POINTS: u32 = 2;
/// Victory points while holding a ringed tile.
pub const RING_POINTS: u32 = 1;
/// Permanent victory points earned for razing an enemy castle.
pub const CONQUEST_POINTS: u32 = 1;

pub const MIN_PLAYERS: usize = 2;
pub const MAX_PLAYERS: usize = 4;

/// The island a match is played on, chosen in the lobby. Saved before the
/// sizes were renamed, "small", "medium" and "large" meant 19, 37 and 61
/// tiles: they still read as those.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MapSize {
    /// The classic 19 tiles.
    #[serde(rename = "xs", alias = "small")]
    ExtraSmall,
    /// 37 tiles.
    #[serde(rename = "s", alias = "medium")]
    Small,
    /// 61 tiles.
    #[default]
    #[serde(rename = "m", alias = "large")]
    Medium,
    /// 91 tiles.
    #[serde(rename = "l")]
    Large,
    /// 127 tiles.
    #[serde(rename = "xl")]
    ExtraLarge,
}

impl MapSize {
    pub const ALL: [MapSize; 5] =
        [MapSize::ExtraSmall, MapSize::Small, MapSize::Medium, MapSize::Large, MapSize::ExtraLarge];

    /// Rings of tiles around the centre tile.
    pub const fn radius(self) -> i32 {
        match self {
            MapSize::ExtraSmall => 2,
            MapSize::Small => 3,
            MapSize::Medium => 4,
            MapSize::Large => 5,
            MapSize::ExtraLarge => 6,
        }
    }

    pub const fn tiles(self) -> usize {
        let r = self.radius() as usize;
        3 * r * r + 3 * r + 1
    }

    pub const fn label(self) -> &'static str {
        match self {
            MapSize::ExtraSmall => "Extra small",
            MapSize::Small => "Small",
            MapSize::Medium => "Medium",
            MapSize::Large => "Large",
            MapSize::ExtraLarge => "Extra large",
        }
    }

    /// For a row of choices too narrow for [`MapSize::label`].
    pub const fn short_label(self) -> &'static str {
        match self {
            MapSize::ExtraSmall => "XS",
            MapSize::Small => "S",
            MapSize::Medium => "M",
            MapSize::Large => "L",
            MapSize::ExtraLarge => "XL",
        }
    }

    /// The islands that suit a match of `players`: random settings draw
    /// from these.
    pub const fn for_players(players: usize) -> &'static [MapSize] {
        match players {
            0..=2 => &[MapSize::ExtraSmall, MapSize::Small],
            3 => &[MapSize::Small, MapSize::Medium],
            _ => &[MapSize::Medium, MapSize::Large, MapSize::ExtraLarge],
        }
    }

    /// The goals that suit the island, about one victory point for every
    /// two to four tiles: random settings draw from these.
    pub const fn fitting_goals(self) -> &'static [u32] {
        match self {
            MapSize::ExtraSmall => &[10],
            MapSize::Small => &[10, 15],
            MapSize::Medium => &[15, 20],
            MapSize::Large => &[20, 30],
            MapSize::ExtraLarge => &[30, 40],
        }
    }
}

/// The island's outline, chosen in the lobby. Either way it has the
/// size's number of tiles.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapShape {
    /// Rings of tiles around a centre tile: a hexagon.
    #[default]
    Classic,
    /// A free-form island in one piece, with capes and bays but no lakes.
    Wild,
}

impl MapShape {
    pub const ALL: [MapShape; 2] = [MapShape::Classic, MapShape::Wild];

    pub const fn label(self) -> &'static str {
        match self {
            MapShape::Classic => "Classic",
            MapShape::Wild => "Wild",
        }
    }
}

/// How many of one kind of structure (shrines, mines, lumber mills) stand
/// on the island, chosen in the lobby for each kind.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Amount {
    #[default]
    Off,
    /// One per [`TILES_PER_STRUCTURE_FEW`] tiles, at least one.
    Few,
    /// One per [`TILES_PER_STRUCTURE_MANY`] tiles, at least two.
    Many,
}

impl Amount {
    pub const ALL: [Amount; 3] = [Amount::Off, Amount::Few, Amount::Many];

    pub const fn label(self) -> &'static str {
        match self {
            Amount::Off => "Off",
            Amount::Few => "Few",
            Amount::Many => "Many",
        }
    }

    /// How many on an island of `tiles` (1, 1, 2, 3, 4 at Few and 2, 2, 4,
    /// 6, 8 at Many on the five sizes).
    pub const fn count(self, tiles: usize) -> usize {
        match self {
            Amount::Off => 0,
            Amount::Few => max(1, tiles / TILES_PER_STRUCTURE_FEW),
            Amount::Many => max(2, tiles / TILES_PER_STRUCTURE_MANY),
        }
    }
}

const fn max(a: usize, b: usize) -> usize {
    if a > b { a } else { b }
}

/// Tiles of island per structure of a kind at [`Amount::Few`].
pub const TILES_PER_STRUCTURE_FEW: usize = 30;
/// Tiles of island per structure of a kind at [`Amount::Many`].
pub const TILES_PER_STRUCTURE_MANY: usize = 15;
/// Victory points of each shrine a player's knight stands on.
pub const SHRINE_POINTS: u32 = 2;
/// What a mine pays its holder at the start of each of their turns: this
/// many of iron or stone, drawn.
pub const MINE_YIELD: u32 = 1;
/// Wood a lumber mill pays its holder at the start of each of their turns.
pub const MILL_YIELD: u32 = 1;
/// Tiles a bandit drawn to an empty structure covers at the end of a round.
pub const STRUCTURE_BANDIT_STEPS: u32 = 1;

/// The goal of games saved before goals could be chosen.
pub const fn classic_goal() -> u32 {
    10
}

/// What a match is played with: its goal, its island and the structures
/// on it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// One of [`VICTORY_POINT_GOALS`].
    #[serde(default = "classic_goal")]
    pub victory_points: u32,
    #[serde(default)]
    pub map_size: MapSize,
    #[serde(default)]
    pub map_shape: MapShape,
    #[serde(default)]
    pub shrines: Amount,
    #[serde(default)]
    pub mines: Amount,
    #[serde(default)]
    pub mills: Amount,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            victory_points: DEFAULT_VICTORY_POINTS,
            map_size: MapSize::default(),
            map_shape: MapShape::default(),
            shrines: Amount::Off,
            mines: Amount::Off,
            mills: Amount::Off,
        }
    }
}

impl Settings {
    /// Settings drawn for a match of `players`: an island that suits them,
    /// a goal that suits the island, any shape and any number of each
    /// structure.
    pub fn random(players: usize, rng: &mut Rng) -> Settings {
        let map_size = rng.pick(MapSize::for_players(players)).expect("sizes");
        Settings {
            victory_points: rng.pick(map_size.fitting_goals()).expect("goals"),
            map_size,
            map_shape: rng.pick(&MapShape::ALL).expect("shapes"),
            shrines: rng.pick(&Amount::ALL).expect("amounts"),
            mines: rng.pick(&Amount::ALL).expect("amounts"),
            mills: rng.pick(&Amount::ALL).expect("amounts"),
        }
    }
}

/// The resources of every 19 tiles (a bigger board repeats them).
pub const TILE_RESOURCES: [(Resource, usize); 4] =
    [(Resource::Wood, 5), (Resource::Stone, 5), (Resource::Food, 5), (Resource::Iron, 4)];

/// How many rich (double-yield) tiles appear per 19 non-barren tiles; rich
/// tiles never sit side by side.
pub const RICH_TILES_PER_19: usize = 3;
/// Harvest multiplier of a rich tile.
pub const RICH_TILE_MULTIPLIER: u32 = 2;

/// The island always has at least this many robbers: one stands from the
/// start, and a removed one comes back (see `ROBBER_RESPAWN_ROUNDS`).
pub const MIN_ROBBERS: u32 = 1;
/// Above the minimum, up to `total_settlements / SETTLEMENTS_PER_ROBBER`
/// plus `tiles / TILES_PER_EXTRA_ROBBER`.
pub const SETTLEMENTS_PER_ROBBER: u32 = 4;
/// Bigger islands hold a few more robbers: one more per this many tiles
/// (none extra on 19 or 37 tiles, 1 on 61, 2 on 91, 3 on 127).
pub const TILES_PER_EXTRA_ROBBER: u32 = 40;
/// Chance (numerator / denominator) an extra robber appears at the end of a
/// round while below capacity.
pub const ROBBER_SPAWN_CHANCE: (u64, u64) = (1, 2);
/// After a robber is slain, no robber appears for this many full rounds; one
/// appears at the end of the last of them if the island is below its minimum.
pub const ROBBER_RESPAWN_ROUNDS: u32 = 2;
/// Hit points of a wandering bandit.
pub const ROBBER_HP: u32 = 2;

// Hit points of buildings, roads and tile buildings.
pub const ROAD_HP: u32 = 2;
pub const OUTPOST_HP: u32 = 3;
pub const TOWN_HP: u32 = 3;
pub const CITY_HP: u32 = 4;
pub const TILE_BUILDING_HP: u32 = 3;

// Unit stats: hit points, action points per turn, and attack damage.
pub const VILLAGER_HP: u32 = 1;
pub const VILLAGER_AP: u32 = 1;
pub const KNIGHT_HP: u32 = 3;
pub const KNIGHT_AP: u32 = 1;
pub const KNIGHT_UNIT_DAMAGE: u32 = 2;
pub const KNIGHT_BUILDING_DAMAGE: u32 = 1;
pub const MAGE_HP: u32 = 2;
pub const MAGE_AP: u32 = 2;
pub const RAM_HP: u32 = 4;
pub const RAM_AP: u32 = 1;
pub const RAM_BUILDING_DAMAGE: u32 = 2;
/// Resources stolen when a battering ram raids a player's last settlement.
pub const RAM_RAID_STEAL: u32 = 2;
pub const WOLF_HP: u32 = 1;
pub const WOLF_AP: u32 = 2;
pub const WOLF_UNIT_DAMAGE: u32 = 1;
pub const GIANT_HP: u32 = 5;
pub const GIANT_AP: u32 = 1;
pub const GIANT_DAMAGE: u32 = 2;

/// Damage a garrisoned defense tower deals to each adjacent enemy unit and
/// bandit at the start of its owner's turn.
pub const TOWER_DAMAGE: u32 = 1;
/// HP restored when a villager spends their turn repairing an adjacent
/// friendly building, road or tile building.
pub const REPAIR_AMOUNT: u32 = 1;

// Experience points and mage upgrades.
pub const XP_PER_ACTION: u32 = 1;
pub const MAGE_LV2_XP: u32 = 2;
pub const MAGE_LV3_XP: u32 = 3;
/// Personal rounds a mage waits after casting before casting again.
pub const MAGE_SPELL_COOLDOWN: u32 = 3;

// Global spells share the caster's global mana; free to a caster with a
// castle. Mage spells are free and use each mage's own cooldown.

/// A cartload of goods on iron wheels: every building harvests all its tiles.
pub const WINDFALL_COST: Resources = res(1, 0, 1, 1);
/// An iron horseshoe nailed to a post: harvest double from one tile's
/// adjacent buildings.
pub const LUCK_COST: Resources = res(1, 0, 0, 2);
/// Bait and a hook: move any bandit to any free tile.
pub const LURE_COST: Resources = res(0, 0, 1, 2);
/// Rounds a frost enchantment freezes a tile.
pub const FROST_ROUNDS: u32 = 2;
/// Rounds a bounty enchantment doubles a tile's yield.
pub const BOUNTY_ROUNDS: u32 = 2;
/// Rounds a ward holds: the one it is cast in and the next.
pub const WARD_ROUNDS: u32 = 2;
/// Damage a ward deals to enemy units and bandits caught in or entering it.
pub const WARD_DAMAGE: u32 = 2;
/// HP restored by a mage's Mend spell.
pub const MEND_HEAL: u32 = 1;
/// Damage dealt by a mage's Bolt spell.
pub const BOLT_DAMAGE: u32 = 1;
/// Damage dealt by a mage's Shatter spell.
pub const SHATTER_DAMAGE: u32 = 2;
/// Rounds the caster's global mana takes to refill after a global spell.
pub const MANA_RECHARGE_ROUNDS: u32 = 4;

// Items turn up on the island for non-summoned units to walk onto.

/// The island is topped up to this many hidden items per player.
pub const ITEMS_PER_PLAYER: u32 = 2;
/// Rounds an item lies unclaimed before it vanishes.
pub const ITEM_ROUNDS: u32 = 4;
/// How often each item turns up, against the others.
pub const ITEM_WEIGHTS: [(ItemKind, u32); 8] = [
    (ItemKind::IronOre, 3),
    (ItemKind::Supplies, 3),
    (ItemKind::ManaCrystal, 2),
    (ItemKind::Scroll, 2),
    (ItemKind::Recruit, 2),
    (ItemKind::Relic, 1),
    (ItemKind::Trap, 2),
    (ItemKind::Hoard, 1),
];
pub const IRON_ORE_FIND: Resources = res(0, 0, 0, 2);
/// Of one resource, drawn when found.
pub const SUPPLIES_FIND: u32 = 2;
pub const HOARD_FIND: Resources = res(1, 1, 1, 1);
/// Damage a trap deals to the unit that steps on it.
pub const TRAP_DAMAGE: u32 = 2;
/// Victory points of each relic delivered to a friendly building.
pub const RELIC_POINTS: u32 = 1;

/// Full rounds a knight's blockade holds after it starts packing up.
pub const BLOCKADE_LIFT_ROUNDS: u32 = 2;
/// What a tile pays each turn to the player ringing it with roads and
/// buildings, a castle among them.
pub const RING_INCOME: u32 = 1;

/// How many of one resource the bank takes for one of another, outside
/// this round's market.
pub const BANK_TRADE_RATE: u32 = 4;
/// What the bank takes of this round's hot resource for one of another.
pub const MARKET_HOT_RATE: u32 = 2;
/// What the bank takes of this round's warm resource for one of another.
pub const MARKET_WARM_RATE: u32 = 3;

/// How many events the game keeps for the history and animations.
pub const EVENT_HISTORY: usize = 80;

pub const fn res(wood: u32, stone: u32, food: u32, iron: u32) -> Resources {
    Resources { wood, stone, food, iron }
}

pub const STARTING_RESOURCES: Resources = res(1, 1, 1, 1);
/// Villager tokens every player starts with.
pub const STARTING_VILLAGERS: u32 = 1;

/// Base resources a building collects from its chosen adjacent tile.
pub const OUTPOST_YIELD: u32 = 1;
pub const TOWN_YIELD: u32 = 1;
pub const CITY_YIELD: u32 = 2;

pub const ROAD_COST: Resources = res(2, 1, 0, 0);
/// Every new corner building starts as an outpost.
pub const OUTPOST_COST: Resources = res(2, 2, 1, 0);
/// Outpost → town.
pub const TOWN_UPGRADE_COST: Resources = res(0, 2, 2, 2);
/// Town → castle.
pub const CITY_UPGRADE_COST: Resources = res(0, 4, 3, 3);
/// Buying a villager token into hand.
pub const VILLAGER_CARD_COST: Resources = res(0, 0, 3, 0);

// Tile buildings unlocked by owning a castle (built adjacent to a castle or a
// ringed tile).
pub const TOWER_COST: Resources = res(3, 3, 0, 0);
pub const ARMORY_COST: Resources = res(2, 3, 0, 2);
pub const ARCANUM_COST: Resources = res(2, 2, 1, 2);
pub const SIEGEWORKS_COST: Resources = res(4, 2, 0, 2);

// Converting a villager standing on one of your tile buildings.
pub const KNIGHT_CONVERT_COST: Resources = res(0, 0, 2, 2);
pub const MAGE_CONVERT_COST: Resources = res(0, 0, 2, 2);
pub const RAM_CONVERT_COST: Resources = res(3, 0, 0, 2);
