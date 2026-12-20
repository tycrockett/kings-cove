//! Global seasonal cycle, seasonal events, active modifiers, and deterministic
//! transitions across full player rotations.

use serde::{Deserialize, Serialize};

use crate::{
    balance,
    game::{Event, Game},
    rng::Rng,
    types::{Faction, Resource, Resources},
};

/// The four global seasons in fixed repeating order:
/// `Spring → Summer → Autumn → Winter → Spring`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Season {
    #[default]
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub const ALL: [Season; 4] = [Season::Spring, Season::Summer, Season::Autumn, Season::Winter];

    pub const fn next(self) -> Season {
        match self {
            Season::Spring => Season::Summer,
            Season::Summer => Season::Autumn,
            Season::Autumn => Season::Winter,
            Season::Winter => Season::Spring,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }

    pub const fn theme(self) -> &'static str {
        match self {
            Season::Spring => "Growth",
            Season::Summer => "Conquest",
            Season::Autumn => "Harvest",
            Season::Winter => "Survival",
        }
    }

    /// Seasonal events that may occur during this season.
    pub const fn possible_events(self) -> &'static [SeasonalEvent] {
        match self {
            Season::Spring => &[SeasonalEvent::AbundantGrowth, SeasonalEvent::Flooding],
            Season::Summer => &[SeasonalEvent::Drought, SeasonalEvent::Heatwave],
            Season::Autumn => &[SeasonalEvent::BountifulHarvest, SeasonalEvent::PoorHarvest],
            Season::Winter => &[SeasonalEvent::MildWinter, SeasonalEvent::HarshWinter, SeasonalEvent::Blizzard],
        }
    }
}

/// Occasional randomized global events tied to a specific season.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeasonalEvent {
    // Spring
    AbundantGrowth,
    Flooding,
    // Summer
    Drought,
    Heatwave,
    // Autumn
    BountifulHarvest,
    PoorHarvest,
    // Winter
    MildWinter,
    HarshWinter,
    Blizzard,
}

impl SeasonalEvent {
    pub const ALL: [SeasonalEvent; 9] = [
        SeasonalEvent::AbundantGrowth,
        SeasonalEvent::Flooding,
        SeasonalEvent::Drought,
        SeasonalEvent::Heatwave,
        SeasonalEvent::BountifulHarvest,
        SeasonalEvent::PoorHarvest,
        SeasonalEvent::MildWinter,
        SeasonalEvent::HarshWinter,
        SeasonalEvent::Blizzard,
    ];

    pub const fn season(self) -> Season {
        match self {
            SeasonalEvent::AbundantGrowth | SeasonalEvent::Flooding => Season::Spring,
            SeasonalEvent::Drought | SeasonalEvent::Heatwave => Season::Summer,
            SeasonalEvent::BountifulHarvest | SeasonalEvent::PoorHarvest => Season::Autumn,
            SeasonalEvent::MildWinter | SeasonalEvent::HarshWinter | SeasonalEvent::Blizzard => Season::Winter,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            SeasonalEvent::AbundantGrowth => "Abundant Growth",
            SeasonalEvent::Flooding => "Flooding",
            SeasonalEvent::Drought => "Drought",
            SeasonalEvent::Heatwave => "Heatwave",
            SeasonalEvent::BountifulHarvest => "Bountiful Harvest",
            SeasonalEvent::PoorHarvest => "Poor Harvest",
            SeasonalEvent::MildWinter => "Mild Winter",
            SeasonalEvent::HarshWinter => "Harsh Winter",
            SeasonalEvent::Blizzard => "Blizzard",
        }
    }

