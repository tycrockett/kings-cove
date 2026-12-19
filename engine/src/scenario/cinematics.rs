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
// Act I · The Iron Debt (Chapters 1–3)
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
        "Bad news for your first morning: our watch outpost took a beating before sunrise. Halvar's skiffs are back in the bay—and he's stripping every iron vein he can reach.",
    ),
    introduce(
        ScenarioSpeaker::Halvar,
        None,
        "RIVAL INTRODUCED",
        "Halvar",
        "Raider Captain of the Eastern Fjords",
        "Eastern Fjords · Rival",
        "Hah! New banner over King's Cove? Listen up—I've got a quota to meet before the next tide, and every iron ingot in this bay is coming aboard my skiffs!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "A quota? Since when does a cove raider answer to quotas? Patch our outpost, raise an armory, and run Halvar back across the bridge.",
    ),
];

const CH2_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Halvar fled Saltwind Cove in a hurry—so fast he abandoned half his iron crates right on the jetty.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Funny thing, though: Halvar's a nuisance, not a smith. Why is a cove raider hauling enough iron to arm three fleets—and who is he meeting out past the narrows?",
    ),
    say(
        ScenarioSpeaker::Halvar,
        "Followed me into Smuggler's Strait, did you? Turn back, Commander—if I miss this shipment, you don't want to know who comes collecting!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "He's dug in behind bows and narrow shoals. Claim the neutral mill, open a Market, and break his strait—then we'll find out who's buying all that iron.",
    ),
];

const CH3_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Truce-Bound Raider",
        "You read the manifest—I wasn't forging weapons against King's Cove. I hauled Cassian's iron north, and I saw what they're doing with it… some kind of dark magic, bolting iron straight onto ancient shrines.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Lord Cassian? The Gilded Charter never sails this far north for charity—and iron chained to old shrines makes no sense on any ledger I've ever seen.",
    ),
    introduce(
        ScenarioSpeaker::BailiffOrm,
        None,
        "ENEMY INTRODUCED",
        "Bailiff Orm",
        "Imperial Tax-Bailiff of the Gilded Charter",
        "The Gilded Charter · Enemy",
        "Imperial infrastructure is none of a fisherman's concern. By writ of Lord-Governor Cassian, Frostfall Keep is seized—pay three winters of iron tariffs, or be swept aside.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "A tax-bailiff hiding secrets behind stone walls, and Winter's on the wind. Raise a Castle, bring Mages and Rams, and send Orm swimming south.",
    ),
];

// ============================================================================
// Act II · Iron & Shrines (Chapters 4–6)
// ============================================================================

const CH4_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Word of Bailiff Orm's cold swim spread fast. Before we could trace his iron crates, the Charter sent a Factor with chests of gold to buy off Jarl Soren and lock down the outer fjords.",
    ),
    introduce(
        ScenarioSpeaker::Maren,
        None,
        "ALLY INTRODUCED",
        "Maren",
        "Coastal Mage of the Outer Shoals",
        "The Free Coves · Ally",
        "I'm Maren. Charter crews wrapped my cliff-shrines in heavy iron chains last week—the old stones went dead-cold, and the sea-mist around them smells like salt and graves.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Whatever Lord Cassian is channeling through those shrines, it isn't trade. If you're pushing his banners out of the fjords, my wards are yours.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Soren and the Factor don't trust each other any more than they trust us. Outmaneuver both banners and take the quarry.",
    ),
];

const CH5_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "My cliff-lanterns just spotted red-and-gold warships beyond the fog. The Charter is sealing off the iron narrows—they're desperate to keep us away from their inner islands.",
    ),
    introduce(
        ScenarioSpeaker::Valen,
        None,
        "ENEMY INTRODUCED",
        "Admiral Valen",
        "Commander of the First Imperial Squadron",
        "The Gilded Charter · Enemy",
        "I am Admiral Valen. You burned Lord Cassian's banner at Frostfall and meddled in matters far beyond your coves. This strait is closed by Imperial decree.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Room on your flank, Commander? I hauled half the iron they're using for whatever's out there—and I mean to put it right. My skiffs sail under your flag today!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Two coves against one pompous admiral. Push from the north while I hit his southern flank—let's break his cordon and see what Cassian's hiding!",
    ),
];

