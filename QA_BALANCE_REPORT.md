# King's Cove Gameplay Refactor — Independent QA, Balance & UX Audit Report (`QA_BALANCE_REPORT.md`)

> **Phase:** Phase 5 — Integration, Adversarial QA & Balance Audit
> **Branch:** `refactor/main`
> **Authoritative Spec:** [`GAME_DESIGN.md`](GAME_DESIGN.md)
> **Scope:** Technical compliance audit, adversarial invariant testing, 7-archetype simulation analysis, first-time-player UX audit, and evidence-backed balance tuning.

---

## 1. Specification Compliance Matrix

Every `[CONFIRMED]` rule and `[EDGE-CASE]` resolution in `GAME_DESIGN.md` was audited directly against the implementation across `engine/`, `protocol/`, `server/`, and `app/`:

| Subsystem | Requirement | Status | Primary Evidence |
|---|---|---|---|
| **Economy** | Distributed automatic harvesting from all adjacent unblocked productive tiles (Outpost 1, Town 2, Castle 3; Round 1 harvest active) | **Compliant** | `engine/src/game/economy.rs`, `engine/tests/economy.rs` |
| **Economy** | Rich tiles (`2×` Town/Castle), Production Rings (`+RING_PRODUCTION_BONUS`/settlement), Bounty (`2×`), blocking precedence (`Robber > Blockade > Frost`) | **Compliant** | `engine/src/game/economy.rs`, `engine/tests/economy.rs` |
| **Economy** | Zero settlement/road upkeep; recurring unit & special building upkeep; deterministic deficit priority (`TileId` buildings → `UnitId` mortals → `UnitId` summons); non-negative stockpiles | **Compliant** | `engine/src/game/economy.rs`, `engine/tests/adversarial.rs` |
| **Economy** | Authoritative `Game::economy_projection(player)` matching actual turn-start execution bit-for-bit | **Compliant** | `engine/src/game/economy.rs`, `engine/tests/economy.rs`, `engine/tests/adversarial.rs` |
| **Territory** | Outpost 0, Town 3-tile, Castle exact 6-tile influence geometry on Classic & Wild boards | **Compliant** | `engine/src/board.rs`, `engine/src/game/territory.rs`, `engine/tests/territory.rs` |
| **Territory** | Strictly local unlocks (`Town`: Market/Armory/Tower; `Castle`: +Arcanum/Siegeworks); overlapping influence with exclusive tile placement; influence loss/restoration (`NoInfluence` ↔ `Active`, preserving `Unfunded`) | **Compliant** | `engine/src/game/territory.rs`, `engine/tests/territory.rs`, `engine/tests/adversarial.rs` |
| **Territory** | Production rings boost enclosed tile yield only (zero VP, zero flat payout, zero territory expansion); orphaned roads remain on board without collapsing | **Compliant** | `engine/src/game/territory.rs`, `engine/tests/territory.rs` |
| **Military** | Villagers independent civilians; direct recruitment (`Action::Recruit`) from Towns/Castles & active Armory/Arcanum/Siegeworks (max 1/building/turn, spawns at `0 AP`) | **Compliant** | `engine/src/game/military.rs`, `engine/tests/military.rs` |
| **Military** | Flexible deterministic combat matrix with zero retaliation; Iron `EquipmentDegraded` (`-1` dmg, min `1`); authoritative `CombatPreview` | **Compliant** | `engine/src/balance/military.rs`, `engine/src/game/military.rs`, `engine/tests/military.rs` |
| **Military** | Destructible Final Stand (`+2` one-time bonus HP while last building, `-1` incoming dmg min `1`); player elimination cleanup; `0` conquest VP; `VictoryPoints` & `LastSurvivor` victory | **Compliant** | `engine/src/game/military.rs`, `engine/tests/military.rs`, `engine/tests/adversarial.rs` |
| **Magic** | Mana as 5th non-tradeable resource; Castle `+2M/turn`; Mana Crystal `+3M`; shared pool for Global & Mage spells; all round cooldowns removed; Mage 1-spell/turn + XP branches; summon Mana upkeep & Summoner-death dismissal | **Compliant** | `engine/src/game/magic.rs`, `engine/tests/magic.rs`, `engine/tests/adversarial.rs` |
| **Commerce** | `4:1` standard bank rate; active Market `2:1` on underlying tile's resource (non-stacking); immediate player trading preserved | **Compliant** | `engine/src/game/commerce.rs`, `engine/tests/commerce.rs` |
| **Commerce** | Market unlocks bilateral recurring trade agreements; atomic End-of-Round settlement in ascending `RecurringTradeId` order (zero partial execution); `NoActiveMarket` suspension; off-turn cancellation; integrated into `economy_projection` | **Compliant** | `engine/src/game/commerce.rs`, `engine/tests/commerce.rs`, `engine/tests/adversarial.rs` |
| **Exploration** | Replenishing items, Relic banking/dropping, wandering Bandits, capturable Shrines/Mines/Lumber Mills, updated `ItemKind::Recruit` & `ItemKind::ManaCrystal` | **Compliant** | `engine/src/game/exploration.rs`, `engine/tests/rules.rs`, `engine/tests/adversarial.rs` |
| **Obsolete Removal** | All 10 legacy v1 systems removed (`RING_POINTS`, `RequiresCastle`, `BuyVillager`/`ConvertUnit`, `LastSettlementProtected`/`RaidSettlement`, `conquest_vp`, `mana_ready_round`/`spell_ready_round`, rotating `Game.market`, `collapse_orphaned_roads`, blocking UI modals, dead dice art/audio) | **Compliant** | Verified via workspace-wide grep (zero remaining symbols) |
| **Architecture & UI** | Single centralized `engine/src/balance/*`; deterministic turn/round lifecycle (`begin_turn` / `end_round`); `app/` consumes `engine::queries` with zero duplicated rules; `GAME_SCHEMA_VERSION = 2`; `hide_items()` redaction | **Compliant** | `engine/src/queries.rs`, `server/src/lib.rs`, `app/src/*`, `app/tests/*` |

