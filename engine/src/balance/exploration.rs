//! Exploration, items, bandits, and neutral structure parameters.

use crate::{balance::res, game::ItemKind, types::Resources};

/// Tiles of island per structure of a kind at [`Amount::Few`].
pub const TILES_PER_STRUCTURE_FEW: usize = 30;
/// Tiles of island per structure of a kind at [`Amount::Many`].
pub const TILES_PER_STRUCTURE_MANY: usize = 15;
/// Victory points of each shrine a player's unit stands on.
pub const SHRINE_POINTS: u32 = 2;
/// What a mine pays its holder at the start of each of their turns.
pub const MINE_YIELD: u32 = 1;
/// Wood a lumber mill pays its holder at the start of each of their turns.
pub const MILL_YIELD: u32 = 1;
/// Tiles a bandit drawn to an empty structure covers at the end of a round.
pub const STRUCTURE_BANDIT_STEPS: u32 = 1;

/// Bandits / robbers.
pub const MIN_ROBBERS: u32 = 1;
pub const SETTLEMENTS_PER_ROBBER: u32 = 4;
pub const TILES_PER_EXTRA_ROBBER: u32 = 40;
pub const ROBBER_SPAWN_CHANCE: (u64, u64) = (1, 2);
pub const ROBBER_RESPAWN_ROUNDS: u32 = 2;
pub const ROBBER_HP: u32 = 2;

/// Items.
pub const ITEMS_PER_PLAYER: u32 = 2;
pub const ITEM_ROUNDS: u32 = 2;
pub const ITEM_WEIGHTS: [(ItemKind, u32); 8] = [
    (ItemKind::IronOre, 3),
    (ItemKind::Supplies, 3),
    (ItemKind::ManaCrystal, 2),
    (ItemKind::Scroll, 2),
    (ItemKind::Recruit, 2),
    (ItemKind::Relic, 2),
    (ItemKind::Trap, 2),
    (ItemKind::Hoard, 1),
];
pub const IRON_ORE_FIND: Resources = res(0, 0, 0, 2);
pub const SUPPLIES_FIND: u32 = 2;
pub const HOARD_FIND: Resources = res(1, 1, 1, 1);
pub const TRAP_DAMAGE: u32 = 2;
pub const RELIC_POINTS: u32 = 1;