    pub const fn summary(self) -> &'static str {
        match self {
            SeasonalEvent::AbundantGrowth => "Food +25% extra, Wood +25%, Food cheaper at markets",
            SeasonalEvent::Flooding => "Food -25%, Construction +10%, Unit movement -1 (min 1)",
            SeasonalEvent::Drought => "Food -25%, Food pricier at markets",
            SeasonalEvent::Heatwave => "Cancels Summer movement & military upkeep bonuses",
            SeasonalEvent::BountifulHarvest => "Food +25% extra, Wood +25% extra, Food cheaper",
            SeasonalEvent::PoorHarvest => "Food -25%, Wood -25%, Food prices normalize",
            SeasonalEvent::MildWinter => "Eases Winter cold: Food +25%, Upkeep -25%, Movement +1",
            SeasonalEvent::HarshWinter => "Severe freeze: Food -25% extra, Upkeep +25% extra, fierce bandits",
            SeasonalEvent::Blizzard => "Food -25% extra, Construction +20%, Food scarce",
        }
    }

    /// True if this event is generally beneficial rather than hazardous.
    pub const fn is_positive(self) -> bool {
        matches!(
            self,
            SeasonalEvent::AbundantGrowth | SeasonalEvent::BountifulHarvest | SeasonalEvent::MildWinter
        )
    }
}

/// An active randomized seasonal event and its remaining duration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveSeasonalEvent {
    pub event: SeasonalEvent,
    pub started_round: u32,
    pub rounds_remaining: u32,
    pub total_rounds: u32,
}

/// Centralized effective modifiers for the current season plus any active seasonal event.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonalModifiers {
    /// Combined Food production percentage delta (e.g. `+25`, `+50`, `-50`).
    pub food_production_pct: i32,
    /// Combined Wood production percentage delta (e.g. `+25`).
    pub wood_production_pct: i32,
    /// Combined construction cost percentage delta (e.g. `-10` in Spring).
    pub construction_cost_pct: i32,
    /// Combined temporary recruitment capacity percentage delta (e.g. `+25` in Spring).
    pub recruitment_capacity_pct: i32,
    /// Combined additive delta to unit movement / AP (clamped to min 1).
    pub unit_movement_delta: i32,
    /// Combined Food upkeep percentage delta for military units (`Knight`, `Mage`).
    pub military_food_consumption_pct: i32,
    /// Combined Food upkeep percentage delta for civilians & buildings (`Villager`, `Market`, `Armory`, `Arcanum`).
    pub civilian_food_consumption_pct: i32,
    /// Food market scarcity index: negative = cheaper Food, positive = pricier Food.
    pub food_scarcity_shift: i32,
    /// Bandit spawn probability `(numerator, denominator)`.
    pub robber_spawn_chance: (u64, u64),
    /// Bandit respawn cooldown in rounds after defeat.
    pub robber_respawn_rounds: u32,
    /// Extra bandit capacity slots (still capped by the hard island bandit cap).
    pub robber_cap_bonus: u32,
    /// True when bandits actively hunt player-harvested resource tiles (Winter raiding).
    pub bandits_winter_active: bool,
}

