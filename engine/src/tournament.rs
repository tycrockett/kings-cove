//! Tournament bracket rules: pod sizing, round planning, and map auto-scaling.

use serde::{Deserialize, Serialize};

use crate::{
    balance::{Amount, MapShape, MapSize, Settings},
    rng::Rng,
};

pub const MIN_PLAYERS: usize = 4;
pub const MAX_PLAYERS: usize = 16;
pub const DEFAULT_QUALIFIER_VP: u32 = 10;
pub const DEFAULT_FINAL_VP: u32 = 20;

/// Host-configurable settings for a tournament; map sizes scale automatically
/// by player count and round.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TournamentConfig {
    #[serde(default = "default_qualifier_vp")]
    pub qualifier_victory_points: u32,
    #[serde(default = "default_final_vp")]
    pub final_victory_points: u32,
    #[serde(default)]
    pub map_shape: MapShape,
    #[serde(default)]
    pub shrines: Amount,
    #[serde(default)]
    pub mines: Amount,
    #[serde(default)]
    pub mills: Amount,
    /// When true, island shape and structures are drawn randomly per map,
    /// while VP goals and auto-scaled map sizes still apply.
    #[serde(default)]
    pub random: bool,
}

const fn default_qualifier_vp() -> u32 {
    DEFAULT_QUALIFIER_VP
}

const fn default_final_vp() -> u32 {
    DEFAULT_FINAL_VP
}

impl Default for TournamentConfig {
    fn default() -> Self {
        TournamentConfig {
            qualifier_victory_points: DEFAULT_QUALIFIER_VP,
            final_victory_points: DEFAULT_FINAL_VP,
            map_shape: MapShape::default(),
            shrines: Amount::Off,
            mines: Amount::Off,
            mills: Amount::Off,
            random: false,
        }
    }
}

impl TournamentConfig {
    /// Concrete match [`Settings`] for one pod of `players` players in a
    /// qualifier or final round.
    pub fn settings_for(&self, players: usize, is_final: bool, rng: &mut Rng) -> Settings {
        let victory_points = if is_final { self.final_victory_points } else { self.qualifier_victory_points };
        let map_size = auto_map_size(players, is_final, victory_points);
        if self.random {
            Settings {
                victory_points,
                map_size,
                map_shape: rng.pick(&MapShape::ALL).expect("shapes"),
                shrines: rng.pick(&Amount::ALL).expect("amounts"),
                mines: rng.pick(&Amount::ALL).expect("amounts"),
                mills: rng.pick(&Amount::ALL).expect("amounts"),
            }
        } else {
            Settings {
                victory_points,
                map_size,
                map_shape: self.map_shape,
                shrines: self.shrines,
                mines: self.mines,
                mills: self.mills,
            }
        }
    }
}

/// Auto-sizes an island for `players` (2 or 3) in a qualifier or final round,
/// scaling up when the host picks a higher victory-point goal so the board
/// comfortably supports it.
pub const fn auto_map_size(players: usize, is_final: bool, victory_points: u32) -> MapSize {
    match (is_final, players) {
        (false, 0..=2) => match victory_points {
            0..=10 => MapSize::ExtraSmall,
            11..=20 => MapSize::Small,
            _ => MapSize::Medium,
        },
        (false, _) => match victory_points {
            0..=15 => MapSize::Small,
            16..=30 => MapSize::Medium,
            _ => MapSize::Large,
        },
        (true, 0..=2) => match victory_points {
            0..=15 => MapSize::Small,
            16..=30 => MapSize::Medium,
            _ => MapSize::Large,
        },
        (true, _) => match victory_points {
            0..=20 => MapSize::Medium,
            21..=40 => MapSize::Large,
            _ => MapSize::ExtraLarge,
        },
    }
}

/// Splits `entrants` remaining players into pod sizes for one round.
///
/// While more than 3 players remain, creates `entrants / 2` pods of 2 players,
/// bumping the first pod to 3 players when `entrants` is odd so everyone plays.
/// Once 2 or 3 players remain, returns a single final pod of `[entrants]`.
pub fn pod_sizes(entrants: usize) -> Vec<usize> {
    if entrants <= 3 {
        return vec![entrants];
    }
    let pods = entrants / 2;
    let mut sizes = vec![2; pods];
    if entrants % 2 == 1 {
        sizes[0] = 3;
    }
    sizes
}

