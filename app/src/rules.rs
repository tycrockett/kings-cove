//! What every piece, spell and rule does, in words. Numbers come from the
//! engine's `balance` and outcomes from its own rules, so the text cannot
//! drift from the game.

use kings_cove_engine::{
    BuildingKind, Game, ItemKind, MageBranch, PlayerId, Resources, Spell, StructureKind, Target, TileBuildingKind,
    TileId, UnitId, UnitKind, balance,
};

use crate::art::Glyph;

/// Something the build tray offers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Road,
    Outpost,
    Town,
    City,
    Villager,
    Armory,
    Arcanum,
    Siegeworks,
    Tower,
}

impl Item {
    pub const BASIC: [Item; 4] = [Item::Road, Item::Outpost, Item::Town, Item::City];
    pub const SPECIAL: [Item; 4] = [Item::Armory, Item::Arcanum, Item::Siegeworks, Item::Tower];

    pub const ALL: [Item; 9] = [
        Item::Road,
        Item::Outpost,
        Item::Town,
        Item::City,
        Item::Villager,
        Item::Armory,
        Item::Arcanum,
        Item::Siegeworks,
        Item::Tower,
    ];

    pub fn tile_building_kind(self) -> Option<TileBuildingKind> {
        match self {
            Item::Armory => Some(TileBuildingKind::Armory),
            Item::Arcanum => Some(TileBuildingKind::Arcanum),
            Item::Siegeworks => Some(TileBuildingKind::Siegeworks),
            Item::Tower => Some(TileBuildingKind::Tower),
            _ => None,
        }
    }

    pub fn cost(self) -> Resources {
        match self {
            Item::Road => balance::ROAD_COST,
            Item::Outpost => balance::OUTPOST_COST,
            Item::Town => balance::TOWN_UPGRADE_COST,
            Item::City => balance::CITY_UPGRADE_COST,
            Item::Villager => balance::VILLAGER_CARD_COST,
            Item::Armory => balance::ARMORY_COST,
            Item::Arcanum => balance::ARCANUM_COST,
            Item::Siegeworks => balance::SIEGEWORKS_COST,
            Item::Tower => balance::TOWER_COST,
        }
    }

    pub fn glyph(self) -> Glyph {
        match self {
            Item::Road => Glyph::Road,
            Item::Outpost => Glyph::Building(BuildingKind::Outpost),
            Item::Town => Glyph::Building(BuildingKind::Town),
            Item::City => Glyph::Building(BuildingKind::City),
            Item::Villager => Glyph::Unit(UnitKind::Villager),
            Item::Armory => Glyph::TileBuilding(TileBuildingKind::Armory),
            Item::Arcanum => Glyph::TileBuilding(TileBuildingKind::Arcanum),
            Item::Siegeworks => Glyph::TileBuilding(TileBuildingKind::Siegeworks),
            Item::Tower => Glyph::TileBuilding(TileBuildingKind::Tower),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Item::Road => "Road",
            Item::Outpost => "Outpost",
            Item::Town => "Town",
            Item::City => "Castle",
            Item::Villager => "Villager",
            Item::Armory => "Armory",
            Item::Arcanum => "Arcanum",
            Item::Siegeworks => "Siegeworks",
            Item::Tower => "Tower",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Item::Road => "Build a road",
            Item::Outpost => "Build an outpost",
            Item::Town => "Upgrade to a town",
            Item::City => "Upgrade to a castle",
            Item::Villager => "Buy a villager token",
            Item::Armory => "Build an armory",
            Item::Arcanum => "Build an arcanum",
            Item::Siegeworks => "Build siegeworks",
            Item::Tower => "Build a tower",
        }
    }

