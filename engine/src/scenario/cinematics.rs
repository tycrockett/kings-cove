//! Intermediary dialogue cinematics & character introductions for Story Mode
//! (*The Tide That Returns* — 15 chapters across 5 Acts).
//!
//! Each chapter opens with a brisk, multi-beat dialogue scene that bridges the
//! previous battle's aftermath, introduces new characters with clear roles and
//! affiliations, and sets up the stakes before Turn 1 begins. Major turning points
//! (Chapter 9's fall into the tide and Chapter 15's grand finale) also carry
//! dedicated post-victory outro scenes.

use serde::{Deserialize, Serialize};

use super::{ScenarioId, ScenarioSpeaker};

/// Whether a cutscene plays before Turn 1 or after winning a chapter.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutsceneKind {
    Intro,
    Outro,
}

/// First-appearance dossier banner shown when a key character debuts (or returns transformed).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CharacterIntro {
    pub badge: &'static str,
    pub name: &'static str,
    pub title: &'static str,
    pub affiliation: &'static str,
}

/// One dialogue beat inside a [`StoryCutscene`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct DialogueLine {
    pub speaker: ScenarioSpeaker,
    /// Optional role override when a character's status evolves (e.g. Halvar: Raider -> Captain).
    pub role_override: Option<&'static str>,
    /// Optional character introduction card displayed on this character's debut beat.
    pub intro: Option<CharacterIntro>,
    pub line: &'static str,
}

/// A lightweight dialogue cinematic played between levels.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StoryCutscene {
    pub chapter: ScenarioId,
    pub kind: CutsceneKind,
    /// Concise time/place banner (e.g. `"DAWN · KING'S COVE WATCH PIER"`).
    pub setting: &'static str,
    /// Scene heading (e.g. `"Chapter 1 · Saltwind Cove"`).
    pub title: &'static str,
    /// Ordered dialogue beats (`3..=5` snappy lines).
    pub lines: &'static [DialogueLine],
}

impl DialogueLine {
    pub const fn speaker_role(&self) -> &'static str {
        match self.role_override {
            Some(r) => r,
            None => self.speaker.role(),
        }
    }
}

const fn say(speaker: ScenarioSpeaker, line: &'static str) -> DialogueLine {
    DialogueLine { speaker, role_override: None, intro: None, line }
}

const fn say_as(speaker: ScenarioSpeaker, role: &'static str, line: &'static str) -> DialogueLine {
    DialogueLine { speaker, role_override: Some(role), intro: None, line }
}

const fn introduce(
    speaker: ScenarioSpeaker,
    role_override: Option<&'static str>,
    badge: &'static str,
    name: &'static str,
    title: &'static str,
    affiliation: &'static str,
    line: &'static str,
) -> DialogueLine {
    DialogueLine {
        speaker,
        role_override,
        intro: Some(CharacterIntro { badge, name, title, affiliation }),
        line,
    }
}

// ============================================================================
// Act I · The Free Coves (Chapters 1–3)
// ============================================================================

const CH1_INTRO_LINES: &[DialogueLine] = &[
    introduce(
        ScenarioSpeaker::Torsten,
        None,
        "ALLY INTRODUCED",
        "Old Torsten",
        "Harbor Quartermaster of King's Cove",
        "The Free Coves · Ally",
        "Welcome ashore, Commander. I'm Old Torsten—forty winters keeping the ledgers and piers of King's Cove standing.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Bad news for your first morning: our watch outpost took a beating before sunrise. Halvar's skiffs are back in the bay.",
    ),
    introduce(
        ScenarioSpeaker::Halvar,
        None,
        "RIVAL INTRODUCED",
        "Halvar",
        "Raider Captain of the Eastern Fjords",
        "Eastern Fjords · Rival",
        "Hah! New banner over King's Cove? Listen up—the iron veins and eastern moorings belong to my crew, and I'm taking what's owed!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Ignore his bluster. Patch our outpost, raise an armory, and run Halvar right back across the bridge.",
    ),
];

const CH2_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Halvar fled Saltwind Cove in a hurry—so fast he abandoned half his iron crates right on the jetty.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Funny thing, though: Halvar's a nuisance, not a hoarder. Why is a cove raider stockpiling enough iron to arm three fleets?",
    ),
    say(
        ScenarioSpeaker::Halvar,
        "Followed me into Smuggler's Strait, did you? Keep your nose out of my cargo, Commander—I need every ingot I can haul!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "He's dug in behind bows and narrow shoals. Claim the neutral mill, open a Market, and break his strait—then we'll get answers.",
    ),
];

