//! Pure UI copy, labels, and rulebook text. Every number comes directly from
//! `kings_cove_engine::balance`, and every legality/combat/economy calculation
//! comes from `kings_cove_engine::queries` — zero duplicated rules live here.

use kings_cove_engine::{
    BlockerReason, BuildingCapacity, BuildingKind, CombatPreview, CombatTargetClass, DeficitConsequence, Faction, Game,
    InactiveReason, ItemKind, MageBranch, PlayerId, RecurringSkipReason, Resource, Resources, Season,
    SeasonalModifiers, SpawnerStatus, Spell, StarvationWarning, StructureKind, Target, TileBuildingKind, UnitDeficit,
    UnitKind, balance,
};

use crate::art::Glyph;

pub fn building_title(kind: BuildingKind) -> &'static str {
    building_title_for(kind, Faction::Human)
}

pub fn building_title_for(kind: BuildingKind, faction: Faction) -> &'static str {
    match (faction, kind) {
        (Faction::Human, BuildingKind::Outpost) => "Outpost",
        (Faction::Human, BuildingKind::Town) => "Town",
        (Faction::Human, BuildingKind::City) => "Castle",
        (Faction::Undead, BuildingKind::Outpost) => "Cairn",
        (Faction::Undead, BuildingKind::Town) => "Barrow",
        (Faction::Undead, BuildingKind::City) => "Bonekeep",
    }
}

pub fn tile_building_title(kind: TileBuildingKind) -> &'static str {
    match kind {
        TileBuildingKind::Market => "Market",
        TileBuildingKind::Armory => "Armory",
        TileBuildingKind::ArcheryRange => "Archery Range",
        TileBuildingKind::Arcanum => "Arcanum",
        TileBuildingKind::Siegeworks => "Siegeworks",
        TileBuildingKind::Tollhouse => "Tollhouse",
        TileBuildingKind::RuneVault => "Rune-Vault",
        TileBuildingKind::SaltCrypt => "Salt-Crypt",
        TileBuildingKind::WreckYard => "Wreck-Yard",
    }
}

pub fn unit_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Villager => "Villager",
        UnitKind::Scout => "Scout",
        UnitKind::Knight => "Knight",
        UnitKind::Archer => "Archer",
        UnitKind::Mage => "Mage",
        UnitKind::BatteringRam => "Battering Ram",
        UnitKind::Wolf => "Wolf",
        UnitKind::Giant => "Giant",
        UnitKind::Thrall => "Thrall",
        UnitKind::LanternShade => "Lantern-Shade",
        UnitKind::Skeleton => "Skeleton",
        UnitKind::Necromancer => "Necromancer",
        UnitKind::BoneCatapult => "Bone Catapult",
        UnitKind::RisenCrewman => "Risen Crewman",
        UnitKind::BoneSlinger => "Bone Slinger",
        UnitKind::SeaColossus => "Sea-Colossus",
    }
}

pub fn unit_plural(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Villager => "Villagers",
        UnitKind::Scout => "Scouts",
        UnitKind::Knight => "Knights",
        UnitKind::Archer => "Archers",
        UnitKind::Mage => "Mages",
        UnitKind::BatteringRam => "Battering Rams",
        UnitKind::Wolf => "Wolves",
        UnitKind::Giant => "Giants",
        UnitKind::Thrall => "Thralls",
        UnitKind::LanternShade => "Lantern-Shades",
        UnitKind::Skeleton => "Skeletons",
        UnitKind::Necromancer => "Necromancers",
        UnitKind::BoneCatapult => "Bone Catapults",
        UnitKind::RisenCrewman => "Risen Crewmen",
        UnitKind::BoneSlinger => "Bone Slingers",
        UnitKind::SeaColossus => "Sea-Colossi",
    }
}

pub fn capacity_label(cap: BuildingCapacity) -> String {
    format!("{}/{} {}", cap.occupied, cap.max, unit_plural(cap.unit_kind))
}

pub fn spawner_status_text(st: &SpawnerStatus) -> String {
    if st.cold {
        "Cold in Winter · spawning paused".to_owned()
    } else if st.paused && st.resume_pending {
        "Paused · resumes next turn".to_owned()
    } else if st.paused {
        "Paused · 0 upkeep · units -1 dmg".to_owned()
    } else if let Some(reason) = st.inactive {
        format!("Inactive ({}) · units -1 dmg", inactive_label(reason))
    } else if st.capacity.is_full() {
        format!("Full ({})", capacity_label(st.capacity))
    } else if st.spawn_cooldown > 0 {
        format!("Recovering · {} turn{} to spawn", st.spawn_cooldown + 1, if st.spawn_cooldown == 0 { "" } else { "s" })
    } else {
        format!("Spawns {} end of turn", unit_title(st.unit_kind))
    }
}

pub fn spell_title(spell: Spell) -> &'static str {
    spell.name()
}

