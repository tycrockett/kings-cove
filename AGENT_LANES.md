# King's Cove — Parallel Agent Lanes & Integration Protocol (`AGENT_LANES.md`)

> **Companion documents:** [GAME_DESIGN.md](GAME_DESIGN.md) and [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md).
> **Purpose:** Defines conflict-free file ownership, shared contracts, isolated Git worktree workflow, acceptance criteria, escalation rules, and exact merge order for every implementation phase.

---

## 1. Execution Model & Isolated Git Worktree Rules

1. **Sequential Phases, Parallel Lanes:** Phases 1 → 2 → 3 → 4 → 5 execute strictly sequentially. Parallel implementation agents are dispatched **only** inside Phase 2 (2 lanes) and Phase 3 (3 lanes).
2. **Coordinator Pre-flight Freeze:** Before launching parallel agents for a phase, the Coordinator commits a single green **pre-flight commit** on the integration branch that:
   - Establishes the module file layout so every parallel lane edits disjoint files.
   - Freezes all shared structs, enums, `Action`/`Event`/`RuleError` variants, and function signatures in `types.rs`, `contracts.rs`, and `game/mod.rs`.
   - Passes `cargo test -p kings-cove-engine -p kings-cove-server` before branching.
3. **Isolated Worktrees:** Each parallel agent runs in its own isolated Git worktree (or shared-repo branch workspace) created from the phase's pre-flight commit:
   - Phase 2 branches: `refactor/p2-economy`, `refactor/p2-territory`
   - Phase 3 branches: `refactor/p3-military`, `refactor/p3-magic`, `refactor/p3-commerce`
   - Each worktree uses its own build target (`CARGO_TARGET_DIR` or isolated workspace `target/`) so parallel `cargo test` runs never contend on Cargo locks.
4. **Hard Ownership Rules:**
   - **Owned files:** Agent has full read/write authority.
   - **Read-only files:** Agent may read for context and contract signatures, **must NOT edit**.
   - **Forbidden files:** Another lane's owned files, `protocol/`, `server/`, `app/` (during Phases 2–3), and unrelated crates.
