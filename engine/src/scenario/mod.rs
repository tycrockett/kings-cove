//! Story Mode campaign & guided tutorial engine: **The Tide That Returns**
//! (15 chapters across 5 Acts — Acts I–III Human, Acts IV–V Undead *The Salt-Bound*).
//!
//! Chapters 1–3 form the guided Tutorial Trilogy (with Chapter 10 onboarding the
//! Undead faction). Every chapter runs on genuine, unmodified `kings-cove-engine`
//! rules with hand-crafted maps, reactive character barks, live objectives, and
//! multi-seat AI (including allied bots and 3-way battles).

mod act2_3;
mod act4_5;
mod cinematics;
mod episode1;
mod helpers;
mod tutorials;

pub use cinematics::{CharacterIntro, CutsceneKind, DialogueLine, StoryCutscene};

use serde::{Deserialize, Serialize};

use crate::{
    Event, Faction, Game, ItemKind, Phase, PlayerId, Rng, TileId, VertexId, VictoryReason, bot,
};

/// Identifier for each of the 15 playable Story Mode chapters (*The Tide That Returns*).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioId {
    /// Ch 1 (Act I · Tutorial I): Saltwind Cove — core economy, combat & conquest.
    Episode1,
    /// Ch 2 (Act I · Tutorial II): Smuggler's Strait — Archers, Neutral Structures, Markets, Blockades & Stack Cycling.
    Episode2,
    /// Ch 3 (Act I · Tutorial III): Frostfall Keep — Seasons/Winter, Castles, Mages, Rams & Spawner Pausing.
    Episode3,
    /// Ch 4 (Act II): The Merchant's Price — 3-player FFA over iron-chained cliff-shrines; Maren joins.
    Episode4,
    /// Ch 5 (Act II): Twin Tides — 2v1 Allied battle (You + Halvar vs. Admiral Valen).
    Episode5,
    /// Ch 6 (Act II): The Winter Blockade — Locked Winter reveal: Valen + Cassian's experimental Undead force.
    Episode6,
    /// Ch 7 (Act III): The Golden Toll — Summer offensive vs. Valen & a Shrine-bound Undead garrison.
    Episode7,
    /// Ch 8 (Act III): Harbor of Smoke — Allied Charter Vanguard + Bound Undead host ambush the middle strait.
    Episode8,
    /// Ch 9 (Act III): The Last Pier — Evacuate for 5 rounds, then land the final blow on the weakened Cursed Shrine.
    Episode9,
    /// Ch 10 (Act IV · Undead Guide): The Salt-Grave — wake up Undead free of Cassian's leash; seize Skegg's yard.
    Episode10,
    /// Ch 11 (Act IV): The Bone-Caller's Shoal — free Maren, command Bone Slingers & Bone-Catapults vs. Cassian's corsair.
    Episode11,
    /// Ch 12 (Act IV): Breaking the Anchor — shatter the Anchor-Warden's 3 chains to take Cassian's entire Undead army.
    Episode12,
    /// Ch 13 (Act V): Ghosts on the Jetty — Halvar doesn't recognize you in the fog; battle him before he joins your banner.
    Episode13,
    /// Ch 14 (Act V): The Gilded Bastion — Undead in Locked Summer (*Dried Mist*) vs. Cassian's sunlit citadel.
    Episode14,
    /// Ch 15 (Act V): King's Cove, Undying — Grand 2v2 finale: Your Undead Army + Living Halvar vs. Cassian & Valen.
    Episode15,
}

impl ScenarioId {
    /// All 15 chapters in canonical campaign order.
    pub const ALL: [ScenarioId; 15] = [
        ScenarioId::Episode1,
        ScenarioId::Episode2,
        ScenarioId::Episode3,
        ScenarioId::Episode4,
        ScenarioId::Episode5,
        ScenarioId::Episode6,
        ScenarioId::Episode7,
        ScenarioId::Episode8,
        ScenarioId::Episode9,
        ScenarioId::Episode10,
        ScenarioId::Episode11,
        ScenarioId::Episode12,
        ScenarioId::Episode13,
        ScenarioId::Episode14,
        ScenarioId::Episode15,
    ];

    /// 1-based chapter number (`1..=15`).
    pub const fn chapter_number(self) -> u8 {
        match self {
            Self::Episode1 => 1,
            Self::Episode2 => 2,
            Self::Episode3 => 3,
            Self::Episode4 => 4,
            Self::Episode5 => 5,
            Self::Episode6 => 6,
            Self::Episode7 => 7,
            Self::Episode8 => 8,
            Self::Episode9 => 9,
            Self::Episode10 => 10,
            Self::Episode11 => 11,
            Self::Episode12 => 12,
            Self::Episode13 => 13,
            Self::Episode14 => 14,
            Self::Episode15 => 15,
        }
    }

    /// 1-based Act number (`1..=5`).
    pub const fn act_number(self) -> u8 {
        ((self.chapter_number() - 1) / 3) + 1
    }

