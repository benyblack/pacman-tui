//! Ghosts: one shared movement rule, four different target tiles.
//!
//! There is no pathfinding here, and that is not a simplification — the arcade
//! original works this way. Every ghost runs the identical greedy step below;
//! the personalities come entirely from [`Ghost::target`]. See
//! `RESEARCH/PACMAN_GHOST_AI.md` for the sourcing.

use crate::maze::{Direction, Maze, Position};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GhostName {
    Blinky,
    Pinky,
    Inky,
    Clyde,
}

impl GhostName {
    /// Declaration order is also the order of `Maze::scatter_corners` and of
    /// the ghost start tiles `1`..`4` in the tilemap.
    pub const ALL: [Self; 4] = [Self::Blinky, Self::Pinky, Self::Inky, Self::Clyde];

    /// Dots the player must eat before this ghost leaves the house, on level 1.
    /// Blinky starts outside, so his counter is trivially satisfied.
    pub const fn release_dots(self) -> u32 {
        match self {
            Self::Blinky | Self::Pinky => 0,
            Self::Inky => 30,
            Self::Clyde => 60,
        }
    }

    /// Thresholds used instead of the per-level counters after a life is lost.
    pub const fn global_release_dots(self) -> u32 {
        match self {
            Self::Blinky => 0,
            Self::Pinky => 7,
            Self::Inky => 17,
            Self::Clyde => 32,
        }
    }

    pub const fn index(self) -> usize {
        match self {
            Self::Blinky => 0,
            Self::Pinky => 1,
            Self::Inky => 2,
            Self::Clyde => 3,
        }
    }
}

/// Which tile the gang is currently heading for. Frightened mode arrives with
/// power pellets in milestone 4.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Scatter,
    Chase,
}

#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    pub name: GhostName,
    pub pos: Position,
    pub facing: Direction,
    /// Where this ghost is returned to on a reset.
    pub home: Position,
    /// Waiting in the house. Held ghosts do not move and cannot be collided with.
    pub in_house: bool,
    /// Fractional steps carried between ticks, because ghosts move at a
    /// different speed ratio than the player.
    progress: f64,
}

impl Ghost {
    pub fn new(name: GhostName, home: Position) -> Self {
        Self {
            name,
            pos: home,
            facing: Direction::Left,
            home,
            // Blinky begins on the board; the rest wait to be released.
            in_house: name != GhostName::Blinky,
            progress: 0.0,
        }
    }

    /// Put the ghost back in its starting state, keeping the board as it is.
    pub fn reset(&mut self) {
        self.pos = self.home;
        self.facing = Direction::Left;
        self.in_house = self.name != GhostName::Blinky;
        self.progress = 0.0;
    }

    /// The tile this ghost is steering toward this tick.
    ///
    /// `blinky` is Blinky's live position — only Inky reads it, and that single
    /// dependency is what makes the four of them look like they are cooperating.
    /// `elroy` makes Blinky ignore scatter, which is the Cruise Elroy rule.
    pub fn target(
        &self,
        mode: Mode,
        maze: &Maze,
        player: Position,
        player_facing: Direction,
        blinky: Position,
        elroy: bool,
    ) -> Position {
        let corner = maze.scatter_corners()[self.name.index()];
        let hunting = mode == Mode::Chase || (elroy && self.name == GhostName::Blinky);
        if !hunting {
            return corner;
        }

        match self.name {
            GhostName::Blinky => player,
            GhostName::Pinky => ahead(player, player_facing, 4),
            GhostName::Inky => {
                // Two tiles ahead of the player, then double the vector from
                // Blinky to that tile.
                let pivot = ahead(player, player_facing, 2);
                Position::new(pivot.x * 2 - blinky.x, pivot.y * 2 - blinky.y)
            }
            GhostName::Clyde => {
                // Shy: hunts from a distance, peels off once he gets close.
                if distance_squared(self.pos, player) > 8 * 8 {
                    player
                } else {
                    corner
                }
            }
        }
    }

    /// Accumulate `ratio` steps of movement and take whole steps toward
    /// `target`. Returns every tile the ghost occupied, so a caller can catch a
    /// collision that happened mid-move rather than only at the destination.
    pub fn advance(&mut self, maze: &Maze, target: Position, ratio: f64) -> Vec<Position> {
        let mut visited = Vec::new();
        if self.in_house {
            return visited;
        }
        self.progress += ratio;
        while self.progress >= 1.0 {
            self.progress -= 1.0;
            self.step(maze, target);
            visited.push(self.pos);
        }
        visited
    }