const CH6_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "We pushed past Valen's narrows right into dead Winter—and look at that iron-chained Shrine behind his lines. The mist around it is glowing green…",
    ),
    say(
        ScenarioSpeaker::Valen,
        "You insisted on seeing Lord Cassian's work, Commander? Then behold what your northern iron bought. Witness the first waking—the Charter's tireless new legion!",
    ),
    say(
        ScenarioSpeaker::Maren,
        "By the deep—those aren't men! Skeletal soldiers tethered to a bone-caller right beside Valen's Knights! That's what the iron chains on the shrines were for—he's raising the dead!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "And this Winter chill only feeds them while our Towns and Castles burn extra Food and Wood. Hold our hearths together, shatter Valen's blockade, and end this experiment!",
    ),
];

// ============================================================================
// Act III · The Cursed Shrine (Chapters 7–9)
// ============================================================================

const CH7_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "That Winter depot was only a trial run. Summer opened the road south, and Valen pulled back to the Golden Toll—his fortified garrison is swarming with more of Cassian's bound dead.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I knew those iron chains smelled like black magic… Commander, I'll take my fast skiffs north to watch King's Cove and the shipping lanes while you crack Valen's fortress.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Bring your entire northern fleet to my walls, Commander. My Knights and Cassian's bound dead will keep you entertained right where Lord Cassian wants you.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Strike fast with Castles, veteran Mages, and Rams—Valen sounds far too calm for a man losing a war.",
    ),
];

const CH8_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Valen,
        "Did you truly think the Golden Toll was our prize, Commander? I was the bait to draw your fleet south—Lord Cassian has already anchored his Master Shrine in your empty harbor.",
    ),
    introduce(
        ScenarioSpeaker::Cassian,
        None,
        "ANTAGONIST INTRODUCED",
        "Lord Cassian",
        "Lord-Governor of the Gilded Charter",
        "The Gilded Charter · Supreme Enemy",
        "Living soldiers eat, complain, and bleed. The dead obey iron and mana forever. Vanguard, bound legion—seal the middle strait so these rebels arrive just in time to kneel.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "His living Vanguard on the north shore and a full Undead host on the south—fighting together as one army! Smash through both lines so we can reach King's Cove!",
    ),
];

const CH9_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "Too late, Commander. The Master Shrine is bolted straight into your harbor stone, and its tide of dead is already spilling across King's Cove.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "I can feel the binding from here! We can break his summoning by shattering that Cursed Shrine—but its iron-bound mana will detonate across the whole shore. Every living soul still here will die!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Then nobody touches that Shrine until my boats are clear! I've got every skiff and timber barge lashed to the west pier—hold them off for five rounds while I get our townsfolk past the breakwater!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "You heard him, Commander. Maren and I are staying at your side. Hold the line through Round 5 so Halvar gets everyone out—then we break that Shrine ourselves.",
    ),
];

const CH9_OUTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "The iron chains just snapped—you shattered the heart of the Shrine! Halvar, pull those barges clear of the shockwave!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Commander—Torsten—Maren! The pier is caving in—jump for the boats! Don't stay there!",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "Fools! You've ruptured the Master Shrine—its curse will swallow every soul still standing on that pier!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Halvar's boats made it past the breakwater, Commander… hold fast to my ledger. The blue fire's taking us down—and if the curse wants us, it's getting all of us.",
    ),
];

// ============================================================================
// Act IV · Breaking the Leash (Chapters 10–12)
// ============================================================================

const CH10_INTRO_LINES: &[DialogueLine] = &[
    introduce(
        ScenarioSpeaker::TorstenUndead,
        None,
        "REBORN IN THE CURSE",
        "Old Torsten",
        "Drowned Quartermaster of the Salt-Bound",
        "The Salt-Bound · Undead Ally",
        "Easy now, Commander… shake the kelp off your boots. The Shrine's backlash killed us—and raised us as bones. Yes, I still kept the harbor ledger dry. Mostly.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Here's the twist Cassian never counted on: because we shattered his Master Shrine up close, our minds snapped free of his iron leash. Down here we run on cold sea-mana instead of bread.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Maren washed deeper into the shoal—and the rest of Cassian's Undead army is still chained down here waiting for his call. If we break his grip, we can turn his own legion against him.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Start with Captain Skegg—one of Cassian's bound yard-captains hogging the sunken docks east of us. Raise a Tollhouse and Rune-Vault and take his yard!",
    ),
];