pub fn spell_summary(spell: Spell) -> String {
    match spell {
        Spell::Windfall => "Every corner building immediately harvests all adjacent unblocked tiles.".to_owned(),
        Spell::Luck => format!("Immediately harvest {}× from one unblocked tile touching your buildings.", balance::LUCK_MULTIPLIER),
        Spell::Lure => "Relocate any bandit or spider to any free tile (frozen through this round; Stone Giants are immune).".to_owned(),
        Spell::TideReap => format!(
            "Immediately harvests up to {} tiles and gains +1 Mana per {} Food reaped.",
            balance::WINDFALL_MAX_TILES,
            balance::TIDE_REAP_FOOD_PER_MANA,
        ),
        Spell::SeaMist => format!(
            "Target your tile for {}× instant harvest, or an enemy tile to curse & block it for {} rounds.",
            balance::LUCK_MULTIPLIER,
            balance::FROST_ROUNDS,
        ),
        Spell::PressGang => "Converts any roaming bandit or spider into a loyal Skeleton Warrior (Stone Giants are immune).".to_owned(),
        Spell::Frost => format!("Blocks a tile's harvest for {} rounds.", balance::FROST_ROUNDS),
        Spell::HexWard => format!(
            "Places a single-tile ward dealing {} dmg to enemy units & bandits on or entering that tile for {} rounds.",
            balance::WARD_DAMAGE,
            balance::WARD_ROUNDS,
        ),
        Spell::Bounty => format!("Multiplies a tile's harvest by {}× for {} rounds.", balance::BOUNTY_MULTIPLIER, balance::BOUNTY_ROUNDS),
        Spell::Mend => format!("Restores {} HP to a friendly unit, building, road, or special building.", balance::MEND_HEAL),
        Spell::Ward => format!("Creates a 7-tile ward dealing {} dmg to enemy units & bandits for {} rounds.", balance::WARD_DAMAGE, balance::WARD_ROUNDS),
        Spell::Bolt => format!("Deals {} dmg to an adjacent enemy unit or bandit.", balance::BOLT_DAMAGE),
        Spell::Shatter => format!("Deals {} dmg to an adjacent enemy unit, bandit, building, road, or special building.", balance::SHATTER_DAMAGE),
        Spell::SummonWolf => format!("Summons a Wolf ({} HP, {} MP, {} upkeep).", balance::WOLF_HP, balance::WOLF_AP, balance::unit_upkeep(UnitKind::Wolf)),
        Spell::SummonGiant => format!("Summons a Giant ({} HP, {} MP, {} upkeep).", balance::GIANT_HP, balance::GIANT_AP, balance::unit_upkeep(UnitKind::Giant)),
        Spell::GraveHex => format!(
            "Places a single-tile necrotic hex dealing {} dmg to enemy units & bandits on or entering that tile for {} rounds.",
            balance::WARD_DAMAGE,
            balance::WARD_ROUNDS,
        ),
        Spell::KnitBone => format!(
            "Heals +{} HP to every allied unit on a tile, or repairs +{} HP to a structure.",
            balance::KNIT_BONE_STACK_HEAL,
            balance::KNIT_BONE_STRUCT_HEAL,
        ),
        Spell::FogShroud => format!(
            "Creates a 7-tile spectral fog dealing {} dmg to enemy units & bandits for {} rounds.",
            balance::WARD_DAMAGE,
            balance::WARD_ROUNDS,
        ),
        Spell::Siphon => format!(
            "Deals {} dmg to an adjacent enemy unit or bandit (+{} bonus Mana on kill).",
            balance::SIPHON_DAMAGE,
            balance::SIPHON_KILL_MANA,
        ),
        Spell::RuinTide => format!(
            "Deals {} dmg to EVERY enemy unit on a tile, or {} dmg to an enemy structure.",
            balance::RUIN_TIDE_UNIT_DAMAGE,
            balance::RUIN_TIDE_STRUCT_DAMAGE,
        ),
        Spell::RaiseDead => format!(
            "Immediately raises up to {} Skeletons onto the Necromancer's tile (up to {} carried).",
            balance::RAISE_DEAD_COUNT,
            balance::NECROMANCER_RETINUE_BASE,
        ),
        Spell::RaiseSeaColossus => format!(
            "Summons a Sea-Colossus ({} HP, {} MP, {} upkeep).",
            balance::SEA_COLOSSUS_HP,
            balance::SEA_COLOSSUS_AP,
            balance::unit_upkeep(UnitKind::SeaColossus),
        ),
    }
}

pub fn spell_rules(spell: Spell) -> Vec<String> {
    let cost = balance::spell_mana_cost(spell);
    let caster_label = if spell.faction() == Faction::Undead { "Necromancer" } else { "Mage" };
    let scope = if spell.is_global() {
        format!("Global spell · {cost} Mana (or free with a matching Scroll).")
    } else {
        format!("{caster_label} spell · {cost} Mana + 1 Action (max 1 spell per {caster_label} per turn).")
    };
    let mut lines = vec![scope, spell_summary(spell)];
    if spell.duration_rounds().is_some() {
        lines.push("Casting a tile enchantment on a tile that already holds one replaces it.".to_owned());
    }
    if matches!(
        spell,
        Spell::SummonWolf
            | Spell::SummonGiant
            | Spell::RaiseSeaColossus
    ) {
        lines.push(format!(
            "Max 1 active summon per {caster_label}. Summons cannot collect items and dissipate if their {caster_label} falls."
        ));
    }
    lines
}