    /// One tile toward `target`: look at each non-reverse direction, take
    /// whichever candidate tile lands closest as the crow flies, breaking ties
    /// up > left > down > right.
    fn step(&mut self, maze: &Maze, target: Position) {
        let banned_upward = maze.no_upward_turn().contains(&self.pos);
        let reverse = self.facing.opposite();

        let mut best: Option<(i64, Direction, Position)> = None;
        // `Direction::ALL` is in the tie-break order, and the comparison below
        // is strictly-less, so the first direction wins a tie.
        for dir in Direction::ALL {
            if dir == reverse || (dir == Direction::Up && banned_upward) {
                continue;
            }
            let next = maze.step(self.pos, dir);
            if !maze.tile(next).walkable_by_ghost() {
                continue;
            }
            let d = distance_squared(next, target);
            if best.is_none_or(|(best_d, _, _)| d < best_d) {
                best = Some((d, dir, next));
            }
        }

        // No legal move means a dead end. The original leaves ghosts stuck
        // there rather than letting them reverse, so we do too.
        if let Some((_, dir, next)) = best {
            self.facing = dir;
            self.pos = next;
        }
    }
}

/// `n` tiles ahead of `pos`, reproducing the original's overflow bug.
///
/// Facing up, the arcade's address arithmetic subtracted `n` from the *column*
/// as well as the row. It is a bug, it is load-bearing, and fixing it makes the
/// game worse: it is why turning up into Pinky's face breaks her ambush.
fn ahead(pos: Position, facing: Direction, n: i32) -> Position {
    let (dx, dy) = facing.delta();
    let mut p = Position::new(pos.x + dx * n, pos.y + dy * n);
    if facing == Direction::Up {
        p.x -= n;
    }
    p
}