/// Plans all rounds from Round 1 through the Final for `entrants` players.
/// Each round has one winner per pod, feeding into the next round until
/// 2 or 3 players remain for the single final pod.
pub fn plan_rounds(entrants: usize) -> Vec<Vec<usize>> {
    assert!((MIN_PLAYERS..=MAX_PLAYERS).contains(&entrants), "4–16 tournament players");
    let mut rounds = Vec::new();
    let mut remaining = entrants;
    loop {
        let sizes = pod_sizes(remaining);
        let next = sizes.len();
        rounds.push(sizes);
        if next == 1 {
            break;
        }
        remaining = next;
    }
    rounds
}

/// Human-readable name of round `index` (0-based) in a tournament of
/// `total_rounds` rounds.
pub fn round_name(index: usize, total_rounds: usize) -> String {
    if index + 1 >= total_rounds {
        "Final".to_owned()
    } else if index + 2 == total_rounds && total_rounds >= 3 {
        "Semifinals".to_owned()
    } else if index + 3 == total_rounds && total_rounds >= 4 {
        "Quarterfinals".to_owned()
    } else {
        format!("Round {}", index + 1)
    }
}

/// Short summary of how `entrants` players will split across rounds, e.g.
/// `"Round 1: 3 maps (2p) → Final: 1 map (3p)"`.
pub fn bracket_preview(entrants: usize) -> String {
    if entrants < MIN_PLAYERS {
        return format!("Need at least {MIN_PLAYERS} players to start");
    }
    let clamped = entrants.min(MAX_PLAYERS);
    let rounds = plan_rounds(clamped);
    let total = rounds.len();
    rounds
        .iter()
        .enumerate()
        .map(|(i, sizes)| {
            let name = round_name(i, total);
            let twos = sizes.iter().filter(|&&s| s == 2).count();
            let threes = sizes.iter().filter(|&&s| s == 3).count();
            let desc = match (threes, twos) {
                (0, 1) => "1 map (2p)".to_owned(),
                (1, 0) => "1 map (3p)".to_owned(),
                (0, n) => format!("{n} maps (2p)"),
                (1, 1) => "1×3p + 1×2p".to_owned(),
                (1, n) => format!("1×3p + {n}×2p"),
                (m, 0) => format!("{m} maps (3p)"),
                (m, n) => format!("{m}×3p + {n}×2p"),
            };
            format!("{name}: {desc}")
        })
        .collect::<Vec<_>>()
        .join(" → ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_scaling_rules() {
        assert_eq!(plan_rounds(4), vec![vec![2, 2], vec![2]]);
        assert_eq!(plan_rounds(5), vec![vec![3, 2], vec![2]]);
        assert_eq!(plan_rounds(6), vec![vec![2, 2, 2], vec![3]]);
        assert_eq!(plan_rounds(7), vec![vec![3, 2, 2], vec![3]]);
        assert_eq!(plan_rounds(8), vec![vec![2, 2, 2, 2], vec![2, 2], vec![2]]);
        assert_eq!(plan_rounds(9), vec![vec![3, 2, 2, 2], vec![2, 2], vec![2]]);
        assert_eq!(plan_rounds(10), vec![vec![2, 2, 2, 2, 2], vec![3, 2], vec![2]]);
        assert_eq!(plan_rounds(12), vec![vec![2, 2, 2, 2, 2, 2], vec![2, 2, 2], vec![3]]);
        assert_eq!(
            plan_rounds(16),
            vec![vec![2; 8], vec![2; 4], vec![2, 2], vec![2]]
        );

        for n in MIN_PLAYERS..=MAX_PLAYERS {
            let rounds = plan_rounds(n);
            // Round 1 seats everyone exactly once.
            assert_eq!(rounds[0].iter().sum::<usize>(), n);
            // Final is 1 map with 2 or 3 players (< 4).
            let final_round = rounds.last().unwrap();
            assert_eq!(final_round.len(), 1);
            assert!((2..=3).contains(&final_round[0]));
            // Each round's winners equal the next round's total seats.
            for w in rounds.windows(2) {
                assert_eq!(w[0].len(), w[1].iter().sum::<usize>());
            }
        }
    }

    #[test]
    fn map_sizes_scale_by_stage_and_players() {
        assert_eq!(auto_map_size(2, false, 10), MapSize::ExtraSmall);
        assert_eq!(auto_map_size(2, false, 15), MapSize::Small);
        assert_eq!(auto_map_size(3, false, 10), MapSize::Small);
        assert_eq!(auto_map_size(2, true, 15), MapSize::Small);
        assert_eq!(auto_map_size(2, true, 20), MapSize::Medium);
        assert_eq!(auto_map_size(3, true, 20), MapSize::Medium);
        assert_eq!(auto_map_size(3, true, 30), MapSize::Large);
    }
}
