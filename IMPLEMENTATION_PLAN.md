# King's Cove — Technical Architecture & Implementation Plan (`IMPLEMENTATION_PLAN.md`)

> **Companion documents:** [GAME_DESIGN.md](GAME_DESIGN.md) (authoritative rules) and [AGENT_LANES.md](AGENT_LANES.md) (parallel worktree assignments & merge order).

---

## 1. Repository Baseline & Architectural Diagnosis

The workspace (`Cargo.toml`, Rust 2024 edition) consists of four crates:

| Crate | Current Size | Role | Refactor Impact |
|---|---:|---|---|
| `engine` (`kings-cove-engine`) | 6,624 LOC (11 files) | Deterministic rules, board topology, RNG, AI bots, tournament bracket math. Sole dep: `serde`. | **High** — Core modular refactor, new subsystems, authoritative query API, bot updates. |
| `protocol` (`kings-cove-protocol`) | 442 LOC (1 file) | HTTP/JSON DTOs embedding `Game`, `Action`, `Settings`, `TournamentConfig`. | **Low** — Thin compatibility pass; `MatchView` continues carrying redacted `Game`. |
| `server` (`kings-cove-server`) | 4,514 LOC (8 files) | HTTP server, long-polling, persistence (`kings-cove-data.json`, SQLite accounts), bots, practice mode, tournaments. | **Medium** — Update `practice.rs`, undo/bot hooks, save schema versioning, and tests. |
| `app` (`kings-cove-app`) | 17,887 LOC (16 src + 7 tests) | Native Shell (`nsh-core`) canvas client, HUD, sheets, trade UI, FX, audio. | **High** — Phase 4 board-first UX refactor & removal of all duplicated rules. |

### Key Structural Pain Points Identified in Audit

1. **Monolithic `engine/src/game.rs` (3,854 lines):** All buildings, territory, harvesting, combat, spells, items, trades, queries, and turn resolution live in one file. Parallel agents cannot safely edit it concurrently without severe merge conflicts.
2. **No structured query/projection layer:** `Game` exposes low-level booleans/vectors (`can_*`, `*_spots`), forcing `app` to reconstruct blockers, costs, combat previews, cooldowns, and economy info ad-hoc.
3. **Widespread rule duplication & stale v1 drift in `app/src/`:**
   - Legal-action / blocker checks duplicated in `hud.rs` (`item_blocker`, `spell_blocker`, `tray_unit_actions`), `trade.rs`, `sheets.rs` (`mage_upgrade`, `raid_picker`), `board.rs` (`options`, `resolve_tap`).
   - Combat/ward outcome calculation duplicated in `rules.rs` (`attack_outcome`, `ward_outcome`).
   - Mana cooldown math duplicated in 7 places (`hud.rs`, `nudge.rs`, `state.rs`); hardcoded prose numbers in `rules.rs`/`hud.rs`.
   - Dead v1 dice artifacts (`FxKind::Dice`, `art::die`, `Cue::Dice`, `"roll the dice"` turn subtitle, `dice_hidden`/`dice_until`, `AnimKind::SwapJuggle`/`BanditGlint`).
4. **Server/engine coupling hazards:**
   - `server/src/practice.rs` directly mutates private-style `Game` internals (`cards.villagers`, `buildings`, `units`, `next_piece_id`) and causes a `Match.settings` mismatch with `Game`.
   - `Game.tile_buildings` uses `#[serde(default)]` (empty `Vec`), which panics if a legacy save without `tile_buildings` is loaded.
   - `Match::play_bots` (`server/src/lib.rs`) lacks the `MAX_BOT_STEPS` guard present in `Pod::play_bots` (`server/src/tournament.rs`).

---

## 2. Target Architecture

### 2.1 Engine Modular Decomposition (`engine/src/`)

Before Phase 2 parallel lanes launch, `engine/src/game.rs` is decomposed into cohesive subsystem modules so each agent lane owns distinct files with minimal shared surface:

```text
engine/src/
├── lib.rs              # Flat public re-exports (coordinator-owned)
├── types.rs            # IDs (incl. RecurringTradeId), Resource (5 incl. Mana), Resources (5-field), SignedResources
├── rng.rs              # Deterministic SplitMix64 RNG (unchanged)
├── balance.rs          # Single authoritative source of ALL balance constants & lookup tables
├── board.rs            # Hex topology + Town (3-tile) & Castle (6-tile) influence geometry helpers
├── contracts.rs        # Shared query/projection/legal-action DTOs consumed by UI, bot, and tests
├── queries.rs          # Board-first contextual query implementation (Tile/Vertex/Edge/Unit context, CombatPreview, HUD summary)
├── game/
│   ├── mod.rs          # Game struct, Action, Event, RuleError, Phase, schema_version, apply() router, turn/round lifecycle driver
│   ├── economy.rs      # Lane 2A: distributed harvest, rich/ring/bounty modifiers, upkeep, deficit resolution, economy_projection()
│   ├── territory.rs    # Lane 2B: settlement influence, local unlocks, overlap, support loss/restoration, production rings, road rules
│   ├── military.rs     # Lane 3A: direct recruitment, recruitment timing, flexible combat matrix, final-settlement defense, elimination, conquest victory, repair, blockade
│   ├── magic.rs        # Lane 3B: Castle mana gen, shared mana spending, global & mage spells, Mage XP upgrades, summon upkeep/dismissal
│   ├── commerce.rs     # Lane 3C: Market 2:1 / Bank 4:1 exchange, immediate player trades, recurring trade proposals/cancellation/atomic settlement
│   └── exploration.rs  # Retained items (updated Recruit/ManaCrystal), relic banking/dropping, bandits, neutral structures
├── bot.rs              # Heuristic AI consuming engine queries & new actions
└── tournament.rs       # Multi-round bracket planner (minimal changes)
```

### 2.2 Engine–Server–Client Boundary

- **`engine` is the sole authority for rules, queries, and previews.**
- **`protocol`** remains thin: `MatchView` continues embedding `Option<Game>` (redacted via `Game::hide_items()`). No gameplay types are duplicated in `protocol`.
- **`server`** executes `Game::apply` authoritatively, runs bots, enforces undo eligibility via engine helpers, and persists versioned snapshots.
- **`app`** links `kings-cove-engine` **strictly as a read-only query & optimistic-prediction library**:
  - Every contextual menu, cost badge, blocker message, combat HP preview, influence overlay, economy breakdown, and end-turn readiness hint is obtained by calling `kings_cove_engine::queries::*` on `MatchView.game`.
  - `app/src/rules.rs` is reduced to pure UI copy/glossary formatting parameterized directly from `kings_cove_engine::balance` (zero duplicated math or legality checks).

---

## 3. Shared Contracts Specification

These contracts are frozen during Coordinator Pre-flight commits before Phase 2 and Phase 3 parallel lanes branch. Agents **must not** unilaterally alter these signatures; any needed adjustment goes through the Contract Escalation Protocol in [AGENT_LANES.md](AGENT_LANES.md).

### 3.1 Core State Types (`types.rs`, `game/mod.rs`)

```rust
// engine/src/types.rs
pub struct RecurringTradeId(pub u32); // Copy, Clone, Debug, Eq, Ord, Serialize, Deserialize

pub enum Resource { Wood, Stone, Food, Iron, Mana }
impl Resource {
    pub const ALL: [Resource; 5] = [Wood, Stone, Food, Iron, Mana];
    pub const TRADEABLE: [Resource; 4] = [Wood, Stone, Food, Iron];
    pub const fn is_tradeable(self) -> bool { !matches!(self, Resource::Mana) }
}

pub struct Resources {
    pub wood: u32,
    pub stone: u32,
    pub food: u32,
    pub iron: u32,
    #[serde(default)]
    pub mana: u32,
}

/// Signed delta for net income and trade balance projections.
pub struct ResourceDelta {
    pub wood: i32,
    pub stone: i32,
    pub food: i32,
    pub iron: i32,
    pub mana: i32,
}
```