const CH3_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Truce-Bound Raider",
        "See? I told you I wasn't arming against King's Cove! While we were trading blows in the strait, Lord Cassian's bailiff marched straight into Frostfall Keep.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "The Gilded Charter? Lord Cassian's southern merchant empire never sails this far north unless there's tribute to squeeze.",
    ),
    introduce(
        ScenarioSpeaker::BailiffOrm,
        None,
        "ENEMY INTRODUCED",
        "Bailiff Orm",
        "Imperial Tax-Bailiff of the Gilded Charter",
        "The Gilded Charter · Enemy",
        "By writ of Lord-Governor Cassian, Frostfall Keep is hereby seized. King's Cove owes three winters of back-tariffs—payable in iron or blood.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "A tax-bailiff behind stone walls, and Winter's on the wind. Raise a Castle, bring Mages and Rams, and send Orm swimming south.",
    ),
];

// ============================================================================
// Act II · The Gilded War (Chapters 4–6)
// ============================================================================

const CH4_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Word of Bailiff Orm's cold swim spread fast. The Charter didn't send soldiers next—they sent a Factor with chests of southern gold.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Worse, Jarl Soren of the southern cliffs took their coin. Now both Soren and the Charter Factor are racing to claim the central quarry.",
    ),
    introduce(
        ScenarioSpeaker::Maren,
        None,
        "ALLY INTRODUCED",
        "Maren",
        "Coastal Mage of the Outer Shoals",
        "The Free Coves · Ally",
        "I'm Maren. The Charter taxed my cliff-shrines and burned two watch-beacons—if you're pushing them out of the fjords, my wards are yours.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Soren and the Factor don't trust each other any more than they trust us. Outmaneuver both banners and take the quarry.",
    ),
];

const CH5_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "My cliff-lanterns just spotted red-and-gold sails beyond the fog. The Charter's done with bailiffs and bribes.",
    ),
    introduce(
        ScenarioSpeaker::Valen,
        None,
        "ENEMY INTRODUCED",
        "Admiral Valen",
        "Commander of the First Imperial Squadron",
        "The Gilded Charter · Enemy",
        "I am Admiral Valen. You burned Lord Cassian's banner at Frostfall and humiliated his Factor—now let us see how northern timber fares against Imperial steel.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Room on your flank, Commander? I promised a truce—and nobody raids northern piers except me! My skiffs sail under your flag today.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Two coves against one pompous admiral. Push from the north while I hit his southern flank—let's turn his beachhead into driftwood!",
    ),
];

const CH6_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Valen,
        "Well fought at the narrows, Commander. I underestimated your raider friend—I will not make that mistake twice.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Why waste Knights on your walls when Winter will fight for me? My Frost Mages hold the harbor mill and mine—let King's Cove freeze.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "He's locked the strait in dead Winter, Commander. Our Towns and Castles burn extra Food and Wood just to stay warm.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Keep our hearths fed, crack Valen's blockade line, and torch his supply piers before the snow buries us.",
    ),
];

// ============================================================================
// Act III · The Breaking of the Cove (Chapters 7–9)
// ============================================================================

const CH7_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Summer thawed the harbor, and Valen pulled his battered squadron south to his fortified toll-citadel—the Golden Toll.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "If we strike while the roads are clear, we can shatter his Castles before Lord Cassian sends fresh ships from the capital.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Careful, Commander—Valen withdrew awfully fast for a man who hates losing. Still, I'll stay north to guard the shipping lanes.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Ah—right on schedule. Bring your entire northern fleet to my walls, Commander. Let us see how long you linger here.",
    ),
];

const CH8_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Valen,
        "Did you truly think I held the Golden Toll alone, Commander? I was the bait to draw your fleet south—Lord Cassian himself is already sailing into your empty harbor.",
    ),
    introduce(
        ScenarioSpeaker::Cassian,
        None,
        "ANTAGONIST INTRODUCED",
        "Lord Cassian",
        "Lord-Governor of the Gilded Charter",
        "The Gilded Charter · Supreme Enemy",
        "King's Cove has cost my ledger enough ink. Vanguard, corsairs—seal the middle strait so these northern rebels arrive in time to watch their home burn.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "We raced north as fast as our sails could carry us, and Cassian's trap snapped shut right across the strait! Vanguard to the north, hired corsairs to the south.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Smash through both lines, Commander—every round we lose here is another pier burning at King's Cove!",
    ),
];

const CH9_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "At last, the famous Commander of King's Cove returns to the ashes. Surrender the harbor and I shall let your townsfolk live as Charter subjects.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Too many Imperial hulls to break, Commander—his whole Golden Armada is at our piers. We can't win this fight outright.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I've got every fishing skiff and timber barge lashed to the west pier! Give me six rounds to get the townsfolk past the breakwater!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "You heard him. Maren and I are staying at your side—hold the Evacuation Pier through Round 6, no matter what Cassian throws at us.",
    ),
];