    pub fn no_place(self) -> &'static str {
        match self {
            Item::Road => "No free side touches your roads or buildings",
            Item::Outpost => "No free corner on your roads",
            Item::Town => "No outpost of yours has room: towns need no town or castle next door",
            Item::City => "You have no town to upgrade",
            Item::Villager => "You cannot buy one now",
            Item::Armory | Item::Arcanum | Item::Siegeworks | Item::Tower => {
                "Requires a castle, and a free tile beside your castle or ringed tile"
            }
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Item::Road => "Stretches your reach across the island.",
            Item::Outpost => "A new settlement at the end of your roads.",
            Item::Town => "An outpost grown into a town.",
            Item::City => "A stone castle that unlocks specialist buildings and free global spells.",
            Item::Villager => "Scouts items, repairs buildings, works structures and trains into specialists.",
            Item::Armory => "Trains villagers standing on it into Knights.",
            Item::Arcanum => "Trains villagers standing on it into Mages.",
            Item::Siegeworks => "Trains villagers standing on it into Battering Rams.",
            Item::Tower => "A villager bunkers inside permanently, firing on adjacent enemies each turn.",
        }
    }

    pub fn rules(self) -> Vec<String> {
        match self {
            Item::Road => vec![
                format!("Sits on a tile side ({} HP). Must connect to your roads or buildings.", balance::ROAD_HP),
                "Supply lines: if enemies cut a road off from all of your buildings, orphaned segments collapse immediately.".to_owned(),
                "Close a ring of 6 roads and 6 buildings (including a castle) around a tile to expand buildable territory and score +1 VP.".to_owned(),
            ],
            Item::Outpost => vec![
                format!("Goes on any free corner your roads reach ({} HP, 0 VP).", balance::OUTPOST_HP),
                format!("From round 2 onward, harvests {} from one random adjacent tile each turn (no 2× hot-tile bonus).", balance::OUTPOST_YIELD),
                "Upgrade to a town to score, unlock 2× hot-tile yields, deploy villagers, and resist knight raids.".to_owned(),
            ],
            Item::Town => vec![
                format!("Upgrades an outpost in place ({} HP, {} VP).", balance::TOWN_HP, balance::TOWN_POINTS),
                format!("From round 2 onward, harvests {} from one random adjacent tile each turn (doubled on hot 2× tiles).", balance::TOWN_YIELD),
                "Villagers deploy onto free tiles touching your towns or castles.".to_owned(),
            ],
            Item::City => vec![
                format!("Upgrades a town in place ({} HP, {} VP).", balance::CITY_HP, balance::CITY_POINTS),
                format!("Harvests {} from one random adjacent tile each turn (doubled on hot 2× tiles).", balance::CITY_YIELD),
                "Unlocks Armory, Arcanum, Siegeworks and Tower on its 3 adjacent tiles, and makes global spells free.".to_owned(),
            ],
            Item::Villager => vec![
                format!("{} HP, 1 AP. Deploys onto a free tile next to your town or castle.", balance::VILLAGER_HP),
                "Cannot attack. Collects items, holds shrines/mines/mills, and spends its turn to repair an adjacent friendly building or road (+1 HP).".to_owned(),
                "Walk onto your Armory, Arcanum, Siegeworks or Tower to train into a Knight, Mage, Battering Ram or permanent Defense Tower.".to_owned(),
            ],
            Item::Armory => vec![
                format!("Built on a free tile next to your castle or ringed tile ({} HP). Tile stays productive and passable.", balance::TILE_BUILDING_HP),
                format!("A villager standing here converts into a Knight ({} HP, 1 AP) for {}.", balance::KNIGHT_HP, balance::KNIGHT_CONVERT_COST),
                format!("Knights deal {} dmg to units/bandits and {} dmg to roads, outposts and tile buildings, and can blockade.", balance::KNIGHT_UNIT_DAMAGE, balance::KNIGHT_BUILDING_DAMAGE),
            ],
            Item::Arcanum => vec![
                format!("Built on a free tile next to your castle or ringed tile ({} HP). Tile stays productive and passable.", balance::TILE_BUILDING_HP),
                format!("A villager standing here converts into a Mage ({} HP, {} AP) for {}.", balance::MAGE_HP, balance::MAGE_AP, balance::MAGE_CONVERT_COST),
                format!("Mages cast free spells on a {}-round personal cooldown (max 1/turn) and spend player XP to unlock Warden, Battlemage or Summoner trees.", balance::MAGE_SPELL_COOLDOWN),
            ],
            Item::Siegeworks => vec![
                format!("Built on a free tile next to your castle or ringed tile ({} HP). Tile stays productive and passable.", balance::TILE_BUILDING_HP),
                format!("A villager standing here converts into a Battering Ram ({} HP, 1 AP) for {}.", balance::RAM_HP, balance::RAM_CONVERT_COST),
                format!("Rams deal {} dmg to outposts, towns, castles, roads and tile buildings, and raid a rival's last settlement to steal {} chosen resources.", balance::RAM_BUILDING_DAMAGE, balance::RAM_RAID_STEAL),
            ],
            Item::Tower => vec![
                format!("Built on a free tile next to your castle or ringed tile ({} HP). Tile stays productive.", balance::TILE_BUILDING_HP),
                "Move a villager onto the tower and bunker in for free (permanent).".to_owned(),
                format!("At the start of each of your turns, a garrisoned Defense Tower automatically deals {} dmg to every adjacent enemy unit and bandit.", balance::TOWER_DAMAGE),
            ],
        }
    }
}

