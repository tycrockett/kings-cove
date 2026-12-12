//! Pure UI copy, labels, and rulebook text. Every number comes directly from
//! `kings_cove_engine::balance`, and every legality/combat/economy calculation
//! comes from `kings_cove_engine::queries` — zero duplicated rules live here.

use kings_cove_engine::{
    BlockerReason, BuildingKind, CombatPreview, CombatTargetClass, Game, InactiveReason, ItemKind, MageBranch,
    PlayerId, RecurringSkipReason, Resources, Spell, StructureKind, Target, TileBuildingKind, UnitDeficit, UnitKind,
    balance,
};

use crate::art::Glyph;

pub fn building_title(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::Outpost => "Outpost",
        BuildingKind::Town => "Town",
        BuildingKind::City => "Castle",
    }
}

pub fn tile_building_title(kind: TileBuildingKind) -> &'static str {
    match kind {
        TileBuildingKind::Market => "Market",
        TileBuildingKind::Armory => "Armory",
        TileBuildingKind::Tower => "Defense Tower",
        TileBuildingKind::Arcanum => "Arcanum",
        TileBuildingKind::Siegeworks => "Siegeworks",
    }
}

pub fn unit_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Villager => "Villager",
        UnitKind::Knight => "Knight",
        UnitKind::Mage => "Mage",
        UnitKind::BatteringRam => "Battering Ram",
        UnitKind::Wolf => "Wolf",
        UnitKind::Giant => "Giant",
    }
}

pub fn spell_title(spell: Spell) -> &'static str {
    match spell {
        Spell::Windfall => "Windfall",
        Spell::Luck => "Luck",
        Spell::Lure => "Lure",
        Spell::Frost => "Frost",
        Spell::Bounty => "Bounty",
        Spell::Mend => "Mend",
        Spell::Ward => "Ward",
        Spell::Bolt => "Bolt",
        Spell::Shatter => "Shatter",
        Spell::SummonWolf => "Summon Wolf",
        Spell::SummonGiant => "Summon Giant",
    }
}

pub fn spell_summary(spell: Spell) -> String {
    match spell {
        Spell::Windfall => "Every corner building immediately harvests all adjacent unblocked tiles.".to_owned(),
        Spell::Luck => format!("Immediately harvest {}× from one unblocked tile touching your buildings.", balance::LUCK_MULTIPLIER),
        Spell::Lure => "Relocate any bandit to any free tile (frozen through this round).".to_owned(),
        Spell::Frost => format!("Blocks a tile's harvest for {} rounds.", balance::FROST_ROUNDS),
        Spell::Bounty => format!("Multiplies a tile's harvest by {}× for {} rounds.", balance::BOUNTY_MULTIPLIER, balance::BOUNTY_ROUNDS),
        Spell::Mend => format!("Restores {} HP to a friendly unit, building, road, or special building.", balance::MEND_HEAL),
        Spell::Ward => format!("Creates a 7-tile ward dealing {} dmg to enemy units & bandits for {} rounds.", balance::WARD_DAMAGE, balance::WARD_ROUNDS),
        Spell::Bolt => format!("Deals {} dmg to an adjacent enemy unit or bandit.", balance::BOLT_DAMAGE),
        Spell::Shatter => format!("Deals {} dmg to an adjacent enemy unit, bandit, building, road, or special building.", balance::SHATTER_DAMAGE),
        Spell::SummonWolf => format!("Summons a Wolf ({} HP, {} AP, {} upkeep).", balance::WOLF_HP, balance::WOLF_AP, balance::unit_upkeep(UnitKind::Wolf)),
        Spell::SummonGiant => format!("Summons a Giant ({} HP, {} AP, {} upkeep).", balance::GIANT_HP, balance::GIANT_AP, balance::unit_upkeep(UnitKind::Giant)),
    }
}

pub fn spell_rules(spell: Spell) -> Vec<String> {
    let cost = balance::spell_mana_cost(spell);
    let scope = if spell.is_global() {
        format!("Global spell · {cost} Mana (or free with a matching Scroll).")
    } else {
        format!("Mage spell · {cost} Mana + 1 AP (max 1 spell per Mage per turn).")
    };
    let mut lines = vec![scope, spell_summary(spell)];
    if spell.duration_rounds().is_some() {
        lines.push("Casting a tile enchantment on a tile that already holds one replaces it.".to_owned());
    }
    if matches!(spell, Spell::SummonWolf | Spell::SummonGiant) {
        lines.push("Max 1 active summon per Mage. Summons cannot collect items and dissipate if their Mage falls.".to_owned());
    }
    lines
}