impl SeasonalModifiers {
    /// Computes the exact authoritative modifiers for `(season, active_event)`.
    pub fn compute(season: Season, active_event: Option<SeasonalEvent>) -> SeasonalModifiers {
        let mut m = match season {
            Season::Spring => SeasonalModifiers {
                food_production_pct: balance::SPRING_FOOD_PRODUCTION_PCT,
                wood_production_pct: 0,
                construction_cost_pct: balance::SPRING_CONSTRUCTION_COST_PCT,
                recruitment_capacity_pct: balance::SPRING_RECRUITMENT_CAPACITY_PCT,
                unit_movement_delta: 0,
                military_food_consumption_pct: 0,
                civilian_food_consumption_pct: 0,
                food_scarcity_shift: 0,
                robber_spawn_chance: balance::ROBBER_SPAWN_CHANCE,
                robber_respawn_rounds: balance::ROBBER_RESPAWN_ROUNDS,
                robber_cap_bonus: 0,
                bandits_winter_active: false,
            },
            Season::Summer => SeasonalModifiers {
                food_production_pct: 0,
                wood_production_pct: 0,
                construction_cost_pct: 0,
                recruitment_capacity_pct: 0,
                unit_movement_delta: balance::SUMMER_UNIT_MOVEMENT_DELTA,
                military_food_consumption_pct: balance::SUMMER_MILITARY_FOOD_CONSUMPTION_PCT,
                civilian_food_consumption_pct: 0,
                food_scarcity_shift: 0,
                robber_spawn_chance: balance::ROBBER_SPAWN_CHANCE,
                robber_respawn_rounds: balance::ROBBER_RESPAWN_ROUNDS,
                robber_cap_bonus: 0,
                bandits_winter_active: false,
            },
            Season::Autumn => SeasonalModifiers {
                food_production_pct: balance::AUTUMN_FOOD_PRODUCTION_PCT,
                wood_production_pct: balance::AUTUMN_WOOD_PRODUCTION_PCT,
                construction_cost_pct: 0,
                recruitment_capacity_pct: 0,
                unit_movement_delta: 0,
                military_food_consumption_pct: 0,
                civilian_food_consumption_pct: 0,
                food_scarcity_shift: balance::AUTUMN_FOOD_SCARCITY_SHIFT,
                robber_spawn_chance: balance::ROBBER_SPAWN_CHANCE,
                robber_respawn_rounds: balance::ROBBER_RESPAWN_ROUNDS,
                robber_cap_bonus: 0,
                bandits_winter_active: false,
            },
            Season::Winter => SeasonalModifiers {
                food_production_pct: balance::WINTER_FOOD_PRODUCTION_PCT,
                wood_production_pct: 0,
                construction_cost_pct: 0,
                recruitment_capacity_pct: 0,
                unit_movement_delta: balance::WINTER_UNIT_MOVEMENT_DELTA,
                military_food_consumption_pct: balance::WINTER_FOOD_CONSUMPTION_PCT,
                civilian_food_consumption_pct: balance::WINTER_FOOD_CONSUMPTION_PCT,
                food_scarcity_shift: balance::WINTER_FOOD_SCARCITY_SHIFT,
                robber_spawn_chance: balance::WINTER_ROBBER_SPAWN_CHANCE,
                robber_respawn_rounds: balance::WINTER_ROBBER_RESPAWN_ROUNDS,
                robber_cap_bonus: balance::WINTER_ROBBER_CAP_BONUS,
                bandits_winter_active: true,
            },
        };

        if let Some(ev) = active_event {
            match ev {
                SeasonalEvent::AbundantGrowth => {
                    m.food_production_pct += balance::EVENT_ABUNDANT_GROWTH_FOOD_PCT;
                    m.wood_production_pct += balance::EVENT_ABUNDANT_GROWTH_WOOD_PCT;
                    m.food_scarcity_shift += balance::EVENT_ABUNDANT_GROWTH_SCARCITY_SHIFT;
                }
                SeasonalEvent::Flooding => {
                    m.food_production_pct += balance::EVENT_FLOODING_FOOD_PCT;
                    m.construction_cost_pct += balance::EVENT_FLOODING_CONSTRUCTION_PCT;
                    m.unit_movement_delta += balance::EVENT_FLOODING_MOVEMENT_DELTA;
                }
                SeasonalEvent::Drought => {
                    m.food_production_pct += balance::EVENT_DROUGHT_FOOD_PCT;
                    m.food_scarcity_shift += balance::EVENT_DROUGHT_SCARCITY_SHIFT;
                }
                SeasonalEvent::Heatwave => {
                    m.unit_movement_delta += balance::EVENT_HEATWAVE_MOVEMENT_DELTA;
                    m.military_food_consumption_pct += balance::EVENT_HEATWAVE_MILITARY_FOOD_PCT;
                }
                SeasonalEvent::BountifulHarvest => {
                    m.food_production_pct += balance::EVENT_BOUNTIFUL_HARVEST_FOOD_PCT;
                    m.wood_production_pct += balance::EVENT_BOUNTIFUL_HARVEST_WOOD_PCT;
                    m.food_scarcity_shift += balance::EVENT_BOUNTIFUL_HARVEST_SCARCITY_SHIFT;
                }
                SeasonalEvent::PoorHarvest => {
                    m.food_production_pct += balance::EVENT_POOR_HARVEST_FOOD_PCT;
                    m.wood_production_pct += balance::EVENT_POOR_HARVEST_WOOD_PCT;
                    m.food_scarcity_shift += balance::EVENT_POOR_HARVEST_SCARCITY_SHIFT;
                }
                SeasonalEvent::MildWinter => {
                    m.food_production_pct += balance::EVENT_MILD_WINTER_FOOD_PCT;
                    m.military_food_consumption_pct += balance::EVENT_MILD_WINTER_CONSUMPTION_PCT;
                    m.civilian_food_consumption_pct += balance::EVENT_MILD_WINTER_CONSUMPTION_PCT;
                    m.unit_movement_delta += balance::EVENT_MILD_WINTER_MOVEMENT_DELTA;
                    m.food_scarcity_shift += balance::EVENT_MILD_WINTER_SCARCITY_SHIFT;
                }
                SeasonalEvent::HarshWinter => {
                    m.food_production_pct += balance::EVENT_HARSH_WINTER_FOOD_PCT;
                    m.military_food_consumption_pct += balance::EVENT_HARSH_WINTER_CONSUMPTION_PCT;
                    m.civilian_food_consumption_pct += balance::EVENT_HARSH_WINTER_CONSUMPTION_PCT;
                    m.food_scarcity_shift += balance::EVENT_HARSH_WINTER_SCARCITY_SHIFT;
                    m.robber_spawn_chance = balance::HARSH_WINTER_ROBBER_SPAWN_CHANCE;
                    m.robber_cap_bonus = balance::HARSH_WINTER_ROBBER_CAP_BONUS;
                }
                SeasonalEvent::Blizzard => {
                    m.food_production_pct += balance::EVENT_BLIZZARD_FOOD_PCT;
                    m.construction_cost_pct += balance::EVENT_BLIZZARD_CONSTRUCTION_PCT;
                    m.food_scarcity_shift += balance::EVENT_BLIZZARD_SCARCITY_SHIFT;
                }
            }
        }

        m.food_production_pct =
            m.food_production_pct.clamp(balance::MIN_PRODUCTION_DELTA_PCT, balance::MAX_PRODUCTION_DELTA_PCT);
        m.wood_production_pct =
            m.wood_production_pct.clamp(balance::MIN_PRODUCTION_DELTA_PCT, balance::MAX_PRODUCTION_DELTA_PCT);
        m.construction_cost_pct = m
            .construction_cost_pct
            .clamp(balance::MIN_CONSTRUCTION_COST_DELTA_PCT, balance::MAX_CONSTRUCTION_COST_DELTA_PCT);
        m.military_food_consumption_pct = m
            .military_food_consumption_pct
            .clamp(balance::MIN_CONSUMPTION_DELTA_PCT, balance::MAX_CONSUMPTION_DELTA_PCT);
        m.civilian_food_consumption_pct = m
            .civilian_food_consumption_pct
            .clamp(balance::MIN_CONSUMPTION_DELTA_PCT, balance::MAX_CONSUMPTION_DELTA_PCT);
        m
    }

