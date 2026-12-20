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
        "Welcome to King's Cove, Commander. I'm Old Torsten—I keep this harbor running.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Halvar's raiders hit our watch outpost before dawn. They're stripping every iron vein in the bay.",
    ),
    introduce(
        ScenarioSpeaker::Halvar,
        None,
        "RIVAL INTRODUCED",
        "Halvar",
        "Raider Captain of the Eastern Fjords",
        "Eastern Fjords · Rival",
        "New commander? Doesn't matter. I have an iron quota to fill, and I'm taking everything in this cove.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "A raider working on a quota? Repair our outpost and drive him back across the bridge.",
    ),
];

const CH2_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "We tracked Halvar's loaded boats into Smuggler's Strait.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "He has enough iron here to arm a fleet. Someone powerful is paying him.",
    ),
    say(
        ScenarioSpeaker::Halvar,
        "Turn back, Commander. If I miss this delivery, the man paying me will crush us both.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Break his blockade and take the strait. Then we'll make him talk.",
    ),
];

const CH3_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Truce-Bound Raider",
        "I hauled iron north for Lord Cassian. His men aren't forging weapons—they're bolting it onto ancient shrines for some kind of dark magic.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Lord Cassian runs the Gilded Charter. If he's using northern shrines, his depot at Frostfall Keep will tell us why.",
    ),
    introduce(
        ScenarioSpeaker::BailiffOrm,
        None,
        "ENEMY INTRODUCED",
        "Bailiff Orm",
        "Imperial Tax-Bailiff of the Gilded Charter",
        "The Gilded Charter · Enemy",
        "Frostfall Keep belongs to Lord Cassian. Pay your iron tax and leave, or be crushed.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "He's stalling us. Break through Orm's walls before Winter locks us out.",
    ),
];

// ============================================================================
// Act II · Iron & Shrines (Chapters 4–6)
// ============================================================================

const CH4_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Before we could move on, a Charter Factor bribed Jarl Soren to seal off the outer fjords.",
    ),
    introduce(
        ScenarioSpeaker::Maren,
        None,
        "ALLY INTRODUCED",
        "Maren",
        "Coastal Mage of the Outer Shoals",
        "The Free Coves · Ally",
        "I'm Maren. Charter crews wrapped my cliff-shrines in iron chains last week, and every stone went dead cold.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Whatever Lord Cassian is building, it's draining power straight from the shrines. Help me push them out.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Soren and the Factor don't trust each other. Break both banners and take the quarry.",
    ),
];

const CH5_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "Imperial warships are sealing the strait. Cassian is trying to hide whatever he built on the inner islands.",
    ),
    introduce(
        ScenarioSpeaker::Valen,
        None,
        "ENEMY INTRODUCED",
        "Admiral Valen",
        "Commander of the First Imperial Squadron",
        "The Gilded Charter · Enemy",
        "I am Admiral Valen. You burned Frostfall Keep and defied Lord Cassian. This strait is closed.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Need another fleet, Commander? I hauled the iron that started this mess—now I'm here to help stop it.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Push from the north while I hit his south flank. Let's break Valen's line.",
    ),
];

const CH6_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Torsten,
        "Valen made his stand around an iron-chained shrine. Look at that green glow behind his lines.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "You wanted to see where your iron went, Commander? Meet Lord Cassian's new army.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "Those aren't living soldiers—they're skeletons bound to a necromancer! Cassian is using the shrines to raise the dead.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Now we know why he wanted the iron. Break Valen's blockade and destroy this experiment.",
    ),
];

// ============================================================================
// Act III · The Cursed Shrine (Chapters 7–9)
// ============================================================================

const CH7_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "That Winter outpost was just a test. Valen fell back to the Golden Toll—and he has an undead garrison fighting beside him.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I'll take my fast ships back to guard King's Cove while you break his fortress.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Bring everything you have, Commander. My knights and the dead will keep you right where Lord Cassian wants you.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "He's stalling us. Break through both lines as fast as you can.",
    ),
];

const CH8_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Valen,
        "The Golden Toll was bait. While you fought south, Lord Cassian anchored his Master Shrine in your empty harbor.",
    ),
    introduce(
        ScenarioSpeaker::Cassian,
        None,
        "ANTAGONIST INTRODUCED",
        "Lord Cassian",
        "Lord-Governor of the Gilded Charter",
        "The Gilded Charter · Supreme Enemy",
        "Living soldiers eat, question, and die. The dead obey iron and magic forever. Seal the strait—don't let them reach home.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "His living vanguard holds the north shore and his undead host holds the south. Smash through both lines to reach King's Cove!",
    ),
];

const CH9_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "Too late, Commander. My Master Shrine is bolted into your harbor. Soon the whole north will answer to me.",
    ),
    say(
        ScenarioSpeaker::Maren,
        "If we shatter the Master Shrine, we stop his ritual—but the blast will kill everyone still on shore.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Then don't break it yet! Hold them off for five rounds while I evacuate the townsfolk past the breakwater.",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "Maren and I will stay with you. Hold through Round 5 until Halvar is clear—then shatter the Shrine.",
    ),
];