pub fn spell_hint(spell: Spell, picked_first: bool) -> String {
    match (spell, picked_first) {
        (Spell::Luck, _) => "Tap a tile touching your building for Luck".to_owned(),
        (Spell::SeaMist, _) => "Tap your tile (2× harvest) or an enemy tile (curse & block)".to_owned(),
        (Spell::PressGang, _) => "Tap any bandit or spider to turn it into a loyal Skeleton".to_owned(),
        (Spell::Lure, false) => "Tap the bandit or spider to lure".to_owned(),
        (Spell::Lure, true) => "Tap a free tile to lure it to".to_owned(),
        (Spell::Windfall | Spell::TideReap, _) => String::new(),
        (Spell::Frost | Spell::HexWard | Spell::GraveHex | Spell::Bounty | Spell::Ward | Spell::FogShroud, _) => {
            format!("Tap your tile or an adjacent tile for {}", spell.name())
        }
        (Spell::Mend | Spell::KnitBone, _) => "Tap a damaged friendly unit, building, or road in range".to_owned(),
        (Spell::Bolt | Spell::Siphon, _) => "Tap an adjacent enemy unit, creature, or empty spider web".to_owned(),
        (Spell::Shatter | Spell::RuinTide, _) => "Tap an adjacent enemy unit, creature, web, building, or road".to_owned(),
        (Spell::RaiseDead, _) => "Tap the Necromancer's tile to raise Skeletons".to_owned(),
        (
            Spell::SummonWolf
            | Spell::SummonGiant
            | Spell::RaiseSeaColossus,
            _,
        ) => "Tap an adjacent free tile to summon".to_owned(),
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
            "Lv 2: Wolf ({} HP, {} MP, {}M) → Lv 3: Giant ({} HP, {} MP, {}M)",
            balance::WOLF_HP,
            balance::WOLF_AP,
            balance::spell_mana_cost(Spell::SummonWolf),
            balance::GIANT_HP,
            balance::GIANT_AP,
            balance::spell_mana_cost(Spell::SummonGiant),
        ),
        MageBranch::GraveKeeper => format!(
            "Lv 2: Knit Bone (+{} stack heal, {}M) → Lv 3: Fog-Shroud ({} dmg 7-tile zone, {}M)",
            balance::KNIT_BONE_STACK_HEAL,
            balance::spell_mana_cost(Spell::KnitBone),
            balance::WARD_DAMAGE,
            balance::spell_mana_cost(Spell::FogShroud),
        ),
        MageBranch::HexWeaver => format!(
            "Lv 2: Siphon ({} dmg +{}M kill, {}M) → Lv 3: Ruin-Tide ({} AoE / {} struct, {}M)",
            balance::SIPHON_DAMAGE,
            balance::SIPHON_KILL_MANA,
            balance::spell_mana_cost(Spell::Siphon),
            balance::RUIN_TIDE_UNIT_DAMAGE,
            balance::RUIN_TIDE_STRUCT_DAMAGE,
            balance::spell_mana_cost(Spell::RuinTide),
        ),
        MageBranch::BoneCaller => format!(
            "Lv 2: Raise Dead (+{} Skels, {}M) → Lv 3: Sea-Colossus ({} HP, {} MP, {}M)",
            balance::RAISE_DEAD_COUNT,
            balance::spell_mana_cost(Spell::RaiseDead),
            balance::SEA_COLOSSUS_HP,
            balance::SEA_COLOSSUS_AP,
            balance::spell_mana_cost(Spell::RaiseSeaColossus),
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
            format!("Needs {}", building_title(*required_tier))
        }
        BlockerReason::BuildingInactive(InactiveReason::NoInfluence) => "Inactive: lost influence".to_owned(),
        BlockerReason::BuildingInactive(InactiveReason::Unfunded) => "Inactive: unpaid upkeep".to_owned(),
        BlockerReason::BuildingInactive(InactiveReason::Paused) => "Paused by owner".to_owned(),
        BlockerReason::SettlementCold => "Cold in Winter (unpaid upkeep)".to_owned(),
        BlockerReason::WinterTradeLimitReached { limit } => format!("Winter limit: max {limit} trades/turn"),
        BlockerReason::BuildingCapacityFull { .. } => "Capacity full".to_owned(),
        BlockerReason::AlreadyRecruitedThisTurn => "Already recruited this turn".to_owned(),
        BlockerReason::NoValidTarget => "No valid target".to_owned(),
        BlockerReason::TileOccupied => "Tile is occupied".to_owned(),
        BlockerReason::SettlementTooClose => "Too close to another town/castle".to_owned(),
        BlockerReason::NotConnected => "Connect to your roads".to_owned(),
        BlockerReason::UnitExhausted => "No action remaining".to_owned(),
        BlockerReason::AlreadyAttackedThisTurn => "Already attacked this turn".to_owned(),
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
        InactiveReason::Paused => "Paused",
    }
}

pub fn deficit_label(deficit: UnitDeficit) -> String {
    match deficit {
        UnitDeficit::Starving => format!("Starving (-{} HP)", balance::STARVATION_DAMAGE),
        UnitDeficit::EquipmentDegraded => format!("Unsupplied (-{} dmg)", balance::UNSUPPLIED_DAMAGE_PENALTY),
        UnitDeficit::Disrepair => format!("Disrepair (-{} HP)", balance::DISREPAIR_DAMAGE),
        UnitDeficit::ManaCollapse => "Mana collapse".to_owned(),
        UnitDeficit::UnfundedNecromancer => "Drained (spawning halted)".to_owned(),
    }
}

pub fn deficit_consequence_text(c: &DeficitConsequence) -> (String, bool) {
    match *c {
        DeficitConsequence::SettlementCold { kind, count, next_turn_count } => {
            let name = building_title(kind);
            if next_turn_count > 0 {
                (
                    format!("{name} goes Cold next turn ({next_turn_count}/{count}) — no recruit, decays past grace"),
                    true,
                )
            } else {
                (format!("{name} Winter upkeep ({count})"), false)
            }
        }
        DeficitConsequence::BuildingInactive { kind, count, next_turn_count } => {
            let name = tile_building_title(kind);
            if next_turn_count > 0 {
                (
                    format!("{name} turns Inactive next turn ({next_turn_count}/{count})"),
                    true,
                )
            } else {
                (
                    format!("{name} turns Inactive if unfunded ({count})"),
                    false,
                )
            }
        }
        DeficitConsequence::UnitPenalty { deficit, damage, count, next_turn_count } => {
            let effect = match deficit {
                UnitDeficit::Starving => format!("Starvation (-{damage} HP/turn)"),
                UnitDeficit::EquipmentDegraded => {
                    format!("Unsupplied (-{} dmg, min {})", balance::UNSUPPLIED_DAMAGE_PENALTY, balance::MIN_EFFECTIVE_DAMAGE)
                }
                UnitDeficit::Disrepair => format!("Disrepair (-{damage} HP/turn)"),
                UnitDeficit::ManaCollapse => format!("Mana collapse (-{damage} HP/turn)"),
                UnitDeficit::UnfundedNecromancer => "Necromancer drained (spawning halted)".to_owned(),
            };
            let noun = if count == 1 { "unit" } else { "units" };
            if next_turn_count > 0 {
                (format!("{effect} next turn ({next_turn_count}/{count} {noun})"), true)
            } else {
                (format!("{effect} ({count} {noun})"), false)
            }
        }
        DeficitConsequence::RecurringTradeSkips { count, next_turn_count } => {
            let noun = if count == 1 { "trade" } else { "trades" };
            if next_turn_count > 0 {
                (
                    format!("Outgoing recurring {noun} skip next round ({next_turn_count}/{count})"),
                    true,
                )
            } else {
                (format!("Outgoing recurring {noun} skip if reserves are short ({count})"), false)
            }
        }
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
        Target::Robber(r) => g.robber(r).map(|r| r.kind.title()).unwrap_or("Bandit").to_owned(),
        Target::Unit(u) => g
            .unit(u)
            .map(|u| format!("{}'s {}", player_name(names, u.owner), unit_title(u.kind)))
            .unwrap_or_else(|| "Enemy unit".to_owned()),
        Target::Building(v) => g
            .building(v)
            .map(|b| format!("{}'s {}", player_name(names, b.owner), building_title_for(b.kind, g.faction_of(b.owner))))
            .unwrap_or_else(|| "Building".to_owned()),
        Target::Road(e) => g
            .road(e)
            .map(|r| format!("{}'s Road", player_name(names, r.owner)))
            .unwrap_or_else(|| "Road".to_owned()),
        Target::TileBuilding(t) => g
            .tile_building(t)
            .map(|tb| format!("{}'s {}", player_name(names, tb.owner), tile_building_title(tb.kind)))
            .unwrap_or_else(|| "Building".to_owned()),
        Target::SpiderWeb(_) => "Spider Web".to_owned(),
    }
}