```rust
// engine/src/game/mod.rs — State Additions & Changes
pub enum TileBuildingKind { Market, Armory, Tower, Arcanum, Siegeworks }

pub enum InactiveReason { NoInfluence, Unfunded }

pub struct TileBuilding {
    pub owner: PlayerId,
    pub kind: TileBuildingKind,
    pub hp: u32,
    pub inactive: Option<InactiveReason>, // None == Active
    pub recruited_this_turn: bool,        // Reset in begin_turn
    // REMOVED: pub garrisoned: bool
}

pub struct Building {
    pub owner: PlayerId,
    pub kind: BuildingKind,               // Outpost | Town | City (Castle)
    pub hp: u32,
    pub recruited_this_turn: bool,        // For Town/Castle Villager recruitment
    pub final_stand_granted: bool,        // Ensures +2 bonus HP triggers at most once
}

pub enum UnitDeficit { Starving, EquipmentDegraded, Disrepair, ManaCollapse }

pub struct Unit {
    pub id: UnitId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub tile: TileId,
    pub hp: u32,
    pub ap: u32,
    pub relics: u32,
    pub blockade: Option<Blockade>,
    pub mage_branch: Option<MageBranch>,
    pub mage_level: u8,
    pub cast_this_turn: bool,
    pub summoner: Option<UnitId>,
    pub equipment_degraded: bool,         // Active for current turn when Iron upkeep unpaid
    // REMOVED: pub spell_ready_round: u32
}

pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub resources: Resources,             // Includes .mana
    pub xp: u32,
    pub banked_relics: u32,
    pub scrolls: Vec<Spell>,
    pub forfeited: bool,
    pub eliminated: bool,                 // NEW: true when last corner building destroyed
    // REMOVED: cards: Cards, conquest_vp: u32, mana_ready_round: u32
}

pub struct RecurringTrade {
    pub id: RecurringTradeId,
    pub party_a: PlayerId,                // Proposer
    pub party_b: PlayerId,                // Acceptor
    pub a_gives: Resources,
    pub b_gives: Resources,
    pub created_round: u32,
}

pub struct RecurringTradeProposal {
    pub from: PlayerId,
    pub to: PlayerId,
    pub give: Resources,
    pub want: Resources,
}

pub enum VictoryReason { VictoryPoints, LastSurvivor }

pub enum Phase {
    Setup { step: usize, placing: SetupPlacing },
    Playing,
    Finished { winner: PlayerId, reason: VictoryReason },
}

// Game struct additions / removals:
// + pub schema_version: u32,
// + pub recurring_trades: Vec<RecurringTrade>,
// + pub pending_recurring_trade: Option<RecurringTradeProposal>,
// + pub next_recurring_trade_id: u32,
// - REMOVED: pub market: Option<Market>
```

### 3.2 Commands (`Action`), Errors (`RuleError`), and Events (`Event`)

#### `Action` Diff
- **Added:**
  - `Recruit { kind: UnitKind, source: RecruitSource, tile: TileId }` where `RecruitSource` is `Settlement(VertexId) | TileBuilding(TileId)`
  - `ProposeRecurringTrade { to: PlayerId, give: Resources, want: Resources }`
  - `AcceptRecurringTrade`
  - `DeclineRecurringTrade`
  - `CancelRecurringTrade { id: RecurringTradeId }`
- **Retained:** `SetupBuilding`, `SetupRoad`, `BuildRoad`, `BuildOutpost`, `UpgradeTown`, `UpgradeCity`, `BuildTileBuilding`, `MoveUnit`, `Attack`, `Repair`, `UpgradeMage`, `LayBlockade`, `LiftBlockade`, `CastSpell`, `CastMageSpell`, `ProposeTrade`, `CancelTrade`, `AcceptTrade`, `DeclineTrade`, `CounterTrade`, `ConfirmTrade`, `TradeWithBank`, `EndTurn`, `Forfeit`.
- **Removed:** `BuyVillager`, `Deploy`, `ConvertUnit`, `RaidSettlement`.