const CH9_OUTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Maren,
        "You broke the chains! The Shrine is collapsing—Halvar, get the boats clear!",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "The pier is going under! Commander, Torsten, Maren—jump for the boats!",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "Fools! You ruptured the Master Shrine! Its curse will kill everyone still on that pier!",
    ),
    say(
        ScenarioSpeaker::Torsten,
        "The townsfolk made it out, Commander. That's all that matters. Brace yourself—here comes the blast.",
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
        "Wake up, Commander. The Shrine's blast killed us—and raised us as undead.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Because we shattered the Master Shrine ourselves, Cassian has no hold over our minds.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Maren washed deeper into the reef. Cassian's undead army is still chained down here—if we break his control, we can turn his own legion against him.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Start with Captain Skegg, one of Cassian's bound officers east of us. Take his yard.",
    ),
];

const CH11_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Ahead past the reef—blue ward light. That's Maren.",
    ),
    introduce(
        ScenarioSpeaker::MarenUndead,
        None,
        "REBORN IN THE CURSE",
        "Maren",
        "Bone-Seer of the Salt-Bound",
        "The Salt-Bound · Undead Ally",
        "I'm here, Commander. Breaking the Master Shrine freed my mind too, and these sunken runes are stronger than anything on the surface.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "I traced the iron chains controlling Cassian's undead army. They all lead to one keeper past this shoal.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Cassian's bound Corsair blocks the channel. Break his fleet and clear our path.",
    ),
];

const CH12_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::MarenUndead,
        "There's the Whirlpool Gate. Three massive iron chains bind the entire undead army to Lord Cassian.",
    ),
    introduce(
        ScenarioSpeaker::AnchorWarden,
        None,
        "ENEMY INTRODUCED",
        "The Anchor-Warden",
        "Iron-Chained Keeper of Cassian's Host",
        "Cassian's Bound Legion · Enemy",
        "Halt, unbound dead. Every bone in this trench belongs to Lord Cassian. Kneel, or be destroyed.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "We don't kneel to Cassian—living or dead.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "Shatter all three of his Sea-Chain bastions. Break those chains, and Cassian's entire undead army is ours.",
    ),
];

// ============================================================================
// Act V · The Rising Tide (Chapters 13–15)
// ============================================================================

const CH13_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "We're back on the surface! Through the Winter fog—that's Halvar's rebel jetty.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Rebel",
        "To arms! Undead ships coming out of the fog—Cassian sent his army to finish off the survivors!",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "Halvar, stop—it's us! He can't hear us over the storm, and he thinks we died at King's Cove.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Rebel",
        "You killed the Commander, Torsten, and Maren! You're not taking these people too—hold the line!",
    ),
];

const CH14_INTRO_LINES: &[DialogueLine] = &[
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I still can't believe you came back with Cassian's own army. While we hid in the fog, Cassian taxed the coves dry and starved everyone out.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "I'm rallying every surviving ship to meet you at King's Cove. First, attack Cassian's southern fortress and flush him out.",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "My own undead legion, turned against me? Clever—but I know this curse better than you. Let's see your mist survive High Summer sun.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "High Summer slows our march, taxes our Barrows, and pauses Drowned Ground healing—keep tight formations around our Necromancers and break his citadel.",
    ),
];

const CH15_INTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::TorstenUndead,
        "Back at King's Cove. Lord Cassian and Admiral Valen brought the entire Golden Armada here for one last stand.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Every living ship in the north is sailing beside your undead fleet today, Commander. I'll hit from the north—you strike from the south.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Lord Cassian, the rebels and your own dead have us surrounded. Your dark magic ruined the Charter.",
    ),
    say(
        ScenarioSpeaker::Cassian,
        "Silence, Valen! If I can't rule King's Cove, I'll burn it to the water. Attack!",
    ),
];

const CH15_OUTRO_LINES: &[DialogueLine] = &[
    say(
        ScenarioSpeaker::Cassian,
        "My Golden Armada… beaten by my own dead and northern raiders… impossible.",
    ),
    say(
        ScenarioSpeaker::Valen,
        "Lower the flags. The Gilded Charter is finished in the north.",
    ),
    say_as(
        ScenarioSpeaker::Halvar,
        "Free Coves Captain",
        "Living ships and undead hulls anchoring side by side. Our people can finally come home, and no one will starve this bay again.",
    ),
    say(
        ScenarioSpeaker::MarenUndead,
        "The iron chains are gone, and the cliff-beacons burn bright again. King's Cove is free.",
    ),
    say(
        ScenarioSpeaker::TorstenUndead,
        "It's over, Commander. The Charter is gone, and King's Cove belongs to its people again.",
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