pub fn unit_title(kind: UnitKind) -> &'static str {
    match kind {
        UnitKind::Villager => "Villager",
        UnitKind::Knight => "Knight",
        UnitKind::Mage => "Mage",
        UnitKind::BatteringRam => "Battering ram",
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

pub fn spell_summary(spell: Spell) -> &'static str {
    match spell {
        Spell::Windfall => "Every building harvests all of its adjacent tiles right now.",
        Spell::Luck => "Double harvest right now from one tile touching your buildings.",
        Spell::Lure => "Draws a bandit wherever you want it.",
        Spell::Frost => "Freezes a tile solid.",
        Spell::Bounty => "Blesses a tile with double harvests.",
        Spell::Mend => "Restores 1 HP to a friendly unit, building or road.",
        Spell::Ward => "A 7-tile circle that damages enemy units and bandits.",
        Spell::Bolt => "Hurls arcane lightning at an adjacent enemy or bandit.",
        Spell::Shatter => "Blasts an adjacent enemy, bandit, building or road.",
        Spell::SummonWolf => "Conjures a swift 2-AP Wolf (max 1 summon per mage).",
        Spell::SummonGiant => "Conjures a massive 5-HP siege Giant (max 1 summon per mage).",
    }
}

pub fn spell_rules(spell: Spell) -> Vec<String> {
    let mut lines = vec![match spell {
        Spell::Windfall => "Global spell. Immediately collects from every non-blocked adjacent tile of all your buildings.".to_owned(),
        Spell::Luck => "Global spell. Pick one non-blocked tile touching your buildings to immediately harvest double from it.".to_owned(),
        Spell::Lure => "Global spell. Pick a bandit, then any free tile: it moves there and stays put through this round.".to_owned(),
        Spell::Frost => format!("Mage spell (range 0–1). Stops target tile from producing for {} rounds.", balance::FROST_ROUNDS),
        Spell::Bounty => format!("Mage spell (range 0–1). Doubles target tile's yield for {} rounds.", balance::BOUNTY_ROUNDS),
        Spell::Mend => format!("Mage spell (Warden Lv 2). Restores {} HP to a friendly unit, building, road or tile building in range.", balance::MEND_HEAL),
        Spell::Ward => format!("Mage spell (Warden Lv 3). Deals {} dmg to enemy units and bandits on target tile and its 6 neighbours for {} rounds.", balance::WARD_DAMAGE, balance::WARD_ROUNDS),
        Spell::Bolt => format!("Mage spell (Battlemage Lv 2). Deals {} dmg to an adjacent enemy unit or bandit.", balance::BOLT_DAMAGE),
        Spell::Shatter => format!("Mage spell (Battlemage Lv 3). Deals {} dmg to an adjacent enemy unit, bandit, building, road or tile building.", balance::SHATTER_DAMAGE),
        Spell::SummonWolf => format!("Mage spell (Summoner Lv 2). Summons a Wolf ({} HP, {} AP, {} dmg vs units/bandits) on an adjacent free tile. Replaces any prior summon from this mage; cannot collect items.", balance::WOLF_HP, balance::WOLF_AP, balance::WOLF_UNIT_DAMAGE),
        Spell::SummonGiant => format!("Mage spell (Summoner Lv 3). Summons a Giant ({} HP, {} AP, {} dmg vs units and buildings) on an adjacent free tile. Replaces any prior summon from this mage; cannot collect items.", balance::GIANT_HP, balance::GIANT_AP, balance::GIANT_DAMAGE),
    }];
    if spell.duration_rounds().is_some() {
        lines.push("A spell cast on a tile that already holds one replaces it.".to_owned());
    }
    lines
}

pub fn mana_rule() -> String {
    format!(
        "Global spells share one mana pool ({}-round recharge, free once you own a castle). Mages cast free on their own {}-round cooldown.",
        balance::MANA_RECHARGE_ROUNDS,
        balance::MAGE_SPELL_COOLDOWN
    )
}