/// Short inline preview summary directly from `CombatPreview`.
pub fn combat_preview_badge(preview: &CombatPreview) -> String {
    if preview.eliminates_player.is_some() {
        format!("-{} · Eliminates!", preview.damage)
    } else if preview.destroys_target && preview.spillover_kills > 0 {
        format!("-{} · {} KILLS (cleave)", preview.damage, 1 + preview.spillover_kills)
    } else if preview.destroys_target && preview.spillover_damage > 0 {
        format!("-{} · Destroys (+{} cleave)", preview.damage, preview.spillover_damage)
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
            format!(
                "Spawns a free Scout ({} HP, {} MP, 0 upkeep, cannot attack) nearby (or +{} Food if no free tile).",
                balance::SCOUT_HP,
                balance::SCOUT_AP,
                balance::SUPPLIES_FIND,
            )
        }
        ItemKind::Trap => format!("Deals {} damage to the discovering unit.", balance::TRAP_DAMAGE),
        ItemKind::Hoard => format!("Grants {}, and spawns a bandit on an adjacent tile.", balance::HOARD_FIND),
    }
}

pub fn item_found(kind: ItemKind, _count: u32, gained: &Resources, scroll: Option<Spell>) -> String {
    match kind {
        ItemKind::IronOre | ItemKind::Supplies | ItemKind::Hoard => format!("{}: +{gained}", item_title(kind)),
        ItemKind::ManaCrystal => format!("Mana crystal: +{} Mana", balance::MANA_CRYSTAL_FIND),
        ItemKind::Scroll => format!("Scroll: free {}", scroll.map_or("spell", Spell::name)),
        ItemKind::Recruit => {
            if gained.is_empty() {
                "Recruit: a free Scout joined".to_owned()
            } else {
                format!("Recruit: +{gained}")
            }
        }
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
        StructureKind::Shrine => format!("+{} mana/turn", balance::SHRINE_YIELD),
        StructureKind::Mine => format!("+{} iron or stone/turn", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("+{} wood/turn", balance::MILL_YIELD),
    }
}

pub fn structure_rule(kind: StructureKind) -> String {
    match kind {
        StructureKind::Shrine => format!("Pays the holder {} mana at turn start.", balance::SHRINE_YIELD),
        StructureKind::Mine => format!("Pays the holder {} iron or stone at turn start.", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("Pays the holder {} wood at turn start.", balance::MILL_YIELD),
    }
}

pub fn player_name(names: &[String], p: PlayerId) -> String {
    names.get(p.index()).cloned().unwrap_or_else(|| format!("Player {}", p.0 + 1))
}

/// Short one-line summary of a season's signature effects (used on banners & previews).
pub fn season_brief(season: Season) -> String {
    match season {
        Season::Spring => format!(
            "Food +{}% · Build {}% · Recruit cap +{}%",
            balance::SPRING_FOOD_PRODUCTION_PCT,
            balance::SPRING_CONSTRUCTION_COST_PCT,
            balance::SPRING_RECRUITMENT_CAPACITY_PCT,
        ),
        Season::Summer => format!(
            "Humans: Move +{}, Mil Food {}% · Undead: Move {}, Barrow/Bonekeep upkeep, 1/t spawn",
            balance::SUMMER_UNIT_MOVEMENT_DELTA,
            balance::SUMMER_MILITARY_FOOD_CONSUMPTION_PCT,
            balance::SUMMER_UNDEAD_MOVEMENT_DELTA,
        ),
        Season::Autumn => format!(
            "Food +{}% · Wood +{}% · Cheaper Food at market",
            balance::AUTUMN_FOOD_PRODUCTION_PCT,
            balance::AUTUMN_WOOD_PRODUCTION_PCT,
        ),
        Season::Winter => format!(
            "Food {}% · Unit Food +{}% · Town/Castle Winter upkeep · Max {} Bank/Market trades/t · Move {} · Active bandits",
            balance::WINTER_FOOD_PRODUCTION_PCT,
            balance::WINTER_FOOD_CONSUMPTION_PCT,
            balance::WINTER_BANK_TRADE_LIMIT,
            balance::WINTER_UNIT_MOVEMENT_DELTA,
        ),
    }
}

/// Authoritative list of active seasonal modifier descriptions `(label, is_positive)`
/// derived directly from `SeasonalModifiers`.
pub fn season_modifier_lines(mods: &SeasonalModifiers) -> Vec<(String, bool)> {
    let mut lines = Vec::new();
    if mods.food_production_pct != 0 {
        let sign = if mods.food_production_pct > 0 { "+" } else { "" };
        lines.push((format!("Food production {sign}{}%", mods.food_production_pct), mods.food_production_pct > 0));
    }
    if mods.wood_production_pct != 0 {
        let sign = if mods.wood_production_pct > 0 { "+" } else { "" };
        lines.push((format!("Wood production {sign}{}%", mods.wood_production_pct), mods.wood_production_pct > 0));
    }
    if mods.construction_cost_pct != 0 {
        let sign = if mods.construction_cost_pct > 0 { "+" } else { "" };
        lines.push((
            format!("Construction costs {sign}{}%", mods.construction_cost_pct),
            mods.construction_cost_pct < 0,
        ));
    }
    if mods.recruitment_capacity_pct != 0 {
        let sign = if mods.recruitment_capacity_pct > 0 { "+" } else { "" };
        lines.push((
            format!("Recruitment capacity {sign}{}% (temporary)", mods.recruitment_capacity_pct),
            mods.recruitment_capacity_pct > 0,
        ));
    }
    if mods.unit_movement_delta != 0 {
        if mods.unit_movement_delta > 0 {
            lines.push((format!("Unit movement +{}", mods.unit_movement_delta), true));
        } else {
            lines.push((
                format!("Unit movement {} (min {})", mods.unit_movement_delta, balance::MIN_UNIT_MOVEMENT),
                false,
            ));
        }
    }
    if mods.military_food_consumption_pct != 0 && mods.military_food_consumption_pct == mods.civilian_food_consumption_pct {
        let sign = if mods.military_food_consumption_pct > 0 { "+" } else { "" };
        lines.push((
            format!("Food consumption {sign}{}%", mods.military_food_consumption_pct),
            mods.military_food_consumption_pct < 0,
        ));
    } else {
        if mods.military_food_consumption_pct != 0 {
            let sign = if mods.military_food_consumption_pct > 0 { "+" } else { "" };
            lines.push((
                format!("Military Food upkeep {sign}{}%", mods.military_food_consumption_pct),
                mods.military_food_consumption_pct < 0,
            ));
        }
        if mods.civilian_food_consumption_pct != 0 {
            let sign = if mods.civilian_food_consumption_pct > 0 { "+" } else { "" };
            lines.push((
                format!("Civilian Food upkeep {sign}{}%", mods.civilian_food_consumption_pct),
                mods.civilian_food_consumption_pct < 0,
            ));
        }
    }
    if mods.food_scarcity_shift != 0 {
        let buy = mods.bank_exchange_rate(Resource::Wood, Resource::Food);
        let sell = mods.bank_exchange_rate(Resource::Food, Resource::Wood);
        if mods.food_scarcity_shift < 0 {
            lines.push((format!("Food abundant at market (buy {buy}:1 · sell {sell}:1)"), true));
        } else {
            lines.push((format!("Food scarce at market (buy {buy}:1 · sell {sell}:1)"), false));
        }
    }
    if mods.bandits_winter_active {
        lines.push((
            format!(
                "Winter settlement upkeep: Town {} · Castle {} (cold locks recruit; -{} HP after {} grace turn, min 1 HP)",
                balance::WINTER_TOWN_UPKEEP,
                balance::WINTER_CASTLE_UPKEEP,
                balance::SETTLEMENT_WINTER_DECAY_DAMAGE,
                balance::SETTLEMENT_WINTER_UNFUNDED_GRACE_TURNS,
            ),
            false,
        ));
        lines.push((
            format!("Winter rationing: max {} Bank/Market trades per turn", balance::WINTER_BANK_TRADE_LIMIT),
            false,
        ));
        lines.push(("Winter bandits: high spawn rate & raiding resource tiles".to_owned(), false));
    }
    if lines.is_empty() {
        lines.push(("Normal production & upkeep".to_owned(), true));
    }
    lines
}

/// Concise HUD copy for a pre-attrition starvation warning.
pub fn starvation_warning_text(w: &StarvationWarning) -> (String, bool) {
    match *w {
        StarvationWarning::Immediate { starving_units, food_shortfall } => {
            let noun = if starving_units == 1 { "unit" } else { "units" };
            (format!("Starvation next turn: {starving_units} {noun} (-{food_shortfall} Food)"), true)
        }
        StarvationWarning::Approaching { turns_until_shortage, .. } => {
            let t = if turns_until_shortage == 1 { "1 turn" } else { "turns" };
            let txt = if turns_until_shortage == 1 {
                format!("Food runs out in {t}!")
            } else {
                format!("Food runs out in {turns_until_shortage} {t}")
            };
            (txt, turns_until_shortage <= 1)
        }
        StarvationWarning::WinterRisk { at_risk_units, projected_winter_deficit } => {
            let noun = if at_risk_units == 1 { "unit" } else { "units" };
            (format!("Winter Food risk: {at_risk_units} {noun} ({projected_winter_deficit}/t)"), false)
        }
    }
}

pub struct Section {
    pub title: String,
    pub glyph: Option<Glyph>,
    pub cost: Option<Resources>,
    pub lines: Vec<String>,
}

pub fn rulebook() -> Vec<Section> {
    let page = |title: &str, glyph, cost, lines: Vec<String>| Section { title: title.to_owned(), glyph, cost, lines };
    let start = balance::STARTING_RESOURCES;
    let mut pages = vec![
        page(
            "Goal & Victory",
            Some(Glyph::Building(BuildingKind::City)),
            None,
            vec![
                "Conquest (default): destroy every opposing team's Outposts, Towns, and Castles until only your kingdom or team survives. Conquest always remains active as a fallback in every mode.".to_owned(),
                "Dominion (optional): outscore every rival team by the configured settlement point lead (Outpost/Cairn = 1 pt, Town/Barrow = 2 pts, Castle/Bonekeep = 3 pts).".to_owned(),
                "King of the Hill (optional): control every Shrine on the island uncontested until the start of your next turn. Stepping an opposing unit onto any Shrine contests it and pauses the victory hold.".to_owned(),
                "Teams: pick matching team colors in the lobby (including bots) to play as allies — teammates share victory, can stack units, repair/mend each other, and never harm each other with attacks or wards.".to_owned(),
                "When a player loses their final corner building, they are eliminated and all of their remaining units, roads, and special buildings fall.".to_owned(),
            ],
        ),
        page(
            "Turns, Harvesting & Upkeep",
            None,
            None,
            vec![
                format!(
                    "Setup: place a Town + Road, then an Outpost + Road. Everyone starts with {start} and {} Villager.",
                    balance::STARTING_VILLAGERS
                ),
                format!(
                    "Deterministic harvesting starts on Round 1: every settlement harvests adjacent unblocked resource tiles (Outpost {}, Town {}, Castle {}; {}× on Rich tiles for Towns/Castles; +{} per settlement on Production Rings; {}× under Bounty). Open Plains (~{}% of tiles) yield no resource but host Armories, Archery Ranges, Arcanums, and Siegeworks.",
                    balance::OUTPOST_YIELD,
                    balance::TOWN_YIELD,
                    balance::CITY_YIELD,
                    balance::RICH_TILE_MULTIPLIER,
                    balance::RING_PRODUCTION_BONUS,
                    balance::BOUNTY_MULTIPLIER,
                    balance::PLAINS_TILE_PCT,
                ),
                format!(
                    "Storage capacity: each tradeable resource (Wood, Stone, Food, Iron) stores up to {} (+{} per Town, +{} per Castle, max {}). Surplus above capacity is trimmed after turn-start upkeep.",
                    balance::BASE_STORAGE_CAPACITY,
                    balance::TOWN_STORAGE_CAPACITY,
                    balance::CASTLE_STORAGE_CAPACITY,
                    balance::MAX_STORAGE_CAPACITY,
                ),
                format!(
                    "Recurring upkeep runs after harvesting. Towns ({}) & Castles ({}) require Winter upkeep only; unfunded settlements turn Cold (spawning paused, -{} HP/turn after {} grace turn, min 1 HP). Military spawner buildings carry the upkeep for their units: unfunded buildings turn Inactive (pausing spawns, making their units Unsupplied at -{} dmg, min {}, and decaying -{} HP/turn after {} unfunded turns). You can Pause a spawner to cut upkeep; resuming takes effect on your next turn's upkeep.",
                    balance::WINTER_TOWN_UPKEEP,
                    balance::WINTER_CASTLE_UPKEEP,
                    balance::SETTLEMENT_WINTER_DECAY_DAMAGE,
                    balance::SETTLEMENT_WINTER_UNFUNDED_GRACE_TURNS,
                    balance::UNSUPPLIED_DAMAGE_PENALTY,
                    balance::MIN_EFFECTIVE_DAMAGE,
                    balance::BUILDING_DECAY_DAMAGE,
                    balance::BUILDING_UNFUNDED_GRACE_TURNS,
                ),
                "Tap any resource card anytime to inspect its production, recurring consumption, trades, net income, and deficit runway.".to_owned(),
            ],
        ),
        page(
            "Settlements & Local Influence",
            Some(Glyph::Building(BuildingKind::Town)),
            None,
            vec![
                format!("Road ({}): {} HP. Connects your expansion across tile edges.", balance::ROAD_COST, balance::ROAD_HP),
                format!("Outpost ({}): {} HP, {} yield/tile, no local influence.", balance::OUTPOST_COST, balance::OUTPOST_HP, balance::OUTPOST_YIELD),
                format!("Town ({}): {} HP, {} yield/tile, 3-tile local influence (unlocks Market, Armory, Archery Range), recruits up to {} Villagers.", balance::TOWN_UPGRADE_COST, balance::TOWN_HP, balance::TOWN_YIELD, balance::TOWN_VILLAGER_CAPACITY),
                format!("Castle ({}): {} HP, {} yield/tile, 6-tile local influence (adds Arcanum & Siegeworks), +{} Mana cap, recruits up to {} Villagers.", balance::CITY_UPGRADE_COST, balance::CITY_HP, balance::CITY_YIELD, balance::CASTLE_MANA_CAPACITY, balance::CASTLE_VILLAGER_CAPACITY),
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
                        TileBuildingKind::Market => format!("Tap tile to sell its resource {}:1 & unlocks recurring trades", balance::MARKET_TRADE_RATE),
                        TileBuildingKind::Armory => format!("Auto-spawns up to {} Knights (end of turn)", balance::ARMORY_KNIGHT_CAPACITY),
                        TileBuildingKind::ArcheryRange => format!("Auto-spawns up to {} Archers (end of turn)", balance::ARCHERY_RANGE_ARCHER_CAPACITY),
                        TileBuildingKind::Arcanum => format!("+{} Mana/turn & auto-spawns up to {} Mages (end of turn)", balance::ARCANUM_MANA_INCOME, balance::ARCANUM_MAGE_CAPACITY),
                        TileBuildingKind::Siegeworks => format!("Auto-spawns up to {} Battering Rams (end of turn)", balance::SIEGEWORKS_RAM_CAPACITY),
                        TileBuildingKind::Tollhouse => format!(
                            "Undead: {}:1 tile trade, recurring trades & Tide-Offering ({} Food → {} Mana/turn)",
                            balance::MARKET_TRADE_RATE,
                            balance::TIDE_OFFERING_FOOD_COST,
                            balance::TIDE_OFFERING_MANA_GAIN,
                        ),
                        TileBuildingKind::RuneVault => format!(
                            "Undead: +{} Mana/turn, heals adjacent Necromancers +{} HP/turn & auto-spawns up to {} Necromancers ({} in Winter)",
                            balance::RUNE_VAULT_MANA_INCOME,
                            balance::RUNE_VAULT_NECRO_HEAL,
                            balance::RUNE_VAULT_NECROMANCER_CAPACITY,
                            balance::RUNE_VAULT_NECROMANCER_CAPACITY + balance::UNDEAD_WINTER_CAPACITY_BONUS,
                        ),
                        TileBuildingKind::SaltCrypt => format!(
                            "Undead: auto-spawns up to {} Range-{} Bone Slingers ({} HP, {} MP, {} dmg vs units / {} vs structures)",
                            balance::SALT_CRYPT_BONE_SLINGER_CAPACITY,
                            balance::BONE_SLINGER_ATTACK_RANGE,
                            balance::BONE_SLINGER_HP,
                            balance::BONE_SLINGER_AP,
                            balance::combat_damage(UnitKind::BoneSlinger, CombatTargetClass::UnitOrRobber),
                            balance::combat_damage(UnitKind::BoneSlinger, CombatTargetClass::Settlement),
                        ),
                        TileBuildingKind::WreckYard => format!(
                            "Undead: auto-spawns up to {} Range-2 Bone Catapults ({} in Winter)",
                            balance::WRECK_YARD_CATAPULT_CAPACITY,
                            balance::WRECK_YARD_CATAPULT_CAPACITY + balance::UNDEAD_WINTER_CAPACITY_BONUS,
                        ),
                    };
                    format!(
                        "• {} ({} tier, {}, {}): {}.",
                        tile_building_title(k),
                        building_title_for(k.required_tier(), k.faction()),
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
                "Buildings automatically spawn 1 unit at the end of your turn up to their local cap (no recruitment cost; spawner buildings carry upkeep). Fallen units take 1 full turn to recover before respawning. If a unit's spawner is Unfunded, Paused, out of influence, or destroyed, its units become Unsupplied (-1 dmg, min 1).".to_owned(),
                format!(
                    "Kill Momentum & Veterancy: killing a Light unit or Bandit heals +{} HP (+{} XP); killing a Heavy unit or Mage heals +{} HP (+{} XP); Battering Rams heal +{} / +{} HP on destroying structures. Villagers & Scouts grant 0 heal/XP. Combat units auto-promote at {} XP (Lv 2) and {} XP (Lv 3).",
                    balance::KILL_HEAL_LIGHT,
                    balance::XP_KILL_LIGHT,
                    balance::KILL_HEAL_HEAVY,
                    balance::XP_KILL_HEAVY,
                    balance::RAM_RAZE_LIGHT_HEAL,
                    balance::RAM_RAZE_SETTLEMENT_HEAL,
                    balance::UNIT_LV2_XP,
                    balance::UNIT_LV3_XP,
                ),
                format!(
                    "• Villager ({} HP, {} MP, 1 per Town/Castle): civilian explorer, holds structures, repairs (+{} HP).",
                    balance::VILLAGER_HP,
                    balance::VILLAGER_AP,
                    balance::REPAIR_AMOUNT,
                ),
                format!(
                    "• Scout ({} HP, {} MP, 0 upkeep, found via Recruit item): fast explorer that collects items & holds neutral structures; cannot attack.",
                    balance::SCOUT_HP,
                    balance::SCOUT_AP,
                ),
                format!(
                    "• Knight ({} HP, {} MP): {} dmg vs units/light structures, {} vs settlements; can blockade. Lv 2: +1 dmg · Lv 3: +1 HP, +1 MP.",
                    balance::KNIGHT_HP,
                    balance::KNIGHT_AP,
                    balance::combat_damage(UnitKind::Knight, CombatTargetClass::UnitOrRobber),
                    balance::combat_damage(UnitKind::Knight, CombatTargetClass::Settlement),
                ),
                format!(
                    "• Archer ({} HP, {} MP, range {}): {} dmg vs units/bandits, {} vs structures & settlements. Lv 2: +1 dmg · Lv 3: +1 HP, +1 dmg.",
                    balance::ARCHER_HP,
                    balance::ARCHER_AP,
                    balance::ARCHER_ATTACK_RANGE,
                    balance::combat_damage(UnitKind::Archer, CombatTargetClass::UnitOrRobber),
                    balance::combat_damage(UnitKind::Archer, CombatTargetClass::Settlement),
                ),
                format!(
                    "• Battering Ram ({} HP, {} MP): {} dmg vs units, {} vs structures & settlements; heals on razing buildings. Lv 2: +1 siege dmg · Lv 3: +1 HP, +1 MP.",
                    balance::RAM_HP,
                    balance::RAM_AP,
                    balance::combat_damage(UnitKind::BatteringRam, CombatTargetClass::UnitOrRobber),
                    balance::combat_damage(UnitKind::BatteringRam, CombatTargetClass::Settlement),
                ),
                format!(
                    "• Mage ({} HP, {} MP): earns individual XP from casting spells (+{} XP) and spell kills; chooses Warden/Battlemage/Summoner at {} XP and auto-unlocks Lv 3 at {} XP.",
                    balance::MAGE_HP,
                    balance::MAGE_AP,
                    balance::XP_MAGE_SPELL,
                    balance::MAGE_LV2_XP,
                    balance::MAGE_LV3_XP,
                ),
                format!(
                    "Final Stand: a player's last remaining corner building gains +{} bonus HP, but remains destructible. Losing it eliminates the player.",
                    balance::FINAL_SETTLEMENT_BONUS_HP,
                ),
            ],
        ),
        page(
            "Factions: Free Coves vs. The Salt-Bound",
            Some(Glyph::Unit(UnitKind::Skeleton)),
            None,
            vec![
                "Choose your faction in the lobby (for yourself or any bot): Humans (Free Coves) or Undead (The Salt-Bound).".to_owned(),
                "Humans: Kill-Healing restores HP on every kill, Spring grants +25% recruitment cap & -10% build cost, and Summer grants +1 MP & -25% military Food upkeep.".to_owned(),
                format!(
                    "Undead (The Salt-Bound): stack up to {} units per tile! Rune-Vaults raise solo Necromancers ({} HP, {}/turn upkeep; can spend a full turn without moving or casting to Heal to full HP for 0 Mana) and heal adjacent Necromancers +{} HP/turn. Each funded Necromancer auto-raises {} Skeleton/turn directly onto its tile (cap {} carried; wandering Skeletons count toward your {} × Necromancers cap). Salt-Crypts spawn Range-{} Bone Slingers ({} HP, {} MP, {} dmg); Wreck-Yards spawn Bone Catapults.",
                    balance::UNDEAD_MAX_UNITS_PER_TILE,
                    balance::NECROMANCER_HP,
                    balance::NECROMANCER_UPKEEP,
                    balance::RUNE_VAULT_NECRO_HEAL,
                    balance::NECROMANCER_AUTO_SPAWN_COUNT,
                    balance::NECROMANCER_RETINUE_BASE,
                    balance::NECROMANCER_RETINUE_BASE,
                    balance::BONE_SLINGER_ATTACK_RANGE,
                    balance::BONE_SLINGER_HP,
                    balance::BONE_SLINGER_AP,
                    balance::combat_damage(UnitKind::BoneSlinger, CombatTargetClass::UnitOrRobber),
                ),
                format!(
                    "Pied Piper Herding, Feral Skeletons & Fallen Bones: Skeletons ({} HP) cannot move on their own—when a Necromancer moves, up to {} Skeletons on its tile move with it (tiles reject moves without room). At end of turn, solo Skeletons within {} tile of a Necromancer auto-pull onto its tile; remaining solo Skeletons go Feral (uncontrolled, no decay—they randomly wander {}% of turns and have a {}% chance to bite ANY adjacent enemy or your own buildings!). Human, Bandit, and Necromancer deaths leave Bone Piles that automatically rise within {} tile of a funded Necromancer. Barrow/Bonekeep territory turns into Drowned Ground (+{} HP regen/turn outside Summer).",
                    balance::SKELETON_HP,
                    balance::NECROMANCER_RETINUE_BASE,
                    balance::NECROMANCER_PULL_RADIUS,
                    balance::FERAL_WANDER_CHANCE_PCT,
                    balance::FERAL_BITE_CHANCE_PCT,
                    balance::NECROMANCER_BONE_RAISE_RADIUS,
                    balance::DROWNED_GROUND_HEAL,
                ),
                format!(
                    "Opposite Seasons & Soul Toll: Undead surge in Winter (0 heating, full MP, +{} Rune-Vault & Wreck-Yard cap) and plan through Summer (High Sun: {} MP, Barrow {} / Bonekeep {} shade upkeep, 1/turn auto-spawn, Drowned Ground regen paused—while bone raising & Rune-Vault healing stay active). Any kill harvests +{} Mana via Soul Toll instead of healing; Tollhouses trade 2:1 & transmute {} Food → {} Mana.",
                    balance::UNDEAD_WINTER_CAPACITY_BONUS,
                    balance::SUMMER_UNDEAD_MOVEMENT_DELTA,
                    balance::SUMMER_BARROW_UPKEEP,
                    balance::SUMMER_BONEKEEP_UPKEEP,
                    balance::SOUL_TOLL_LIGHT,
                    balance::TIDE_OFFERING_FOOD_COST,
                    balance::TIDE_OFFERING_MANA_GAIN,
                ),
            ],
        ),
        page(
            "Magic & Shared Mana",
            Some(Glyph::Spellbook),
            None,
            vec![
                format!("Every turn generates +{} Mana up to your Mana capacity (base {}, +{} per Castle). Mana Crystals grant +{} Mana and may exceed capacity. Mana cannot be traded.", balance::BASE_MANA_INCOME, balance::BASE_MANA_CAPACITY, balance::CASTLE_MANA_CAPACITY, balance::MANA_CRYSTAL_FIND),
                "No spell cooldowns! Both Global spells and Mage spells draw from your shared Mana pool. Scrolls cast Global spells for 0 Mana.".to_owned(),
                format!("Each Mage tracks its own XP (+{} per spell cast, plus spell kills) to specialize at {} XP and auto-unlock Lv 3 at {} XP.", balance::XP_MAGE_SPELL, balance::MAGE_LV2_XP, balance::MAGE_LV3_XP),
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
        "Hidden items appear across the island ({} per player) and vanish after {} rounds. Any non-summon unit can collect them.",
        balance::ITEMS_PER_PLAYER,
        balance::ITEM_ROUNDS,
    )];
    items.extend(ItemKind::ALL.into_iter().map(|kind| format!("• {}: {}", item_title(kind), item_rule(kind))));
    pages.push(page("Exploration Items", Some(Glyph::Chest), None, items));

    let mut structs = vec![
        "Stand a unit on a Shrine, Mine, or Lumber Mill for 1 full turn to capture it. Once captured, your unit is free to move away while you keep its turn-start production until another player captures it or a bandit seizes it.".to_owned(),
    ];
    structs.extend(StructureKind::ALL.into_iter().map(|kind| format!("• {}: {}", structure_title(kind), structure_rule(kind))));
    pages.push(page("Shrines, Mines & Mills", Some(Glyph::Shrine), None, structs));

    pages.push(page(
        "Commerce & Recurring Trades",
        Some(Glyph::Trade),
        None,
        vec![
            format!("Base Bank exchange is {}:1 for Wood, Stone, Food, or Iron (Mana cannot be traded), shifting with seasonal Food scarcity (cheaper in Autumn, pricier in Winter).", balance::BANK_TRADE_RATE),
            format!("Tap an active Market on the map to trade its tile's resource (base {}:1, responsive to seasons); owning a Market also unlocks Recurring Trade Agreements.", balance::MARKET_TRADE_RATE),
            "Recurring Trades settle automatically at the end of each round (all-or-nothing) and can be cancelled by either party anytime.".to_owned(),
        ],
    ));

    pages.push(page(
        "Seasons, Events & Roaming Creatures",
        Some(Glyph::Shrine),
        None,
        vec![
            format!("Seasons cycle globally (Spring → Summer → Autumn → Winter), each lasting a hidden {}-{} full rounds with a warning as the next season approaches.", balance::SEASON_MIN_ROUNDS, balance::SEASON_MAX_ROUNDS),
            format!("Spring (Growth): {}.", season_brief(Season::Spring)),
            format!("Summer (Conquest): {}. Stone Giants ({} HP) spawn in Summer, roam midfield, and stomp to split 3–4 tile edges apart for {} rounds (impassable, blocks melee & roads; heals gradually). Immune to Lure & Press-Gang.", season_brief(Season::Summer), balance::STONE_GIANT_HP, balance::EARTH_CRACK_DURATION_ROUNDS),
            format!("Autumn (Harvest): {}. Giant Spiders ({} HP) spawn in Autumn and spin {} HP webs between players ({} rounds). Entering a web stops movement and cocoons units for {} turns (stasis: cannot move, attack, or be attacked). Empty webs can be attacked or blasted with spells.", season_brief(Season::Autumn), balance::SPIDER_HP, balance::SPIDER_WEB_HP, balance::SPIDER_WEB_DURATION_ROUNDS, balance::SPIDER_WEB_STUCK_TURNS),
            format!("Winter (Survival): {}.", season_brief(Season::Winter)),
            format!("Defeating roaming creatures awards bounties (+{} res for Bandits, {} for Spiders, {} for Stone Giants). Units only suffer starvation attrition when Food upkeep cannot be met.", balance::ROBBER_BOUNTY_AMOUNT, balance::SPIDER_BOUNTY, balance::STONE_GIANT_BOUNTY),
        ],
    ));

    pages
}