    /// Seasonal bank exchange rate (`give` units for `1` unit of `get`), guaranteed
    /// to be `>= MIN_EXCHANGE_RATE (2)` so circular trading is never profitable.
    pub fn bank_exchange_rate(&self, give: Resource, get: Resource) -> u32 {
        let base = balance::BANK_TRADE_RATE as i32;
        let delta = if get == Resource::Food {
            self.food_scarcity_shift
        } else if give == Resource::Food {
            -self.food_scarcity_shift
        } else {
            0
        };
        (base + delta).clamp(balance::MIN_EXCHANGE_RATE as i32, balance::MAX_BANK_EXCHANGE_RATE as i32) as u32
    }

    /// Seasonal active-Market exchange rate (`give` units for `1` unit of `get`),
    /// always `>= MIN_EXCHANGE_RATE (2)` and `<= bank_exchange_rate(give, get)`.
    pub fn market_exchange_rate(&self, give: Resource, get: Resource) -> u32 {
        let base = balance::MARKET_TRADE_RATE as i32;
        let delta = if get == Resource::Food {
            self.food_scarcity_shift.max(0)
        } else if give == Resource::Food {
            (-self.food_scarcity_shift).max(0)
        } else {
            0
        };
        let rate =
            (base + delta).clamp(balance::MIN_EXCHANGE_RATE as i32, balance::MAX_MARKET_EXCHANGE_RATE as i32) as u32;
        rate.min(self.bank_exchange_rate(give, get)).max(balance::MIN_EXCHANGE_RATE)
    }