    /// Display title of this chapter's Act.
    pub const fn act_title(self) -> &'static str {
        match self.act_number() {
            1 => "Act I · The Iron Debt",
            2 => "Act II · Iron & Shrines",
            3 => "Act III · The Cursed Shrine",
            4 => "Act IV · Breaking the Leash",
            _ => "Act V · The Rising Tide",
        }
    }

    /// Short atmospheric tagline for the Act.
    pub const fn act_summary(self) -> &'static str {
        match self.act_number() {
            1 => "Drive off Halvar's raiders and trace his stolen iron shipments to uncover who is behind them.",
            2 => "Follow Cassian's iron shipments to the ancient shrines—and witness his dark experiment.",
            3 => "Race home against Cassian's combined host, evacuate the cove, and shatter the Master Shrine.",
            4 => "Rise free of Cassian's curse and wrest control of his Undead army from his bound keepers.",
            _ => "Reunite with living Halvar and turn Cassian's own Undead army against his Golden Armada.",
        }
    }

    /// Chapter display title.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Episode1 => "Saltwind Cove",
            Self::Episode2 => "Smuggler's Strait",
            Self::Episode3 => "Frostfall Keep",
            Self::Episode4 => "The Merchant's Price",
            Self::Episode5 => "Twin Tides",
            Self::Episode6 => "The Winter Blockade",
            Self::Episode7 => "The Golden Toll",
            Self::Episode8 => "Harbor of Smoke",
            Self::Episode9 => "The Last Pier",
            Self::Episode10 => "The Salt-Grave",
            Self::Episode11 => "The Bone-Caller's Shoal",
            Self::Episode12 => "Breaking the Anchor",
            Self::Episode13 => "Ghosts on the Jetty",
            Self::Episode14 => "The Gilded Bastion",
            Self::Episode15 => "King's Cove, Undying",
        }
    }

    /// Short mechanical / tactical subtitle shown on the campaign chart.
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Episode1 => "Harbor Defense · Economy & Combat",
            Self::Episode2 => "Break the Narrows · Archers & Markets",
            Self::Episode3 => "Storm the Tax-Depot · Castles, Mages & Rams",
            Self::Episode4 => "3-Way Shrine Dispute · Maren Joins",
            Self::Episode5 => "Allied Battle · You & Halvar vs. Valen",
            Self::Episode6 => "Locked Winter · Cassian's Dark Experiment",
            Self::Episode7 => "Summer Offensive · Valen & Bound Undead",
            Self::Episode8 => "Allied Ambush · Vanguard & Undead Host",
            Self::Episode9 => "Evacuate 5 Rounds · Shatter the Shrine",
            Self::Episode10 => "Rise from the Deep · Necromancers & Herding",
            Self::Episode11 => "Maren Returns · Bone Slingers & Bone-Catapults",
            Self::Episode12 => "Break the 3 Chains · Seize the Army",
            Self::Episode13 => "Mistaken Foe · Undead You vs. Halvar",
            Self::Episode14 => "Dried Mist Summer · Assault the Bastion",
            Self::Episode15 => "2v2 Finale · Living & Dead vs. Armada",
        }
    }

    /// Faction commanded by the player in this chapter (`Human` Ch 1–9, `Undead` Ch 10–15).
    pub const fn faction(self) -> Faction {
        if self.chapter_number() <= 9 { Faction::Human } else { Faction::Undead }
    }

    /// True only for Chapter 1 (*Saltwind Cove*), the standalone interactive tutorial.
    pub const fn is_tutorial(self) -> bool {
        matches!(self, Self::Episode1)
    }

    /// True for heavily guided onboarding chapters (Chapters 1–3 + Ch 10 Undead Guide).
    pub const fn is_guided(self) -> bool {
        matches!(self, Self::Episode1 | Self::Episode2 | Self::Episode3 | Self::Episode10)
    }

    /// Primary speaker who introduces and guides this chapter.
    pub const fn guide_speaker(self) -> ScenarioSpeaker {
        match self {
            Self::Episode1 | Self::Episode2 | Self::Episode3 | Self::Episode6 | Self::Episode9 => {
                ScenarioSpeaker::Torsten
            }
            Self::Episode4 | Self::Episode7 | Self::Episode8 => ScenarioSpeaker::Maren,
            Self::Episode5 => ScenarioSpeaker::Halvar,
            Self::Episode10 | Self::Episode13 | Self::Episode15 => ScenarioSpeaker::TorstenUndead,
            Self::Episode11 | Self::Episode12 | Self::Episode14 => ScenarioSpeaker::MarenUndead,
        }
    }

    /// Concise pre-mission story briefing spoken by [`Self::guide_speaker`] on the Campaign Sea-Chart.
    pub const fn briefing(self) -> &'static str {
        match self {
            Self::Episode1 => "Halvar's raiders damaged our watch outpost to strip the bay's iron. Repair the outpost, build an Armory, and drive him out.",
            Self::Episode2 => "We tracked Halvar's iron boats to Smuggler's Strait. Claim the Mill, build Archers and a Market, and break his blockade to find out who hired him.",
            Self::Episode3 => "Halvar says Lord Cassian is using northern iron on ancient shrines for dark magic. Storm Bailiff Orm's depot at Frostfall Keep before Winter hits.",
            Self::Episode4 => "Charter crews wrapped my cliff-shrines in iron chains, and Jarl Soren took their gold to guard the quarry. Push both banners out.",
            Self::Episode5 => "Admiral Valen is sealing the strait to hide Cassian's inner islands. My ships sail with you now—break his blockade together.",
            Self::Episode6 => "Valen dug in around an iron-chained shrine in dead Winter, with a strange green glow behind his lines. Break his blockade and expose what Cassian built.",
            Self::Episode7 => "Valen fell back to the Golden Toll with an undead garrison beside his knights. Bring Castles, Mages, and Rams to break both lines.",
            Self::Episode8 => "The Golden Toll was a decoy—Cassian anchored a Master Shrine at King's Cove. Break through his living vanguard and undead army to get home.",
            Self::Episode9 => "Cassian's Master Shrine is flooding King's Cove with undead. Hold out through Round 5 while Halvar evacuates the townsfolk, then shatter the weakened Shrine.",
            Self::Episode10 => "The Shrine's blast killed us and raised us as undead—free of Cassian's control. Build a Tollhouse and Rune-Vault, raise Skeletons, and take Skegg's yard.",
            Self::Episode11 => "The blast freed my mind too. Use Bone Slingers from your Salt-Crypt and Bone-Catapults from a Wreck-Yard to break Cassian's bound Corsair.",
            Self::Episode12 => "The Anchor-Warden guards the three iron sea-chains binding Cassian's undead army. Shatter all three Sea-Chain bastions to take control of his legion.",
            Self::Episode13 => "We're back on the surface beside Halvar's rebel jetty. He thinks we died at King's Cove and mistakes us for Cassian's army—break his line so he'll listen.",
            Self::Episode14 => "Halvar is rallying every living ship to meet us at King's Cove. First, assault Cassian's sunlit southern fortress—High Summer slows our dead (-1 MP), taxes Barrows, and pauses Drowned Ground healing.",
            Self::Episode15 => "Living Halvar sails on our north flank while we unleash Cassian's own undead army from the south. Defeat Cassian and Valen to free King's Cove.",
        }
    }

    /// Post-victory story epilogue line spoken by [`Self::guide_speaker`].
    pub const fn epilogue(self) -> &'static str {
        match self {
            Self::Episode1 => "Halvar fled and left half his iron behind. Let's follow him and find out who he's supplying.",
            Self::Episode2 => "Halvar called a truce and gave up his employer: Lord Cassian is hauling iron to ancient northern shrines.",
            Self::Episode3 => "Frostfall Keep is ours, and Orm fled south to warn Admiral Valen. Meanwhile, Charter agents are locking down the outer fjords.",
            Self::Episode4 => "The outer fjords are ours, and my magic is yours. Ahead, Admiral Valen's fleet is sealing the strait.",
            Self::Episode5 => "Valen's line broke and his ships retreated into the Winter freeze. Whatever Cassian is hiding lies just ahead.",
            Self::Episode6 => "Valen retreated south, and the truth is out: Cassian is chaining ancient shrines to raise an undead army.",
            Self::Episode7 => "Valen was a decoy. Black smoke and green fire are rising over King's Cove.",
            Self::Episode8 => "We broke Cassian's trap in the strait. Now we race home to King's Cove.",
            Self::Episode9 => "Halvar's boats escaped, and the Master Shrine shattered. The curse took us beneath the tide.",
            Self::Episode10 => "Skegg's yard is ours. Now we push deeper into the reef to find Maren.",
            Self::Episode11 => "The channel is clear. Only the Anchor-Warden's three chains still bind Cassian's undead army.",
            Self::Episode12 => "All three chains are shattered. Cassian's undead army is ours—now we return to the surface.",
            Self::Episode13 => "The fog cleared and Halvar finally recognized us. Cassian has been starving the living coves, and now Halvar's fleet sails with us.",
            Self::Episode14 => "The Gilded Bastion has fallen. Cassian is retreating to King's Cove—straight into Halvar's waiting fleet.",
            Self::Episode15 => "Cassian's Golden Armada is defeated and the Charter is finished. Living and dead share King's Cove in peace.",
        }
    }

    /// Next chapter in the campaign, or `None` after Chapter 15.
    pub const fn next(self) -> Option<ScenarioId> {
        match self {
            Self::Episode1 => Some(Self::Episode2),
            Self::Episode2 => Some(Self::Episode3),
            Self::Episode3 => Some(Self::Episode4),
            Self::Episode4 => Some(Self::Episode5),
            Self::Episode5 => Some(Self::Episode6),
            Self::Episode6 => Some(Self::Episode7),
            Self::Episode7 => Some(Self::Episode8),
            Self::Episode8 => Some(Self::Episode9),
            Self::Episode9 => Some(Self::Episode10),
            Self::Episode10 => Some(Self::Episode11),
            Self::Episode11 => Some(Self::Episode12),
            Self::Episode12 => Some(Self::Episode13),
            Self::Episode13 => Some(Self::Episode14),
            Self::Episode14 => Some(Self::Episode15),
            Self::Episode15 => None,
        }
    }

    /// Stable string slug for local progress storage.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Episode1 => "episode1",
            Self::Episode2 => "episode2",
            Self::Episode3 => "episode3",
            Self::Episode4 => "episode4",
            Self::Episode5 => "episode5",
            Self::Episode6 => "episode6",
            Self::Episode7 => "episode7",
            Self::Episode8 => "episode8",
            Self::Episode9 => "episode9",
            Self::Episode10 => "episode10",
            Self::Episode11 => "episode11",
            Self::Episode12 => "episode12",
            Self::Episode13 => "episode13",
            Self::Episode14 => "episode14",
            Self::Episode15 => "episode15",
        }
    }

    pub fn from_slug(s: &str) -> Option<ScenarioId> {
        Self::ALL.into_iter().find(|id| id.slug() == s)
    }

    /// Display label used in the in-game menu header.
    pub const fn ui_title(self) -> &'static str {
        match self {
            ScenarioId::Episode1 => "Ch. 1 · Act I",
            ScenarioId::Episode2 => "Ch. 2 · Act I",
            ScenarioId::Episode3 => "Ch. 3 · Act I",
            ScenarioId::Episode4 => "Ch. 4 · Act II",
            ScenarioId::Episode5 => "Ch. 5 · Act II",
            ScenarioId::Episode6 => "Ch. 6 · Act II",
            ScenarioId::Episode7 => "Ch. 7 · Act III",
            ScenarioId::Episode8 => "Ch. 8 · Act III",
            ScenarioId::Episode9 => "Ch. 9 · Act III",
            ScenarioId::Episode10 => "Ch. 10 · Act IV",
            ScenarioId::Episode11 => "Ch. 11 · Act IV",
            ScenarioId::Episode12 => "Ch. 12 · Act IV",
            ScenarioId::Episode13 => "Ch. 13 · Act V",
            ScenarioId::Episode14 => "Ch. 14 · Act V",
            ScenarioId::Episode15 => "Ch. 15 · Finale",
        }
    }

    /// Geographic name of the chapter's island.
    pub const fn map_name(self) -> &'static str {
        match self {
            ScenarioId::Episode1 => "King's Cove",
            other => other.title(),
        }
    }

    /// Display name of the scenario's primary rival.
    pub const fn rival_name(self) -> &'static str {
        match self {
            Self::Episode1 | Self::Episode2 | Self::Episode13 => "Halvar",
            Self::Episode3 => "Bailiff Orm",
            Self::Episode4 => "Charter Factor",
            Self::Episode5 | Self::Episode6 | Self::Episode7 => "Admiral Valen",
            Self::Episode8 | Self::Episode9 | Self::Episode14 | Self::Episode15 => "Lord Cassian",
            Self::Episode10 => "Captain Skegg",
            Self::Episode11 => "Drowned Corsair",
            Self::Episode12 => "Anchor-Warden",
        }
    }

    /// Pre-battle dialogue cinematic introducing the characters and bridging from the previous chapter.
    pub const fn intro_cutscene(self) -> StoryCutscene {
        cinematics::intro_cutscene(self)
    }

    /// Optional post-victory dialogue cinematic for major narrative climaxes (Chapters 9 & 15).
    pub const fn outro_cutscene(self) -> Option<StoryCutscene> {
        cinematics::outro_cutscene(self)
    }
}

