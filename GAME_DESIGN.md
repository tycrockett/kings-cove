# King's Cove — Authoritative Gameplay Specification (`GAME_DESIGN.md`)

> **Status:** Authoritative design specification for the King's Cove gameplay refactor (Phase 1).
> **Scope:** Defines all post-refactor gameplay mechanics, deterministic turn resolution, provisional balance parameters, obsolete systems to remove, and open edge cases requiring sign-off before Phase 2 implementation begins.

## Decision & Stability Legend

Every rule or number in this specification is tagged to distinguish fixed architecture from tunable balance and reviewable edge cases:

- **`[CONFIRMED]`** — Agreed gameplay rule. Implementation agents must implement this exactly and must not alter it.
- **`[PROVISIONAL]`** — Initial numeric balance value centralized in `engine/src/balance.rs`. Implemented as specified in Phases 2–3, then validated and tuned via simulation in Phase 5.
- **`[EDGE-CASE]`** — Specific interaction detail resolved deterministically here so parallel lanes never conflict; highlighted in [Section 11](#11-edge-case-resolutions--review-checklist) for architect/user review prior to Phase 2.

---

## 1. Design Pillars

1. **Deterministic, transparent economy** `[CONFIRMED]` — No dice rolls or per-building random tile sampling. Players can see and plan exact per-turn production, recurring trades, upkeep, and net income.
2. **Local territorial development** `[CONFIRMED]` — Settlements project local influence onto nearby tiles; special buildings unlock and operate locally rather than kingdom-wide.
3. **Board-first clarity** `[CONFIRMED]` — Selecting pieces, settlements, buildings, or tiles surfaces contextual actions, costs, and exact outcomes directly from the engine.
4. **Meaningful Turn 1** `[CONFIRMED]` — Every player begins with immediately actionable economic, expansion, or recruitment decisions on their very first turn.
5. **Engine authority** `[CONFIRMED]` — Every rule, legal-action check, cost, upkeep consequence, combat preview, and economic projection is computed solely by `kings-cove-engine`. The UI never duplicates gameplay logic.

---

## 2. Economy

### 2.1 Resources

King's Cove has **five** economic resources `[CONFIRMED]`:

| Resource | Category | Primary Sources | Tradeable (Bank / Player) |
|---|---|---|---|
| **Wood** | Material | Forest tiles, Lumber Mills | Yes / Yes |
| **Stone** | Material | Quarry tiles, Mines | Yes / Yes |
| **Food** | Material | Farmland tiles | Yes / Yes |
| **Iron** | Material | Mountain tiles, Mines | Yes / Yes |
| **Mana** | Arcane | Turn regen (`+1/turn` up to capacity: base `3`, `+3` per Castle), Held Shrines (`+1/turn`), Mana Crystals | No / No `[EDGE-CASE #1]` |

- All player stockpiles are non-negative integers (`u32`). Stockpiles **never** go negative `[CONFIRMED]`.
- **Resource deficits** (`production < consumption`) are permitted while existing reserves can cover the shortfall `[CONFIRMED]`.

### 2.2 Distributed Automatic Harvesting

At the start of a player's turn, **every** corner settlement owned by that player automatically harvests **every adjacent productive tile** `[CONFIRMED]`.

- **Productive tile:** Any tile that is not `barren` (neutral structures sit on barren tiles) and not blocked.
- **Blocking precedence on a tile:** `Robber` > `Blockade` > `Frost` enchantment `[CONFIRMED]`. A blocked tile yields `0` for all settlements touching it (and emits one block event per affected tile).
- **Base yield per adjacent productive tile** `[CONFIRMED]`:
  - **Outpost:** `1`
  - **Town:** `2`
  - **Castle:** `3`
- **Rich resource tiles** `[CONFIRMED]`:
  - Retained on map generation (non-adjacent placement preserved).
  - Rich tile multiplier: **`2×`** base settlement yield `[PROVISIONAL]`.
  - Applies to **Town and Castle** (retaining existing Outpost exclusion so upgrading on a rich tile remains a major milestone) `[EDGE-CASE #2]`.
- **Production Ring modifier** `[CONFIRMED]`:
  - A completed settlement-and-road ring increases the production of its enclosed tile rather than granting territory or VP.
  - Bonus: **`+1` per adjacent harvesting settlement** on the enclosed tile `[PROVISIONAL]` (equivalently `+6` total across the 6 surrounding corners when unblocked).
- **Bounty enchantment modifier** `[CONFIRMED]`:
  - Doubles the final tile harvest for each settlement touching the enchanted tile (`×2`) `[PROVISIONAL]`.
- **Exact deterministic tile yield formula** for a building `B` touching unblocked productive tile `T`:
  ```text
  base = match B.kind { Outpost => 1, Town => 2, City(Castle) => 3 }
  rich_base = if T.rich && B.kind != Outpost { base * RICH_TILE_MULTIPLIER } else { base }
  ring_bonus = if ring_owner(T) == Some(B.owner) { RING_PRODUCTION_BONUS } else { 0 }
  bounty_mult = if has_bounty(T) { BOUNTY_MULTIPLIER } else { 1 }
  yield(B, T) = (rich_base + ring_bonus) * bounty_mult
  ```
- **First-turn harvesting** `[EDGE-CASE #3]`:
  - Harvesting occurs starting on **Round 1** (removing the legacy `round >= 2` skip). Because harvesting is deterministic and per-player on their own turn start, every player receives their first harvest immediately upon starting Turn 1, ensuring rich first-turn decisions alongside modest starting reserves (`2 Wood, 2 Stone, 2 Food, 1 Iron, 0 Mana` `[PROVISIONAL]`).

### 2.3 Recurring Upkeep

- **Settlements (Outpost, Town, Castle) and Roads:** `0` upkeep `[CONFIRMED]`.
- **Units and applicable Special Buildings:** consume recurring upkeep at the start of the owner's turn (after harvesting) `[CONFIRMED]`.

#### Provisional Upkeep Table `[PROVISIONAL]`

| Entity | Per-Turn Upkeep | Deficit / Unfunded Consequence |
|---|---|---|
| **Villager** | `1 Food` | **Starvation:** `-1 HP` (dies at `0 HP`) |
| **Knight** | `1 Food, 1 Iron` | **Food short:** `-1 HP` starvation. **Iron short:** `EquipmentDegraded` (`-1` combat damage, min `1`, until funded next turn) |
| **Archer** | `1 Food, 1 Wood` | **Food short:** `-1 HP` starvation. **Wood short:** `-1 HP` disrepair |
| **Mage** | `1 Food` | **Starvation:** `-1 HP` (dies at `0 HP`) |
| **Battering Ram** | `1 Wood, 1 Iron` | **Wood short:** `-1 HP` disrepair. **Iron short:** `EquipmentDegraded` (`-1` combat damage, min `1`, until funded next turn) |
| **Wolf (Summon)** | `1 Mana` | **Mana collapse:** `-1 HP` (immediately dissipates since max HP is `1`) |
| **Giant (Summon)** | `2 Mana` | **Mana collapse:** `-2 HP` per unfunded turn (dissipates at `0 HP`) |
| **Market** | `0` (exempt) | Always funded while supported by influence |
| **Defense Tower** | `1 Stone` | Temporarily **Inactive** (does not auto-fire this turn) |
| **Armory** | `1 Iron` | Temporarily **Inactive** (cannot recruit Knights this turn) |
| **Archery Range** | `1 Wood` | Temporarily **Inactive** (cannot recruit Archers this turn) |
| **Arcanum** | `1 Food` | Temporarily **Inactive** (cannot recruit Mages this turn) |
| **Siegeworks** | `1 Wood` | Temporarily **Inactive** (cannot recruit Battering Rams this turn) |

*(Note: A special building that is already inactive due to lost territorial influence does **not** consume upkeep.)* `[EDGE-CASE #4]`

### 2.4 Deficit Resolution & Deterministic Priority Order

When reserves + turn harvest cannot cover all upkeep obligations, resolution follows a strict deterministic order `[CONFIRMED]` `[EDGE-CASE #5]`:

1. **Special Buildings first** (sorted by `TileId` ascending, skipping buildings lacking supporting territorial influence):
   - A building's upkeep is **all-or-nothing**. If reserves cover it, deduct and mark `Active`. Otherwise deduct nothing and mark `Inactive(Unfunded)`.
2. **Mortal Units next** (sorted by `UnitId` ascending):
   - For each resource required by the unit's upkeep, attempt to pay that resource atomically from reserves.
   - If unpaid for that resource, record the resource-specific deficit status and immediately apply any damage consequence (`-1 HP` for Food starvation or Wood disrepair; `EquipmentDegraded` flag for Iron shortage). Units reaching `0 HP` die (dropping any carried relics).
3. **Summoned Creatures last** (sorted by `UnitId` ascending):
   - Attempt to pay full Mana upkeep atomically. If short, deduct nothing for that summon and apply Mana collapse damage (`-1 HP` Wolf, `-2 HP` Giant; dissipates at `0 HP`).

*(Why this order: buildings have small predictable costs and toggling them inactive avoids cascading damage; deterministic ID order guarantees identical results between engine execution and UI `EconomyProjection`.)*

### 2.5 Authoritative Economic Projections

The engine exposes `Game::economy_projection(player)` computing for the player's **next turn** (and current-turn remaining obligations) `[CONFIRMED]`:
- Per-resource **current stockpile**.
- Per-resource **gross production** broken down by source:
  - Settlement harvests (per tile & building, showing rich / ring / bounty modifiers and blocked status)
  - Castle mana generation
  - Held neutral structures (Shrine, Mine, Lumber Mill)
- Per-resource **recurring trade delta** (incoming and outgoing from active recurring trade agreements, noting agreements expected to skip).
- Per-resource **gross upkeep consumption** broken down by active special buildings and units.
- Per-resource **net income** (`i32`, signed).
- **Projected deficits & at-risk entities** (exact list of special buildings that would become inactive and units that would suffer starvation/degradation/collapse if reserves stay unchanged).

---

## 3. Territory & Local Influence

### 3.1 Settlement Influence Geometry `[CONFIRMED]`

- **Outpost:** `0` tiles (no special building influence).
- **Town:** influences its **3 adjacent tiles** (`board.vertex(v).tiles` — up to 3 tiles on interior vertices, fewer on coastal vertices).
- **Castle:** influences **6 nearby tiles** — the **3 adjacent tiles** touching vertex `v` **plus** the **3 outer tiles** touching `board.vertex_neighbors(v)`.

**Exact Hex-Lattice Proof (Pointy-Top Lattice in `engine/src/board.rs`):**
A vertex `v = (vx, vy)` on the integer lattice `(2q + r, 3r)` has physical squared distance `D² = (3·dx² + dy²) / 4` (in units of hex circumradius `R`) to any tile center `(cx, cy)`:
- Distance `1R` (`3·dx² + dy² = 4`): the exact **3 tiles** sharing vertex `v` (`v.tiles`).
- Distance `2R` (`3·dx² + dy² = 16`): the exact **3 tiles** touching `vertex_neighbors(v)` that do not touch `v`.
- Next ring is at `√7 R ≈ 2.646R` (`3·dx² + dy² = 28`).
- Defining Castle influence as `v.tiles ∪ ⋃_{n ∈ vertex_neighbors(v)} n.tiles` yields the exact symmetrical 6-tile footprint on all interior vertices and naturally remains land-contiguous on Wild-shaped coastlines.

### 3.2 Local Building Unlocks & Placement `[CONFIRMED]`

- Building unlocks are **strictly local** to the influenced tile, never kingdom-wide.
- A player's local unlock tier on tile `T` is the highest tier among their settlements influencing `T`:
  - **No influence** → cannot build any special building on `T`.
  - **Town influence** → unlocks `Market`, `Armory`, `ArcheryRange`, `Tower` on `T`.
  - **Castle influence** → unlocks `Market`, `Armory`, `ArcheryRange`, `Tower`, `Arcanum`, `Siegeworks` on `T`.
- **Overlapping influence** is permitted:
  - Multiple owned settlements overlapping `T` grant the highest tier (`Castle > Town`) and provide redundant support if one settlement falls.
  - Multiple players may simultaneously influence `T`.
- **Exclusive placement:** Only **one** special building may exist on tile `T`. Valid placement requires:
  - Tile is non-barren and has no neutral structure.
  - No existing `TileBuilding` on `T`.
  - No robber and no enemy unit on `T` (a friendly unit may stand on `T`).
  - Player has required local influence tier on `T` and sufficient resources.

### 3.3 Supporting Influence Loss & Restoration `[CONFIRMED]`

- Every special building has a required support tier:
  - `Market`, `Armory`, `ArcheryRange`, `Tower` → require at least one owned **Town or Castle** influencing its tile.
  - `Arcanum`, `Siegeworks` → require at least one owned **Castle** influencing its tile.
- **On influence loss** (e.g., the supporting Town/Castle is destroyed and no other owned settlement of sufficient tier covers the tile):
  - The special building remains on the board (not destroyed) and immediately transitions to `Inactive(NoInfluence)`.
  - It provides no capabilities (cannot recruit, Tower does not fire, Market provides no 2:1 discount or recurring-trade unlock) and consumes no upkeep.
  - Emits `Event::TileBuildingStatusChanged`.
- **On influence restoration** (the player later upgrades/builds a Town or Castle whose influence covers the tile at the required tier):
  - Supporting influence is restored automatically.
  - The building resumes `Active` status immediately upon restoration (and will begin paying upkeep on the owner's next turn start) `[EDGE-CASE #6]`.

### 3.4 Production Rings `[CONFIRMED]`

- **Definition:** Tile `T` is ringed by player `P` if and only if:
  1. All 6 edges of `T` hold roads owned by `P`, **and**
  2. All 6 vertices of `T` hold corner buildings (`Outpost`, `Town`, or `Castle`) owned by `P`. `[EDGE-CASE #7]`
- **Effect:** Increases production of enclosed tile `T` for `P`'s adjacent settlements (see Section 2.2).
- **Removed legacy ring effects** `[CONFIRMED]`:
  - No VP award (`RING_POINTS` removed).
  - No separate flat ring payout (`RING_INCOME` removed).
  - No territorial/tile-building zone expansion from rings.
  - No Castle-on-ring prerequisite.
- **Broken & restored rings:** Ring status is derived dynamically from current board state. Destroying any edge road or corner building immediately breaks the ring bonus; rebuilding it immediately restores the bonus.

### 3.5 Roads & Settlement Expansion `[CONFIRMED]`

- Roads sit on tile edges and must connect to an owned corner building or owned road.
- Outposts are built on empty vertices touching an owned road.
- Towns and Castles cannot stand on adjacent vertices (`settlement_nearby` distance-2 rule preserved).
- **No transportation or supply mechanics** `[CONFIRMED]`: roads do not transport resources, carry units, or limit unit supply.
- **Orphaned road behavior** `[EDGE-CASE #8]`: Road network connectivity requires tracing to an owned corner building to build new roads/outposts, and legacy `collapse_orphaned_roads` is **removed** (disconnected roads remain on the board as physical structures and can be reconnected, rather than auto-collapsing like a supply-line mechanic).

---

## 4. Building Progression

### 4.1 Corner Settlements `[CONFIRMED]`

| Tier | Harvest / Adj. Tile | Local Influence | Mana / Turn | Upkeep | Local Unlocks |
|---|---:|---|---:|---:|---|
| **Outpost** | 1 | None | 0 | 0 | None (can upgrade to Town) |
| **Town** | 2 | 3 adjacent tiles | 0 | 0 | Villager recruitment, Market, Armory, Defense Tower |
| **Castle** | 3 | 6 nearby tiles | +3 cap | 0 | All Town unlocks + Arcanum, Siegeworks |

### 4.2 Special Buildings (`TileBuildingKind`) `[CONFIRMED]`

Special buildings **directly provide** their capabilities whenever `Active` (supported by local influence and funded):

| Building | Local Unlock Tier | Direct Capability | Upkeep `[PROVISIONAL]` |
|---|---|---|---|
| **Market** | Town | Grants 2:1 bank sell rate for underlying tile's resource (non-stacking) + unlocks recurring player trade agreements | `0` |
| **Armory** | Town | Directly recruits **Knights** | `1 Iron` |
| **Archery Range** | Town | Directly recruits **Archers** | `1 Wood` |
| **Defense Tower** | Town | Automatically fires at adjacent enemy units & bandits at owner's turn start (no Villager garrisoning required) | `1 Stone` |
| **Arcanum** | Castle | Directly recruits **Mages** | `1 Food` |
| **Siegeworks** | Castle | Directly recruits **Battering Rams** | `1 Wood` |

---

## 5. Military, Combat & Victory

### 5.1 Civilian Villagers & Direct Recruitment `[CONFIRMED]`

- **Villagers are independent civilian units**, never prerequisites or fodder for military units or towers.
  - Villagers can move, collect items, capture/hold neutral structures, and `Repair` adjacent damaged friendly buildings/roads/special buildings.
- **Direct Recruitment (`Action::Recruit`)**:
  - **Villager** → recruited from any owned **Town or Castle** onto an adjacent unoccupied, item-free tile.
  - **Knight** → recruited from any active owned **Armory** onto the Armory's tile or an adjacent unoccupied, item-free tile.
  - **Archer** → recruited from any active owned **Archery Range** onto the Archery Range's tile or an adjacent unoccupied, item-free tile.
  - **Mage** → recruited from any active owned **Arcanum** onto the Arcanum's tile or an adjacent unoccupied, item-free tile.
  - **Battering Ram** → recruited from any active owned **Siegeworks** onto the Siegeworks' tile or an adjacent unoccupied, item-free tile.
- **Recruitment timing & cadence** `[CONFIRMED]` `[EDGE-CASE #9]`:
  - Newly recruited units spawn resting (`0 MP`, action spent — ready on the owner's next turn).
  - Each Town/Castle (for Villagers) and each active special building (for Knight/Mage/Ram) may recruit **at most 1 unit per turn** (`recruited_this_turn` flag reset on `begin_turn`). This rewards building multiple production sites and prevents instant single-turn army bursts from one building.
- **Local Building-Specific Recruitment Capacity** `[CONFIRMED]` `[EDGE-CASE #16]`:
  - Every recruitment building enforces a **local, per-building unit capacity** (centralized in `engine/src/balance/military.rs`), never pooled globally:
    - **Town:** `2` Villagers (`TOWN_VILLAGER_CAPACITY`)
    - **Castle:** `4` Villagers (`CASTLE_VILLAGER_CAPACITY`)
    - **Armory:** `3` Knights (`ARMORY_KNIGHT_CAPACITY`)
    - **Archery Range:** `3` Archers (`ARCHERY_RANGE_ARCHER_CAPACITY`)
    - **Arcanum:** `2` Mages (`ARCANUM_MAGE_CAPACITY`)
    - **Siegeworks:** `2` Battering Rams (`SIEGEWORKS_RAM_CAPACITY`)
  - **Originating-building association:** Each directly recruited unit stores `recruit_origin` pointing to its originating building (`Settlement(VertexId)` or `TileBuilding(TileId)`). Recruitment requires `occupied < max` at the selected building (`RuleError::BuildingCapacityFull` when exhausted).
  - **Free movement & zero micromanagement:** Units travel freely across the map with no proximity restrictions, and there is no manual unit assignment, reassignment, or garrison management. Existing recruitment costs and recurring upkeep remain unchanged.
  - **Unit death:** When a unit dies, it is removed from the board and immediately frees 1 capacity slot at its originating building.
  - **Settlement upgrades:** Upgrading `Town → Castle` preserves all existing Villager associations at that vertex while raising max capacity (`2 → 4`).
  - **Non-building units:** Summoned creatures (`Wolf`, `Giant`, tethered to their Summoner Mage) and exploration `ItemKind::Recruit` Villagers are not recruited from buildings (`recruit_origin = None`) and do not consume building capacity.
  - **Temporary building inactivity (`NoInfluence` / `Unfunded`):** Inactive recruiting buildings are not destroyed; their associated units stay alive, functional, and bound to that building. Recruitment is blocked while inactive, and unit deaths continue to free slots at that building.
  - **Destruction & Reconstruction Edge-Case Rules (Anti-Exploit):**
    1. **Surviving units on destruction:** When a recruitment building is destroyed (`hp == 0`), its living associated units remain **alive and functional** and transition to `RecruitOrigin::Orphaned` (unless the player is eliminated by losing their final corner building).
    2. **No spillover to existing buildings:** Orphaned units never spill into already-standing recruitment buildings; existing buildings keep strictly local occupancy and unit deaths at existing buildings always free local slots there.
    3. **Automatic orphan adoption on construction or capacity-increasing upgrade:** Whenever a player constructs a recruiting special building (`Armory`, `Arcanum`, `Siegeworks`) or upgrades a settlement (`Outpost → Town`, `Town → Castle`) — whether on the **same location** or a **different location** — that building automatically adopts up to its available free capacity (`max - occupied`) of the player's living `Orphaned` units of the matching `UnitKind` in deterministic ascending `UnitId` order.
       - *Same-spot or cross-tile rebuild exploit prevented:* Rebuilding a destroyed `3/3` Armory on the same tile or any other tile immediately adopts the 3 orphaned Knights (`3/3`, 0 free slots). Deliberate demolition/destruction and reconstruction can never yield extra capacity.
       - *Settlement tier mismatch:* If a `4/4` Castle is destroyed (4 orphaned Villagers) and the player rebuilds an Outpost (0 cap, adopts 0) and upgrades it to a Town (cap 2), the Town adopts the 2 lowest-`UnitId` orphaned Villagers (`2/2`); the remaining 2 stay `Orphaned` until adopted by a Castle upgrade (`4/4`) or another Town (`2/2`).
       - *Different building kind or owner:* Orphan adoption strictly matches both `owner` and recruited `UnitKind`. An Arcanum built on a razed Armory's tile starts `0/2 Mages` (Knights stay orphaned for a future Armory); an enemy Armory built on the razed tile starts `0/3 Knights`.
  - **Contextual UI presentation:** Occupied and maximum capacity (e.g., `2/3 Knights`) are shown contextually when selecting a recruitment building, and recruitment is disabled when local capacity is exhausted. No capacity indicators are added to the main HUD.

### 5.2 Deterministic Flexible Combat Matrix `[CONFIRMED]`

- Combat is **100% deterministic** with **no retaliation** and **no randomness**.
- Every unit gets **Movement Points (`MP`)** plus **1 separate Action per turn** (`action_ready`: Attack, Cast Spell, Repair, or Blockade). Using an action does not cost movement, so units can move before, between, or after acting.
- **Flexible combat with natural strengths and weaknesses:** Military units are no longer hard-banned from attacking other target classes (e.g., Knights can damage Towns/Castles weakly; Battering Rams can damage units weakly), except civilian Villagers and spell-focused Mages who do not make melee attacks.
- When an enemy unit occupies an enemy `TileBuilding`, attackers may choose to target either the unit or the `TileBuilding` directly.

#### Provisional Unit Stats & Damage Matrix `[PROVISIONAL]`

| Unit | HP | MP | vs Units / Bandits | vs Outpost / Road / Special Bldg | vs Town / Castle | Role |
|---|---:|---:|---:|---:|---:|---|
| **Villager** | 2 | 3 | — | — | — | Civilian explorer, relic carrier, repairer |
| **Knight** | 5 | 2 | **2** | **2** | **1** | Frontline combatant & tile blockader |
| **Archer** | 2 | 3 | **2** | **1** | **1** | Fast ranged skirmisher (attacks up to 2 tiles away) |
| **Mage** | 2 | 2 | — *(spells)* | — *(spells)* | — *(spells)* | Mobile arcane specialist (XP upgrades) |
| **Battering Ram** | 7 | 1 | **1** | **3** | **3** | Heavy siege engine against structures & castles |
| **Wolf** *(Summon)* | 1 | 3 | **1** | **1** | **0** | Fast flanker / bandit hunter (hit-and-run) |
| **Giant** *(Summon)* | 6 | 1 | **2** | **3** | **2** | Heavy apex bruiser & siege summon |

*(When a unit has `EquipmentDegraded` from unpaid Iron upkeep, its non-zero attack damages are reduced by `1`, minimum `1`.)*

### 5.3 Final Settlement Defense, Elimination & Victory `[CONFIRMED]`

- **Final Settlement Defensive Bonus (Destructible):**
  - Legacy `LastSettlementProtected` invulnerability and `Action::RaidSettlement` are **removed**.
  - When a player is reduced to their **last remaining corner building** (or last Town/Castle while holding no other Town/Castle — specifically: when `player_corner_buildings(owner) == 1` `[EDGE-CASE #10]`):
    - That final settlement gains **Final Stand Defense**: incoming damage from attacks and spells is reduced by **`1` (minimum `1`)** `[PROVISIONAL]`, and upon becoming the player's sole remaining corner building it immediately receives a one-time **`+2` bonus HP** fortification (raising effective max HP by `+2` while it remains their last building) `[PROVISIONAL]`.
    - Because minimum damage is `1`, the final settlement is tough to crack yet **always destructible**.
- **Player Elimination:**
  - When a player's last corner building is destroyed (0 Outposts, 0 Towns, 0 Castles remaining), that player is immediately **eliminated** (`Player.eliminated = true`):
    - Any remaining units, roads, and special buildings of the eliminated player are cleared from the board.
    - All pending or active recurring trade agreements involving the eliminated player are automatically cancelled.
    - Emits `Event::PlayerEliminated { player, by }`.
- **Victory Condition (`VictoryReason::LastSurvivor`)**:
  - **Conquest (Sole Victory Condition):** Destroy every opponent's Outposts, Towns, and Castles (or have them forfeit) until only one non-eliminated, non-forfeited player remains in the match. Victory Points (`VictoryReason::VictoryPoints`, `victory_points`, `TOWN_POINTS`, `CITY_POINTS`, `SHRINE_POINTS`, `RELIC_POINTS`) are completely removed.

---

## 6. Magic

### 6.1 Mana Economy `[CONFIRMED]`

- **Mana** is the fifth resource stored in `Player.resources.mana`.
- **Generation & Capacity:** Every turn generates a flat **`+1 Mana`** (`BASE_MANA_INCOME`) up to the player's **Mana capacity** (`BASE_MANA_CAPACITY = 3`, plus **`+3`** `CASTLE_MANA_CAPACITY` per owned Castle). Passive regeneration never exceeds capacity.
- **No cooldowns:** Legacy `mana_ready_round` (global 4-round cooldown) and `spell_ready_round` (Mage 3-round cooldown) are **completely removed**.
- **Shared pool:** Both Global spells (`CastSpell`) and Mage spells (`CastMageSpell`) deduct their `mana_cost` directly from `player.resources.mana`.
  - Free **Scrolls** (from exploration items) still cast their stored Global spell for `0 Mana`.
  - A Mage uses its 1 per-turn Action and may cast at most **1 spell per turn** (`cast_this_turn`), preventing single-unit infinite cast loops while leaving mana as the strategic limiter and preserving movement.
  - Global spells have no round cooldown and may be cast whenever the player can pay their mana cost `[EDGE-CASE #11]`.
- **Mana Crystal item:** Grants **`+3 Mana`** `[PROVISIONAL]` immediately to the finder's mana stockpile (may exceed Mana capacity).

### 6.2 Spell Catalog & Mana Costs `[PROVISIONAL]`

| Spell | Scope / Unlock | Mana Cost | Effect |
|---|---|---:|---|
| **Windfall** | Global | **5** | Every owned corner building immediately harvests all adjacent unblocked productive tiles (using current yield rules). |
| **Luck** | Global | **3** | Chosen adjacent productive unblocked tile immediately pays `2×` normal harvest to all of caster's settlements touching it. |
| **Lure** | Global | **2** | Relocate any bandit to any unoccupied tile (frozen through current round). |
| **Frost** | Mage Lv1 (Base) | **2** | Enchant own/adj productive tile: blocks harvest for 2 rounds. |
| **Bounty** | Mage Lv1 (Base) | **3** | Enchant own/adj productive tile: `2×` harvest for 2 rounds. |
| **Mend** | Mage Lv2 (Warden) | **2** | Heal `+2 HP` `[PROVISIONAL]` to adjacent friendly unit, building, road, or special building. |
| **Ward** | Mage Lv3 (Warden) | **4** | Create 7-tile ward for 2 rounds; immediately deals `2 dmg` to enemy units & bandits in zone and strikes intruders. |
| **Bolt** | Mage Lv2 (Battlemage) | **2** | Deal `2 dmg` `[PROVISIONAL]` to adjacent enemy unit or bandit. |
| **Shatter** | Mage Lv3 (Battlemage) | **4** | Deal `3 dmg` `[PROVISIONAL]` to adjacent enemy unit, bandit, building, road, or special building (respects Final Stand `-1` reduction). |
| **Summon Wolf** | Mage Lv2 (Summoner) | **2** | Summon a `Wolf` (1 HP, 3 MP, `1 Mana/turn` upkeep) on an adjacent unoccupied tile (max 1 active summon per Mage). |
| **Summon Giant** | Mage Lv3 (Summoner) | **5** | Summon a `Giant` (6 HP, 1 MP, `2 Mana/turn` upkeep) on an adjacent unoccupied tile (max 1 active summon per Mage). |

### 6.3 Mage Progression & Summon Lifecycle `[CONFIRMED]`

- Mage specializations (`Warden`, `Battlemage`, `Summoner`) and XP upgrades (`Lv1 → Lv2: 2 XP`, `Lv2 → Lv3: 3 XP` `[PROVISIONAL]`) are retained.
- Summoned creatures (`Wolf`, `Giant`) consume per-turn Mana upkeep (Section 2.3).
- **Summoner death behavior** `[EDGE-CASE #12]`: If a Summoner Mage dies, its existing summon is **immediately dismissed** (`Event::SummonDismissed`) — fixing the current orphaned-summon bug while keeping the arcane tether intuitive.

---

## 7. Commerce

### 7.1 Bank Exchanges & Market Building `[CONFIRMED]`

- **Standard Bank Exchange:** `4:1` (`4` of any tradeable resource for `1` of any other tradeable resource).
- **Legacy rotating round Market (`Market { hot, warm }`) is removed.**
- **Market Special Building:**
  - Built on a productive resource tile within a Town or Castle influence zone.
  - While **Active** (supported by Town/Castle influence), grants **`2:1`** bank sell rate for **the resource type of the tile it stands on** (e.g., a Market on a Wood tile lets its owner trade `2 Wood → 1 Stone/Food/Iron`).
  - **Non-stacking:** Owning two active Markets on Wood tiles still grants `2:1` on Wood (never `1:1`). Owning one active Market on Wood and one on Stone grants `2:1` on both Wood and Stone.

### 7.2 Immediate Player Trading `[CONFIRMED]`

- Existing immediate player-to-player `TradeOffer` flow (`ProposeTrade`, `AcceptTrade`, `CounterTrade`, `DeclineTrade`, `ConfirmTrade`, `CancelTrade`) is preserved for the 4 tradeable resources (`Wood`, `Stone`, `Food`, `Iron`).

### 7.3 Recurring Player Trade Agreements `[CONFIRMED]`

- **Unlock:** Proposing a recurring trade agreement requires the **proposer** to own at least **one Active Market** `[EDGE-CASE #13]`.
- **Proposal & Acceptance:**
  - Active player sends `Action::ProposeRecurringTrade { to: PlayerId, give: Resources, want: Resources }` (bilateral, non-empty tradeable bundles, non-forfeited/non-eliminated target).
  - Target player responds via `Action::AcceptRecurringTrade` or `Action::DeclineRecurringTrade` (reusing the clean open-offer UX slot or a dedicated pending recurring proposal slot; max 1 pending proposal at a time).
  - Upon acceptance, creates a persistent `RecurringTrade { id, party_a, party_b, a_gives, b_gives, created_round }` and emits `Event::RecurringTradeEstablished`.
- **Automatic Atomic Settlement:**
  - Recurring trades settle **once per round during End-of-Round transition** (after all players finish Round `R` and before Round `R+1` Turn 1 begins) `[EDGE-CASE #14]`.
  - Settled in ascending `RecurringTradeId` order for strict determinism.
  - **All-or-nothing atomicity:** Before transferring, the engine verifies:
    1. Neither party is eliminated or forfeited.
    2. At least one party still holds an active Market (if not, skip with `SkipReason::NoActiveMarket` — agreement stays suspended until restored or cancelled).
    3. `party_a.resources.covers(&a_gives)` **AND** `party_b.resources.covers(&b_gives)`.
  - If all checks pass: both sides deduct and receive simultaneously (`Event::RecurringTradeSettled`).
  - If either party cannot cover their full side: **nothing transfers** (no partial execution) and `Event::RecurringTradeSkipped` is emitted; the agreement remains active for future rounds.
- **Cancellation:**
  - Either party may cancel an active recurring trade at any time during `Phase::Playing` (on their turn or opponent's turn, prior to round-end settlement) via `Action::CancelRecurringTrade { id }`, emitting `Event::RecurringTradeCancelled`.
  - Automatically cancelled if either party is eliminated or forfeits.

---

## 8. Exploration `[CONFIRMED]`

Retained mechanics:
- **Replenishing hidden items** (`ITEMS_PER_PLAYER = 2`, `ITEM_ROUNDS = 2`, distance-weighted spawns).
- **Bandits (`Robber`):** Roam at round end, drawn toward unoccupied neutral structures, block tile production, steal items on landing, seize unoccupied structures.
- **Capturable neutral structures:** `Shrine` (`+1 Mana` at turn start while held), `Mine` (`+1 Iron` or `Stone` at turn start), `LumberMill` (`+1 Wood` at turn start).

**Updated Item Effects for Refactor Compatibility:**
- `ItemKind::Recruit` — Since villager tokens are removed, spawns a free **Villager** (with `0 AP`) directly on the finder's tile if free, else a free neighbor of the finder, else a free tile adjacent to an owned settlement, else refunds `VILLAGER_RECRUIT_COST` in Food `[EDGE-CASE #15]`.
- `ItemKind::ManaCrystal` — Immediately grants `+MANA_CRYSTAL_FIND` (`+3`) Mana (replaces cooldown reset).
- `ItemKind::Scroll` — Grants 1 free cast of a random Global spell (`0 Mana`).
- `IronOre`, `Supplies`, `Trap`, `Hoard` — Retained unchanged (`ItemKind::Relic` removed with Victory Points).

---

## 9. Explicit Deterministic Turn & Round Lifecycle `[CONFIRMED]`

Every state transition follows this exact order with no hidden side effects:

### Phase A — Setup (`Phase::Setup`)
1. Snake draft `[0..n, (0..n).rev()]`:
   - First pass (`0..n`): each player places 1 **Town** (distance-2 rule) + 1 adjacent **Road**.
   - Second pass (`n..2n`): each player places 1 **Outpost** + 1 adjacent **Road**.
2. On final setup road:
   - Spawn initial hidden items (`ITEMS_PER_PLAYER * players.len()`).
   - Transition to `Phase::Playing`, `round = 1`.
   - Call `begin_turn(first_active_player)`.

### Phase B — Turn Start (`begin_turn(player)`)
Executed atomically in this exact sequence:
1. Set `current = player`; clear any stale open immediate trade offer; emit `Event::TurnStarted { player, round }`.
2. Reset per-turn flags for `player`:
   - Units: `unit.ap = mods.apply_unit_movement(unit.kind.max_ap())`, `unit.action_ready = true`, `unit.attacked_this_turn = false`, `unit.cast_this_turn = false`, clear transient `EquipmentDegraded` (re-evaluated in step 6).
   - Settlements & special buildings: `recruited_this_turn = false`.
3. **Distributed Harvesting & Income** (runs on **every round including Round 1**):
   - Every owned corner building harvests all adjacent unblocked productive tiles (applying Rich, Production Ring, and Bounty modifiers) → emit `Event::Produced` / `Event::ProductionBlocked` / `Event::ProductionBlockaded` / `Event::ProductionStopped`.
   - Generate flat `+BASE_MANA_INCOME` Mana (capped at `BASE_MANA_CAPACITY + castles * CASTLE_MANA_CAPACITY`) → emit `Event::ManaGenerated` when `amount > 0`.
   - Held neutral structures (`Shrine`, `Mine`, `LumberMill`) pay income → emit `Event::StructurePaid`.
4. **Upkeep & Deficit Resolution** (deterministic priority order from Section 2.4):
   - Special buildings (influence-supported only, by `TileId`): pay upkeep or set `Inactive(Unfunded)` → emit `Event::UpkeepPaid` / `Event::TileBuildingStatusChanged`.
   - Mortal units (by `UnitId`): pay resource-specific upkeep or apply starvation (`-1 HP`) / degradation (`EquipmentDegraded`) → emit `Event::UpkeepPaid` / `Event::UnitUpkeepDeficit` / `Event::UnitDied`.
   - Summoned units (by `UnitId`): pay Mana upkeep or apply Mana collapse damage → emit `Event::UpkeepPaid` / `Event::UnitUpkeepDeficit` / `Event::SummonDismissed`.
5. **Defense Tower Auto-Fire:**
   - Every **Active** (supported + funded) `Tower` owned by `player` fires `TOWER_DAMAGE` at every adjacent enemy unit and bandit → emit `Event::TowerFired` + damage/kill events.
6. **Victory check** (in case tower kills eliminated a rival's unit? No—buildings determine elimination, but check remains safe).

### Phase C — Action Phase (`Game::apply`)
Active player takes any legal sequence of actions until `Action::EndTurn`:
- Build roads, Outposts, upgrade Town/Castle, build Special Buildings (locally unlocked).
- Recruit Villagers/Knights/Mages/Rams directly from settlements/special buildings.
- Move, Attack, Repair, Lay/Lift Blockade, Upgrade Mage.
- Cast Global Spells and Mage Spells (paying shared Mana).
- Bank trade (4:1 or 2:1 via active Market), immediate player trades, propose/cancel recurring trade agreements.
- Non-active players may answer open immediate/recurring trade proposals, cancel their own active recurring trades, or forfeit.

### Phase D — End of Turn & End of Round (`end_turn` / `end_round`)
1. Advance to next non-eliminated, non-forfeited player.
2. When turn order wraps to the first active player of a new round, execute `end_round`:
   1. **Recurring Trade Settlement:** Process all active `RecurringTrade`s in ascending `id` order atomically (`Event::RecurringTradeSettled` / `Event::RecurringTradeSkipped`).
   2. **Bandit Movement & Structure Seizure:** Movable bandits advance toward unoccupied structures or wander; ward strikes, item stealing, and structure seizures resolve.
   3. **Bandit Spawning:** Check `robbers_quiet_until` and `robber_capacity()`.
   4. **Enchantment Expiry:** Expire `Frost`, `Bounty`, `Ward` with `last_round <= round` (`Event::SpellFaded`).
   5. **Blockade Lifting:** Complete `Blockade::Lifting` with `free_after <= round` (`Event::BlockadeEnded`).
   6. **Item Expiry & Replenishment:** Expire old items (`Event::ItemVanished`), spawn new hidden items (`Event::ItemAppeared`).
   7. Emit `Event::RoundEnded { round }`; increment `round += 1`.
3. Call `begin_turn(next_player)`.

---

## 10. Centralized Provisional Balance Sheet `[PROVISIONAL]`

All values below live exclusively in `engine/src/balance.rs` (zero hardcoded copies in logic or UI). Costs are calibrated for the higher distributed harvest economy (~6–9 resources/turn at game start vs ~2 previously):

### 10.1 Starting State & Construction Costs
| Parameter | Provisional Value | Notes |
|---|---:|---|
| `STARTING_RESOURCES` | `2W, 2S, 2F, 1I, 0M` | Combined with Round 1 harvest (~8–10 res) guarantees immediate Turn 1 actions |
| `ROAD_COST` | `2W, 2S` | Scaled for distributed harvest |
| `OUTPOST_COST` | `3W, 2S, 2F` | New expansion node (1/tile; tuned in Phase 5) |
| `TOWN_UPGRADE_COST` | `2W, 4S, 3F, 2I` | Doubles tile harvest + unlocks 3-tile influence (tuned in Phase 5) |
| `CASTLE_UPGRADE_COST` | `3W, 6S, 5F, 5I` | Triples tile harvest + 6-tile influence + 3 Mana capacity (tuned in Phase 5) |
| `MARKET_COST` | `3W, 3S, 2F` | Town-tier; 0 upkeep (tuned in Phase 5 so Market is a meaningful fork vs Outpost) |
| `ARMORY_COST` | `2W, 3S, 2I` | Town-tier; 1 Iron upkeep (tuned in Phase 5) |
| `ARCHERY_RANGE_COST` | `3W, 3S, 1I` | Town-tier; 1 Wood upkeep, recruits Archers (cap 3) |
| `TOWER_COST` | `2W, 3S, 1I` | Town-tier; 1 Stone upkeep, `TOWER_DAMAGE = 1` (tuned in Phase 5) |
| `ARCANUM_COST` | `3W, 3S, 2F, 2I` | Castle-tier; 1 Mana upkeep (tuned in Phase 5) |
| `SIEGEWORKS_COST` | `4W, 3S, 2I` | Castle-tier; 1 Wood upkeep (tuned in Phase 5) |

### 10.2 Unit Recruitment Costs & Combat Stats
| Unit | Recruit Cost | HP | MP | Upkeep | Unit/Bandit Dmg | Light Struct Dmg | Town/Castle Dmg |
|---|---|---:|---:|---|---:|---:|---:|
| **Villager** | `4F` | 2 | 3 | `1F` | 0 | 0 | 0 |
| **Knight** | `4F, 3I` | 5 | 2 | `1F, 1I` | 2 | 2 | 1 |
| **Archer** | `3W, 3F` | 2 | 3 | `1F, 1W` | 2 | 1 | 1 |
| **Mage** | `4F, 3I, 2M` | 2 | 2 | `1F` | 0 *(spells)* | 0 *(spells)* | 0 *(spells)* |
| **Battering Ram** | `5W, 3I` | 7 | 1 | `1W, 1I` | 1 | 3 | 3 |
| **Wolf** | `2M` *(spell)* | 1 | 3 | `1M` | 1 | 1 | 0 |
| **Giant** | `5M` *(spell)* | 6 | 1 | `2M` | 2 | 3 | 2 |

### 10.3 Building HP & Modifiers
| Parameter | Provisional Value |
|---|---:|
| `ROAD_HP` | `2` |
| `OUTPOST_HP` | `3` |
| `TOWN_HP` | `5` |
| `CASTLE_HP` | `7` |
| `TILE_BUILDING_HP` | `4` |
| `FINAL_SETTLEMENT_BONUS_HP` | `+2` |
| `FINAL_SETTLEMENT_DAMAGE_REDUCTION` | `1` (min `1` dmg) |
| `RICH_TILE_MULTIPLIER` | `2` |
| `RING_PRODUCTION_BONUS` | `+2` per adjacent harvesting settlement (tuned in Phase 5) |
| `BASE_MANA_INCOME` | `1` flat per turn (up to Mana capacity) |
| `BASE_MANA_CAPACITY` | `3` base Mana capacity |
| `CASTLE_MANA_CAPACITY` | `+3` Mana capacity per Castle |
| `MANA_CRYSTAL_FIND` | `3` Mana |
| `BANK_TRADE_RATE` | `4` |
| `MARKET_TRADE_RATE` | `2` |
| `TOWN_VILLAGER_CAPACITY` | `2` Villagers per Town |
| `CASTLE_VILLAGER_CAPACITY` | `4` Villagers per Castle |
| `ARMORY_KNIGHT_CAPACITY` | `3` Knights per Armory |
| `ARCANUM_MAGE_CAPACITY` | `2` Mages per Arcanum |
| `SIEGEWORKS_RAM_CAPACITY` | `2` Battering Rams per Siegeworks |

---

## 11. Edge-Case Resolutions & Review Checklist

Review these deterministic decisions before Phase 2 dispatch — changing any of them after implementation starts is much more expensive than adjusting them now:

| # | Edge Case | Proposed Resolution in This Spec | Alternative |
|---|---|---|---|
| **1** | Can **Mana** be traded? | Non-tradeable at Bank and in Player trades (preserves Castle identity & progressive mana HUD disclosure). | Allow player-to-player Mana trading (still non-bank). |
| **2** | Do **Rich tiles** boost Outposts? | Rich (`2×`) applies to **Town & Castle only** (matches current engine, incentivizes upgrading). | Apply `2×` to Outposts too (Outpost on Rich = 2). |
| **3** | Does **Round 1** harvest? | **Yes** — harvesting runs starting Round 1 so every player has immediate meaningful Turn 1 actions. | Skip Round 1 harvest and give larger `STARTING_RESOURCES`. |
| **4** | Do **Influence-Lost** special buildings consume upkeep? | **No** — disconnected buildings are already inactive and pay `0` upkeep. | Still charge upkeep unless demolished. |
| **5** | Upkeep **deficit priority order**? | Active special buildings (`TileId` order) → mortal units (`UnitId` order) → summons (`UnitId` order). | Units first, then buildings. |
| **6** | When does a **restored** special building reactivate? | Immediately upon regaining Town/Castle influence (begins paying upkeep next turn start). | Remains inactive until next upkeep tick pays for it. |
| **7** | Does a **Production Ring** require a Town/Castle on a corner? | **No** — any 6 owned corner buildings (`Outpost`/`Town`/`Castle`) + 6 owned roads complete a production ring. | Require at least 1 Town or Castle on the ring. |
| **8** | What happens to **orphaned roads** when a connecting building/road is destroyed? | Legacy `collapse_orphaned_roads` is **removed** (no supply-line mechanic); orphaned roads stay on board and can be reconnected, but new roads/outposts require connectivity to an owned corner building. | Keep `collapse_orphaned_roads`. |
| **9** | Per-building **recruitment limit** per turn? | Max **1 recruitment per settlement/special building per turn**, newly recruited units start with `0 AP`. | Unlimited recruits per building per turn (gated only by free tiles & resources). |
| **10** | What qualifies as a player's **Final Settlement**? | Player's last remaining corner building (`player_corner_buildings == 1`) — and losing it eliminates the player. | Last Town/Castle specifically (even if Outposts exist). |
| **11** | Can multiple **Global Spells** be cast in one turn? | **Yes** — mana stockpile is the sole gate (no per-turn cap on global spells; Mages still max 1 spell/turn + 1 AP). | Cap global spells to 1 per turn. |
| **12** | What happens to a **Summon** if its Summoner Mage dies? | Summon is **immediately dismissed** (`SummonDismissed`), fixing the existing orphaned-summon bug. | Summon persists as long as player pays Mana upkeep. |
| **13** | Who must own an active **Market** for recurring trades? | **Proposer** must own an active Market to propose (and at least one party must have an active Market for settlement). | Require **both** parties to own an active Market. |
| **14** | **When** do recurring trade agreements settle? | Once per round at **End-of-Round** (before Round `R+1` starts), in ascending `RecurringTradeId` order, fully atomic. | At the start of `party_a`'s turn between harvest and upkeep. |
| **15** | What does `ItemKind::Recruit` grant without villager cards? | Spawns a free `Villager` (`0 AP`) on an adjacent free tile (fallback: near owned settlement, else `+3 Food`), with `recruit_origin = None` (does not consume building capacity). | Replace with Food/Iron supply bundle. |
| **16** | What happens to unit capacity when a recruitment building is **destroyed and rebuilt**? | Living associated units remain alive & functional and become `Orphaned` (without affecting existing buildings). Any newly built/upgraded compatible building by that owner (same or different spot) automatically adopts up to its free capacity of living `Orphaned` units of matching `UnitKind` in ascending `UnitId` order, preventing demolition/reconstruction capacity exploits. | Same-tile-only tracking (vulnerable to cross-tile rebuild cycling) or global capacity pooling. |

---

## 12. Obsolete Systems Removal Ledger `[CONFIRMED]`

These legacy mechanics must be **completely removed** rather than maintained alongside their replacements:

1. **Random single-tile harvesting** (`rng.pick` per building in `begin_turn`) and `round >= 2` harvest skip.
2. **Legacy ring territory & VP:** `RING_POINTS`, `RING_INCOME`, `Event::RingPaid`, and ring+6-neighbor expansion in `tile_building_zone`.
3. **Kingdom-wide Castle building unlock gate** (`RuleError::RequiresCastle` global check).
4. **Villager token pool & conversion pipeline:** `Cards { villagers }`, `Action::BuyVillager`, `Action::Deploy`, `Action::ConvertUnit`, `TileBuilding.garrisoned`, `Event::CardBought`, `Event::UnitConverted`, `Event::TowerGarrisoned`, `*_CONVERT_COST`, `VILLAGER_CARD_COST`.
5. **Last-settlement invulnerability & raid workaround:** `RuleError::LastSettlementProtected`, `Action::RaidSettlement`, `Event::SettlementRaided`, `RAM_RAID_STEAL`, `sheets::raid_picker`.
6. **Building-destruction VP:** `Player.conquest_vp`, `balance::CONQUEST_POINTS`.
7. **Round-based spell cooldowns & non-mana global spell costs:** `Player.mana_ready_round`, `Unit.spell_ready_round`, `MANA_RECHARGE_ROUNDS`, `MAGE_SPELL_COOLDOWN`, `WINDFALL_COST`/`LUCK_COST`/`LURE_COST` resource bundles, free-global-spells-with-Castle rule.
8. **Random rotating round Market:** `Game.market`, `struct Market`, `open_market`, `MARKET_HOT_RATE`, `MARKET_WARM_RATE`, `Event::MarketOpened`.
9. **Road supply-line collapse:** `collapse_orphaned_roads`, `Event::RoadCollapsed` (pending Confirmation #8).
10. **Legacy UI modes, blocking modals & dead v1 dice code:** `turn_briefing_overlay`, `sheets::item_card`, `sheets::attack_confirm`, `sheets::raid_picker`, `FxKind::Dice`, `art::die`, `Cue::Dice`, `dice_hidden`/`dice_until`, `"roll the dice"` banner copy, `AnimKind::SwapJuggle`/`BanditGlint`, stale v1 `item_reveal` copy.