#### `RuleError` Diff
- **Added:** `InsufficientMana`, `BuildingInactive(InactiveReason)`, `AlreadyRecruitedThisTurn`, `LocalUnlockRequired`, `RequiresActiveMarket`, `RecurringTradeAlreadyPending`, `NoPendingRecurringTrade`, `NoSuchRecurringTrade`, `NonTradeableResource`, `PlayerEliminated`.
- **Removed:** `NoCard`, `NotNextToYourTown`, `ManaEmpty`, `RequiresCastle`, `LastSettlementProtected`, `CannotConvert`.

#### `Event` Diff (Deterministic Ordering Preserved)
- **Added:**
  - `ManaGenerated { player, castles, amount }`
  - `UpkeepPaid { player, resources: Resources }`
  - `TileBuildingStatusChanged { tile, owner, kind, inactive: Option<InactiveReason> }`
  - `UnitUpkeepDeficit { unit, owner, deficit: UnitDeficit, damage: u32 }`
  - `UnitRecruited { unit, owner, kind, source: RecruitSource, tile }`
  - `FinalStandActivated { vertex, owner, bonus_hp: u32 }`
  - `PlayerEliminated { player, by: Option<PlayerId> }`
  - `RecurringTradeProposed { from, to, give, want }`
  - `RecurringTradeDeclined { from, to }`
  - `RecurringTradeEstablished { id, party_a, party_b, a_gives, b_gives }`
  - `RecurringTradeSettled { id, party_a, party_b, a_gives, b_gives }`
  - `RecurringTradeSkipped { id, reason: RecurringSkipReason }`
  - `RecurringTradeCancelled { id, by: Option<PlayerId> }`
