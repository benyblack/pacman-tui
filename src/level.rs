//! Per-level difficulty: the table that makes level 5 harder than level 1.
//!
//! Every number here is either sourced from `RESEARCH/PACMAN_GHOST_AI.md` or is
//! an explicit **clamp** standing in for a row the research could not verify. No
//! value in this file is a guess: where the Dossier is unread, the last sourced
//! value is carried forward and a test pins that choice down deliberately.

/// One row of the difficulty table.
///
/// Speeds are ratios of [`crate::game::BASE_TILES_PER_SECOND`], exactly as the
/// Dossier expresses them — the ratios are what create the feel.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub number: u32,
    pub player_speed: f64,
    pub ghost_speed: f64,
    pub ghost_frightened_speed: f64,
    pub ghost_tunnel_speed: f64,
    /// How long an energizer frightens the gang. **Zero means energizers still
    /// clear and score, but the ghosts never turn blue** — which really is what
    /// the arcade does at the top levels.
    pub frightened_seconds: f64,
    /// Pellets left when Blinky enters Cruise Elroy, and then its second gear.
    pub elroy1_dots: u32,
    pub elroy2_dots: u32,
}

/// Pellets left when Blinky speeds up, sourced for level 1 only.
///
/// The research marks "later levels raise the thresholds" as deduced rather than
/// verified, so every level gets level 1's numbers until Table A.1 is read. The
/// clamp makes the late game *easier* than the arcade, which is the safe
/// direction to be wrong in.
const ELROY1_DOTS: u32 = 20;
const ELROY2_DOTS: u32 = 10;

/// Frightened seconds for the levels the research actually verified, as
/// `(level, seconds)` in ascending order.
///
/// Levels 1–5 are Table A.1 rows the research read; the zeroes at 17, 19 and 20
/// are also verified. Levels 6–16 and 18 are **not** — see [`frightened_seconds`].
const SOURCED_FRIGHTENED: [(u32, f64); 8] = [
    (1, 6.0),
    (2, 5.0),
    (3, 4.0),
    (4, 3.0),
    (5, 2.0),
    (17, 0.0),
    (19, 0.0),
    (20, 0.0),
];

/// Frightened duration for `level`, carrying the last sourced value forward.
///
/// The research verified levels 1–5 and the zeroes at 17/19/20+, and explicitly
/// did **not** verify 6–16 or 18. Rather than invent those rows, each unsourced
/// level takes the nearest sourced level below it: 6–16 hold level 5's 2s, and 18
/// holds level 17's 0s. Levels 6–16 are known to be wrong in *direction* — the
/// research notes level 6 jumps back up — so this clamp makes the middle game
/// harder than the arcade, not easier. It is a deliberate placeholder, and
/// dropping the real rows in later is a data change with no logic behind it.
fn frightened_seconds(level: u32) -> f64 {
    SOURCED_FRIGHTENED
        .iter()
        .take_while(|&&(sourced, _)| sourced <= level)
        .last()
        .map_or(0.0, |&(_, seconds)| seconds)
}