    /// Production percentage delta for `resource`.
    pub const fn production_pct_for(&self, resource: Resource) -> i32 {
        match resource {
            Resource::Food => self.food_production_pct,
            Resource::Wood => self.wood_production_pct,
            Resource::Stone | Resource::Iron | Resource::Mana => 0,
        }
    }

    /// Applies seasonal production modifier to `base` units of `resource`.
    pub const fn apply_production(&self, resource: Resource, base: u32) -> u32 {
        balance::apply_production_pct(base, self.production_pct_for(resource))
    }

    /// Applies seasonal construction cost modifier to a base building/road cost.
    pub fn apply_construction_cost(&self, base: Resources) -> Resources {
        balance::apply_construction_cost_pct(base, self.construction_cost_pct)
    }

    /// Applies seasonal Food consumption modifier to a unit's base upkeep.
    pub fn apply_unit_upkeep(&self, base: Resources, is_military: bool) -> Resources {
        if base.food == 0 {
            return base;
        }
        let delta = if is_military {
            self.military_food_consumption_pct
        } else {
            self.civilian_food_consumption_pct
        };
        let mut out = base;
        out.food = balance::apply_upkeep_pct(base.food, delta);
        out
    }

    /// Applies seasonal Food consumption modifier to a special building's base upkeep.
    pub fn apply_building_upkeep(&self, base: Resources, is_military_spawner: bool) -> Resources {
        if base.food == 0 {
            return base;
        }
        let delta = if is_military_spawner {
            self.military_food_consumption_pct
        } else {
            self.civilian_food_consumption_pct
        };
        let mut out = base;
        out.food = balance::apply_upkeep_pct(base.food, delta);
        out
    }

    /// Effective movement / AP for a unit with `base_ap` (clamped to minimum 1).
    pub const fn apply_unit_movement(&self, base_ap: u32) -> u32 {
        let adjusted = base_ap as i32 + self.unit_movement_delta;
        if adjusted < balance::MIN_UNIT_MOVEMENT as i32 {
            balance::MIN_UNIT_MOVEMENT
        } else {
            adjusted as u32
        }
    }

    /// Faction-aware movement / AP for a unit under `(season, faction)`:
    /// - Humans gain Summer `+1 MP` and suffer Winter `-1 MP` (plus active weather events).
    /// - Undead ignore Winter `-1 MP` slowdowns and suffer Summer `-1 MP` under High Sun.
    pub const fn apply_unit_movement_for(&self, base_ap: u32, season: Season, faction: Faction) -> u32 {
        let delta = match (faction, season) {
            (Faction::Human, _) => self.unit_movement_delta,
            (Faction::Undead, Season::Summer) => balance::SUMMER_UNDEAD_MOVEMENT_DELTA,
            (Faction::Undead, Season::Winter) => 0,
            (Faction::Undead, _) => self.unit_movement_delta,
        };
        let adjusted = base_ap as i32 + delta;
        if adjusted < balance::MIN_UNIT_MOVEMENT as i32 {
            balance::MIN_UNIT_MOVEMENT
        } else {
            adjusted as u32
        }
    }

    /// Effective local recruitment capacity for a building with `base_capacity`.
    pub const fn apply_recruitment_capacity(&self, base_capacity: u32) -> u32 {
        balance::apply_capacity_pct(base_capacity, self.recruitment_capacity_pct)
    }

    /// Faction-aware local recruitment capacity:
    /// - Humans receive the Spring `+25%` capacity surge.
    /// - Undead military spawners receive `+1` capacity during Winter (and no Spring surge).
    pub const fn apply_recruitment_capacity_for(
        &self,
        base_capacity: u32,
        season: Season,
        faction: Faction,
        is_military: bool,
    ) -> u32 {
        if base_capacity == 0 {
            return 0;
        }
        match faction {
            Faction::Human => self.apply_recruitment_capacity(base_capacity),
            Faction::Undead => {
                if is_military && matches!(season, Season::Winter) {
                    base_capacity + balance::UNDEAD_WINTER_CAPACITY_BONUS
                } else {
                    base_capacity
                }
            }
        }
    }
}