pub fn spell_hint(spell: Spell, picked_first: bool) -> String {
    match (spell, picked_first) {
        (Spell::Luck, _) => "Tap a tile touching your building for Luck".to_owned(),
        (Spell::Lure, false) => "Tap the bandit to lure".to_owned(),
        (Spell::Lure, true) => "Tap a free tile to lure it to".to_owned(),
        (Spell::Windfall, _) => String::new(),
        (Spell::Frost | Spell::Bounty | Spell::Ward, _) => {
            format!("Tap your tile or an adjacent tile for {}", spell.name())
        }
        (Spell::Mend, _) => "Tap a damaged friendly unit, building, or road in range".to_owned(),
        (Spell::Bolt, _) => "Tap an adjacent enemy unit or bandit".to_owned(),
        (Spell::Shatter, _) => "Tap an adjacent enemy unit, bandit, building, or road".to_owned(),
        (Spell::SummonWolf | Spell::SummonGiant, _) => "Tap an adjacent free tile to summon".to_owned(),
    }
}

pub fn branch_summary(branch: MageBranch) -> String {
    match branch {
        MageBranch::Warden => format!(
            "Lv 2: Mend (+{} HP, {}M) → Lv 3: Ward ({} dmg 7-tile zone, {}M)",
            balance::MEND_HEAL,
            balance::spell_mana_cost(Spell::Mend),
            balance::WARD_DAMAGE,
            balance::spell_mana_cost(Spell::Ward),
        ),
        MageBranch::Battlemage => format!(
            "Lv 2: Bolt ({} dmg, {}M) → Lv 3: Shatter ({} dmg vs all, {}M)",
            balance::BOLT_DAMAGE,
            balance::spell_mana_cost(Spell::Bolt),
            balance::SHATTER_DAMAGE,
            balance::spell_mana_cost(Spell::Shatter),
        ),
        MageBranch::Summoner => format!(
            "Lv 2: Wolf ({} HP, {} AP, {}M) → Lv 3: Giant ({} HP, {}M)",
            balance::WOLF_HP,
            balance::WOLF_AP,
            balance::spell_mana_cost(Spell::SummonWolf),
            balance::GIANT_HP,
            balance::spell_mana_cost(Spell::SummonGiant),
        ),
    }
}

pub fn blocker_text(blocker: &BlockerReason) -> String {
    match blocker {
        BlockerReason::NotYourTurn => "Wait for your turn".to_owned(),
        BlockerReason::SetupInProgress => "Finish setup first".to_owned(),
        BlockerReason::InsufficientResources { shortfall } => {
            if shortfall.is_empty() {
                "Not enough resources".to_owned()
            } else {
                format!("Need {shortfall}")
            }
        }
        BlockerReason::InsufficientMana { need, have } => format!("Need {need} Mana (have {have})"),
        BlockerReason::NoLocalInfluence { required_tier } => {
            format!("Needs {} influence", building_title(*required_tier))
        }
        BlockerReason::BuildingInactive(InactiveReason::NoInfluence) => "Inactive: lost influence".to_owned(),
        BlockerReason::BuildingInactive(InactiveReason::Unfunded) => "Inactive: unpaid upkeep".to_owned(),
        BlockerReason::AlreadyRecruitedThisTurn => "Already recruited this turn".to_owned(),
        BlockerReason::NoValidTarget => "No valid target".to_owned(),
        BlockerReason::TileOccupied => "Tile is occupied".to_owned(),
        BlockerReason::SettlementTooClose => "Too close to another town/castle".to_owned(),
        BlockerReason::NotConnected => "Connect to your roads".to_owned(),
        BlockerReason::UnitExhausted => "0 AP remaining".to_owned(),
        BlockerReason::AlreadyCastThisTurn => "Already cast this turn".to_owned(),
        BlockerReason::NotEnoughXp { need, have } => format!("Need {need} XP (have {have})"),
        BlockerReason::MageMaxLevel => "Max level reached".to_owned(),
        BlockerReason::RequiresActiveMarket => "Build an active Market".to_owned(),
        BlockerReason::ClearUnitFirst => "Defeat enemy unit first".to_owned(),
        BlockerReason::Rule(e) => e.to_string(),
    }
}