/// Straight-line distance, squared. Squared is enough for comparisons and keeps
/// the whole decision in integers, as the original did.
fn distance_squared(a: Position, b: Position) -> i64 {
    let dx = (a.x - b.x) as i64;
    let dy = (a.y - b.y) as i64;
    dx * dx + dy * dy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maze() -> Maze {
        Maze::standard()
    }

    fn ghost_at(name: GhostName, pos: Position) -> Ghost {
        let mut g = Ghost::new(name, pos);
        g.in_house = false;
        g
    }

    #[test]
    fn blinky_targets_the_player_directly() {
        let m = maze();
        let g = ghost_at(GhostName::Blinky, Position::new(1, 1));
        let player = Position::new(10, 20);
        let t = g.target(Mode::Chase, &m, player, Direction::Left, g.pos, false);
        assert_eq!(t, player);
    }

    #[test]
    fn pinky_aims_four_tiles_ahead() {
        let m = maze();
        let g = ghost_at(GhostName::Pinky, Position::new(1, 1));
        let player = Position::new(10, 20);
        let cases = [
            (Direction::Left, Position::new(6, 20)),
            (Direction::Right, Position::new(14, 20)),
            (Direction::Down, Position::new(10, 24)),
        ];
        for (facing, expected) in cases {
            let t = g.target(Mode::Chase, &m, player, facing, g.pos, false);
            assert_eq!(t, expected, "facing {facing:?}");
        }
    }

    #[test]
    fn pinky_facing_up_reproduces_the_overflow_bug() {
        let m = maze();
        let g = ghost_at(GhostName::Pinky, Position::new(1, 1));
        let player = Position::new(10, 20);
        let t = g.target(Mode::Chase, &m, player, Direction::Up, g.pos, false);
        // Four up AND four left, not just four up.
        assert_eq!(t, Position::new(6, 16));
    }

    #[test]
    fn inky_doubles_the_vector_from_blinky() {
        let m = maze();
        let g = ghost_at(GhostName::Inky, Position::new(1, 1));
        let player = Position::new(10, 20);
        let blinky = Position::new(8, 20);
        // Pivot is two tiles left of the player at (8,20); doubling the vector
        // from Blinky (8,20) to the pivot gives the pivot itself.
        let t = g.target(Mode::Chase, &m, player, Direction::Left, blinky, false);
        assert_eq!(t, Position::new(8, 20));

        // Move Blinky away and the target swings out to twice the distance.
        let blinky = Position::new(4, 20);
        let t = g.target(Mode::Chase, &m, player, Direction::Left, blinky, false);
        assert_eq!(t, Position::new(12, 20));
    }

    #[test]
    fn inkys_lookahead_has_the_same_up_bug() {
        let m = maze();
        let g = ghost_at(GhostName::Inky, Position::new(1, 1));
        let player = Position::new(10, 20);
        let blinky = Position::new(10, 20);
        // Pivot = 2 up and 2 left = (8,18); doubled from Blinky at the player.
        let t = g.target(Mode::Chase, &m, player, Direction::Up, blinky, false);
        assert_eq!(t, Position::new(6, 16));
    }

    #[test]
    fn clyde_hunts_from_afar_and_chickens_out_up_close() {
        let m = maze();
        let player = Position::new(13, 23);
        let corner = m.scatter_corners()[GhostName::Clyde.index()];

        // Nine tiles away on one axis: still hunting.
        let far = ghost_at(GhostName::Clyde, Position::new(13, 14));
        assert_eq!(
            far.target(Mode::Chase, &m, player, Direction::Left, far.pos, false),
            player
        );

        // Eight tiles away is not "> 8", so he peels off to his corner.
        let near = ghost_at(GhostName::Clyde, Position::new(13, 15));
        assert_eq!(
            near.target(Mode::Chase, &m, player, Direction::Left, near.pos, false),
            corner
        );
    }

    #[test]
    fn scattering_ghosts_head_for_their_own_corners() {
        let m = maze();
        let player = Position::new(13, 23);
        for name in GhostName::ALL {
            let g = ghost_at(name, Position::new(13, 14));
            let t = g.target(Mode::Scatter, &m, player, Direction::Left, g.pos, false);
            assert_eq!(t, m.scatter_corners()[name.index()], "{name:?}");
        }
    }

    #[test]
    fn cruise_elroy_makes_blinky_ignore_scatter_but_not_the_others() {
        let m = maze();
        let player = Position::new(13, 23);

        let blinky = ghost_at(GhostName::Blinky, Position::new(13, 14));
        assert_eq!(
            blinky.target(Mode::Scatter, &m, player, Direction::Left, blinky.pos, true),
            player,
            "Elroy Blinky keeps hunting through a scatter phase"
        );

        let pinky = ghost_at(GhostName::Pinky, Position::new(13, 14));
        assert_eq!(
            pinky.target(Mode::Scatter, &m, player, Direction::Left, pinky.pos, true),
            m.scatter_corners()[GhostName::Pinky.index()],
            "the others still scatter"
        );
    }

    #[test]
    fn a_ghost_never_reverses_direction() {
        let m = maze();
        // In the corridor along row 20, heading right, with the target behind.
        let mut g = ghost_at(GhostName::Blinky, Position::new(5, 20));
        g.facing = Direction::Right;
        let behind = Position::new(1, 20);
        g.step(&m, behind);
        assert_ne!(g.facing, Direction::Left, "must not turn back");
        assert!(
            g.pos.x > 5 || g.pos.y != 20,
            "should have moved on, not back"
        );
    }

    #[test]
    fn ties_break_upward_first() {
        // A plus-shaped junction: the target is equidistant up and left, and up
        // must win.
        let m = Maze::parse("#####\n##_##\n#_P_#\n##_##\n#####\n").expect("valid");
        let mut g = ghost_at(GhostName::Blinky, Position::new(2, 2));
        g.facing = Direction::Right; // so left is not the reverse
        g.step(&m, Position::new(1, 1));
        assert_eq!(g.pos, Position::new(2, 1));
        assert_eq!(g.facing, Direction::Up);
    }

    #[test]
    fn a_ghost_walks_through_the_house_door_but_not_through_walls() {
        let m = maze();
        // Standing on the door tile row, heading up and out of the house.
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 12));
        g.facing = Direction::Up;
        let above = Position::new(13, 11);
        g.step(&m, above);
        assert_eq!(g.pos, above, "the door must not block a ghost");

        // Now aim at something inside a wall block; the ghost stays on corridor.
        let mut g = ghost_at(GhostName::Blinky, Position::new(1, 1));
        g.facing = Direction::Right;
        for _ in 0..6 {
            g.step(&m, Position::new(3, 3));
            assert!(
                m.tile(g.pos).walkable_by_ghost(),
                "stepped into a wall at {:?}",
                g.pos
            );
        }
    }

    #[test]
    fn held_ghosts_do_not_move_and_speed_ratios_accumulate() {
        let m = maze();
        let mut g = Ghost::new(GhostName::Inky, Position::new(13, 15));
        assert!(g.in_house);
        assert!(g.advance(&m, Position::new(1, 1), 1.0).is_empty());
        assert_eq!(g.pos, Position::new(13, 15));

        // Released, at half speed: every other tick produces one step.
        g.in_house = false;
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 11));
        assert_eq!(g.advance(&m, Position::new(13, 8), 0.5).len(), 0);
        assert_eq!(g.advance(&m, Position::new(13, 8), 0.5).len(), 1);
    }

    #[test]
    fn a_fast_ghost_reports_every_tile_it_crossed() {
        let m = maze();
        let mut g = ghost_at(GhostName::Blinky, Position::new(1, 20));
        g.facing = Direction::Right;
        // Two whole steps in one tick: both tiles must be reported so a
        // collision in the middle cannot be missed.
        let visited = g.advance(&m, Position::new(10, 20), 2.0);
        assert_eq!(visited.len(), 2);
        assert_eq!(visited[1], g.pos);
        assert_ne!(visited[0], visited[1]);
    }

    #[test]
    fn resetting_returns_a_ghost_home_and_back_into_the_house() {
        let m = maze();
        let mut g = ghost_at(GhostName::Clyde, Position::new(14, 15));
        g.advance(&m, Position::new(1, 1), 1.0);
        g.reset();
        assert_eq!(g.pos, Position::new(14, 15));
        assert!(g.in_house, "only Blinky starts outside");

        let mut b = ghost_at(GhostName::Blinky, Position::new(13, 14));
        b.reset();
        assert!(!b.in_house);
    }
}
