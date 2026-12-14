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

/// Team colour: players sharing a [`Team`] are allies and win together.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Team {
    #[default]
    Red,
    Blue,
    White,
    Purple,
}

impl Team {
    pub const ALL: [Team; 4] = [Team::Red, Team::Blue, Team::White, Team::Purple];

    pub const fn from_index(index: usize) -> Team {
        Self::ALL[index % Self::ALL.len()]
    }

    pub const fn index(self) -> usize {
        match self {
            Team::Red => 0,
            Team::Blue => 1,
            Team::White => 2,
            Team::Purple => 3,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Team::Red => "Red",
            Team::Blue => "Blue",
            Team::White => "White",
            Team::Purple => "Purple",
        }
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
        self.wood + self.stone + self.food + self.iron + self.mana
    }

    pub fn is_empty(&self) -> bool {
        self.total() == 0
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