/// Authoritative global seasonal state stored on [`Game`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonState {
    #[serde(default)]
    pub current: Season,
    /// Full rounds completed in the current season (`0` on the first round of the season).
    #[serde(default)]
    pub rounds_elapsed: u32,
    /// Authoritative hidden season duration in rounds (`4..=8`).
    /// Redacted to `None` in client views so players cannot read the exact remaining duration.
    #[serde(default)]
    pub duration: Option<u32>,
    /// True when the next seasonal transition is approaching (within `SEASON_APPROACHING_ROUNDS`).
    #[serde(default)]
    pub approaching: bool,
    /// Currently active randomized seasonal event, if any.
    #[serde(default)]
    pub active_event: Option<ActiveSeasonalEvent>,
    /// Number of season transitions that have occurred since the match began.
    #[serde(default)]
    pub cycle_index: u32,
    /// When `true` (used by tutorials/scenarios), season progression and random seasonal events are paused.
    #[serde(default)]
    pub locked: bool,
}

impl Default for SeasonState {
    fn default() -> Self {
        SeasonState {
            current: Season::Spring,
            rounds_elapsed: 0,
            duration: Some(balance::SEASON_DEFAULT_DURATION),
            approaching: false,
            active_event: None,
            cycle_index: 0,
            locked: false,
        }
    }
}

impl SeasonState {
    /// Initializes Spring with an authoritative random duration in `SEASON_MIN_ROUNDS..=SEASON_MAX_ROUNDS`.
    pub fn new(rng: &mut Rng) -> Self {
        let duration = draw_season_duration(rng);
        SeasonState {
            current: Season::Spring,
            rounds_elapsed: 0,
            duration: Some(duration),
            approaching: duration <= balance::SEASON_APPROACHING_ROUNDS,
            active_event: None,
            cycle_index: 0,
            locked: false,
        }
    }

    /// Active seasonal modifiers for the current season and any active event.
    pub fn modifiers(&self) -> SeasonalModifiers {
        SeasonalModifiers::compute(self.current, self.active_event.map(|e| e.event))
    }

    /// Next season in the global cycle.
    pub const fn next_season(&self) -> Season {
        self.current.next()
    }

    /// Redacts the hidden exact duration before sending state to clients.
    pub fn hide_duration(&mut self) {
        self.duration = None;
    }
}

/// Clear pre-attrition starvation warning exposed via authoritative HUD queries.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StarvationWarning {
    /// Units will suffer starvation HP damage on the player's next turn unless Food is acquired.
    Immediate { starving_units: u32, food_shortfall: u32 },
    /// Food reserves are draining toward starvation within `turns_until_shortage` turns.
    Approaching { turns_until_shortage: u32, at_risk_units: u32 },
    /// Winter is approaching and current Food output/reserves will not sustain units once Winter begins.
    WinterRisk { at_risk_units: u32, projected_winter_deficit: i32 },
}

pub(super) fn draw_season_duration(rng: &mut Rng) -> u32 {
    let span = (balance::SEASON_MAX_ROUNDS - balance::SEASON_MIN_ROUNDS + 1) as usize;
    balance::SEASON_MIN_ROUNDS + rng.below(span) as u32
}

fn draw_event_duration(rng: &mut Rng, max_allowed: u32) -> u32 {
    let min = balance::SEASONAL_EVENT_MIN_ROUNDS.min(max_allowed).max(1);
    let max = balance::SEASONAL_EVENT_MAX_ROUNDS.min(max_allowed).max(min);
    let span = (max - min + 1) as usize;
    min + rng.below(span) as u32
}

impl Game {
    /// Active global seasonal modifiers (current season + active seasonal event).
    pub fn seasonal_modifiers(&self) -> SeasonalModifiers {
        self.season.modifiers()
    }

    /// Redacts hidden server-only secrets (unrevealed items AND hidden season duration)
    /// before shipping a `Game` snapshot to clients.
    pub fn redact_for_client(&mut self) {
        self.hide_items();
        self.season.hide_duration();
    }

    /// Sets the season directly (useful for scenarios and tests); clears any event from another season.
    pub fn set_season(&mut self, season: Season, duration: u32) {
        self.season.current = season;
        self.season.rounds_elapsed = 0;
        self.season.duration = Some(duration.max(1));
        self.season.approaching = duration <= balance::SEASON_APPROACHING_ROUNDS;
        if self.season.active_event.is_some_and(|ev| ev.event.season() != season) {
            self.season.active_event = None;
        }
    }

