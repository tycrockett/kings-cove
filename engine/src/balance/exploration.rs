//! Exploration, items, bandits, and neutral structure parameters.

use crate::{balance::res, game::ItemKind, types::Resources};

/// Tiles of island per structure of a kind at [`Amount::Few`].
pub const TILES_PER_STRUCTURE_FEW: usize = 30;
/// Tiles of island per structure of a kind at [`Amount::Many`].
pub const TILES_PER_STRUCTURE_MANY: usize = 15;
/// Mana a shrine pays its holder at the start of each of their turns.
pub const SHRINE_YIELD: u32 = 1;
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

/// Giant Spider (Autumn roaming web-spinner).
pub const SPIDER_HP: u32 = 3;
pub const SPIDER_SPAWN_CHANCE: (u64, u64) = (2, 3);
pub const SPIDER_EXTRA_SPAWN_CHANCE: (u64, u64) = (1, 3);
pub const SPIDER_RESPAWN_ROUNDS: u32 = 3;
/// Initial rounds a newly spawned spider roams before spinning its first web.
pub const SPIDER_ROAM_ROUNDS: u32 = 2;
/// Cooldown rounds between webs during Autumn (roughly once per season).
pub const SPIDER_WEB_COOLDOWN_AUTUMN: u32 = 5;
/// Cooldown rounds between webs outside Autumn (if a spider survives past Autumn).
pub const SPIDER_WEB_COOLDOWN_OFFSEASON: u32 = 8;
/// Duration in full rounds an empty spider web remains on a tile.
pub const SPIDER_WEB_DURATION_ROUNDS: u32 = 3;
/// HP of an unoccupied spider web when attacked or blasted by spells.
pub const SPIDER_WEB_HP: u32 = 10;
/// Number of turns a unit entering a spider web is cocooned (cannot move, attack, or be attacked).
pub const SPIDER_WEB_STUCK_TURNS: u8 = 2;
/// Bounty awarded for slaying a Giant Spider.
pub const SPIDER_BOUNTY: Resources = res(1, 0, 1, 0);
/// Island tile threshold above which a second Spider may roam concurrently.
pub const LARGE_MAP_CREATURE_TILES: usize = 38;

/// Stone Giant (Summer roaming earthshaker).
pub const STONE_GIANT_HP: u32 = 6;
pub const STONE_GIANT_SPAWN_CHANCE: (u64, u64) = (2, 3);
pub const STONE_GIANT_EXTRA_SPAWN_CHANCE: (u64, u64) = (1, 3);
pub const STONE_GIANT_RESPAWN_ROUNDS: u32 = 3;
/// Initial rounds a newly spawned stone giant roams before its first stomp.
pub const STONE_GIANT_ROAM_ROUNDS: u32 = 2;
/// Cooldown rounds between stomps during Summer.
pub const STONE_GIANT_STOMP_COOLDOWN_SUMMER: u32 = 4;
/// Cooldown rounds between stomps outside Summer (if a stone giant survives past Summer).
pub const STONE_GIANT_STOMP_COOLDOWN_OFFSEASON: u32 = 7;
/// Full rounds a seismic crack lasts while gradually auto-repairing each round.
pub const EARTH_CRACK_DURATION_ROUNDS: u32 = 5;
/// Minimum and maximum contiguous interior hex edges split by one Stone Giant stomp.
pub const EARTH_CRACK_MIN_EDGES: usize = 3;
pub const EARTH_CRACK_MAX_EDGES: usize = 4;
/// Bounty awarded for slaying a Stone Giant.
pub const STONE_GIANT_BOUNTY: Resources = res(0, 2, 0, 1);

/// Items.
pub const ITEMS_PER_PLAYER: u32 = 2;
pub const ITEM_ROUNDS: u32 = 2;
pub const ITEM_WEIGHTS: [(ItemKind, u32); 7] = [
    (ItemKind::IronOre, 3),
    (ItemKind::Supplies, 3),
    (ItemKind::ManaCrystal, 2),
    (ItemKind::Scroll, 2),
    (ItemKind::Recruit, 2),
    (ItemKind::Trap, 2),
    (ItemKind::Hoard, 1),
];
pub const IRON_ORE_FIND: Resources = res(0, 0, 0, 2);
pub const SUPPLIES_FIND: u32 = 2;
pub const HOARD_FIND: Resources = res(1, 1, 1, 1);
pub const TRAP_DAMAGE: u32 = 2;