const CH9_OUTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "The last refugee barge cleared the breakwater! Commander—Torsten—Maren! The pier's collapsing, jump for the boat!",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Too late—Cassian's rams just shattered the sea-wall! Halvar, take the people north! Don't turn back!",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "Let the northern sea swallow their stubbornness. King's Cove belongs to the Gilded Charter at last.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "They made it out, Commander… hold fast to my ledger. The cold tide's taking us down—and the sea keeps a long memory.",
    ),
];

// ============================================================================
// Act IV · The Drowned Reach (Chapters 10–12)
// ============================================================================

const CH10_INTRO_LINES: &[DialogueLine] = &[
    introduce(
        ScenarioSpeaker::TorstenUndead,
        None,
        "REBORN IN THE DEEP",
        "Old Torsten",
        "Drowned Quartermaster of the Salt-Bound",
        "The Salt-Bound · Undead Ally",
        "Easy now, Commander… shake the kelp off your boots. Yes, we're bones—and yes, I still kept the harbor ledger dry. Mostly.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Welcome to the Drowned Reach. Down here, drowned crews who refuse to rest rise as the Salt-Bound—run on cold sea-mana instead of bread.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Maren's somewhere deeper in the reef, and the drowned crews whisper of an ancient jailer—the Anchor-Warden—who locks the way back to the surface.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "First, a territorial ghost-pirate named Captain Skegg hogs the sunken shipyard east of us. Raise a Tollhouse and Rune-Vault and take his yard!",
    ),
];

const CH11_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Skegg's shipyard is ours, and look what's shining past the reef—blue rune-light! Only one mage paints wards that neat.",
    ),
    introduce(
        ScenarioSpeaker::MarenUndead,
        None,
        "REBORN IN THE DEEP",
        "Maren",
        "Bone-Seer of the Salt-Bound",
        "The Salt-Bound · Undead Ally",
        "Still alive—well, close enough, Commander. The sunken runes down here answer far faster than surface fire ever did.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "I found the Whirlpool Gate back to King's Cove, but a Drowned Corsair guards the shoal ahead with bone-ships of his own.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Use our Salt-Crypt Wraiths to slip through his lines and build a Wreck-Yard for Bone-Catapults. We're sailing home.",
    ),
];

const CH12_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::MarenUndead,
        "There it is—the Whirlpool Gate! Three massive iron sea-chains pin the current shut so no drowned hull can ever climb to the surface.",
    ),
    introduce(
        ScenarioSpeaker::AnchorWarden,
        None,
        "GUARDIAN INTRODUCED",
        "The Anchor-Warden",
        "Ancient Keeper of the Drowned Reach",
        "The Abyssal Ledger · Enemy",
        "Halt, oath-breakers. The sea keeps what the sea claims. Your names are inked in salt—you will not carry dead bones back to the sun.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "With respect, iron-helm, nobody touches MY ledger! Besides, Lord Cassian still owes King's Cove a harbor.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "The freezing abyssal current empowers our Winter Surge! Shatter all three of the Anchor-Warden's Sea-Chain bastions and break the gate open!",
    ),
];

// ============================================================================
// Act V · The Rising Tide (Chapters 13–15)
// ============================================================================

const CH13_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Surface air! Freezing Winter fog, snow on the timber—never thought I'd miss northern weather. Look! That's Halvar's rebel jetty!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Rebel",
        "Hold the planks, lads! Valen's got us boxed in—wait… what in the nine fjords is sailing out of that green fog?!",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Impossible… skeletal hulls flying the banner of King's Cove?! Sound battle stations—keep those ghosts off our flanks!",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Ho there, Halvar! You still owe two barrels of pitch and a mooring fee! Now form up beside us—Winter belongs to the dead!",
    ),
];

const CH14_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Valen's armada is broken, and the northern coves are rising! Cassian's holed up in his sunlit southern fortress—the Gilded Bastion.",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "So Valen wasn't losing his mind. Drowned harbor rats crawling back out of the surf! Let's see how your cold mist survives High Summer sun!",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "He chose his ground well, Commander. High Summer dries our mist—our Command Tether shrinks to 1 tile and Drowned Ground won't heal us.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Keep our Necromancers tight behind our Wraiths and Bone-Catapults. Crack his golden walls and force Cassian into the open!",
    ),
];

const CH15_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Full circle, Commander—we're back on King's Cove's own piers! Cassian's bringing every last warship up from the south for a desperate final assault.",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "If I cannot rule these northern waters, I will burn every pier of King's Cove to the waterline! Forward, Golden Armada!",
    ),
    say(
        ScenarioSpeaker::AnchorWarden,
        "And from the northern trench, the deep collects its debt. Neither gilded tyrant nor mutinous dead shall defy the Anchor.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Cassian to the south, the Anchor-Warden to the north, and King's Cove in our hands. End them both—claim our harbor forever!",
    ),
];