const CH11_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Skegg's yard is ours, and look what's shining past the reef—blue rune-light! Only one mage paints wards that neat.",
    ),
    introduce(
        ScenarioSpeaker::MarenUndead,
        None,
        "REBORN IN THE CURSE",
        "Maren",
        "Bone-Seer of the Salt-Bound",
        "The Salt-Bound · Undead Ally",
        "Still standing—well, close enough, Commander. Breaking the Master Shrine freed my mind too, and these sunken runes answer far faster than surface fire ever did.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "I traced the iron tethers binding Cassian's legion: they all run past this shoal to one master keeper. First, Cassian's bound Drowned Corsair blocks the channel ahead.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Use our Salt-Crypt Wraiths to slip through his lines and build a Wreck-Yard for Bone-Catapults. Every crew we free swells our army.",
    ),
];

const CH12_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::MarenUndead,
        "There it is—the Whirlpool Gate! Three massive iron sea-chains bind the whole Undead host to Lord Cassian's command, and his chief keeper guards them all.",
    ),
    introduce(
        ScenarioSpeaker::AnchorWarden,
        None,
        "ENEMY INTRODUCED",
        "The Anchor-Warden",
        "Iron-Chained Keeper of Cassian's Host",
        "Cassian's Bound Legion · Enemy",
        "Halt, unbound dead. The iron writ binds every bone in this trench to the Lord-Governor's call. You will bend to the chains—or be ground to salt.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "With respect, iron-helm, nobody puts King's Cove on Cassian's ledger—dead or alive!",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "The freezing abyssal current empowers our Winter Surge! Shatter all three of the Anchor-Warden's Sea-Chain bastions—break his chains, and Cassian's entire Undead army is ours!",
    ),
];

// ============================================================================
// Act V · The Rising Tide (Chapters 13–15)
// ============================================================================

const CH13_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Surface air! Freezing Winter fog, snow on the timber—and look through the mist, Commander! That's Halvar's rebel jetty, and his people look half-starved!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Rebel",
        "Sound the horn! Skeletal warships coming out of the fog—Cassian sent his dead to finish off the survivors!",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Hold on, Halvar—it's us! He can't hear a word over the surf and he thinks we died on that pier! All he sees are bone-ships!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Rebel",
        "You took the Commander, Torsten, and Maren at King's Cove—you're not taking these people too! Form the shield wall, lads!",
    ),
];

const CH14_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Still can't believe my eyes—you three actually came back with Cassian's own dead army! While we were hiding in the fog, Cassian taxed the coves dry and starved every living harbor.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I'm rallying every living skiff in the fjords to meet you at King's Cove. First, crack Cassian's sunlit southern fortress—the Gilded Bastion—and flush him out!",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "My own legion… marching under the dead banner of King's Cove?! Clever—but I forged that curse, Commander! Let's see how your cold mist survives High Summer sun!",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "He knows our weakness well. High Summer dries our mist—our Command Tether shrinks to 1 tile and Drowned Ground won't heal us. Keep our Necromancers tight behind our Wraiths and Catapults!",
    ),
];

const CH15_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Full circle, Commander—King's Cove itself! Cassian pulled his Golden Armada and Admiral Valen right back to our home waters for one last stand.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Every living ship that survived Cassian's famine is flying beside your bone-fleet today, Commander! Living steel on the north flank, your Salt-Bound on the south—let's end him!",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Lord Cassian, their dead legion and northern rebels are closing from both sides—your dark magic has ruined the entire Charter!",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "Silence, Valen! If I cannot rule these northern waters, I will burn every pier of King's Cove to the waterline! Forward, Golden Armada!",
    ),
];

const CH15_OUTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "My Golden Armada… broken by my own summoned dead and northern fishermen… impossible!",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Strike the banners… the Gilded Charter is finished in the north. Yield the harbor.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Ha! Living skiffs and ghost-ships anchoring side by side—our people can finally come home, and nobody will ever starve or tax this bay again!",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "The cliff-beacons are lit warm gold again, free of every iron chain. Our people are coming home, Commander.",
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