/// Speaker for in-world guide notes and reactive character barks.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioSpeaker {
    /// Old Torsten, the dry, practical Norse harbor quartermaster (Acts I–III).
    #[default]
    Torsten,
    /// Halvar, the boastful cove raider turned loyal Free Coves captain.
    Halvar,
    /// Bailiff Orm, smug Gilded Charter tax-collector holding Frostfall Keep (Chapter 3).
    BailiffOrm,
    /// Skeletal Old Torsten, still clutching his damp harbor ledger (Acts IV–V).
    TorstenUndead,
    /// Maren, sharp-tongued coastal mage joining in Act II.
    Maren,
    /// Maren reborn as Bone-Seer of the Salt-Bound (Acts IV–V).
    MarenUndead,
    /// Admiral Valen, disciplined naval commander of the Gilded Charter.
    Valen,
    /// Lord-Governor Cassian, ruthless aristocratic leader of the Gilded Charter.
    Cassian,
    /// The Anchor-Warden, ancient solemn keeper of the Drowned Reach.
    AnchorWarden,
}

impl ScenarioSpeaker {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Torsten => "Old Torsten",
            Self::Halvar => "Halvar",
            Self::BailiffOrm => "Bailiff Orm",
            Self::TorstenUndead => "Old Torsten",
            Self::Maren => "Maren",
            Self::MarenUndead => "Maren",
            Self::Valen => "Admiral Valen",
            Self::Cassian => "Lord Cassian",
            Self::AnchorWarden => "The Anchor-Warden",
        }
    }

    pub const fn role(self) -> &'static str {
        match self {
            Self::Torsten => "Harbor Quartermaster",
            Self::Halvar => "Raider Captain",
            Self::BailiffOrm => "Gilded Charter Tax-Bailiff",
            Self::TorstenUndead => "Drowned Quartermaster",
            Self::Maren => "Coastal Mage",
            Self::MarenUndead => "Bone-Seer",
            Self::Valen => "Gilded Charter Admiral",
            Self::Cassian => "Lord-Governor of the Charter",
            Self::AnchorWarden => "Keeper of the Deep",
        }
    }

    /// Context-aware speaker role for `chapter` so evolving characters (such as
    /// Halvar's arc from Raider Captain to Truce-Bound Raider to Free Coves Captain)
    /// always display their current standing in the story.
    pub const fn role_in(self, chapter: ScenarioId) -> &'static str {
        match (self, chapter.chapter_number()) {
            (Self::Halvar, 1..=2) => "Raider Captain",
            (Self::Halvar, 3) => "Truce-Bound Raider",
            (Self::Halvar, 13) => "Free Coves Rebel",
            (Self::Halvar, _) => "Free Coves Captain",
            _ => self.role(),
        }
    }
}