pub fn casting_rules() -> Vec<String> {
    vec![
        "Cast global spells (Windfall, Luck, Lure) from the spellbook on your turn — free once you own a castle.".to_owned(),
        mana_rule(),
        "Earn player-wide XP (+1 each) from collecting items, casting spells, killing enemies/bandits, or destroying buildings. Spend XP on any Mage to unlock Warden, Battlemage or Summoner spells.".to_owned(),
        "A mana crystal refills global mana AND resets every mage's cooldown. A spell scroll casts a global spell free.".to_owned(),
    ]
}

pub fn spell_hint(spell: Spell, picked_first: bool) -> String {
    match (spell, picked_first) {
        (Spell::Luck, _) => "Tap a tile touching your building for Luck".to_owned(),
        (Spell::Lure, false) => "Tap the bandit to lure".to_owned(),
        (Spell::Lure, true) => "Tap a free tile to lure it to".to_owned(),
        (Spell::Windfall, _) => String::new(),
        (Spell::Frost | Spell::Bounty | Spell::Ward, _) => format!("Tap your tile or an adjacent tile for {}", spell.name()),
        (Spell::Mend, _) => "Tap a damaged friendly unit, building or road in range".to_owned(),
        (Spell::Bolt, _) => "Tap an adjacent enemy unit or bandit".to_owned(),
        (Spell::Shatter, _) => "Tap an adjacent enemy unit, bandit, building or road".to_owned(),
        (Spell::SummonWolf | Spell::SummonGiant, _) => "Tap an adjacent free tile to summon".to_owned(),
    }
}

pub fn branch_summary(branch: MageBranch) -> &'static str {
    match branch {
        MageBranch::Warden => "Lv 2: Mend (+1 HP) → Lv 3: Ward (7-tile zone, 2 dmg)",
        MageBranch::Battlemage => "Lv 2: Bolt (1 dmg) → Lv 3: Shatter (2 dmg vs units/buildings)",
        MageBranch::Summoner => "Lv 2: Summon Wolf (1 HP, 2 AP) → Lv 3: Summon Giant (5 HP, 2 dmg)",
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
        ItemKind::IronOre => format!("{}.", balance::IRON_ORE_FIND),
        ItemKind::Supplies => format!("{} of one resource, whichever turns up.", balance::SUPPLIES_FIND),
        ItemKind::ManaCrystal => "Refills your global mana and resets all of your mages' cooldowns at once.".to_owned(),
        ItemKind::Scroll => "One free cast of a random global spell (leaves your mana full).".to_owned(),
        ItemKind::Recruit => "A villager token.".to_owned(),
        ItemKind::Relic => format!(
            "Carried by the unit. Deliver it next to any of your outposts, towns or castles to bank +{} permanent VP! Drops if the carrier falls.",
            balance::RELIC_POINTS
        ),
        ItemKind::Trap => format!("Deals {} damage to the unit (fells villagers and mages; wounds knights and rams).", balance::TRAP_DAMAGE),
        ItemKind::Hoard => format!("{}, but a bandit appears next to it.", balance::HOARD_FIND),
    }
}