5. **Contract Conflict Escalation Protocol:**
   - If an agent discovers a missing field, signature mismatch, or rule conflict in a frozen read-only file (`game/mod.rs`, `types.rs`, `contracts.rs`, or another lane's module), the agent **MUST STOP and report the exact conflict** to the Coordinator with a minimal proposed diff.
   - Agents **MUST NEVER** silently edit shared contract files or another lane's files to "make it compile."

---

## 2. Phase 2 — Economy & Territory Foundations

### 2.0 Coordinator Pre-flight (Before Dispatching Phase 2 Agents)
On integration branch `refactor/main` (all existing tests green):
1. Decompose `engine/src/game.rs` into `engine/src/game/{mod.rs, economy.rs, territory.rs, military.rs, magic.rs, commerce.rs, exploration.rs}` with **zero behavior change** (pure code move).
2. Create `engine/src/contracts.rs` containing the frozen Phase 2 DTOs:
   - `ResourceDelta`, `EconomyProjection`, `ProductionBreakdown`, `UpkeepBreakdown`, `InfluenceSummary`, `InactiveReason`, `UnitDeficit`, `BlockerReason`.
3. Add frozen Phase 2 struct fields & stubs in `engine/src/game/mod.rs`:
   - `TileBuilding.inactive: Option<InactiveReason>`
   - `Unit.equipment_degraded: bool`
   - Phase 2 `Event` variants (`UpkeepPaid`, `TileBuildingStatusChanged`, `UnitUpkeepDeficit`) and `RuleError::LocalUnlockRequired`, `RuleError::BuildingInactive(InactiveReason)`.
   - Lifecycle call stubs in `game/mod.rs`: `economy::harvest_turn`, `economy::resolve_upkeep`, `territory::reconcile_influence`.
4. Partition `engine/src/balance.rs` into clearly marked lane-owned sub-modules (`balance/economy.rs`, `balance/territory.rs`, etc.) **or** dedicated lane files `engine/src/balance/mod.rs` + `engine/src/balance/{economy,territory,military,magic,commerce,exploration}.rs` re-exported flat from `balance::*`!
   - *Design Note:* Splitting `balance.rs` into `engine/src/balance/{mod,economy,territory,military,magic,commerce,exploration}.rs` guarantees **zero merge conflicts** on balance constants across all parallel lanes while keeping every parameter centralized under `engine/src/balance/`!
5. Run `cargo test -p kings-cove-engine -p kings-cove-server` and tag/record the pre-flight commit.

### 2.1 Lane 2A — Economy Agent (`refactor/p2-economy`)

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/src/game/economy.rs`, `engine/src/balance/economy.rs`, `engine/tests/economy.rs` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/types.rs`, `engine/src/board.rs`, `engine/src/game/mod.rs`, `engine/src/game/territory.rs` |
| **Forbidden** | `engine/src/game/{territory,military,magic,commerce,exploration}.rs`, `engine/src/board.rs`, `protocol/`, `server/`, `app/` |

**Responsibilities:**
- Implement distributed automatic harvesting from all adjacent productive tiles (Outpost `1`, Town `2`, Castle `3`) starting Round 1.
- Implement Rich tile (`2×` for Town/Castle), Production Ring bonus (`+1`/adjacent settlement using `territory::ring_owner`), and Bounty (`2×`) modifiers with exact blocking precedence (`Robber > Blockade > Frost`).
- Implement recurring upkeep for units (`balance::unit_upkeep`) and applicable special buildings (`balance::tile_building_upkeep`); settlements & roads cost `0`.
- Implement non-negative reserve draining (deficits allowed while reserves cover them) and deterministic deficit resolution order: influence-supported special buildings (`TileId` order) → mortal units (`UnitId` order) → summons (`UnitId` order).
- Skip upkeep for buildings with `inactive == Some(InactiveReason::NoInfluence)`.
- Apply resource-specific unit deficit consequences (`Food` starvation `-1 HP`, `Wood` disrepair `-1 HP`, `Iron` `equipment_degraded = true`, `Mana` collapse damage — with Mana upkeep stubbed ready for `Resource::Mana` in Phase 3B or consuming `Resources.mana` if added in Phase 2 pre-flight).
- Implement `Game::economy_projection(player) -> EconomyProjection` matching actual `begin_turn` execution bit-for-bit.
- Remove legacy random `rng.pick` harvesting, `round >= 2` skip, and `RING_INCOME`/`Event::RingPaid`.

**Acceptance Criteria:**
- `cargo test -p kings-cove-engine --test economy` passes covering: distributed 1/2/3 yields, Round-1 harvest, rich/ring/bounty stacking, blocking precedence, reserve drain to 0 (never negative), deterministic multi-entity deficit priority, building inactivity on unfunded upkeep, unit starvation death + relic drop, `equipment_degraded` reset/re-apply, and exact `EconomyProjection` vs simulated turn equality.
- Zero hardcoded balance numbers in `economy.rs`.

### 2.2 Lane 2B — Territory Agent (`refactor/p2-territory`)

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/src/game/territory.rs`, `engine/src/board.rs` *(influence geometry methods only)*, `engine/src/balance/territory.rs`, `engine/tests/territory.rs` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/types.rs`, `engine/src/game/mod.rs` |
| **Forbidden** | `engine/src/game/{economy,military,magic,commerce,exploration}.rs`, `protocol/`, `server/`, `app/` |

**Responsibilities:**
- Add `Board::town_influence_tiles(VertexId) -> Vec<TileId>` (3 adjacent tiles) and `Board::castle_influence_tiles(VertexId) -> Vec<TileId>` (exact 6 nearby tiles: `v.tiles ∪ ⋃_{n ∈ vertex_neighbors(v)} n.tiles`).
- Implement `Game::influence_at(TileId) -> InfluenceSummary`, `Game::local_unlock_tier(PlayerId, TileId) -> Option<BuildingKind>`, and `Game::tile_building_spots(PlayerId, TileBuildingKind)`.
- Enforce local building unlocks: Outpost = none; Town = `{Market, Armory, Tower}` on 3 tiles; Castle = Town unlocks + `{Arcanum, Siegeworks}` on 6 tiles. Remove global `RequiresCastle` gate.
- Permit overlapping influence (same-player highest-tier wins; multi-player overlap allowed) while enforcing exclusive 1-building-per-tile placement.
- Implement `reconcile_influence(&mut self)` called after building destruction, upgrade, or construction:
  - Transition unsupported special buildings to `Some(InactiveReason::NoInfluence)` and emit `Event::TileBuildingStatusChanged`.
  - Restore `NoInfluence` buildings to `None` (Active) when supporting settlement tier is rebuilt/upgraded.
- Refactor `ring_owner(TileId)` to pure production-ring detection (6 owned roads + 6 owned corner buildings, no Castle requirement).
- Remove legacy ring VP (`RING_POINTS`), legacy ring territory expansion in `tile_building_zone`, and legacy `collapse_orphaned_roads` *(per Edge Case #8)*.
- Preserve road connectivity, Outpost placement on connected vertices, and `settlement_nearby` distance-2 rule.

**Acceptance Criteria:**
- `cargo test -p kings-cove-engine --test territory` passes covering: Outpost 0 / Town 3 / Castle 6 geometry on interior, coastal, and Wild maps; local unlock enforcement (Town can't build Arcanum/Siegeworks; distant Castle doesn't unlock Town's tiles); overlapping same-player & multi-player influence + exclusive placement; support loss on Town/Castle destruction (building stays on board, becomes `NoInfluence`); restoration on rebuild; ring detection, breaking, and restoration; 0 VP from rings.

### 2.3 Phase 2 Merge Order & Integration Gate
1. **Merge `refactor/p2-territory` first** into `refactor/main` (provides `ring_owner`, `local_unlock_tier`, `reconcile_influence` used by Economy).
2. **Merge `refactor/p2-economy` second** into `refactor/main`.
3. **Coordinator Integration Pass:**
   - Wire `begin_turn` in `engine/src/game/mod.rs` to call `economy::harvest_turn` and `economy::resolve_upkeep`.
   - Wire building build/upgrade/damage paths in `game/mod.rs` to call `territory::reconcile_influence`.
   - Remove obsolete `RING_POINTS`, `RING_INCOME`, `Event::RingPaid`, `RuleError::RequiresCastle`.
   - Update `engine/tests/rules.rs`, `engine/src/bot.rs`, and `server` tests for Phase 2 changes so **the entire engine + server test suite passes** (`cargo test -p kings-cove-engine -p kings-cove-server`).
4. **Gate:** Do NOT start Phase 3 until `refactor/main` is completely green and both Phase 2 worktrees are cleaned up.

---

## 3. Phase 3 — Military, Magic & Commerce

### 3.0 Coordinator Pre-flight (Before Dispatching Phase 3 Agents)
On `refactor/main` (after Phase 2 gate passes):
1. Add `Resource::Mana` and `Resources.mana` + `Resource::TRADEABLE` in `engine/src/types.rs` (keeping existing 4-arg helper or updating `balance::res(w, s, f, i)` / `res_mana(...)` cleanly).
2. Add `TileBuildingKind::Market` in `engine/src/game/mod.rs` (and wire Town-tier local unlock in `territory.rs`).
3. Freeze Phase 3 state fields, `Action`, `RuleError`, `Event`, and `contracts.rs` additions:
   - `Building.recruited_this_turn`, `Building.final_stand_granted`, `TileBuilding.recruited_this_turn`, `Player.eliminated`, `RecurringTrade`, `RecurringTradeProposal`, `VictoryReason`.
   - Remove `Cards`, `Player.conquest_vp`, `Player.mana_ready_round`, `Unit.spell_ready_round`, `TileBuilding.garrisoned`, `Game.market` (replacing call sites with `todo!()` stubs in the 3 lane modules so each lane fills its own module cleanly).
   - Add `Action::{Recruit, ProposeRecurringTrade, AcceptRecurringTrade, DeclineRecurringTrade, CancelRecurringTrade}` and remove `BuyVillager`, `Deploy`, `ConvertUnit`, `RaidSettlement`.
4. Commit pre-flight snapshot (workspace compiles via lane stubs) and branch 3 isolated worktrees.

### 3.1 Lane 3A — Military Agent (`refactor/p3-military`)

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/src/game/military.rs`, `engine/src/balance/military.rs`, `engine/tests/military.rs` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/types.rs`, `engine/src/game/{mod,economy,territory,exploration}.rs` |
| **Forbidden** | `engine/src/game/{magic,commerce}.rs`, `protocol/`, `server/`, `app/` |

**Responsibilities:**
- Implement direct recruitment (`Action::Recruit`) from Town/Castle (`Villager`), active Armory (`Knight`), active Arcanum (`Mage`), active Siegeworks (`BatteringRam`), enforcing spawn adjacency, `0 AP` starting state, `recruited_this_turn` cap, and `BuildingInactive` rejection.
- Preserve Villagers as independent civilians (move, items, relic delivery, neutral structures, `Repair`).
- Implement flexible deterministic combat matrix via `balance::combat_damage(UnitKind, CombatTargetClass)` with `equipment_degraded` (`-1`, min `1`) and no retaliation.
- Implement `Game::combat_preview(UnitId, Target) -> Result<CombatPreview, RuleError>`.
- Implement Final Stand defense (`+2` one-time bonus HP + `-1` incoming damage min `1`) when `player_corner_buildings == 1`, keeping the settlement destructible.
- Implement player elimination when last corner building falls (remove remaining units/roads/tile buildings, drop relics, cancel trades via hook, emit `PlayerEliminated`) and `VictoryReason::LastSurvivor` victory check.
- Update Defense Tower auto-fire to fire for every **Active** (`inactive.is_none()`) Tower without garrisoning.
- Remove all conversion, `BuyVillager`, `Deploy`, `RaidSettlement`, `LastSettlementProtected`, and `conquest_vp` logic.

**Acceptance Criteria:**
- `cargo test -p kings-cove-engine --test military` passes covering: direct recruitment from all 4 sources + inactive rejection + once-per-turn cap + `0 AP` timing; full combat matrix incl. Knight vs Castle & Ram vs Unit & Iron-degraded damage; `combat_preview` exact match against actual `Attack` result; Final Stand activation & destruction; player elimination & `LastSurvivor` win; zero VP for destroying enemy Castle; Villager repair, relic banking, and structure capture.

### 3.2 Lane 3B — Magic Agent (`refactor/p3-magic`)

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/src/game/magic.rs`, `engine/src/balance/magic.rs`, `engine/tests/magic.rs` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/types.rs`, `engine/src/game/{mod,economy,territory}.rs` |
| **Forbidden** | `engine/src/game/{military,commerce}.rs`, `protocol/`, `server/`, `app/` |

**Responsibilities:**
- Implement Castle mana generation helper (`magic::generate_castle_mana(game, player)`) called by turn-start harvesting (`+CASTLE_MANA_INCOME` per Castle, emits `Event::ManaGenerated`).
- Implement shared mana expenditure (`balance::spell_mana_cost(Spell)`) for both Global spells (`CastSpell`) and Mage spells (`CastMageSpell`), plus 0-mana Scroll bypass for Global spells.
- Retain Mage XP upgrades (`Warden`, `Battlemage`, `Summoner`, Lv1→Lv2→Lv3) and `1 AP` + `cast_this_turn` Mage cast limit.
- Implement summon mana upkeep handling & collapse consequences (Wolf `-1 HP`, Giant `-2 HP`) and `magic::dismiss_summons_of(game, mage_id)` called on Mage death.
- Implement `ManaCrystal` effect (`+MANA_CRYSTAL_FIND` Mana).
- Remove all cooldown fields, checks, and constants (`mana_ready_round`, `spell_ready_round`, `MANA_RECHARGE_ROUNDS`, `MAGE_SPELL_COOLDOWN`, resource-cost global spells, free-cast-with-Castle rule).

**Acceptance Criteria:**
- `cargo test -p kings-cove-engine --test magic` passes covering: Castle mana generation (0, 1, 2 Castles, Castle destruction stops future generation); Global & Mage spells draining shared Mana; casting multiple spells in consecutive/same rounds with no cooldowns; insufficient mana rejection; Scroll free cast; Mana Crystal grant; all 3 Mage branches & Lv2/Lv3 spells; summon mana upkeep & mana-deficit dissipation; summoner death dismissing summon.

### 3.3 Lane 3C — Commerce Agent (`refactor/p3-commerce`)

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/src/game/commerce.rs`, `engine/src/balance/commerce.rs`, `engine/tests/commerce.rs` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/types.rs`, `engine/src/game/{mod,economy,territory}.rs` |
| **Forbidden** | `engine/src/game/{military,magic}.rs`, `protocol/`, `server/`, `app/` |

**Responsibilities:**
- Implement `Game::bank_rate(PlayerId, Resource) -> Result<u32, RuleError>`:
  - Reject `Resource::Mana` (`NonTradeableResource`).
  - Return `2` (`MARKET_TRADE_RATE`) if player owns at least one **Active** (`inactive.is_none()`) `TileBuildingKind::Market` on a tile producing that resource.
  - Duplicate Markets on the same resource do NOT stack (still `2`).
  - Otherwise return `4` (`BANK_TRADE_RATE`).
- Preserve immediate player-to-player `TradeOffer` flow for tradeable resources (`Wood`, `Stone`, `Food`, `Iron`), rejecting `Mana`.
- Implement recurring trade lifecycle:
  - `ProposeRecurringTrade`: requires active player to own >= 1 active Market; rejects Mana, empty bundles, self, eliminated/forfeited targets, or duplicate pending proposal.
  - `AcceptRecurringTrade` / `DeclineRecurringTrade`: target player responds; acceptance appends `RecurringTrade` with monotonic `RecurringTradeId`.
  - `CancelRecurringTrade { id }`: either party may cancel anytime during `Playing`; also provide `cancel_all_for_player(game, player)` for elimination/forfeit.
- Implement `commerce::settle_recurring_trades(game)` called during `end_round`:
  - Process in ascending `RecurringTradeId` order.
  - Strictly atomic: verify active players, >= 1 active Market among parties, and both parties' full coverage before mutating either stockpile.
  - Emit `RecurringTradeSettled` or `RecurringTradeSkipped` (zero partial transfers!).
- Implement `commerce::project_recurring_trades(game, player) -> Vec<RecurringTradeProjection>` consumed by `economy_projection`.

**Acceptance Criteria:**
- `cargo test -p kings-cove-engine --test commerce` passes covering: 4:1 default bank trade; 2:1 Market trade matching tile resource; duplicate Markets staying 2:1; inactive Market reverting to 4:1; Mana trade rejection; immediate player trades; recurring trade unlock gate; proposal/accept/decline/cancel; atomic round-end settlement; insufficient-resource skip with zero partial transfer; multi-agreement deterministic ordering; cancellation on player elimination/forfeit; `EconomyProjection` reflection of recurring trades.

### 3.4 Phase 3 Merge Order & Integration Gate
1. **Merge `refactor/p3-magic` first** (activates `Mana` production/upkeep hooks in `economy.rs` and `exploration.rs` `ManaCrystal`).
2. **Merge `refactor/p3-military` second** (wires `Recruit`, combat, Final Stand, elimination, summon dismissal on Mage death, and `exploration.rs` `Recruit` item update).
3. **Merge `refactor/p3-commerce` third** (wires `Market` rates, recurring trades into `end_round`, `cancel_all_for_player` into elimination/forfeit, and `project_recurring_trades` into `economy_projection`).
4. **Coordinator Integration Pass:**
   - Complete `engine/src/queries.rs` (`tile_context`, `vertex_context`, `edge_context`, `unit_context`, `hud_summary`, `combat_preview`).
   - Update `engine/src/game/mod.rs` `Action::is_undoable_kind` / `undoable`.
   - Upgrade `engine/src/bot.rs` to play all v2 rules cleanly.
   - Update `server/src/practice.rs`, `server/src/lib.rs` (schema version handling + `MAX_BOT_STEPS` + hidden-item test), and `engine/tests/{rules,bot}.rs`.
   - Run full `cargo test -p kings-cove-engine -p kings-cove-server` and verify 100% pass.

---

## 4. Phase 4 — UI/UX Refactor Lane (`refactor/p4-ui`)

Single cohesive agent lane executed after Phase 3 gate passes.

| Category | Paths |
|---|---|
| **Owned (R/W)** | `app/src/*`, `app/tests/*` |
| **Read-Only** | `GAME_DESIGN.md`, `IMPLEMENTATION_PLAN.md`, `engine/src/contracts.rs`, `engine/src/queries.rs`, `engine/src/balance/*`, `protocol/src/lib.rs` |
| **Forbidden** | `engine/src/game/*`, `engine/src/balance/*`, `server/*` *(if a read-only query helper is missing in `engine/src/queries.rs`, escalate to Coordinator rather than duplicating logic in `app/`)* |

**Responsibilities:**
- Replace mode-heavy global build tray + blocking modal flow (`item_card`, `attack_confirm`, `raid_picker`, `turn_briefing_overlay`) with **board-first contextual interaction** driven by `Game::tile_context`, `vertex_context`, `edge_context`, `unit_context`, and `hud_summary`.
- Implement compact HUD with resource stockpiles + signed net income, progressive Mana disclosure (`hud_summary.show_mana`), and on-demand Economy Breakdown drawer (production, recurring trades, upkeep, starvation/inactivity alerts).
- Render Town (3-tile) and Castle (6-tile) territorial influence overlays, local unlocks, production ring indicators, rich tile effects, and inactive building badges.
- Display inline combat damage & post-attack HP previews from `CombatPreview` before committing attacks; keep selected units active while `unit_context.has_remaining_actions`.
- Provide contextual Market 2:1 / 4:1 exchange and recurring trade agreement management.
- Fix end-turn prompt using `hud_summary.has_meaningful_actions`.
- Delete all dead v1 dice code (`FxKind::Dice`, `art::die`, `Cue::Dice`, `"roll the dice"`, `dice_hidden`/`dice_until`, `SwapJuggle`, `BanditGlint`) and obsolete conversion/cooldown/legacy-market UI.
- Rewrite `app/tests/*` to verify new UX, mobile & wide viewports, Turn-1 actionability, and zero regressions on lobby/handoff/tournament/account flows.

**Acceptance Criteria:**
- `cargo test --workspace` passes completely (engine + server + app headless tests).
- Static audit confirms zero duplicated gameplay rules, cost formulas, combat math, or cooldown logic in `app/src/`.

---

## 5. Phase 5 — Integration, Adversarial QA & Balance Lane (`refactor/p5-qa-balance`)

Independent audit lane executed after Phase 4 gate passes.

| Category | Paths |
|---|---|
| **Owned (R/W)** | `engine/tests/adversarial.rs`, `engine/tests/balance_sim.rs`, `engine/src/balance/*` *(tuning backed by simulation evidence)*, verified defect fixes across workspace, `QA_BALANCE_REPORT.md` |
| **Forbidden** | Adding new gameplay mechanics to compensate for balance issues |

**Responsibilities:**
- Audit every `[CONFIRMED]` rule in `GAME_DESIGN.md` against actual code across `engine`, `protocol`, `server`, and `app`.
- Build and run `engine/tests/adversarial.rs` covering every exploit and edge case (resource duplication, negative stockpiles, invalid construction/recruitment, influence loss/restoration, broken/restored rings, upkeep deficits, recurring trade atomicity & cancellation, Castle destruction with active summons, Final Stand elimination, save/load round-trips, UI-vs-engine query parity).
- Build and run `engine/tests/balance_sim.rs` simulating all 7 strategic archetypes across multiple seeds and map sizes, evaluating Turn-1 actionability, pacing, Town/Castle timings, army sustainability, Market/ring ROI, mana economy, and strategy diversity.
- Perform first-time-player UX audit of the complete player journey (match creation → Turn 1 → mid-game → victory).
- Fix verified defects and apply evidence-backed `balance/*` adjustments only.
- Deliver `QA_BALANCE_REPORT.md` with spec compliance matrix, resolved defects, test & simulation results, balance rationale, remaining risks, and human playtesting checklist.
