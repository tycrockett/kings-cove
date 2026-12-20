//! Global seasonal cycle, seasonal events, exchange rate adjustments, and
//! bandit winter pressure parameters. All numerical values are centralized
//! initial balancing constants.

use crate::types::{Resource, Resources};

/// Minimum full rounds (player rotations) a season lasts.
pub const SEASON_MIN_ROUNDS: u32 = 4;
/// Maximum full rounds (player rotations) a season lasts.
pub const SEASON_MAX_ROUNDS: u32 = 8;
/// Default duration used when a game is constructed without an RNG (e.g. unit tests).
pub const SEASON_DEFAULT_DURATION: u32 = 6;
/// Remaining rounds threshold at which the upcoming seasonal transition is communicated
/// (keeps exact remaining rounds hidden within 1..=2 rounds while giving players time to prepare).
pub const SEASON_APPROACHING_ROUNDS: u32 = 2;

/// Probability per eligible round end that a randomized seasonal event triggers
/// when no seasonal event is currently active (`numerator / denominator`).
pub const SEASONAL_EVENT_CHANCE: (u64, u64) = (1, 4);
/// Minimum duration (in rounds) of a seasonal event.
pub const SEASONAL_EVENT_MIN_ROUNDS: u32 = 2;
/// Maximum duration (in rounds) of a seasonal event.
pub const SEASONAL_EVENT_MAX_ROUNDS: u32 = 3;

// ----- Base seasonal modifiers (percentage deltas unless noted) -----

// Spring — Growth
pub const SPRING_FOOD_PRODUCTION_PCT: i32 = 25;
pub const SPRING_CONSTRUCTION_COST_PCT: i32 = -10;
pub const SPRING_RECRUITMENT_CAPACITY_PCT: i32 = 25;

// Summer — Conquest (Humans) / High Sun (Undead)
pub const SUMMER_UNIT_MOVEMENT_DELTA: i32 = 1;
pub const SUMMER_UNDEAD_MOVEMENT_DELTA: i32 = -1;
pub const SUMMER_MILITARY_FOOD_CONSUMPTION_PCT: i32 = -25;

// Autumn — Harvest
pub const AUTUMN_FOOD_PRODUCTION_PCT: i32 = 25;
pub const AUTUMN_WOOD_PRODUCTION_PCT: i32 = 25;

// Winter — Survival (Humans) / The Salt Tide (Undead)
pub const WINTER_FOOD_PRODUCTION_PCT: i32 = -40;
pub const WINTER_FOOD_CONSUMPTION_PCT: i32 = 25;
pub const WINTER_UNIT_MOVEMENT_DELTA: i32 = -1;
/// Extra local recruitment capacity granted to Undead military spawners during Winter.
pub const UNDEAD_WINTER_CAPACITY_BONUS: u32 = 1;
/// Maximum NPC Bank/Market trades a player may execute per turn during Winter.
pub const WINTER_BANK_TRADE_LIMIT: u32 = 2;

/// Minimum unit movement / action points regardless of seasonal penalties.
pub const MIN_UNIT_MOVEMENT: u32 = 1;

/// Clamp bounds on combined production percentage deltas (`-85%` to `+100%`).
pub const MIN_PRODUCTION_DELTA_PCT: i32 = -85;
pub const MAX_PRODUCTION_DELTA_PCT: i32 = 100;

/// Clamp bounds on combined food consumption percentage deltas (`-50%` to `+75%`).
pub const MIN_CONSUMPTION_DELTA_PCT: i32 = -50;
pub const MAX_CONSUMPTION_DELTA_PCT: i32 = 75;

/// Clamp bounds on combined construction cost percentage deltas (`-25%` to `+30%`).
pub const MIN_CONSTRUCTION_COST_DELTA_PCT: i32 = -25;
pub const MAX_CONSTRUCTION_COST_DELTA_PCT: i32 = 30;

// ----- Seasonal Event modifier deltas -----

// Spring events
pub const EVENT_ABUNDANT_GROWTH_FOOD_PCT: i32 = 25;
pub const EVENT_ABUNDANT_GROWTH_WOOD_PCT: i32 = 25;
pub const EVENT_FLOODING_FOOD_PCT: i32 = -25;
pub const EVENT_FLOODING_CONSTRUCTION_PCT: i32 = 10;
pub const EVENT_FLOODING_MOVEMENT_DELTA: i32 = -1;