- **Updated:** `Won { winner, reason: VictoryReason }`, `Produced` (now includes breakdown metadata or per-tile aggregate reflecting distributed harvest + rich + ring + bounty).
- **Removed:** `RingPaid`, `CardBought`, `Deployed`, `UnitConverted`, `TowerGarrisoned`, `SettlementRaided`, `RoadCollapsed` *(pending Edge Case #8)*, `MarketOpened`.

### 3.3 Authoritative Engine Queries & Legal-Action Contracts (`contracts.rs`, `queries.rs`)

The UI and bots consume these read-only engine projections instead of computing rules locally:

```rust
// engine/src/contracts.rs
pub enum BlockerReason {
    NotYourTurn,
    SetupInProgress,
    InsufficientResources { shortfall: Resources },
    InsufficientMana { need: u32, have: u32 },
    NoLocalInfluence { required_tier: BuildingKind },
    BuildingInactive(InactiveReason),
    AlreadyRecruitedThisTurn,
    NoValidTarget,
    TileOccupied,
    SettlementTooClose,
    NotConnected,
    UnitExhausted,
    AlreadyCastThisTurn,
    NotEnoughXp { need: u32, have: u32 },
    MageMaxLevel,
    RequiresActiveMarket,
    ClearUnitFirst,
    Rule(RuleError),
}

pub struct ActionOption<A> {
    pub action: A,
    pub cost: Resources,
    pub available: bool,
    pub blocker: Option<BlockerReason>,
}

pub struct EconomyProjection {
    pub stockpile: Resources,
    pub production: ProductionBreakdown,    // settlements (per tile), ring bonuses, castle mana, structures
    pub recurring_trades: Vec<RecurringTradeProjection>, // expected settle vs expected skip
    pub upkeep: UpkeepBreakdown,            // per special building + per unit
    pub net_income: ResourceDelta,
    pub projected_stockpile: Resources,
    pub projected_inactive_buildings: Vec<TileId>,
    pub projected_unit_deficits: Vec<(UnitId, Vec<UnitDeficit>)>,
}

pub struct InfluenceSummary {
    pub tile: TileId,
    pub owner_tiers: Vec<(PlayerId, BuildingKind)>, // Highest tier (Town or City) per influencing player
    pub unlocked_for_viewer: Vec<TileBuildingKind>,
    pub ring_owner: Option<PlayerId>,
}

pub struct CombatPreview {
    pub attacker: UnitId,
    pub target: Target,
    pub damage: u32,
    pub target_hp_before: u32,
    pub target_hp_after: u32,
    pub destroys_target: bool,
    pub eliminates_player: Option<PlayerId>,
    pub final_stand_reduction: u32,
    pub attacker_degraded: bool,
    pub xp_gained: u32,
}

pub struct TileContext { /* tile metadata, influence, special building status, build/recruit options, unit summary */ }
pub struct VertexContext { /* settlement stats, upgrade option + yield delta, recruit villager option, build outpost option */ }
pub struct EdgeContext { /* road status, build road option */ }
pub struct UnitContext { /* unit stats, deficit badges, move/attack(with CombatPreview)/repair/blockade/spell/upgrade options, has_remaining_actions */ }
pub struct PlayerHudSummary {
    pub economy: EconomyProjection,
    pub show_mana: bool,                    // true iff player has Castle, Mana > 0, Arcanum, or Mage
    pub bank_rates: [(Resource, u32); 4],   // 2 or 4 for Wood/Stone/Food/Iron
    pub has_active_market: bool,
    pub can_propose_recurring_trade: bool,
    pub has_meaningful_actions: bool,       // Authoritative End-Turn readiness signal!
    pub points: u32,
    pub victory_points: u32,
}
```

### 3.4 Turn Lifecycle Hook Boundaries (`game/mod.rs`)

`game/mod.rs` owns the top-level `begin_turn` and `end_round` orchestrators and delegates each step to one lane's module function:

```text
begin_turn(player, rng):
  1. game::mod        -> set current, clear immediate trade, emit TurnStarted, reset per-turn flags
  2. economy::harvest_turn(self, player, rng)          // Lane 2A (reads territory::ring_owner & magic::castle_mana)
  3. economy::resolve_upkeep(self, player)             // Lane 2A (calls military/magic unit-death & territory active checks)
  4. military::fire_active_towers(self, player)        // Lane 3A (reads TileBuilding.inactive.is_none())

end_round(rng):
  1. commerce::settle_recurring_trades(self)           // Lane 3C
  2. exploration::advance_bandits_and_items(self, rng) // Preserved exploration module
  3. magic::expire_enchantments(self)                  // Lane 3B
  4. military::tick_blockades(self)                    // Lane 3A
  5. game::mod        -> emit RoundEnded, increment round
```

---

## 4. Centralized Balance Architecture (`engine/src/balance.rs`)

All numeric parameters live in `engine/src/balance.rs`, organized into clearly demarcated sections so lanes never collide and Phase 5 balance tuning edits only one file:

1. **Victory & Map Settings** (`VICTORY_POINT_GOALS`, `TOWN_POINTS`, `CITY_POINTS`, `SHRINE_POINTS`, `RELIC_POINTS`, map sizes, structure densities)
2. **Economy Parameters** (`STARTING_RESOURCES`, `OUTPOST_YIELD = 1`, `TOWN_YIELD = 2`, `CASTLE_YIELD = 3`, `RICH_TILE_MULTIPLIER`, `RING_PRODUCTION_BONUS`, building/unit upkeep functions `unit_upkeep(UnitKind) -> Resources` and `tile_building_upkeep(TileBuildingKind) -> Resources`, starvation/collapse damage constants)
3. **Territory & Building Costs/HP** (`ROAD_COST`, `OUTPOST_COST`, `TOWN_UPGRADE_COST`, `CASTLE_UPGRADE_COST`, `MARKET_COST`, `ARMORY_COST`, `TOWER_COST`, `ARCANUM_COST`, `SIEGEWORKS_COST`, building HP constants)
4. **Military & Combat Matrix** (`unit_recruit_cost(UnitKind)`, unit HP/AP, `combat_damage(UnitKind, CombatTargetClass) -> u32`, `FINAL_SETTLEMENT_BONUS_HP`, `FINAL_SETTLEMENT_DAMAGE_REDUCTION`, `TOWER_DAMAGE`, `REPAIR_AMOUNT`)
5. **Magic Parameters** (`CASTLE_MANA_INCOME`, `spell_mana_cost(Spell) -> u32`, spell damage/heal/duration constants, `MAGE_LV2_XP`, `MAGE_LV3_XP`, `MANA_CRYSTAL_FIND`)
6. **Commerce Parameters** (`BANK_TRADE_RATE = 4`, `MARKET_TRADE_RATE = 2`)
7. **Exploration Parameters** (`ITEMS_PER_PLAYER`, `ITEM_ROUNDS`, `ITEM_WEIGHTS`, bandit/structure constants)

---

## 5. Obsolete Code & Duplicated Rule Elimination Matrix

| Legacy Concept | Engine Locations to Remove / Refactor | Server / Protocol / App Locations to Remove / Refactor |
|---|---|---|
| Random 1-tile harvest & Round-1 skip | `game.rs:3492-3547` (`rng.pick`, `round >= 2`) | `app/tests/roll_gains.rs` (update for Round 1 distributed harvest) |
| Legacy ring VP, flat payout, territory expansion | `balance.rs` (`RING_POINTS`, `RING_INCOME`), `game.rs:1648, 1759-1764, 3550-3561` (`Event::RingPaid`) | `app/src/state.rs:2676-2709`, `app/src/hud.rs:624, 2747`, `app/src/rules.rs:140` |
| Kingdom-wide Castle building gate | `game.rs:1777` (`RequiresCastle`), `tile_building_zone` | `app/src/hud.rs:1404, 1446, 1618, 1757` (`special_lock_banner`) |
| Villager cards, deploy, conversion, tower garrison | `game.rs` (`Cards`, `BuyVillager`, `Deploy`, `ConvertUnit`, `TileBuilding.garrisoned`, `CardBought`, `UnitConverted`, `TowerGarrisoned`), `balance.rs` (`*_CONVERT_COST`, `VILLAGER_CARD_COST`) | `server/src/practice.rs:42`, `app/src/hud.rs:1004-1030, 1280`, `app/src/board.rs:297`, `app/src/nudge.rs:29,51` |
| Last-settlement invulnerability & Ram Raid | `game.rs` (`LastSettlementProtected`, `RaidSettlement`, `SettlementRaided`, `raid_targets`), `balance.rs` (`RAM_RAID_STEAL`) | `app/src/sheets.rs:384-462` (`raid_picker`), `app/src/state.rs` (`raid_picker`), `app/src/board.rs` (`Tap::Raid`) |
| Conquest VP on Castle destruction | `game.rs` (`Player.conquest_vp`), `balance.rs` (`CONQUEST_POINTS`) | `app/src/rules.rs:495`, `app/src/hud.rs` (VP display) |
| Spell cooldowns & resource-cost global spells | `game.rs` (`mana_ready_round`, `spell_ready_round`, `ManaEmpty`), `balance.rs` (`MANA_RECHARGE_ROUNDS`, `MAGE_SPELL_COOLDOWN`, `WINDFALL/LUCK/LURE_COST`) | `app/src/hud.rs` (7 cooldown sites + `Spell::ALL` bug at L2691), `app/src/sheets.rs:136-161`, `app/src/nudge.rs:291,341`, `app/src/state.rs:2295` |
| Random rotating round Market | `game.rs` (`Market`, `open_market`, `Game.market`, `Event::MarketOpened`), `balance.rs` (`MARKET_HOT_RATE`, `MARKET_WARM_RATE`) | `app/src/trade.rs` (market strip), `app/src/hud.rs` (`turn_briefing_overlay`), `app/tests/animations_and_briefing.rs` |
| Orphaned road collapse *(Edge Case #8)* | `game.rs:3250-3281` (`collapse_orphaned_roads`, `Event::RoadCollapsed`) | `app/src/rules.rs:496`, `app/src/board.rs` anims |
| Blocking modals & dead v1 dice code | — | `app/src/hud.rs` (`turn_briefing_overlay`, `"Rolling…"`), `app/src/sheets.rs` (`item_card`, `attack_confirm`, `raid_picker`), `app/src/fx.rs` (`FxKind::Dice`, v1 `item_reveal` copy), `app/src/art.rs` (`die`), `app/src/sound.rs`/`synth.rs` (`Cue::Dice`), `app/src/board.rs` (`SwapJuggle`, `BanditGlint`, `token`), `app/src/state.rs` (`"roll the dice"`, `dice_hidden`/`dice_until`) |

---

## 6. Migration, Serialization, Server & Bot Strategy

### 6.1 Persistence & Schema Versioning (`kings-cove-data.json`)
- Add `pub const GAME_SCHEMA_VERSION: u32 = 2;` and `Game.schema_version: u32` (default `1` when missing).
- Because the refactor removes `Market`, `Cards`, cooldowns, and adds `Mana`, `RecurringTrade`, and `TileBuilding.inactive`, in-progress v1 matches cannot meaningfully resume under v2 rules.
- **Migration policy:** On `server` startup, if a saved match/pod in `kings-cove-data.json` fails v2 deserialization or has `schema_version < GAME_SCHEMA_VERSION`, mark it cleanly archived/pruned (logging a clear startup notice) rather than panicking (`server/src/main.rs:135` currently panics on incompatible JSON!).
- **Fix `tile_buildings` length invariant:** Add a post-deserialization / constructor invariant check asserting `tile_buildings.len() == board.tiles.len()` so indexing can never panic.

### 6.2 Server Fixes & Updates
- **`server/src/practice.rs`:** Rewrite `practice::game` after Phase 3 to construct a valid v2 mid-game scenario via legal engine builders/actions (no villager cards, includes a Town, Castle, active Market, Armory, Arcanum, Mana reserves, and ready units) and pass matching `Settings` to `Store::open` (fixing the settings mismatch).
- **`server/src/lib.rs`:**
  - Add `MAX_BOT_STEPS = 20_000` guard to `Match::play_bots` (matching `Pod::play_bots`).
  - Update `Action::is_undoable_kind` / `Action::undoable` for `Recruit`, `ProposeRecurringTrade`, `CancelRecurringTrade` (note: `AcceptRecurringTrade` / `CancelRecurringTrade` affect another player and are non-undoable; `Recruit` onto a safe tile without revealing an item is undoable).
  - Add server test verifying `Game::hide_items()` redaction in `MatchView`.
- **Bot strategy (`engine/src/bot.rs`):**
  - During Phases 2–3, keep `bot.rs` compiling with minimal shims at each phase integration boundary.
  - At the end of Phase 3 integration (before Phase 4 & 5), upgrade `bot.rs` to play all v2 systems competently (distributed harvest scoring, local Town/Castle influence building, Market/Armory/Arcanum/Siegeworks placement, direct recruitment, upkeep-aware economy cap so bots don't starve themselves, mana spellcasting, recurring trade evaluation) — essential so Phase 5's automated game simulations produce meaningful balance data!

---

## 7. Five-Phase Sequential Execution Roadmap

Phases execute **strictly sequentially**; parallel worktrees are used **within** Phases 2 and 3 only.

| Phase | Scope | Parallel Lanes | Mandatory Exit Gate |
|---|---|---|---|
| **Phase 1** *(Current)* | Architecture & Specification (`GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `AGENT_LANES.md`) | None (Architect) | Human review & sign-off on all 15 edge cases in `GAME_DESIGN.md §11`. |
| **Phase 2** | Economy & Territory Foundations | Coordinator Pre-flight → **Lane 2A (Economy)** + **Lane 2B (Territory)** in isolated worktrees → Integration (`2B` then `2A`) | Full `cargo test -p kings-cove-engine -p kings-cove-server` green; economy projection & influence geometry verified; no legacy random harvest or ring VP/territory left. |
| **Phase 3** | Military, Magic & Commerce | Coordinator Pre-flight → **Lane 3A (Military)** + **Lane 3B (Magic)** + **Lane 3C (Commerce)** in isolated worktrees → Integration (`3B` → `3A` → `3C` → `queries.rs` + `bot.rs` + `practice.rs`) | Full workspace engine + server + bot tests green; zero villager-conversion, cooldown, rotating-market, or conquest-VP remnants; full `queries.rs` contract implemented and tested. |
| **Phase 4** | Board-First UI/UX Refactor | Single cohesive UI lane (`app/src/*`, `app/tests/*`) | `cargo test --workspace` green; zero duplicated rules in `app/src/`; obsolete modals/dice/cooldown UI removed; mobile & wide layout headless tests pass. |
| **Phase 5** | Integration, Adversarial QA & Balance | Independent Audit + Adversarial Tests + Simulation Harness + UX Audit + Final Report | Zero spec compliance gaps; adversarial & regression suites pass; multi-strategy simulation report + evidenced `balance.rs` tuning + final report delivered. |

---

## 8. Testing & Verification Strategy

1. **Phase 2 Tests:**
   - `engine/tests/economy.rs`: distributed harvest (1/2/3), rich tile stacking, ring production bonus, bounty stacking, Round-1 harvest, upkeep deduction, reserve drain without negative stockpiles, deterministic deficit order, `EconomyProjection` exact equality with simulated next turn.
   - `engine/tests/territory.rs`: Outpost 0 / Town 3 / Castle 6 geometry (interior + coastal + Wild maps), local unlock enforcement, multi-settlement & multi-player overlap, exclusive placement, influence loss on Town/Castle destruction, restoration on rebuild, ring break/restore, no ring VP or territory expansion.
2. **Phase 3 Tests:**
   - `engine/tests/military.rs`: direct recruitment from Town/Castle/Armory/Arcanum/Siegeworks, `0 AP` spawn & once-per-building-per-turn cap, combat effectiveness matrix (incl. Iron-degraded penalty), Final Stand defense + destructibility, player elimination cleanup + LastSurvivor victory, zero conquest VP, Villager repair/relics/structures.
   - `engine/tests/magic.rs`: Castle mana income, shared mana spending for Global & Mage spells, Scroll 0-mana cast, Mana Crystal `+3 Mana`, Mage XP branches, summon mana upkeep & collapse, summoner death dismissal, absence of cooldowns.
   - `engine/tests/commerce.rs`: 4:1 bank trade, Market 2:1 resource-specific rate, non-stacking duplicate Markets, inactive Market loses discount, recurring trade proposal/accept/decline/cancel, atomic settlement, skip on insufficient funds (zero partial transfer), simultaneous multi-agreement deterministic order, economy projection integration.
3. **Phase 4 Tests:**
   - Rewrite/expand `app/tests/*` for board-first contextual actions, compact HUD + on-demand economy drawer, conditional Mana visibility, inline combat preview, elimination of blocking modals, Turn-1 actionability, and mobile/wide viewport constraints.
4. **Phase 5 Tests:**
   - `engine/tests/adversarial.rs`: exploit/invariant fuzzing (negative stock attempts, double-spending, illegal placement/recruitment, circular recurring trades, Castle loss with active summons, simultaneous eliminations, serialization round-trips).
   - `engine/tests/balance_sim.rs`: headless multi-seed bot simulations across 7 strategic archetypes measuring Turn-1 actionability, Town/Castle timing, army sustainability, Market/ring ROI, mana economy, and victory pacing.