impl Level {
    /// The table row for `number`. Levels are 1-based; `0` reads as level 1.
    pub fn new(number: u32) -> Self {
        let number = number.max(1);

        // `RESEARCH/PACMAN_GHOST_AI.md:124-130`, verified for every band.
        let (player_speed, ghost_speed, ghost_tunnel_speed) = match number {
            1 => (0.80, 0.75, 0.40),
            2..=4 => (0.90, 0.85, 0.45),
            5..=20 => (1.00, 0.95, 0.50),
            // The player slows back down at 21; the ghosts do not.
            _ => (0.90, 0.95, 0.50),
        };

        // The Dossier leaves this blank from 21 on, and it is unreachable there:
        // `frightened_seconds` is 0 by then, so no ghost ever turns blue. Level
        // 20's value stands in rather than leaving a hole in the row.
        let ghost_frightened_speed = match number {
            1 => 0.50,
            2..=4 => 0.55,
            _ => 0.60,
        };

        Self {
            number,
            player_speed,
            ghost_speed,
            ghost_frightened_speed,
            ghost_tunnel_speed,
            frightened_seconds: frightened_seconds(number),
            elroy1_dots: ELROY1_DOTS,
            elroy2_dots: ELROY2_DOTS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_one_matches_the_sourced_row() {
        let level = Level::new(1);
        assert_eq!(level.number, 1);
        assert_eq!(level.player_speed, 0.80);
        assert_eq!(level.ghost_speed, 0.75);
        assert_eq!(level.ghost_frightened_speed, 0.50);
        assert_eq!(level.ghost_tunnel_speed, 0.40);
        assert_eq!(level.frightened_seconds, 6.0);
    }

    #[test]
    fn levels_two_to_four_share_one_row() {
        for number in 2..=4 {
            let level = Level::new(number);
            assert_eq!(level.player_speed, 0.90, "level {number}");
            assert_eq!(level.ghost_speed, 0.85, "level {number}");
            assert_eq!(level.ghost_frightened_speed, 0.55, "level {number}");
            assert_eq!(level.ghost_tunnel_speed, 0.45, "level {number}");
        }
    }

    #[test]
    fn levels_five_to_twenty_share_one_row() {
        for number in 5..=20 {
            let level = Level::new(number);
            assert_eq!(level.player_speed, 1.00, "level {number}");
            assert_eq!(level.ghost_speed, 0.95, "level {number}");
            assert_eq!(level.ghost_tunnel_speed, 0.50, "level {number}");
        }
    }

    #[test]
    fn level_twenty_one_slows_the_player_but_not_the_ghosts() {
        let level = Level::new(21);
        assert_eq!(level.player_speed, 0.90);
        assert_eq!(level.ghost_speed, 0.95);
        assert_eq!(level.ghost_tunnel_speed, 0.50);
    }

    #[test]
    fn the_gang_gets_faster_relative_to_the_player_as_levels_climb() {
        // The ratio is what the game actually runs on, so assert on it directly
        // rather than on the two speeds separately.
        let ratio = |n| {
            let level = Level::new(n);
            level.ghost_speed / level.player_speed
        };
        assert!(ratio(1) < ratio(2), "level 1 to 2");
        assert!(ratio(2) < ratio(5), "level 2 to 5");
        assert!(ratio(5) < ratio(21), "level 5 to 21");
    }

    #[test]
    fn frightened_time_shortens_over_the_first_five_levels() {
        let seconds: Vec<f64> = (1..=5).map(|n| Level::new(n).frightened_seconds).collect();
        assert_eq!(seconds, vec![6.0, 5.0, 4.0, 3.0, 2.0]);
    }

    #[test]
    fn unsourced_middle_levels_clamp_to_level_fives_two_seconds() {
        // Deliberate: the research did not verify 6-16, so they hold the last
        // value it did verify rather than an invented one.
        for number in 6..=16 {
            assert_eq!(
                Level::new(number).frightened_seconds,
                2.0,
                "level {number} should clamp to level 5"
            );
        }
    }

    #[test]
    fn frightened_time_is_zero_where_the_research_verified_zero() {
        for number in [17, 19, 20] {
            assert_eq!(
                Level::new(number).frightened_seconds,
                0.0,
                "level {number} is a sourced zero"
            );
        }
    }

    #[test]
    fn unsourced_level_eighteen_carries_the_zero_forward() {
        assert_eq!(Level::new(18).frightened_seconds, 0.0);
    }

    #[test]
    fn energizers_never_frighten_past_level_twenty() {
        for number in [21, 40, 999] {
            assert_eq!(Level::new(number).frightened_seconds, 0.0, "level {number}");
        }
    }

    #[test]
    fn elroy_thresholds_are_clamped_to_level_ones_sourced_pair() {
        for number in [1, 2, 5, 17, 21, 100] {
            let level = Level::new(number);
            assert_eq!(level.elroy1_dots, 20, "level {number}");
            assert_eq!(level.elroy2_dots, 10, "level {number}");
        }
    }

    #[test]
    fn level_zero_reads_as_level_one() {
        assert_eq!(Level::new(0), Level::new(1));
    }
}