// Summer events
pub const EVENT_DROUGHT_FOOD_PCT: i32 = -25;
pub const EVENT_HEATWAVE_MOVEMENT_DELTA: i32 = -1;
pub const EVENT_HEATWAVE_MILITARY_FOOD_PCT: i32 = 25;

// Autumn events
pub const EVENT_BOUNTIFUL_HARVEST_FOOD_PCT: i32 = 25;
pub const EVENT_BOUNTIFUL_HARVEST_WOOD_PCT: i32 = 25;
pub const EVENT_POOR_HARVEST_FOOD_PCT: i32 = -25;
pub const EVENT_POOR_HARVEST_WOOD_PCT: i32 = -25;

// Winter events
pub const EVENT_MILD_WINTER_FOOD_PCT: i32 = 25;
pub const EVENT_MILD_WINTER_CONSUMPTION_PCT: i32 = -25;
pub const EVENT_MILD_WINTER_MOVEMENT_DELTA: i32 = 1;
pub const EVENT_HARSH_WINTER_FOOD_PCT: i32 = -25;
pub const EVENT_HARSH_WINTER_CONSUMPTION_PCT: i32 = 25;
pub const EVENT_BLIZZARD_FOOD_PCT: i32 = -25;
pub const EVENT_BLIZZARD_CONSTRUCTION_PCT: i32 = 20;

// ----- Seasonal trade pricing & anti-exploit bounds -----

/// Hard floor on EVERY NPC exchange rate (Bank or Market) so any circular trade
/// `A -> B -> ... -> A` has product >= 2^k >= 4 > 1 and is strictly unprofitable.
pub const MIN_EXCHANGE_RATE: u32 = 2;
/// Hard ceiling on Bank exchange rates.
pub const MAX_BANK_EXCHANGE_RATE: u32 = 6;
/// Hard ceiling on Market exchange rates.
pub const MAX_MARKET_EXCHANGE_RATE: u32 = 4;

/// Food scarcity index adjustments (positive = Food scarcer/more expensive;
/// negative = Food cheaper/more abundant).
/// +1 means buying Food costs +1 more and selling Food costs -1 less.
pub const AUTUMN_FOOD_SCARCITY_SHIFT: i32 = -1;
pub const WINTER_FOOD_SCARCITY_SHIFT: i32 = 1;
pub const EVENT_ABUNDANT_GROWTH_SCARCITY_SHIFT: i32 = -1;
pub const EVENT_DROUGHT_SCARCITY_SHIFT: i32 = 1;
pub const EVENT_BOUNTIFUL_HARVEST_SCARCITY_SHIFT: i32 = -1;
pub const EVENT_POOR_HARVEST_SCARCITY_SHIFT: i32 = 1;
pub const EVENT_MILD_WINTER_SCARCITY_SHIFT: i32 = -1;
pub const EVENT_HARSH_WINTER_SCARCITY_SHIFT: i32 = 1;
pub const EVENT_BLIZZARD_SCARCITY_SHIFT: i32 = 1;

// ----- Winter bandit pressure, cap & bounty -----

/// Bandit spawn probability during normal winter (`4 / 5` = 80%).
pub const WINTER_ROBBER_SPAWN_CHANCE: (u64, u64) = (4, 5);
/// Bandit spawn probability during Harsh Winter (`9 / 10` = 90%).
pub const HARSH_WINTER_ROBBER_SPAWN_CHANCE: (u64, u64) = (9, 10);
/// Respawn cooldown in rounds after killing a bandit during Winter (normal is `ROBBER_RESPAWN_ROUNDS = 2`).
pub const WINTER_ROBBER_RESPAWN_ROUNDS: u32 = 1;
/// Extra robber capacity slots added during Winter (still subject to hard population cap).
pub const WINTER_ROBBER_CAP_BONUS: u32 = 1;
/// Extra robber capacity slots added during Harsh Winter (still subject to hard population cap).
pub const HARSH_WINTER_ROBBER_CAP_BONUS: u32 = 2;
/// Steps a bandit may move per round end toward a harvested resource tile during Winter.
pub const WINTER_BANDIT_STEPS: u32 = 2;
/// Hard upper bound on total bandits alive on any island regardless of season or settlements.
pub const MAX_ROBBERS_HARD_CAP: u32 = 6;
/// Minimum cap on small islands (`tiles / ROBBER_CAP_TILES_DIVISOR`, clamped to `[MIN_ROBBER_CAP, MAX_ROBBERS_HARD_CAP]`).
pub const MIN_ROBBER_CAP: u32 = 3;
pub const ROBBER_CAP_TILES_DIVISOR: u32 = 12;