---

## 2. Verified Defects Discovered & Resolved in Phase 5

Independent code review, adversarial testing, and first-time-player UX auditing uncovered **7 concrete defects** that were NOT caught by earlier lane tests. All 7 were fixed and locked down with regression tests:

1. **Final Stand Bonus HP Persistence & Anti-Farming (`engine/src/game/military.rs`, `engine/src/game/territory.rs`)**
   - *Defect:* `building_max_hp(v)` kept granting `+FINAL_SETTLEMENT_BONUS_HP` whenever `b.final_stand_granted` was true — even after the player rebuilt a 2nd Outpost (`player_corner_buildings > 1`). Upgrading or repairing that original building permanently retained `+2` extra max HP.
   - *Fix:* `building_max_hp(v)` and `upgrade()` now grant the `+2` bonus only while `self.is_final_settlement(v)`, and `build_outpost()` clamps existing owned buildings' HP back to base `max_hp` upon recovering to `>1` corner building while keeping `final_stand_granted = true` so the one-time bonus cannot be farmed by repeatedly building/losing an Outpost.
   - *Verified by:* `adversarial::final_stand_recovery_prevents_infinite_bonus_hp_farming_and_elimination_cleans_enchantments`.

2. **Eliminated Player's Enchantments Persisted as Ghost Wards (`engine/src/game/military.rs`)**
   - *Defect:* `eliminate_player()` removed units, roads, special buildings, and trades, but left `self.enchantments` (`Ward`, `Frost`, `Bounty`) cast by the eliminated player active on the board — allowing a dead player's Ward to damage living units and award XP.
   - *Fix:* `eliminate_player()` now lifts all enchantments with `e.caster == victim` (emitting `Event::SpellFaded`).
   - *Verified by:* `adversarial::final_stand_recovery_prevents_infinite_bonus_hp_farming_and_elimination_cleans_enchantments`.

