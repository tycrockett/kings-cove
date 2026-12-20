//! Identifiers and resource bundles.

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! id {
    ($(#[$doc:meta])* $name:ident($inner:ty)) => {
        $(#[$doc])*
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub $inner);

        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id!(
    /// A hex tile: holds at most one unit or robber.
    TileId(u16)
);
id!(
    /// A tile corner, shared by up to three tiles: holds at most one building.
    VertexId(u16)
);
id!(
    /// A tile side, shared by up to two tiles: holds at most one road.
    EdgeId(u16)
);
id!(
    /// A seat at the table, in turn order.
    PlayerId(u8)
);
id!(
    /// A unit standing on the board.
    UnitId(u32)
);
id!(
    /// A neutral robber / bandit.
    RobberId(u32)
);
id!(
    /// A persistent recurring player trade agreement.
    RecurringTradeId(u32)
);

/// Distinct visual identity color assigned to a player within a match.
/// Never shared by two players in the same match, and independent of [`TeamId`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerColor {
    #[default]
    Red,
    Blue,
    White,
    Purple,
}

impl PlayerColor {
    pub const ALL: [PlayerColor; 4] = [PlayerColor::Red, PlayerColor::Blue, PlayerColor::White, PlayerColor::Purple];

    pub const fn from_index(index: usize) -> PlayerColor {
        Self::ALL[index % Self::ALL.len()]
    }

    pub const fn index(self) -> usize {
        match self {
            PlayerColor::Red => 0,
            PlayerColor::Blue => 1,
            PlayerColor::White => 2,
            PlayerColor::Purple => 3,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            PlayerColor::Red => "Red",
            PlayerColor::Blue => "Blue",
            PlayerColor::White => "White",
            PlayerColor::Purple => "Purple",
        }
    }
}

/// Playable faction determining a player's settlements, special buildings,
/// unit roster, spells, combat momentum, and seasonal strengths.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Faction {
    /// Living coastal kingdoms: Spring growth, Summer speed, Kill-Healing, durable elites.
    #[default]
    Human,
    /// The Salt-Bound: Winter surge & immunity, Soul Toll (+Mana on kill), skeletal swarms & necromancy.
    Undead,
}

impl Faction {
    pub const ALL: [Faction; 2] = [Faction::Human, Faction::Undead];

    pub const fn name(self) -> &'static str {
        match self {
            Faction::Human => "Human",
            Faction::Undead => "Undead",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Faction::Human => "Free Coves",
            Faction::Undead => "The Salt-Bound",
        }
    }

    pub const fn tagline(self) -> &'static str {
        match self {
            Faction::Human => "Kill-Healing · Spring Surge · Durable Elites",
            Faction::Undead => "Soul Toll (+Mana) · Winter Surge · Swarms & Necromancy",
        }
    }
}

/// Numerical team identifier (`1..=4`), independent of [`PlayerId`] and [`PlayerColor`].
/// Players sharing a [`TeamId`] are allies and win together.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TeamId(pub u8);

impl Default for TeamId {
    fn default() -> Self {
        TeamId(1)
    }
}

impl TeamId {
    pub const ALL: [TeamId; 4] = [TeamId(1), TeamId(2), TeamId(3), TeamId(4)];

    pub const fn from_index(index: usize) -> TeamId {
        Self::ALL[index % Self::ALL.len()]
    }

    pub const fn from_number(number: u8) -> Option<TeamId> {
        match number {
            1..=4 => Some(TeamId(number)),
            _ => None,
        }
    }

    pub const fn number(self) -> u8 {
        self.0
    }

    pub const fn index(self) -> usize {
        self.0.saturating_sub(1) as usize
    }

    pub const fn is_valid(self) -> bool {
        self.0 >= 1 && self.0 <= 4
    }

    pub const fn label(self) -> &'static str {
        match self.0 {
            1 => "Team 1",
            2 => "Team 2",
            3 => "Team 3",
            4 => "Team 4",
            _ => "Team",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self.0 {
            1 => "1",
            2 => "2",
            3 => "3",
            4 => "4",
            _ => "?",
        }
    }
}

impl fmt::Display for TeamId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl Serialize for TeamId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.0)
    }
}