/// A short reactive line triggered by a live game event (each fires at most once).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioBark {
    pub id: &'static str,
    pub speaker: ScenarioSpeaker,
    pub line: &'static str,
}

/// Which board feature or HUD control a non-intrusive tutorial hint points at.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScenarioHintTarget {
    /// Highlight a hex tile on the board (with an optional floating tooltip).
    Tile(TileId),
    /// Highlight a tile edge on the board (for building a road).
    Edge(crate::EdgeId),
    /// Highlight a tile corner on the board (for building or attacking a settlement).
    Vertex(VertexId),
    /// Highlight the End Turn button in the dock.
    EndTurn,
    /// Highlight the Trade button in the dock.
    Trade,
    /// Highlight the Spells button in the dock.
    Spells,
}

/// A non-intrusive visual hint (glowing ring + concise tooltip) for the active objective.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioHint {
    pub target: ScenarioHintTarget,
    pub tooltip: String,
    /// Optional tile to pan/focus on when the player taps the objective pill.
    pub focus_tile: Option<TileId>,
}

/// One trackable checklist item inside a scenario's live objective list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioObjective {
    pub id: String,
    pub title: String,
    pub done: bool,
}

/// Live guidance rendered by the client for the current scenario objective.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioGuidance {
    /// 1-based index of the current objective.
    pub step: usize,
    /// Total number of objectives in this scenario.
    pub total_steps: usize,
    /// Concise imperative title (e.g. `"Build an Armory"`).
    pub title: String,
    /// Short 1-line explanation of why or how.
    pub detail: String,
    /// In-world guide line for this objective.
    pub guide_line: String,
    /// Character portrait & title speaking the `guide_line`.
    #[serde(default)]
    pub guide_speaker: ScenarioSpeaker,
    /// Non-intrusive board or HUD highlight + tooltip for the suggested next tap.
    pub hint: Option<ScenarioHint>,
    /// Full ordered checklist of objectives for this scenario with live completion status.
    pub objectives: Vec<ScenarioObjective>,
    /// True once all objectives have been completed (victory).
    pub completed: bool,
}

/// Named landmarks on Episode 1 ("Saltwind Cove") so objectives, hints, and rival
/// AI reference exact topology without magic indices.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoveLandmarks {
    pub mill_tile: TileId,
    pub rich_wood_tile: TileId,
    pub iron_tile: TileId,
    pub plains_armory_tile: TileId,
    pub south_food_tile: TileId,
    pub rich_stone_tile: TileId,
    pub bridge_bandit_tile: TileId,
    pub chest_tile: TileId,
    pub east_guard_tile: TileId,
    pub player_town: VertexId,
    pub expand_road: crate::EdgeId,
    pub expand_outpost: VertexId,
    pub halvar_watch: VertexId,
    pub halvar_camp: VertexId,
}

impl Default for CoveLandmarks {
    fn default() -> Self {
        Self {
            mill_tile: TileId(0),
            rich_wood_tile: TileId(0),
            iron_tile: TileId(0),
            plains_armory_tile: TileId(0),
            south_food_tile: TileId(0),
            rich_stone_tile: TileId(0),
            bridge_bandit_tile: TileId(0),
            chest_tile: TileId(0),
            east_guard_tile: TileId(0),
            player_town: VertexId(0),
            expand_road: crate::EdgeId(0),
            expand_outpost: VertexId(0),
            halvar_watch: VertexId(0),
            halvar_camp: VertexId(0),
        }
    }
}

/// Optional alternate win rule for story missions (beyond standard conquest).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioVictoryRule {
    /// Standard conquest: defeat all enemy factions.
    #[default]
    Conquest,
    /// Hold out alive until `evac_round` so Halvar evacuates the townsfolk,
    /// then shatter the weakened Cursed Shrine bastion at `shrine_vertex` (Chapter 9).
    EvacuateThenShatter { evac_round: u32, shrine_vertex: VertexId },
}