pub fn item_found(kind: ItemKind, count: u32, gained: &Resources, scroll: Option<Spell>) -> String {
    match kind {
        ItemKind::IronOre | ItemKind::Supplies | ItemKind::Hoard => format!("{}: {gained}", item_title(kind)),
        ItemKind::ManaCrystal => "Mana crystal: mana & mages refilled".to_owned(),
        ItemKind::Scroll => format!("Scroll: a free {}", scroll.map_or("spell", Spell::name)),
        ItemKind::Recruit => "Recruit: a villager token".to_owned(),
        ItemKind::Relic => format!("Relic picked up! Bring home for +{} VP", count * balance::RELIC_POINTS),
        ItemKind::Trap => format!("A trap! Took {} damage", balance::TRAP_DAMAGE),
    }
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
    let page = |title: &str, glyph, lines: Vec<String>| Section { title: title.to_owned(), glyph, cost: None, lines };
    let start = balance::STARTING_RESOURCES;
    let mut pages = vec![
        page(
            "Goal",
            Some(Glyph::Building(BuildingKind::City)),
            vec![
                match goal {
                    Some(goal) => format!("The first player to {goal} victory points wins."),
                    None => format!("The first player to the match's goal ({}) wins.", goals_text()),
                },
                format!(
                    "Towns: {} VP · Castles: {} VP · Held Shrines: {} VP · Held Rings: {} VP · Delivered Relics: {} VP · Razed Enemy Castles: +{} permanent Conquest VP.",
                    balance::TOWN_POINTS,
                    balance::CITY_POINTS,
                    balance::SHRINE_POINTS,
                    balance::RING_POINTS,
                    balance::RELIC_POINTS,
                    balance::CONQUEST_POINTS
                ),
            ],
        ),
        page(
            "Setting up & Turns",
            None,
            vec![
                format!("Snake-order setup: each player places a town + road, then an outpost + road, starting with {start} and {} villager token.", balance::STARTING_VILLAGERS),
                "No dice rolls! Round 1 skips harvesting. From round 2 onward, at the start of your turn each of your buildings harvests 1 random adjacent tile (doubled on Rich tiles and under Bounty).".to_owned(),
                "Garrisoned Defense Towers also auto-fire at the start of your turn, dealing 1 dmg to adjacent enemies and bandits.".to_owned(),
            ],
        ),
    ];
    pages.extend(Item::ALL.into_iter().map(|item| Section {
        title: item.title().to_owned(),
        glyph: Some(item.glyph()),
        cost: Some(item.cost()),
        lines: std::iter::once(item.summary().to_owned()).chain(item.rules()).collect(),
    }));
    pages.push(page(
        "Combat, HP & Siege",
        Some(Glyph::Unit(UnitKind::Knight)),
        vec![
            "No retaliation: attackers deal damage cleanly without taking counter-damage.".to_owned(),
            format!("Knights ({} HP): {} dmg vs units/bandits, {} dmg vs roads/outposts/tile buildings, can blockade.", balance::KNIGHT_HP, balance::KNIGHT_UNIT_DAMAGE, balance::KNIGHT_BUILDING_DAMAGE),
            format!("Battering Rams ({} HP): {} dmg vs outposts, towns, castles, roads & tile buildings. Cannot attack units.", balance::RAM_HP, balance::RAM_BUILDING_DAMAGE),
            format!("Last Settlement Protection: a rival's final town or castle cannot be destroyed; a Ram raids it instead to steal {} chosen resources.", balance::RAM_RAID_STEAL),
            "Supply lines: destroying a road or building causes any road segments disconnected from all of that owner's buildings to collapse immediately.".to_owned(),
        ],
    ));
    pages.push(page("Spells & XP", Some(Glyph::Spellbook), casting_rules()));
    pages.extend(Spell::ALL.into_iter().map(|spell| Section {
        title: format!("Spell: {}", spell_title(spell)),
        glyph: Some(Glyph::Spell(spell)),
        cost: if spell.is_global() { Some(spell.cost()) } else { None },
        lines: std::iter::once(spell_summary(spell).to_owned()).chain(spell_rules(spell)).collect(),
    }));
    let mut items = vec![
        format!("Hidden items appear across the island ({} per player) and vanish after {} rounds. Any non-summoned unit can collect them (+1 XP).", balance::ITEMS_PER_PLAYER, balance::ITEM_ROUNDS),
    ];
    items.extend(ItemKind::ALL.into_iter().map(|kind| format!("• {}: {}", item_title(kind), item_rule(kind))));
    pages.push(page("Items & Relics", Some(Glyph::Chest), items));
    pages.push(page(
        "Shrines, mines and mills",
        Some(Glyph::Shrine),
        {
            let mut lines = vec![
                "Barren structure tiles serve whichever player has a unit standing on them, and draw nearby wandering bandits while empty.".to_owned(),
            ];
            lines.extend(StructureKind::ALL.into_iter().map(|kind| format!("• {}: {}", structure_title(kind), structure_rule(kind))));
            lines
        },
    ));
    pages.push(page(
        "Trading",
        Some(Glyph::Trade),
        vec![
            format!("The bank trades {} for 1 (with two changing market rates of {} for 1 and {} for 1 each round), or offer trades directly to other players.", balance::BANK_TRADE_RATE, balance::MARKET_HOT_RATE, balance::MARKET_WARM_RATE),
        ],
    ));
    pages
}

pub fn structure_title(kind: StructureKind) -> &'static str {
    match kind {
        StructureKind::Shrine => "Shrine",
        StructureKind::Mine => "Mine",
        StructureKind::LumberMill => "Lumber mill",
    }
}

pub fn player_name(names: &[String], p: PlayerId) -> String {
    names.get(p.index()).cloned().unwrap_or_else(|| format!("Player {}", p.0 + 1))
}