impl<'de> Deserialize<'de> for TeamId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TeamIdVisitor;

        impl<'de> serde::de::Visitor<'de> for TeamIdVisitor {
            type Value = TeamId;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a team number (1..=4) or legacy team color name")
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .ok()
                    .and_then(TeamId::from_number)
                    .ok_or_else(|| E::custom(format!("team number {v} out of range 1..=4")))
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                u8::try_from(v)
                    .ok()
                    .and_then(TeamId::from_number)
                    .ok_or_else(|| E::custom(format!("team number {v} out of range 1..=4")))
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                let s = v.trim().to_ascii_lowercase();
                match s.as_str() {
                    "1" | "team_1" | "team 1" | "red" => Ok(TeamId(1)),
                    "2" | "team_2" | "team 2" | "blue" => Ok(TeamId(2)),
                    "3" | "team_3" | "team 3" | "white" => Ok(TeamId(3)),
                    "4" | "team_4" | "team 4" | "purple" => Ok(TeamId(4)),
                    _ => Err(E::custom(format!("invalid team id {v:?}"))),
                }
            }
        }

        deserializer.deserialize_any(TeamIdVisitor)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Resource {
    Wood,
    Stone,
    Food,
    Iron,
    Mana,
}

impl Resource {
    pub const ALL: [Resource; 5] =
        [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron, Resource::Mana];

    /// Resources that can be exchanged with the bank or traded between players.
    pub const TRADEABLE: [Resource; 4] = [Resource::Wood, Resource::Stone, Resource::Food, Resource::Iron];

    pub const fn is_tradeable(self) -> bool {
        !matches!(self, Resource::Mana)
    }

    pub fn name(self) -> &'static str {
        match self {
            Resource::Wood => "Wood",
            Resource::Stone => "Stone",
            Resource::Food => "Food",
            Resource::Iron => "Iron",
            Resource::Mana => "Mana",
        }
    }
}

/// A bundle of resources: an inventory, a cost, or one side of a trade.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Resources {
    pub wood: u32,
    pub stone: u32,
    pub food: u32,
    pub iron: u32,
    #[serde(default)]
    pub mana: u32,
}

impl Resources {
    pub const ZERO: Resources = Resources { wood: 0, stone: 0, food: 0, iron: 0, mana: 0 };

    pub fn one(resource: Resource) -> Self {
        let mut r = Self::ZERO;
        *r.get_mut(resource) = 1;
        r
    }

    pub fn get(&self, resource: Resource) -> u32 {
        match resource {
            Resource::Wood => self.wood,
            Resource::Stone => self.stone,
            Resource::Food => self.food,
            Resource::Iron => self.iron,
            Resource::Mana => self.mana,
        }
    }

    pub fn get_mut(&mut self, resource: Resource) -> &mut u32 {
        match resource {
            Resource::Wood => &mut self.wood,
            Resource::Stone => &mut self.stone,
            Resource::Food => &mut self.food,
            Resource::Iron => &mut self.iron,
            Resource::Mana => &mut self.mana,
        }
    }

    pub fn total(&self) -> u32 {
        self.wood
            .saturating_add(self.stone)
            .saturating_add(self.food)
            .saturating_add(self.iron)
            .saturating_add(self.mana)
    }

    pub fn is_empty(&self) -> bool {
        self.wood == 0 && self.stone == 0 && self.food == 0 && self.iron == 0 && self.mana == 0
    }

    pub fn is_tradeable_bundle(&self) -> bool {
        self.mana == 0
    }

    /// Holds at least `other` of every resource.
    pub fn covers(&self, other: &Resources) -> bool {
        Resource::ALL.iter().all(|&r| self.get(r) >= other.get(r))
    }

    pub fn add(&mut self, other: &Resources) {
        for r in Resource::ALL {
            *self.get_mut(r) += other.get(r);
        }
    }

    /// Takes `other` away; the caller checked [`Self::covers`].
    pub fn remove(&mut self, other: &Resources) {
        debug_assert!(self.covers(other));
        for r in Resource::ALL {
            *self.get_mut(r) -= other.get(r);
        }
    }

    /// What `self` lacks of `cost`.
    pub fn shortfall(&self, cost: &Resources) -> Resources {
        let mut r = Resources::ZERO;
        for k in Resource::ALL {
            *r.get_mut(k) = cost.get(k).saturating_sub(self.get(k));
        }
        r
    }

    /// What `self` holds beyond `cost`.
    pub fn beyond(&self, cost: &Resources) -> Resources {
        cost.shortfall(self)
    }
}

impl fmt::Display for Resources {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = Resource::ALL
            .iter()
            .filter(|&&r| self.get(r) > 0)
            .map(|&r| format!("{} {}", self.get(r), r.name()))
            .collect();
        if parts.is_empty() { f.write_str("nothing") } else { f.write_str(&parts.join(", ")) }
    }
}