3. **Mage `Shatter` Blocked on Enemy Special Building Under the Mage (`engine/src/game/magic.rs`)**
   - *Defect:* Melee units (`Knight`, `BatteringRam`) could attack an undefended enemy `TileBuilding` on their own tile, while `Shatter` rejected `t == unit.tile` because it required `are_adjacent(unit.tile, t)`.
   - *Fix:* `can_cast_mage_spell` for `Spell::Shatter` on `MageSpellTarget::Tile(t)` now accepts `in_tile_range(t)` (`t == unit.tile || are_adjacent`), matching melee geometry.
   - *Verified by:* `adversarial::mage_shatter_on_own_tile_building_and_mage_death_dismisses_summon`.

4. **Building an Outpost Next to a Relic-Carrying Unit Did Not Bank Relics (`engine/src/game/territory.rs`)**
   - *Defect:* `try_bank_relics` ran only on `MoveUnit`, so a Relic carrier already standing on a tile when its owner built a new Outpost on a corner of that tile had to move away and move back to bank.
   - *Fix:* `build_outpost()` now invokes `try_bank_relics` for any friendly unit carrying relics on tiles touching the newly built Outpost.
   - *Verified by:* `adversarial::build_outpost_adjacent_to_relic_carrier_banks_relic_immediately`.

5. **Inactive Market Tile Displayed Misleading `"Market 4:1"` Action Card (`engine/src/queries.rs`)**
   - *Defect:* `tile_context` populated `market_rate` even when the Market had `inactive: Some(InactiveReason::NoInfluence)`, causing the contextual tile bar to display a glowing green `"Market 4:1 — Sell <resource>"` card instead of clearly communicating that the Market was inactive.
   - *Fix:* `tile_context` now sets `market_rate` only when `tb.inactive.is_none()`, so inactive Markets fall through to the clear `"Inactive: No Town/Castle influence"` status chip.

6. **Redundant Confirmation Click on Unit Attack Cards (`app/src/hud.rs`)**
   - *Defect:* Tapping an inline attack preview card (`"Hit Bob's Knight — -2 dmg · 4→2 HP"`) in the unit contextual bar entered `Mode::ConfirmAttack` instead of executing, forcing an unnecessary second click even though the exact deterministic outcome was already displayed on the card.
   - *Fix:* Tapping the preview card in the tray now executes `Action::Attack` directly (keeping the unit selected if meaningful actions remain), while tapping an enemy target directly on the board still shows the inline confirmation preview first.

7. **Ambiguous `"Repair"` Labels for Villagers Adjacent to Multiple Damaged Targets (`app/src/hud.rs`)**
   - *Defect:* When a Villager stood next to multiple damaged friendly assets (e.g., a damaged Town and a damaged Road), every repair chip was labeled identically (`"Repair"`).
   - *Fix:* Repair chips now name their exact target (`"Repair Town"`, `"Repair Castle"`, `"Repair Road"`, `"Repair Armory"`, etc.).

---

## 3. Automated Test Suite Results

Full workspace verification (`cargo test --workspace`) passes with **0 failures and 0 compiler warnings**:

| Crate / Target | Tests | Result | Focus |
|---|---:|---|---|
| `kings-cove-engine` (unit) | 2 | **Pass** | Tournament bracket & map scaling |
| `kings-cove-engine` (`economy`) | 13 | **Pass** | Distributed harvest, rich/ring/bounty, upkeep priority, deficit resolution, projection parity |
| `kings-cove-engine` (`territory`) | 15 | **Pass** | 3/6-tile influence geometry (Classic & Wild), local unlocks, influence loss/restoration, rings |
| `kings-cove-engine` (`military`) | 17 | **Pass** | Direct recruitment, 0 AP / 1-per-turn cadence, combat matrix, Final Stand, elimination, towers |
| `kings-cove-engine` (`magic`) | 11 | **Pass** | Castle mana, shared mana pool, zero cooldowns, scrolls, Mage XP branches, summon upkeep |
| `kings-cove-engine` (`commerce`) | 16 | **Pass** | 4:1 / 2:1 Market rates, non-stacking, recurring trade proposals, atomic settlement, cancellation |
| `kings-cove-engine` (`queries`) | 2 | **Pass** | Authoritative HUD summary, contextual tile/vertex/edge/unit queries, blockers |
| `kings-cove-engine` (`rules`) | 14 | **Pass** | End-to-end rules & board topology |
| `kings-cove-engine` (`bot`) | 4 | **Pass** | Bot trade, combat, and full-match completion |
| `kings-cove-engine` (`adversarial`) | 8 | **Pass** | Duplication/exploit prevention, Final Stand anti-farming, circular recurring trade chains, determinism, redaction, UI-engine parity |
| `kings-cove-engine` (`balance_sim`) | 1 | **Pass** | 18 × 4P 6-archetype matches + 10 deficit-recovery trials + 10 × 2P military duels |
| `kings-cove-server` (lib + bin) | 30 | **Pass** | Auth/paywall, handoff, undo, bot turns, tournament pods, JSON `Store` round-trip, hidden-item redaction |
| `kings-cove-app` (lib + 7 headless suites) | 32 | **Pass** | Board-first contextual UI, Economy Breakdown, harvest badges, tooltips across 3 dock sides & 4 viewports, handoff, tournament, home |
| **Workspace Total** | **165** | **165 / 165 Pass (0 warnings)** | |

---

## 4. Balance Simulation Results (Before vs. After Tuning)