/// Persistent runtime progress for an active solo scenario.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScenarioState {
    pub id: ScenarioId,
    pub landmarks: CoveLandmarks,
    /// True once the player has repaired their starting damaged Outpost (Ch 1).
    pub repaired_outpost: bool,
    /// True once the player has ended at least one turn and received a turn-start harvest.
    pub saw_harvest_turn: bool,
    /// True once the player has completed a Bank or Market trade.
    pub completed_trade: bool,
    /// True once the player has defeated at least one bandit.
    pub cleared_bandit: bool,
    /// True once the isthmus Mana Crystal chest has been spawned for the mid-game push.
    pub isthmus_chest_spawned: bool,
    /// True once the player has collected the isthmus Mana Crystal chest.
    pub found_chest: bool,
    /// True once the player has cast any global spell.
    pub cast_spell: bool,
    /// IDs of reactive character barks already delivered so each fires once.
    pub seen_barks: Vec<String>,
    /// Most recent reactive bark (cleared or replaced as new beats fire).
    pub latest_bark: Option<(ScenarioSpeaker, String)>,
    /// Chapter-specific landmark tiles (indexed by each chapter's builder).
    #[serde(default)]
    pub chapter_tiles: Vec<TileId>,
    /// Chapter-specific landmark vertices (indexed by each chapter's builder).
    #[serde(default)]
    pub chapter_vertices: Vec<VertexId>,
    /// Generalized milestone keys achieved in Chapters 2–15 (e.g. `"built_market"`, `"toggled_wraith"`).
    #[serde(default)]
    pub milestones: Vec<String>,
    /// Victory condition governing this chapter.
    #[serde(default)]
    pub victory_rule: ScenarioVictoryRule,
    /// Bot personality style per seat index (seat 0 is human and ignored).
    #[serde(default)]
    pub ai_styles: Vec<bot::Style>,
}

/// Player seat indices inside solo scenarios.
pub const HUMAN_SEAT: PlayerId = PlayerId(0);
pub const RIVAL_SEAT: PlayerId = PlayerId(1);

impl ScenarioState {
    /// Builds a fresh playable [`Game`] and matching [`ScenarioState`] for `id`.
    pub fn start(id: ScenarioId, player_name: &str) -> (Game, ScenarioState) {
        match id {
            ScenarioId::Episode1 => episode1::build_episode_1(player_name),
            ScenarioId::Episode2 => tutorials::build_episode_2(player_name),
            ScenarioId::Episode3 => tutorials::build_episode_3(player_name),
            ScenarioId::Episode4 => act2_3::build_episode_4(player_name),
            ScenarioId::Episode5 => act2_3::build_episode_5(player_name),
            ScenarioId::Episode6 => act2_3::build_episode_6(player_name),
            ScenarioId::Episode7 => act2_3::build_episode_7(player_name),
            ScenarioId::Episode8 => act2_3::build_episode_8(player_name),
            ScenarioId::Episode9 => act2_3::build_episode_9(player_name),
            ScenarioId::Episode10 => act4_5::build_episode_10(player_name),
            ScenarioId::Episode11 => act4_5::build_episode_11(player_name),
            ScenarioId::Episode12 => act4_5::build_episode_12(player_name),
            ScenarioId::Episode13 => act4_5::build_episode_13(player_name),
            ScenarioId::Episode14 => act4_5::build_episode_14(player_name),
            ScenarioId::Episode15 => act4_5::build_episode_15(player_name),
        }
    }

    pub(crate) fn has_milestone(&self, key: &str) -> bool {
        self.milestones.iter().any(|m| m == key)
    }

    pub(crate) fn mark_milestone(&mut self, key: &str) {
        if !self.has_milestone(key) {
            self.milestones.push(key.to_owned());
        }
    }

    pub(crate) fn trigger_bark(
        &mut self,
        id: &'static str,
        speaker: ScenarioSpeaker,
        line: &'static str,
    ) -> Option<ScenarioBark> {
        if self.seen_barks.iter().any(|seen| seen == id) {
            return None;
        }
        self.seen_barks.push(id.to_owned());
        Some(ScenarioBark { id, speaker, line })
    }

    /// Observes freshly emitted engine `events` after any action (player or rival)
    /// to update milestone flags and return any newly triggered character bark.
    pub fn observe_events(&mut self, events: &[Event]) -> Option<ScenarioBark> {
        let bark = match self.id {
            ScenarioId::Episode1 => self.observe_episode_1(events),
            ScenarioId::Episode2 | ScenarioId::Episode3 => tutorials::observe_tutorial_events(self, events),
            ScenarioId::Episode4
            | ScenarioId::Episode5
            | ScenarioId::Episode6
            | ScenarioId::Episode7
            | ScenarioId::Episode8
            | ScenarioId::Episode9 => act2_3::observe_act2_3_events(self, events),
            ScenarioId::Episode10
            | ScenarioId::Episode11
            | ScenarioId::Episode12
            | ScenarioId::Episode13
            | ScenarioId::Episode14
            | ScenarioId::Episode15 => act4_5::observe_act4_5_events(self, events),
        };
        if let Some(ref b) = bark {
            self.latest_bark = Some((b.speaker, b.line.to_owned()));
        }
        bark
    }