pub fn inactive_label(reason: InactiveReason) -> &'static str {
    match reason {
        InactiveReason::NoInfluence => "No influence",
        InactiveReason::Unfunded => "Unfunded",
    }
}

pub fn deficit_label(deficit: UnitDeficit) -> String {
    match deficit {
        UnitDeficit::Starving => format!("Starving (-{} HP)", balance::STARVATION_DAMAGE),
        UnitDeficit::EquipmentDegraded => format!("Degraded (-{} dmg)", balance::DEGRADED_DAMAGE_PENALTY),
        UnitDeficit::Disrepair => format!("Disrepair (-{} HP)", balance::DISREPAIR_DAMAGE),
        UnitDeficit::ManaCollapse => "Mana collapse".to_owned(),
    }
}

pub fn recurring_skip_label(reason: RecurringSkipReason) -> &'static str {
    match reason {
        RecurringSkipReason::PartyInactive => "Party inactive",
        RecurringSkipReason::NoActiveMarket => "No active Market",
        RecurringSkipReason::InsufficientResources => "Short resources",
    }
}

/// Concise label for a combat target, using authoritative engine state.
pub fn target_label(g: &Game, names: &[String], target: Target) -> String {
    match target {
        Target::Robber(_) => "Bandit".to_owned(),
        Target::Unit(u) => g
            .unit(u)
            .map(|u| format!("{}'s {}", player_name(names, u.owner), unit_title(u.kind)))
            .unwrap_or_else(|| "Enemy unit".to_owned()),
        Target::Building(v) => g
            .building(v)
            .map(|b| format!("{}'s {}", player_name(names, b.owner), building_title(b.kind)))
            .unwrap_or_else(|| "Building".to_owned()),
        Target::Road(e) => g
            .road(e)
            .map(|r| format!("{}'s Road", player_name(names, r.owner)))
            .unwrap_or_else(|| "Road".to_owned()),
        Target::TileBuilding(t) => g
            .tile_building(t)
            .map(|tb| format!("{}'s {}", player_name(names, tb.owner), tile_building_title(tb.kind)))
            .unwrap_or_else(|| "Building".to_owned()),
    }
}

/// Short inline preview summary directly from `CombatPreview`.
pub fn combat_preview_badge(preview: &CombatPreview) -> String {
    if preview.eliminates_player.is_some() {
        format!("-{} · Eliminates!", preview.damage)
    } else if preview.destroys_target {
        format!("-{} · Destroys", preview.damage)
    } else {
        format!("-{} · {}→{} HP", preview.damage, preview.target_hp_before, preview.target_hp_after)
    }
}

pub fn item_title(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::IronOre => "Iron ore",
        ItemKind::Supplies => "Supplies",
        ItemKind::ManaCrystal => "Mana crystal",
        ItemKind::Scroll => "Spell scroll",
        ItemKind::Recruit => "Recruit",
        ItemKind::Relic => "Relic",
        ItemKind::Trap => "Trap",
        ItemKind::Hoard => "Bandit's hoard",
    }
}

pub fn item_rule(kind: ItemKind) -> String {
    match kind {
        ItemKind::IronOre => format!("Grants {}.", balance::IRON_ORE_FIND),
        ItemKind::Supplies => format!("Grants {} of one tradeable resource.", balance::SUPPLIES_FIND),
        ItemKind::ManaCrystal => format!("Immediately grants +{} Mana.", balance::MANA_CRYSTAL_FIND),
        ItemKind::Scroll => "Grants one free (0 Mana) cast of a random global spell.".to_owned(),
        ItemKind::Recruit => {
            format!("Spawns a free Villager (0 AP) nearby (or refunds {} if no free tile).", balance::VILLAGER_RECRUIT_COST)
        }
        ItemKind::Relic => format!(
            "Carried by the unit. Deliver next to any of your buildings for +{} permanent VP. Drops if the carrier falls.",
            balance::RELIC_POINTS
        ),
        ItemKind::Trap => format!("Deals {} damage to the discovering unit.", balance::TRAP_DAMAGE),
        ItemKind::Hoard => format!("Grants {}, and spawns a bandit on an adjacent tile.", balance::HOARD_FIND),
    }
}