    /// Activates a specific seasonal event immediately for `duration` rounds (authoritative / testing helper).
    pub fn start_seasonal_event(&mut self, event: SeasonalEvent, duration: u32) {
        let dur = duration.max(1);
        self.season.active_event = Some(ActiveSeasonalEvent {
            event,
            started_round: self.round,
            rounds_remaining: dur,
            total_rounds: dur,
        });
        self.log(Event::SeasonalEventStarted { event, season: self.season.current, duration: dur });
    }

    /// Locks the match to a calm, fixed season with no seasonal transitions or random weather events
    /// (useful for tutorials and story scenarios with fixed weather).
    pub fn lock_season(&mut self, season: Season) {
        self.season.current = season;
        self.season.rounds_elapsed = 0;
        self.season.duration = Some(u32::MAX / 2);
        self.season.approaching = false;
        self.season.active_event = None;
        self.season.locked = true;
    }

    /// Advances the global season clock and seasonal events at the end of a full round.
    pub(super) fn advance_season(&mut self, rng: &mut Rng) {
        if self.season.locked {
            return;
        }
        let next_round = self.round + 1;
        let dur = self.season.duration.unwrap_or(balance::SEASON_DEFAULT_DURATION).max(1);
        self.season.rounds_elapsed += 1;

        if self.season.rounds_elapsed >= dur {
            // Expire any lingering event from the ending season.
            if let Some(ev) = self.season.active_event.take() {
                self.log(Event::SeasonalEventEnded { event: ev.event });
            }
            let from = self.season.current;
            let to = from.next();
            if from == Season::Winter {
                for b in self.buildings.iter_mut().flatten() {
                    b.cold = false;
                    b.winter_unfunded_turns = 0;
                }
            }
            let next_dur = draw_season_duration(rng);
            self.season.current = to;
            self.season.rounds_elapsed = 0;
            self.season.duration = Some(next_dur);
            self.season.approaching = next_dur <= balance::SEASON_APPROACHING_ROUNDS;
            self.season.cycle_index += 1;
            self.log(Event::SeasonChanged { from, to, round: next_round });
            self.maybe_trigger_seasonal_event(next_round, next_dur, rng);
            return;
        }

        // Tick any active event within the continuing season.
        if let Some(mut ev) = self.season.active_event {
            ev.rounds_remaining = ev.rounds_remaining.saturating_sub(1);
            if ev.rounds_remaining == 0 {
                self.season.active_event = None;
                self.log(Event::SeasonalEventEnded { event: ev.event });
            } else {
                self.season.active_event = Some(ev);
            }
        }

        // Communicate approaching transition once remaining rounds reach the warning threshold.
        let remaining = dur.saturating_sub(self.season.rounds_elapsed);
        let was_approaching = self.season.approaching;
        self.season.approaching = remaining <= balance::SEASON_APPROACHING_ROUNDS;
        if !was_approaching && self.season.approaching {
            self.log(Event::SeasonApproaching {
                current: self.season.current,
                next: self.season.current.next(),
            });
        }

        // Occasional randomized seasonal event if none is active and enough season remains.
        if self.season.active_event.is_none() && remaining >= balance::SEASONAL_EVENT_MIN_ROUNDS {
            self.maybe_trigger_seasonal_event(next_round, remaining, rng);
        }
    }

    fn maybe_trigger_seasonal_event(&mut self, started_round: u32, remaining_season_rounds: u32, rng: &mut Rng) {
        let (num, den) = balance::SEASONAL_EVENT_CHANCE;
        if remaining_season_rounds == 0 || !rng.chance(num, den) {
            return;
        }
        let pool = self.season.current.possible_events();
        let Some(event) = rng.pick(pool) else { return };
        let duration = draw_event_duration(rng, remaining_season_rounds);
        self.season.active_event = Some(ActiveSeasonalEvent {
            event,
            started_round,
            rounds_remaining: duration,
            total_rounds: duration,
        });
        self.log(Event::SeasonalEventStarted { event, season: self.season.current, duration });
    }
}