    fn observe_episode_1(&mut self, events: &[Event]) -> Option<ScenarioBark> {
        let mut new_bark: Option<ScenarioBark> = None;
        for ev in events {
            match ev {
                Event::Repaired { player, .. } if *player == HUMAN_SEAT => {
                    self.repaired_outpost = true;
                    if let Some(b) = self.trigger_bark(
                        "torsten_repair",
                        ScenarioSpeaker::Torsten,
                        "Good as new—Villagers can repair damaged buildings and roads for free.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::Built { player, kind: crate::BuildingKind::Outpost, .. } if *player == HUMAN_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_outpost",
                        ScenarioSpeaker::Torsten,
                        "Outposts harvest every tile they touch.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::Upgraded { player, to: crate::BuildingKind::Town, .. } if *player == HUMAN_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_town",
                        ScenarioSpeaker::Torsten,
                        "Towns double your harvest and let you build on adjacent tiles.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::TurnStarted { player, round } if *player == HUMAN_SEAT && *round >= 2 => {
                    self.saw_harvest_turn = true;
                    if *round == 2
                        && let Some(b) = self.trigger_bark(
                            "torsten_harvest",
                            ScenarioSpeaker::Torsten,
                            "Your settlements harvest their adjacent tiles automatically every turn.",
                        )
                    {
                        new_bark = Some(b);
                    }
                }
                Event::BankTraded { player, .. } if *player == HUMAN_SEAT => {
                    self.completed_trade = true;
                }
                Event::TileBuildingBuilt { player, kind: crate::TileBuildingKind::Armory, .. }
                    if *player == HUMAN_SEAT =>
                {
                    if let Some(b) = self.trigger_bark(
                        "halvar_armory",
                        ScenarioSpeaker::Halvar,
                        "Raising an armory? You're not keeping this iron from me.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::RobberKilled { by, .. } if *by == HUMAN_SEAT => {
                    self.cleared_bandit = true;
                    if let Some(b) = self.trigger_bark(
                        "halvar_bandit",
                        ScenarioSpeaker::Halvar,
                        "You took out my bridge guard! Stay back!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::ItemFound { player, .. } if *player == HUMAN_SEAT => {
                    self.found_chest = true;
                }
                Event::SpellCast { player, .. } if *player == HUMAN_SEAT => {
                    self.cast_spell = true;
                }
                Event::UnitPromoted { player, level, .. } if *player == HUMAN_SEAT && *level >= 2 => {
                    if let Some(b) = self.trigger_bark(
                        "torsten_veteran",
                        ScenarioSpeaker::Torsten,
                        "A veteran star—that unit hits harder and heals on every kill.",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::FinalStandActivated { owner, .. } if *owner == RIVAL_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "halvar_final_stand",
                        ScenarioSpeaker::Halvar,
                        "Bar the doors! This outpost isn't falling!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                Event::PlayerEliminated { player, .. } if *player == RIVAL_SEAT => {
                    if let Some(b) = self.trigger_bark(
                        "halvar_defeated",
                        ScenarioSpeaker::Halvar,
                        "Enough—we're pulling out! Take the cove; I still have ships at the strait!",
                    ) {
                        new_bark = Some(b);
                    }
                }
                _ => {}
            }
        }
        new_bark
    }

    /// Computes the current active objective and context-aware hint from the live [`Game`] state.
    pub fn guidance(&self, game: &Game) -> ScenarioGuidance {
        match self.id {
            ScenarioId::Episode1 => episode1::episode_1_guidance(self, game),
            ScenarioId::Episode2 => tutorials::episode_2_guidance(self, game),
            ScenarioId::Episode3 => tutorials::episode_3_guidance(self, game),
            ScenarioId::Episode4
            | ScenarioId::Episode5
            | ScenarioId::Episode6
            | ScenarioId::Episode7
            | ScenarioId::Episode8
            | ScenarioId::Episode9 => act2_3::act2_3_guidance(self, game),
            ScenarioId::Episode10 => act4_5::episode_10_guidance(self, game),
            ScenarioId::Episode11
            | ScenarioId::Episode12
            | ScenarioId::Episode13
            | ScenarioId::Episode14
            | ScenarioId::Episode15 => act4_5::act4_5_guidance(self, game),
        }
    }

    /// Runs chapter-specific scripted triggers (chest spawns, mid-match weather flips,
    /// Chapter 9 evacuation survival victory, reinforcement waves).
    pub fn sync_scripted_items(&mut self, game: &mut Game) {
        match self.id {
            ScenarioId::Episode1 => {
                if !self.isthmus_chest_spawned && (game.round >= 3 || self.cleared_bandit) {
                    let expiry = game.round + 4;
                    game.spawn_scripted_item(self.landmarks.chest_tile, ItemKind::ManaCrystal, expiry);
                    self.isthmus_chest_spawned = true;
                }
            }
            ScenarioId::Episode3 => tutorials::sync_episode_3(self, game),
            ScenarioId::Episode9 => act2_3::sync_episode_9(self, game),
            _ => {}
        }

        // Enforce Chapter 9's two-stage victory rule: hold through `evac_round`,
        // then shatter the weakened Cursed Shrine bastion at `shrine_vertex`.
        if matches!(game.phase, Phase::Playing)
            && let ScenarioVictoryRule::EvacuateThenShatter { evac_round, shrine_vertex } = self.victory_rule
            && game.round >= evac_round
            && !game.players[HUMAN_SEAT.index()].eliminated
            && game.building(shrine_vertex).is_none()
        {
            game.phase = Phase::Finished { winner: HUMAN_SEAT, reason: VictoryReason::LastSurvivor };
        }
    }

    /// Plays all non-human seats (both allied bots like Halvar and rival enemies) until
    /// control returns to `HUMAN_SEAT` or the match ends.
    pub fn take_rival_turn(&mut self, game: &mut Game, rng: &mut Rng) {
        if !matches!(game.phase, Phase::Playing)
            || (game.current == HUMAN_SEAT && !game.is_inactive_player(HUMAN_SEAT))
        {
            return;
        }
        match self.id {
            ScenarioId::Episode1 => episode1::halvar_turn(self, game, rng),
            ScenarioId::Episode2 => tutorials::episode_2_rival_turn(self, game, rng),
            _ => {
                // Loop across every active non-human seat (handles 2p, 3p FFA, and 2v1/2v2 allied matches).
                // When the human seat has been eliminated or forfeited in an allied chapter (Ch. 5 / Ch. 15),
                // play the remaining AI seats out to a decisive conclusion instead of stalling mid-match.
                let human_out = game.is_inactive_player(HUMAN_SEAT);
                let max_steps = if human_out { 512 } else { 16 };
                for _ in 0..max_steps {
                    if !matches!(game.phase, Phase::Playing)
                        || (game.current == HUMAN_SEAT && !game.is_inactive_player(HUMAN_SEAT))
                    {
                        break;
                    }
                    let seat = game.current;
                    let style = self.ai_styles.get(seat.index()).copied().unwrap_or(bot::Style::Balanced);
                    helpers::play_bot_seat(game, seat, style, rng);
                }
                if matches!(game.phase, Phase::Playing) && game.is_inactive_player(HUMAN_SEAT) {
                    let winner = game
                        .active_players()
                        .into_iter()
                        .find(|&p| !game.are_allies(p, HUMAN_SEAT))
                        .or_else(|| game.active_players().into_iter().next())
                        .unwrap_or(HUMAN_SEAT);
                    game.phase = Phase::Finished { winner, reason: VictoryReason::LastSurvivor };
                }
            }
        }
    }
}

/// Constructs a default `ScenarioState` shell for Chapters 2–15.
pub(crate) fn base_state(
    id: ScenarioId,
    chapter_tiles: Vec<TileId>,
    chapter_vertices: Vec<VertexId>,
    victory_rule: ScenarioVictoryRule,
    ai_styles: Vec<bot::Style>,
) -> ScenarioState {
    ScenarioState {
        id,
        landmarks: CoveLandmarks::default(),
        repaired_outpost: false,
        saw_harvest_turn: false,
        completed_trade: false,
        cleared_bandit: false,
        isthmus_chest_spawned: false,
        found_chest: false,
        cast_spell: false,
        seen_barks: Vec::new(),
        latest_bark: None,
        chapter_tiles,
        chapter_vertices,
        milestones: Vec::new(),
        victory_rule,
        ai_styles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;

    #[test]
    fn all_15_story_chapters_start_advance_and_match_faction_arc() {
        assert_eq!(ScenarioId::ALL.len(), 15);
        for (idx, id) in ScenarioId::ALL.into_iter().enumerate() {
            assert_eq!(id.chapter_number() as usize, idx + 1);
            assert_eq!(id.is_tutorial(), id == ScenarioId::Episode1, "only Chapter 1 should be marked tutorial");
            let expected_faction = if idx < 9 { Faction::Human } else { Faction::Undead };
            assert_eq!(id.faction(), expected_faction, "chapter {} faction mismatch", idx + 1);
            assert_eq!(ScenarioId::from_slug(id.slug()), Some(id));

            let (mut game, mut state) = ScenarioState::start(id, "Astrid");
            assert_eq!(game.faction_of(HUMAN_SEAT), expected_faction);
            assert_eq!(game.phase, Phase::Playing);
            assert_eq!(game.current, HUMAN_SEAT);

            let g1 = state.guidance(&game);
            assert!(!g1.title.is_empty());
            assert!(!g1.objectives.is_empty());
            assert!(!g1.completed);

            // End player turn and verify multi-seat AI (allies + rivals) executes cleanly back to player!
            let mut rng = Rng::new(100 + idx as u64);
            let before = game.event_seq;
            game.apply(HUMAN_SEAT, Action::EndTurn, &mut rng).unwrap();
            state.take_rival_turn(&mut game, &mut rng);
            let fresh: Vec<Event> = game.events.iter().filter(|e| e.seq > before).map(|e| e.event.clone()).collect();
            let _ = state.observe_events(&fresh);
            state.sync_scripted_items(&mut game);

            if matches!(game.phase, Phase::Playing) {
                assert_eq!(game.current, HUMAN_SEAT, "chapter {} must return turn to player", idx + 1);
                assert_eq!(game.round, 2, "chapter {} should advance to Round 2", idx + 1);
            }
        }
    }

    #[test]
    fn chapter_9_evacuate_then_shatter_weakens_shrine_on_round_6_and_wins_on_destroy() {
        let (mut game, mut state) = ScenarioState::start(ScenarioId::Episode9, "Astrid");
        let ScenarioVictoryRule::EvacuateThenShatter { evac_round, shrine_vertex } = state.victory_rule else {
            panic!("Ch. 9 must use EvacuateThenShatter");
        };
        assert_eq!(evac_round, 6);
        let mut rng = Rng::new(909);
        // Simulate holding out to Round 6 (boost player buildings so test stays deterministic).
        for b in game.buildings.iter_mut().flatten() {
            if b.owner == HUMAN_SEAT {
                b.hp = 50;
            }
        }
        while game.round < 6 && matches!(game.phase, Phase::Playing) {
            let before = game.event_seq;
            game.apply(HUMAN_SEAT, Action::EndTurn, &mut rng).unwrap();
            state.take_rival_turn(&mut game, &mut rng);
            let fresh: Vec<Event> = game.events.iter().filter(|e| e.seq > before).map(|e| e.event.clone()).collect();
            let _ = state.observe_events(&fresh);
            state.sync_scripted_items(&mut game);
        }
        // On Round 6, Halvar's barges clear the breakwater: the Cursed Shrine weakens to 1 HP,
        // and the match stays live until the player lands the final blow on the Shrine.
        assert_eq!(game.round, 6);
        assert_eq!(game.phase, Phase::Playing);
        assert_eq!(game.building(shrine_vertex).expect("shrine should still stand at 1 HP").hp, 1);
        assert!(!state.guidance(&game).completed);
        assert_eq!(state.guidance(&game).step, 2);

        // Shattering the weakened Cursed Shrine triggers immediate victory.
        game.buildings[shrine_vertex.index()] = None;
        state.sync_scripted_items(&mut game);
        assert_eq!(game.phase, Phase::Finished { winner: HUMAN_SEAT, reason: VictoryReason::LastSurvivor });
        assert!(state.guidance(&game).completed);
    }

    #[test]
    fn all_15_story_chapters_have_intro_cutscenes_and_key_character_introductions() {
        let mut introduced_speakers = Vec::new();
        for id in ScenarioId::ALL {
            let intro = id.intro_cutscene();
            assert_eq!(intro.chapter, id);
            assert_eq!(intro.kind, CutsceneKind::Intro);
            assert!(!intro.setting.is_empty());
            assert!(!intro.title.is_empty());
            assert!(intro.lines.len() >= 3, "chapter {} intro should have at least 3 beats", id.chapter_number());
            for line in intro.lines {
                assert!(!line.line.is_empty());
                if line.intro.is_some() {
                    introduced_speakers.push(line.speaker);
                }
            }
        }
        for required in [
            ScenarioSpeaker::Torsten,
            ScenarioSpeaker::Halvar,
            ScenarioSpeaker::BailiffOrm,
            ScenarioSpeaker::Maren,
            ScenarioSpeaker::Valen,
            ScenarioSpeaker::Cassian,
            ScenarioSpeaker::TorstenUndead,
            ScenarioSpeaker::MarenUndead,
            ScenarioSpeaker::AnchorWarden,
        ] {
            assert!(
                introduced_speakers.contains(&required),
                "expected character introduction beat for {required:?}"
            );
        }
        assert!(ScenarioId::Episode9.outro_cutscene().is_some());
        assert!(ScenarioId::Episode15.outro_cutscene().is_some());
    }

    #[test]
    fn story_dialogue_continuity_and_speaker_consistency() {
        // 1. No chapter briefing or epilogue should refer to its own guide_speaker in 3rd person.
        for id in ScenarioId::ALL {
            let speaker = id.guide_speaker();
            let self_name = match speaker {
                ScenarioSpeaker::Torsten | ScenarioSpeaker::TorstenUndead => "Torsten",
                ScenarioSpeaker::Halvar => "Halvar",
                ScenarioSpeaker::Maren | ScenarioSpeaker::MarenUndead => "Maren",
                _ => continue,
            };
            assert!(
                !id.briefing().contains(self_name),
                "Ch. {} briefing (spoken by {speaker:?}) refers to {self_name} in 3rd person: {}",
                id.chapter_number(),
                id.briefing()
            );
            assert!(
                !id.epilogue().contains(self_name),
                "Ch. {} epilogue (spoken by {speaker:?}) refers to {self_name} in 3rd person: {}",
                id.chapter_number(),
                id.epilogue()
            );
        }

        // 2. Halvar's displayed role evolves across the campaign.
        assert_eq!(ScenarioSpeaker::Halvar.role_in(ScenarioId::Episode1), "Raider Captain");
        assert_eq!(ScenarioSpeaker::Halvar.role_in(ScenarioId::Episode3), "Truce-Bound Raider");
        assert_eq!(ScenarioSpeaker::Halvar.role_in(ScenarioId::Episode5), "Free Coves Captain");
        assert_eq!(ScenarioSpeaker::Halvar.role_in(ScenarioId::Episode13), "Free Coves Rebel");

        // 3. Chapter 3 defeat bark must come from Bailiff Orm (never prematurely from Valen).
        let (_, mut ch3) = ScenarioState::start(ScenarioId::Episode3, "Astrid");
        let ch3_bark = ch3
            .observe_events(&[Event::PlayerEliminated { player: RIVAL_SEAT, by: Some(HUMAN_SEAT) }])
            .expect("Ch 3 rival elimination bark");
        assert_eq!(ch3_bark.speaker, ScenarioSpeaker::BailiffOrm);

        // 4. Chapter 5 & 15 allied Halvar fall must NOT fire Valen's or Cassian's defeat bark.
        for (ch, enemy_seat, enemy_speaker) in [
            (ScenarioId::Episode5, PlayerId(2), ScenarioSpeaker::Valen),
            (ScenarioId::Episode15, PlayerId(3), ScenarioSpeaker::Valen),
        ] {
            let (_, mut st) = ScenarioState::start(ch, "Astrid");
            let halvar_bark = st
                .observe_events(&[Event::PlayerEliminated { player: PlayerId(1), by: Some(enemy_seat) }])
                .expect("allied Halvar bark");
            assert_eq!(halvar_bark.speaker, ScenarioSpeaker::Halvar);
            let rival_bark = st
                .observe_events(&[Event::PlayerEliminated { player: enemy_seat, by: Some(HUMAN_SEAT) }])
                .expect("enemy defeat bark");
            assert_eq!(rival_bark.speaker, enemy_speaker);
        }

        // 5. Chapter 13 is the mistaken-identity duel vs. Halvar: defeating him triggers his recognition bark.
        let (_, mut ch13) = ScenarioState::start(ScenarioId::Episode13, "Astrid");
        let ch13_bark = ch13
            .observe_events(&[Event::PlayerEliminated { player: RIVAL_SEAT, by: Some(HUMAN_SEAT) }])
            .expect("Ch 13 Halvar recognition bark");
        assert_eq!(ch13_bark.speaker, ScenarioSpeaker::Halvar);
        assert!(ch13_bark.line.contains("Torsten"));

        // 6. Multi-rival chapters (Ch 4, 6, 7, 8) only fire their final victory bark once BOTH rivals fall.
        for (ch, win_id) in [
            (ScenarioId::Episode4, "ch4_maren_win"),
            (ScenarioId::Episode6, "ch6_torsten_thaw"),
            (ScenarioId::Episode7, "ch7_smoke_north"),
            (ScenarioId::Episode8, "ch8_home_bound"),
        ] {
            let (_, mut st) = ScenarioState::start(ch, "Astrid");
            let first = st
                .observe_events(&[Event::PlayerEliminated { player: PlayerId(1), by: Some(HUMAN_SEAT) }])
                .expect("first rival down bark");
            assert_ne!(first.id, win_id, "must not fire victory bark while second rival lives");
            let second = st
                .observe_events(&[Event::PlayerEliminated { player: PlayerId(2), by: Some(HUMAN_SEAT) }])
                .expect("second rival down bark");
            assert_eq!(second.id, win_id);
        }
    }

    #[test]
    fn allied_story_chapter_finishes_cleanly_when_human_forfeits() {
        let (mut game, mut state) = ScenarioState::start(ScenarioId::Episode5, "Astrid");
        let mut rng = Rng::new(505);
        game.apply(HUMAN_SEAT, Action::Forfeit, &mut rng).unwrap();
        state.take_rival_turn(&mut game, &mut rng);
        assert!(
            matches!(game.phase, Phase::Finished { .. }),
            "allied chapter must finish cleanly after human forfeit instead of softlocking in {:?}",
            game.phase
        );
    }

    #[test]
    fn chapter_9_reinforcement_waves_respect_occupancy_and_elimination() {
        let (mut game, mut state) = ScenarioState::start(ScenarioId::Episode9, "Astrid");
        // Occupy wave-1 spawn tile TileId(17) exclusively with a human unit before Round 3.
        game.units.retain(|u| u.tile != TileId(17));
        helpers::place_unit(&mut game, HUMAN_SEAT, crate::UnitKind::Knight, TileId(17));
        game.round = 3;
        state.sync_scripted_items(&mut game);
        assert!(
            game.units_at(TileId(17)).all(|u| u.owner == HUMAN_SEAT),
            "wave 1 must not spawn enemy units on top of human units"
        );
    }
}