const CH15_OUTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "The Gilded Charter… ruined by ghosts and northern fishermen… impossible!",
    ),
    say(
        ScenarioSpeaker::AnchorWarden,
        "Your will outlasts even the iron chains of the deep. Keep your harbor, Commander—the tide yields King's Cove to you.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Ha! Living skiffs and ghost-ships anchoring side by side—nobody in the nine fjords will ever dare tax this bay again!",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "The beacons are lit from cliff to cliff. Our people are coming home, Commander.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Ledger's finally balanced, Commander—zero tariffs, one undying harbor, and Halvar's tab still open. Welcome home to King's Cove.",
    ),
];

/// Returns the pre-battle story cinematic (character introductions + narrative bridge) for `id`.
pub const fn intro_cutscene(id: ScenarioId) -> StoryCutscene {
    match id {
        ScenarioId::Episode1 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "DAWN · KING'S COVE WATCH PIER",
            title: "Chapter 1 · Saltwind Cove",
            lines: CH1_INTRO_LINES,
        },
        ScenarioId::Episode2 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "TWO DAYS LATER · SMUGGLER'S STRAIT",
            title: "Chapter 2 · Smuggler's Strait",
            lines: CH2_INTRO_LINES,
        },
        ScenarioId::Episode3 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "FIRST SNOW · FROSTFALL KEEP",
            title: "Chapter 3 · Frostfall Keep",
            lines: CH3_INTRO_LINES,
        },
        ScenarioId::Episode4 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "ACT II · THE OUTER FJORDS",
            title: "Chapter 4 · The Merchant's Price",
            lines: CH4_INTRO_LINES,
        },
        ScenarioId::Episode5 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "MISTY STRAITS · THE IRON NARROWS",
            title: "Chapter 5 · Twin Tides",
            lines: CH5_INTRO_LINES,
        },
        ScenarioId::Episode6 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "DEEP WINTER · NORTHERN HARBOR MILLS",
            title: "Chapter 6 · The Winter Blockade",
            lines: CH6_INTRO_LINES,
        },
        ScenarioId::Episode7 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "ACT III · HIGH SUMMER SOUTH",
            title: "Chapter 7 · The Golden Toll",
            lines: CH7_INTRO_LINES,
        },
        ScenarioId::Episode8 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "SMOKE ON THE HORIZON · MIDDLE STRAIT",
            title: "Chapter 8 · Harbor of Smoke",
            lines: CH8_INTRO_LINES,
        },
        ScenarioId::Episode9 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "BURNING PIERS · KING'S COVE",
            title: "Chapter 9 · The Last Pier",
            lines: CH9_INTRO_LINES,
        },
        ScenarioId::Episode10 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "ACT IV · BENEATH THE WAVES",
            title: "Chapter 10 · The Salt-Grave",
            lines: CH10_INTRO_LINES,
        },
        ScenarioId::Episode11 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "SUNKEN REEFS · THE BONE-CALLER'S SHOAL",
            title: "Chapter 11 · The Bone-Caller's Shoal",
            lines: CH11_INTRO_LINES,
        },
        ScenarioId::Episode12 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "ABYSSAL TRENCH · THE WHIRLPOOL GATE",
            title: "Chapter 12 · Breaking the Anchor",
            lines: CH12_INTRO_LINES,
        },
        ScenarioId::Episode13 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "ACT V · WINTER FOG OFF THE JETTY",
            title: "Chapter 13 · Ghosts on the Jetty",
            lines: CH13_INTRO_LINES,
        },
        ScenarioId::Episode14 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "SUNLIT CITADEL · THE GILDED BASTION",
            title: "Chapter 14 · The Gilded Bastion",
            lines: CH14_INTRO_LINES,
        },
        ScenarioId::Episode15 => StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Intro,
            setting: "THE FINAL RECKONING · KING'S COVE",
            title: "Chapter 15 · King's Cove, Undying",
            lines: CH15_INTRO_LINES,
        },
    }
}

/// Returns the post-victory story cinematic for major act climaxes (Ch 9 & Ch 15).
pub const fn outro_cutscene(id: ScenarioId) -> Option<StoryCutscene> {
    match id {
        ScenarioId::Episode9 => Some(StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Outro,
            setting: "ACT III FINALE · BENEATH THE TIDE",
            title: "The Fall of King's Cove",
            lines: CH9_OUTRO_LINES,
        }),
        ScenarioId::Episode15 => Some(StoryCutscene {
            chapter: id,
            kind: CutsceneKind::Outro,
            setting: "EPILOGUE · KING'S COVE, UNDYING",
            title: "The Undying Harbor",
            lines: CH15_OUTRO_LINES,
        }),
        _ => None,
    }
}