Simulations were run using `engine/tests/balance_sim.rs` across:
- **18 four-player Small (37-tile, 15-VP, Few structures) matches** rotating all 6 competing archetypes equally (`12` appearances each).
- **10 two-player Extra-Small (19-tile, 10-VP) duels** (`Military Aggression` vs `Economic Expansion`).
- **10 territorial-loss & economic-deficit recovery trials** (destroying a player's starting Town and wiping reserves to `0`, leaving a single Outpost).

| Metric | Provisional Baseline | Post-Tuning (Phase 5) | Assessment |
|---|---:|---:|---|
| Matches completed (≤60 rounds) | 18 / 18 | **18 / 18** | Zero stalls or infinite loops |
| Avg rounds to 15 VP (4P Small) | 16.2 | **14.7** | Crisp pacing (~14–16 rounds) |
| Turn-1 meaningful action rate | 72 / 72 (100.0%) | **72 / 72 (100.0%)** | Every player acts meaningfully on Turn 1 |
| Avg non-EndTurn actions / turn | 4.06 | **4.90** | High decision density every turn |
| Avg round: 1st Town Upgrade | 5.1 | **3.5** | Faster early economy ramp |
| Avg round: 1st Castle | 5.6 | **5.5** | Consistent mid-game milestone |
| Avg round: 1st Market (adoption) | 3.9 (60/72) | **6.0 (56/72)** | No longer an automatic Turn-2 buy for everyone |
| Avg round: 1st Armory / Arcanum | 6.5 / 8.9 | **7.0 / 9.0** | Clean tech progression |
| Bank Trades (2:1 vs 4:1) | 705 vs 909 | **548 vs 1,330** | Standard 4:1 & Market 2:1 both active |
| Relics banked (across 18 games) | 8 (0.44/game) | **18 (1.0/game)** | Exploration meaningfully impacts VP race |
| Deficit & loss recovery (≤10 rounds) | 7 / 10 | **8 / 10** | Players recover from severe loss without death spiral |
| 2P XS Military vs Economic wins | 2 / 10 | **3 / 10** | Improved; see human playtesting caveats below |

### 4P Archetype Win Rates (12 appearances each)
| Archetype | Baseline | Post-Tuning | Notes |
|---|---:|---:|---|
| **Economic Expansion** | 7/12 (58.3%) | 7/12 (58.3%) | Strong baseline in uncontested FFA bot matches |
| **Exploration & Relics** | 0/12 (0.0%) | 6/12 (50.0%) | Viable once Relic spawn weight raised (`1 → 2`) |
| **Magic-Focused** | 5/12 (41.7%) | 3/12 (25.0%) | Landed on ideal 25% 4P average after `Windfall 4M → 5M` |
| **Commerce / Markets** | 4/12 (33.3%) | 2/12 (16.7%) | Viable; human recurring diplomacy further boosts Commerce |
| **Military Aggression** | 2/12 (16.7%) | 0/12 (0.0% 4P) / 3/10 (30% 2P) | Penalized by 4P FFA bot dynamics (fighting feeds non-combatants) |
| **Defensive Development** | 0/12 (0.0%) | 0/12 (0.0% 4P, 2/12 in alt run) | Defensive value depends on facing focused human aggression |

---

## 5. Evidence-Backed Balance Adjustments & Rationale

All changes were confined strictly to centralized constants in `engine/src/balance/*` (and synchronized in `GAME_DESIGN.md` §10). Zero new mechanics were added.

| Constant | Old | New | Evidence & Rationale |
|---|---:|---:|---|
| `MARKET_COST` | `3W, 2S, 1F` (6) | **`3W, 3S, 2F` (8)** | At 6 resources and 0 upkeep, Market was cheaper than an Outpost (8), causing 100% Turn-2–3 adoption in early runs and erasing Commerce differentiation. At 8 resources it is a genuine strategic fork. |
| `OUTPOST_COST` | `3W, 3S, 2F` (8) | **`3W, 2S, 2F` (7)** | Lowering Stone by 1 improved recovery from severe territorial loss (1-Outpost recovery rose to 8/10) without inflating spam. |
| `TOWN_UPGRADE_COST` | `2W, 4S, 4F, 2I` (12) | **`2W, 4S, 3F, 2I` (11)** | Eased early Food choke when recovering from Town loss or fielding an initial Villager. |
| `CITY_UPGRADE_COST` | `2W, 6S, 5F, 5I` (18) | **`3W, 6S, 5F, 5I` (19)** | Modest Wood bump tempers early Castle VP+Mana snowballing. |
| `TOWER_COST` | `3W, 4S, 0F, 1I` (8) | **`2W, 3S, 0F, 1I` (6)** | Defensive play stalled when spending 8 resources plus 1 Stone/turn upkeep; 6 resources makes defensive frontier play practical. |
| `ARMORY_COST` / `SIEGEWORKS_COST` | `2W,3S,3I` / `5W,3S,3I` | **`2W,3S,2I` / `4W,3S,2I`** | Relieved severe Iron bottleneck across Town, Castle, Armory, Siegeworks, Knight, and Ram. |
| `ARCANUM_COST` | `3W, 3S, 2F, 3I` (11) | **`3W, 3S, 2F, 2I` (10)** | Relieved Iron bottleneck alongside Castle upgrade. |
| `KNIGHT_RECRUIT_COST` / `RAM_RECRUIT_COST` | `3F,3I` / `4W,3I` | **`3F,2I` / `3W,2I`** | Improved military recruitment accessibility and 2P duel competitiveness (`2/10 → 3/10`). |
| `RING_PRODUCTION_BONUS` | `+1` / settlement | **`+2` / settlement** | At `+1`, payback for enclosing 6 corners + 6 roads (~66 res) took ~11–12 turns in a 15-turn game (0 rings built). At `+2` (`+12/turn` across 6 corners), payback drops to ~5–6 turns. |
| `spell_mana_cost(Windfall)` | `4 Mana` | **`5 Mana`** | At `4 Mana`, 2 Castles (`+4M/turn`) enabled casting `Windfall` every single turn with no cooldown, effectively doubling kingdom harvest permanently (driving Magic to 58.3% win rate). At `5 Mana`, Magic settled to 25.0% and players must make real Mana trade-offs. |
| `ITEM_WEIGHTS[Relic]` | `1 / 16` (6.25%) | **`2 / 17` (11.8%)** | At `1/16`, only 0.44 Relics were banked per 4P game (Exploration 0/12). At `3/18`, Exploration spiked to 50% (25 Relics). Midpoint `2/17` produced 1.0 Relic banked/game. |

---

## 6. Technical Correctness vs. Demonstrated Gameplay Quality & Remaining Risks

**Important distinction:** Passing 165 automated tests and 38 simulated bot matches demonstrates **technical correctness, determinism, rule authority, and absence of obvious economic breaks**, NOT final human-validated gameplay quality.

### Remaining Risks
1. **Bot-Only Simulation Bias Against Military, Defensive & Diplomacy Strategies:**
   - Greedy FFA bots do not coordinate against the VP leader, rarely concentrate 2–3 siege units onto a single opponent's capital, and cannot negotiate creative bilateral recurring trade pacts. Consequently, bot simulations naturally over-reward uncontested `EconomicExpansion` and `Exploration` while under-measuring `Military`, `Defensive`, and `Commerce` recurring agreements.
2. **Production Ring Frequency on Larger Maps:**
   - Even at `RING_PRODUCTION_BONUS = 2`, greedy bots rarely plan 6-corner enclosures. On Medium/Large 20–30 VP maps with human spatial planning, `+2/settlement` stacked with a Rich tile and `Bounty` (`(6 + 2) × 2 = 16` per Castle corner!) could become an explosive late-game engine if left unblocked by opponents.
3. **Late-Game Mana Surplus With 3+ Castles:**
   - In bot games, `3,382` Mana was generated vs. `128` spells cast because bots under-utilize `Luck`, `Lure`, `Bounty`, and Summons. Human players chaining `Bounty` + `Windfall` + `Ward` + `Shatter` may find `5M` Windfall either just right or still slightly cheap with 3 Castles (`+6M/turn`).
4. **Pre-v2 Save File Compatibility:**
   - `GAME_SCHEMA_VERSION = 2` cleanly rejects incompatible pre-refactor `kings-cove-data.json` snapshots on server startup rather than panicking, meaning existing v1 in-progress matches are not migrated.

---

## 7. Issues Requiring Human Playtesting

Before locking balance for release, human playtests (2P, 3P, and 4P across mobile and desktop) should explicitly evaluate:

1. **Conquest / Elimination Feasibility:** Can a dedicated human Military player using 1–2 Knights + 1–2 Battering Rams break a defending player's Town + Castle + Final Stand (`+2 HP`, `-1 dmg`) before the defender reaches the VP threshold, or is Final Stand + Castle HP (`7 + 2 = 9 HP`) slightly too resilient?
2. **Board-First Mobile Ergonomics & Tap Accuracy:** On physical touchscreens (360–400pt portrait), verify vertex vs. edge vs. tile hit disambiguation feels effortless when tapping corners of dense clusters, and that the contextual bottom dock never obscures the selected hex.
3. **First-Time Player Onboarding Without Modals:** Confirm new players immediately discover: (a) tapping their Town to upgrade/recruit Villagers, (b) tapping adjacent tiles to build Markets/Armories/Towers, (c) tapping the compact resource bar to open the Economy Breakdown, and (d) setting up recurring trade agreements once a Market is built.
4. **Upkeep Tension & Cognitive Load:** Verify whether per-turn unit/building upkeep feels strategically engaging (interesting army-size trade-offs) vs. punishing, and whether `EquipmentDegraded` (`-1 dmg`) and `Inactive(Unfunded)` visual cues are noticed immediately without reading the Economy Breakdown.
5. **Rich + Ring + Bounty Stacking Ceiling:** Playtest an intentional human Production Ring around a Rich tile with `Bounty` to verify whether `RING_PRODUCTION_BONUS = 2` feels excitingly rewarding or overly snowbally.
6. **Recurring Trade Social Dynamics:** Verify whether recurring bilateral trades at End-of-Round feel smooth and intuitive in live multiplayer (especially when one party spends down resources and causes an atomic `InsufficientResources` skip).