pub fn item_found(kind: ItemKind, count: u32, gained: &Resources, scroll: Option<Spell>) -> String {
    match kind {
        ItemKind::IronOre | ItemKind::Supplies | ItemKind::Hoard => format!("{}: +{gained}", item_title(kind)),
        ItemKind::ManaCrystal => format!("Mana crystal: +{} Mana", balance::MANA_CRYSTAL_FIND),
        ItemKind::Scroll => format!("Scroll: free {}", scroll.map_or("spell", Spell::name)),
        ItemKind::Recruit => {
            if gained.is_empty() {
                "Recruit: a free Villager joined".to_owned()
            } else {
                format!("Recruit: +{gained}")
            }
        }
        ItemKind::Relic => format!("Relic picked up! Bring home for +{} VP", count * balance::RELIC_POINTS),
        ItemKind::Trap => format!("A trap! Took {} damage", balance::TRAP_DAMAGE),
    }
}

pub fn structure_title(kind: StructureKind) -> &'static str {
    match kind {
        StructureKind::Shrine => "Shrine",
        StructureKind::Mine => "Mine",
        StructureKind::LumberMill => "Lumber mill",
    }
}

pub fn structure_gain(kind: StructureKind) -> String {
    match kind {
        StructureKind::Shrine => format!("+{} VP", balance::SHRINE_POINTS),
        StructureKind::Mine => format!("+{} iron or stone/turn", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("+{} wood/turn", balance::MILL_YIELD),
    }
}

pub fn structure_rule(kind: StructureKind) -> String {
    match kind {
        StructureKind::Shrine => format!("Worth {} VP while your unit stands on it.", balance::SHRINE_POINTS),
        StructureKind::Mine => format!("Pays the holder {} iron or stone at turn start.", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("Pays the holder {} wood at turn start.", balance::MILL_YIELD),
    }
}

pub fn player_name(names: &[String], p: PlayerId) -> String {
    names.get(p.index()).cloned().unwrap_or_else(|| format!("Player {}", p.0 + 1))
}

pub struct Section {
    pub title: String,
    pub glyph: Option<Glyph>,
    pub cost: Option<Resources>,
    pub lines: Vec<String>,
}

pub fn goals_text() -> String {
    let goals: Vec<String> = balance::VICTORY_POINT_GOALS.iter().map(u32::to_string).collect();
    match goals.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => goals.join(""),
    }
}

pub fn rulebook(goal: Option<u32>) -> Vec<Section> {
    let page = |title: &str, glyph, cost, lines: Vec<String>| Section { title: title.to_owned(), glyph, cost, lines };
    let start = balance::STARTING_RESOURCES;
    let mut pages = vec![
        page(
            "Goal & Victory",
            Some(Glyph::Building(BuildingKind::City)),
            None,
            vec![
                match goal {
                    Some(goal) => format!("Win by reaching {goal} Victory Points, or by being the Last Survivor standing."),
                    None => format!("Win by reaching the match's VP goal ({}), or by being the Last Survivor standing.", goals_text()),
                },
                format!(
                    "Towns: {} VP · Castles: {} VP · Held Shrines: {} VP · Delivered Relics: {} VP.",
                    balance::TOWN_POINTS,
                    balance::CITY_POINTS,
                    balance::SHRINE_POINTS,
                    balance::RELIC_POINTS,
                ),
            ],
        ),
        page(
            "Turns, Harvesting & Upkeep",
            None,
            None,
            vec![
                format!("Setup: place a Town + Road, then an Outpost + Road. Everyone starts with {start}."),
                format!(
                    "Deterministic harvesting starts on Round 1: every settlement harvests all adjacent unblocked tiles (Outpost {}, Town {}, Castle {}; {}× on Rich tiles for Towns/Castles; +{} per settlement on Production Rings; {}× under Bounty).",
                    balance::OUTPOST_YIELD,
                    balance::TOWN_YIELD,
                    balance::CITY_YIELD,
                    balance::RICH_TILE_MULTIPLIER,
                    balance::RING_PRODUCTION_BONUS,
                    balance::BOUNTY_MULTIPLIER,
                ),
                format!(
                    "Recurring upkeep runs after harvesting. Settlements & roads have 0 upkeep. Unfunded special buildings turn Inactive; unfunded units suffer starvation (-{} HP), disrepair (-{} HP), Iron degradation (-{} dmg, min {}), or Mana collapse.",
                    balance::STARVATION_DAMAGE,
                    balance::DISREPAIR_DAMAGE,
                    balance::DEGRADED_DAMAGE_PENALTY,
                    balance::MIN_EFFECTIVE_DAMAGE,
                ),
                "Tap your resource bar anytime to open the Economy Breakdown and inspect exact production, trades, upkeep, and deficit alerts.".to_owned(),
            ],
        ),
        page(
            "Settlements & Local Influence",
            Some(Glyph::Building(BuildingKind::Town)),
            None,
            vec![
                format!("Road ({}): {} HP. Connects your expansion across tile edges.", balance::ROAD_COST, balance::ROAD_HP),
                format!("Outpost ({}): {} HP, 0 VP, {} yield/tile, no local influence.", balance::OUTPOST_COST, balance::OUTPOST_HP, balance::OUTPOST_YIELD),
                format!("Town ({}): {} HP, {} VP, {} yield/tile, 3-tile local influence (unlocks Market, Armory, Tower), recruits Villagers.", balance::TOWN_UPGRADE_COST, balance::TOWN_HP, balance::TOWN_POINTS, balance::TOWN_YIELD),
                format!("Castle ({}): {} HP, {} VP, {} yield/tile, 6-tile local influence (adds Arcanum & Siegeworks), +{} Mana/turn.", balance::CITY_UPGRADE_COST, balance::CITY_HP, balance::CITY_POINTS, balance::CITY_YIELD, balance::CASTLE_MANA_INCOME),
                format!("Production Ring: 6 owned roads + 6 owned corner buildings around a tile add +{} yield per adjacent settlement.", balance::RING_PRODUCTION_BONUS),
                "If a supporting Town/Castle falls and leaves a special building outside influence, it stays on the board as Inactive (0 upkeep) until influence is restored.".to_owned(),
            ],
        ),
        page(
            "Special Buildings",
            Some(Glyph::TileBuilding(TileBuildingKind::Market)),
            None,
            TileBuildingKind::ALL
                .into_iter()
                .map(|k| {
                    let upkeep = balance::tile_building_upkeep(k);
                    let up_s = if upkeep.is_empty() { "0 upkeep".to_owned() } else { format!("{upkeep}/turn upkeep") };
                    let role = match k {
                        TileBuildingKind::Market => format!("{}:1 bank rate on its tile's resource & unlocks recurring trades", balance::MARKET_TRADE_RATE),
                        TileBuildingKind::Armory => format!("Recruits Knights ({})", balance::KNIGHT_RECRUIT_COST),
                        TileBuildingKind::Tower => format!("Auto-fires {} dmg at adjacent enemies & bandits on turn start", balance::TOWER_DAMAGE),
                        TileBuildingKind::Arcanum => format!("Recruits Mages ({})", balance::MAGE_RECRUIT_COST),
                        TileBuildingKind::Siegeworks => format!("Recruits Battering Rams ({})", balance::RAM_RECRUIT_COST),
                    };
                    format!(
                        "• {} ({} tier, {}, {}): {}.",
                        tile_building_title(k),
                        building_title(k.required_tier()),
                        k.cost(),
                        up_s,
                        role,
                    )
                })
                .collect(),
        ),
        page(
            "Units, Combat & Final Stand",
            Some(Glyph::Unit(UnitKind::Knight)),
            None,
            vec![
                "Recruit units directly from your Towns/Castles (Villagers) and active Armory/Arcanum/Siegeworks (max 1/building/turn, spawns with 0 AP).".to_owned(),
                format!(
                    "• Villager ({}, {} HP, {} AP, {} upkeep): civilian explorer, banks Relics, holds structures, repairs (+{} HP).",
                    balance::VILLAGER_RECRUIT_COST,
                    balance::VILLAGER_HP,
                    balance::VILLAGER_AP,
                    balance::unit_upkeep(UnitKind::Villager),
                    balance::REPAIR_AMOUNT,
                ),
                format!(
                    "• Knight ({}, {} HP, {} AP, {} upkeep): {} dmg vs units/light structures, {} vs settlements; can blockade.",
                    balance::KNIGHT_RECRUIT_COST,
                    balance::KNIGHT_HP,
                    balance::KNIGHT_AP,
                    balance::unit_upkeep(UnitKind::Knight),
                    balance::combat_damage(UnitKind::Knight, CombatTargetClass::UnitOrRobber),
                    balance::combat_damage(UnitKind::Knight, CombatTargetClass::Settlement),
                ),
                format!(
                    "• Battering Ram ({}, {} HP, {} AP, {} upkeep): {} dmg vs units, {} vs structures & settlements.",
                    balance::RAM_RECRUIT_COST,
                    balance::RAM_HP,
                    balance::RAM_AP,
                    balance::unit_upkeep(UnitKind::BatteringRam),
                    balance::combat_damage(UnitKind::BatteringRam, CombatTargetClass::UnitOrRobber),
                    balance::combat_damage(UnitKind::BatteringRam, CombatTargetClass::Settlement),
                ),
                format!(
                    "• Mage ({}, {} HP, {} AP, {} upkeep): casts Mana spells and spends player XP ({} / {} XP) to unlock Warden, Battlemage, or Summoner trees.",
                    balance::MAGE_RECRUIT_COST,
                    balance::MAGE_HP,
                    balance::MAGE_AP,
                    balance::unit_upkeep(UnitKind::Mage),
                    balance::MAGE_LV2_XP,
                    balance::MAGE_LV3_XP,
                ),
                format!(
                    "Final Stand: a player's last remaining corner building gains +{} bonus HP and -{} incoming damage (min {}), but remains destructible. Losing it eliminates the player.",
                    balance::FINAL_SETTLEMENT_BONUS_HP,
                    balance::FINAL_SETTLEMENT_DAMAGE_REDUCTION,
                    balance::MIN_EFFECTIVE_DAMAGE,
                ),
            ],
        ),
        page(
            "Magic & Shared Mana",
            Some(Glyph::Spellbook),
            None,
            vec![
                format!("Each Castle generates +{} Mana at turn start. Mana Crystals grant +{} Mana. Mana cannot be traded.", balance::CASTLE_MANA_INCOME, balance::MANA_CRYSTAL_FIND),
                "No spell cooldowns! Both Global spells and Mage spells draw from your shared Mana pool. Scrolls cast Global spells for 0 Mana.".to_owned(),
                format!("Earn +{} XP from items, spells, kills, and razed buildings to upgrade Mages.", balance::XP_PER_ACTION),
            ],
        ),
    ];

    pages.extend(Spell::ALL.into_iter().map(|spell| Section {
        title: format!("Spell: {}", spell_title(spell)),
        glyph: Some(Glyph::Spell(spell)),
        cost: Some(spell.cost()),
        lines: spell_rules(spell),
    }));

    let mut items = vec![format!(
        "Hidden items appear across the island ({} per player) and vanish after {} rounds. Any non-summon unit can collect them (+{} XP).",
        balance::ITEMS_PER_PLAYER,
        balance::ITEM_ROUNDS,
        balance::XP_PER_ACTION,
    )];
    items.extend(ItemKind::ALL.into_iter().map(|kind| format!("• {}: {}", item_title(kind), item_rule(kind))));
    pages.push(page("Items & Relics", Some(Glyph::Chest), None, items));

    let mut structs = vec![
        "Barren structure tiles serve whichever player has a unit standing on them, and draw wandering bandits while empty.".to_owned(),
    ];
    structs.extend(StructureKind::ALL.into_iter().map(|kind| format!("• {}: {}", structure_title(kind), structure_rule(kind))));
    pages.push(page("Shrines, Mines & Mills", Some(Glyph::Shrine), None, structs));

    pages.push(page(
        "Commerce & Recurring Trades",
        Some(Glyph::Trade),
        None,
        vec![
            format!("Standard bank exchange is {}:1 for Wood, Stone, Food, or Iron (Mana cannot be traded).", balance::BANK_TRADE_RATE),
            format!("An active Market grants a {}:1 bank sell rate for its tile's resource (non-stacking) and unlocks Recurring Trade Agreements.", balance::MARKET_TRADE_RATE),
            "Recurring Trades settle automatically at the end of each round (all-or-nothing) and can be cancelled by either party anytime.".to_owned(),
        ],
    ));

    pages
}