pub fn ward_outcome(g: &Game, names: &[String], player: PlayerId, tile: TileId) -> Option<(String, String, PlayerId)> {
    let caster = g.wards_over(tile).find(|e| e.caster != player)?.caster;
    let name = player_name(names, caster);
    Some((
        "Into a ward".to_owned(),
        format!("{name}'s ward strikes for {} damage the moment your unit enters.", balance::WARD_DAMAGE),
        caster,
    ))
}

pub fn structure_gain(kind: StructureKind) -> String {
    match kind {
        StructureKind::Shrine => format!("+{} VP", balance::SHRINE_POINTS),
        StructureKind::Mine => format!("{} iron or stone each turn", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("{} wood each turn", balance::MILL_YIELD),
    }
}

pub fn structure_rule(kind: StructureKind) -> String {
    match kind {
        StructureKind::Shrine => format!("worth {} VP to the player whose unit stands on it.", balance::SHRINE_POINTS),
        StructureKind::Mine => format!("pays the holder {} iron or stone at the start of their turn.", balance::MINE_YIELD),
        StructureKind::LumberMill => format!("pays the holder {} wood at the start of their turn.", balance::MILL_YIELD),
    }
}

pub fn attack_outcome(g: &Game, names: &[String], unit: UnitId, target: Target) -> Option<(String, String)> {
    let attacker = g.unit(unit)?;
    let aname = unit_title(attacker.kind);
    let outcome = match target {
        Target::Robber(r) => {
            let rob = g.robber(r)?;
            let dmg = attacker.kind.unit_damage();
            let left = rob.hp.saturating_sub(dmg);
            let text = if left == 0 {
                format!("Your {aname} deals {dmg} damage and defeats the bandit (+1 XP). No retaliation.")
            } else {
                format!("Your {aname} deals {dmg} damage (bandit left at {left}/{} HP). No retaliation.", balance::ROBBER_HP)
            };
            (format!("{aname} vs Bandit"), text)
        }
        Target::Unit(u) => {
            let def = g.unit(u)?;
            let dname = player_name(names, def.owner);
            let dmg = attacker.kind.unit_damage();
            let left = def.hp.saturating_sub(dmg);
            let text = if left == 0 {
                format!("Your {aname} deals {dmg} damage and defeats {dname}'s {} (+1 XP). No retaliation.", def.kind.name())
            } else {
                format!("Your {aname} deals {dmg} damage ({dname}'s {} left at {left}/{} HP). No retaliation.", def.kind.name(), def.kind.max_hp())
            };
            (format!("{aname} vs {}", unit_title(def.kind)), text)
        }
        Target::Building(v) => {
            let b = g.building(v)?;
            let dname = player_name(names, b.owner);
            let dmg = attacker.kind.building_damage(b.kind);
            let left = b.hp.saturating_sub(dmg);
            let text = if left == 0 {
                let extra = if b.kind == BuildingKind::City {
                    format!(" You gain +{} permanent Conquest VP!", balance::CONQUEST_POINTS)
                } else {
                    String::new()
                };
                format!("Your {aname} deals {dmg} damage and destroys {dname}'s {} (+1 XP).{extra}", b.kind.name())
            } else {
                format!("Your {aname} deals {dmg} damage ({dname}'s {} left at {left}/{} HP).", b.kind.name(), b.kind.max_hp())
            };
            (format!("Attack {}", b.kind.name()), text)
        }
        Target::Road(e) => {
            let r = g.road(e)?;
            let dname = player_name(names, r.owner);
            let dmg = attacker.kind.road_damage();
            let left = r.hp.saturating_sub(dmg);
            let text = if left == 0 {
                format!("Your {aname} destroys {dname}'s road (+1 XP). Any disconnected roads collapse.")
            } else {
                format!("Your {aname} deals {dmg} damage ({dname}'s road left at {left}/{} HP).", balance::ROAD_HP)
            };
            ("Attack road".to_owned(), text)
        }
        Target::TileBuilding(t) => {
            let tb = g.tile_building(t)?;
            let dname = player_name(names, tb.owner);
            let dmg = attacker.kind.tile_building_damage();
            let left = tb.hp.saturating_sub(dmg);
            let text = if left == 0 {
                format!("Your {aname} destroys {dname}'s {} (+1 XP).", tb.kind.name())
            } else {
                format!("Your {aname} deals {dmg} damage ({dname}'s {} left at {left}/{} HP).", tb.kind.name(), tb.kind.max_hp())
            };
            (format!("Attack {}", tb.kind.name()), text)
        }
    };
    Some(outcome)
}