/// Modest resource bounty awarded for defeating a bandit.
pub const ROBBER_BOUNTY_AMOUNT: u32 = 2;

// ----- Deterministic integer modifier math -----

/// Applies a percentage delta (`delta_pct`, e.g. `+25`, `+50`, `-50`) to a resource yield.
/// - `delta_pct == 0`: exact `base`.
/// - `delta_pct > 0`: rounds half up (`(base * pct + 50) / 100`).
/// - `delta_pct < 0`: rounds half down (`(base * pct + 49) / 100`), never below 0.
pub const fn apply_production_pct(base: u32, delta_pct: i32) -> u32 {
    if base == 0 || delta_pct == 0 {
        return base;
    }
    let pct = 100 + delta_pct;
    if pct <= 0 {
        return 0;
    }
    let pct = pct as u32;
    if delta_pct > 0 {
        (base * pct + 50) / 100
    } else {
        (base * pct + 49) / 100
    }
}

/// Applies a percentage delta to a per-unit or per-building Food upkeep cost.
/// Keeps any non-zero upkeep at least `1` when `100 + delta_pct > 0`.
pub const fn apply_upkeep_pct(base: u32, delta_pct: i32) -> u32 {
    if base == 0 || delta_pct == 0 {
        return base;
    }
    let pct = 100 + delta_pct;
    if pct <= 0 {
        return 0;
    }
    let pct = pct as u32;
    let adjusted = if delta_pct > 0 {
        (base * pct + 50) / 100
    } else {
        (base * pct + 49) / 100
    };
    if adjusted == 0 { 1 } else { adjusted }
}

/// Applies a percentage delta to a local building recruitment capacity.
/// Preserves `0` for non-recruiting buildings and keeps recruiting buildings at least `1`.
pub const fn apply_capacity_pct(base: u32, delta_pct: i32) -> u32 {
    if base == 0 || delta_pct == 0 {
        return base;
    }
    let pct = 100 + delta_pct;
    if pct <= 0 {
        return 1;
    }
    let pct = pct as u32;
    let adjusted = if delta_pct > 0 {
        (base * pct + 50) / 100
    } else {
        (base * pct + 49) / 100
    };
    if adjusted == 0 { 1 } else { adjusted }
}

/// Applies a percentage delta (`-10%` in Spring, `+20%` in Blizzard, etc.) to a
/// construction `Resources` bundle deterministically:
/// - Computes total tradeable resource change rounded to nearest integer (at least 1 when non-zero delta).
/// - For discounts, subtracts 1 at a time from the highest-cost tradeable resource that is `> 1`
///   (breaking ties in `Wood, Stone, Food, Iron` order), never reducing a required resource to `0`.
/// - For surcharges, adds 1 at a time to the highest-cost tradeable resource that is `> 0`
///   in the base cost (same deterministic tie-break).
pub fn apply_construction_cost_pct(base: Resources, delta_pct: i32) -> Resources {
    if delta_pct == 0 {
        return base;
    }
    let tradeable_total: u32 = Resource::TRADEABLE.iter().map(|&r| base.get(r)).sum();
    if tradeable_total == 0 {
        return base;
    }
    let mut out = base;
    if delta_pct < 0 {
        let magnitude = (-delta_pct) as u32;
        let discount = ((tradeable_total * magnitude + 50) / 100).max(1);
        for _ in 0..discount {
            let pick = Resource::TRADEABLE
                .into_iter()
                .filter(|&r| out.get(r) > 1)
                .max_by_key(|&r| (out.get(r), std::cmp::Reverse(resource_order(r))));
            let Some(r) = pick else { break };
            *out.get_mut(r) -= 1;
        }
    } else {
        let magnitude = delta_pct as u32;
        let surcharge = ((tradeable_total * magnitude + 50) / 100).max(1);
        for _ in 0..surcharge {
            let pick = Resource::TRADEABLE
                .into_iter()
                .filter(|&r| base.get(r) > 0)
                .max_by_key(|&r| (out.get(r), std::cmp::Reverse(resource_order(r))));
            let Some(r) = pick else { break };
            *out.get_mut(r) += 1;
        }
    }
    out
}

const fn resource_order(r: Resource) -> u8 {
    match r {
        Resource::Wood => 0,
        Resource::Stone => 1,
        Resource::Food => 2,
        Resource::Iron => 3,
        Resource::Mana => 4,
    }
}
