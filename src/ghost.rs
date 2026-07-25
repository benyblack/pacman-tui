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

/// Which tile the gang is currently heading for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Scatter,
    Chase,
}

/// What a single ghost is doing, independently of the gang's [`Mode`].
///
/// One ghost can be eyes heading home while the other three are still blue, so
/// this has to be per-ghost rather than a global flag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GhostState {
    /// Chasing or scattering, per the gang's mode. Lethal on contact.
    Hunting,
    /// Blue and edible.
    Frightened,
    /// Eaten: eyes on their way back to the house. Neither lethal nor edible.
    Returning,
}

impl GhostState {
    pub const fn is_edible(self) -> bool {
        matches!(self, Self::Frightened)
    }

    pub const fn is_lethal(self) -> bool {
        matches!(self, Self::Hunting)
    }
}

/// How a ghost picks its next tile this step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Steering {
    /// Head for a tile: chase, scatter, or eyes returning home.
    Toward(Position),
    /// Frightened. The arcade picks each direction from a pseudo-random number
    /// generator rather than truly at random, so the authentic choice is also
    /// the deterministic, testable one.
    Wander,
}

/// A small xorshift generator, so frightened ghosts are pseudo-random in the
/// same sense the arcade's were: unpredictable to a player, identical on every
/// replay, and therefore testable.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        // Zero is a fixed point of xorshift, so refuse it.
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        // The state alone is a poor generator in its low bits; the multiply is
        // xorshift*, which mixes them.
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A value in `0..n`. Panics on `n == 0`.
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ghost {
    pub name: GhostName,
    pub pos: Position,
    pub facing: Direction,
    /// Where this ghost is returned to on a reset, and where eyes head for.
    pub home: Position,
    /// Waiting in the house. Held ghosts do not move and cannot be collided with.
    pub in_house: bool,
    /// Frightened, eyes, or hunting.
    pub state: GhostState,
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
            state: GhostState::Hunting,
            progress: 0.0,
        }
    }

    /// Put the ghost back in its starting state, keeping the board as it is.
    pub fn reset(&mut self) {
        self.pos = self.home;
        self.facing = Direction::Left;
        self.in_house = self.name != GhostName::Blinky;
        self.state = GhostState::Hunting;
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

    /// Accumulate `ratio` steps of movement and take whole steps as `steering`
    /// directs. Returns every tile the ghost occupied, so a caller can catch a
    /// collision that happened mid-move rather than only at the destination.
    pub fn advance(
        &mut self,
        maze: &Maze,
        steering: Steering,
        ratio: f64,
        rng: &mut Rng,
    ) -> Vec<Position> {
        let mut visited = Vec::new();
        if self.in_house {
            return visited;
        }
        self.progress += ratio;
        while self.progress >= 1.0 {
            self.progress -= 1.0;
            match steering {
                Steering::Toward(target) => self.step(maze, target),
                Steering::Wander => self.step_wander(maze, rng),
            }
            visited.push(self.pos);
        }
        visited
    }

    /// One tile in a direction drawn from `rng`. If the draw is illegal, fall
    /// back through up, left, down, right and take the first legal one.
    ///
    /// Frightened ghosts also ignore the no-upward-turn zones, which is why this
    /// is a separate rule rather than [`Self::step`] with a random target.
    fn step_wander(&mut self, maze: &Maze, rng: &mut Rng) {
        let reverse = self.facing.opposite();
        let legal = |dir: Direction| {
            dir != reverse && maze.tile(maze.step(self.pos, dir)).walkable_by_ghost()
        };

        let drawn = Direction::ALL[rng.below(Direction::ALL.len() as u64) as usize];
        let choice = if legal(drawn) {
            Some(drawn)
        } else {
            // `Direction::ALL` is already up, left, down, right.
            Direction::ALL.into_iter().find(|&dir| legal(dir))
        };

        // No legal move is a dead end; as in `step`, the ghost sits there rather
        // than reversing.
        if let Some(dir) = choice {
            self.facing = dir;
            self.pos = maze.step(self.pos, dir);
        }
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

    fn rng() -> Rng {
        Rng::new(20_260_725)
    }

    /// Walk a frightened ghost around and collect where it went.
    fn wander(steps: usize, seed: u64) -> (Ghost, Vec<Position>) {
        let m = maze();
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 23));
        g.state = GhostState::Frightened;
        let mut rng = Rng::new(seed);
        let mut path = Vec::new();
        for _ in 0..steps {
            g.step_wander(&m, &mut rng);
            path.push(g.pos);
        }
        (g, path)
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
        let mut rng = rng();
        let mut g = Ghost::new(GhostName::Inky, Position::new(13, 15));
        assert!(g.in_house);
        assert!(
            g.advance(&m, Steering::Toward(Position::new(1, 1)), 1.0, &mut rng)
                .is_empty()
        );
        assert_eq!(g.pos, Position::new(13, 15));

        // Released, at half speed: every other tick produces one step.
        g.in_house = false;
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 11));
        let up = Steering::Toward(Position::new(13, 8));
        assert_eq!(g.advance(&m, up, 0.5, &mut rng).len(), 0);
        assert_eq!(g.advance(&m, up, 0.5, &mut rng).len(), 1);
    }

    #[test]
    fn a_fast_ghost_reports_every_tile_it_crossed() {
        let m = maze();
        let mut g = ghost_at(GhostName::Blinky, Position::new(1, 20));
        g.facing = Direction::Right;
        // Two whole steps in one tick: both tiles must be reported so a
        // collision in the middle cannot be missed.
        let visited = g.advance(&m, Steering::Toward(Position::new(10, 20)), 2.0, &mut rng());
        assert_eq!(visited.len(), 2);
        assert_eq!(visited[1], g.pos);
        assert_ne!(visited[0], visited[1]);
    }

    // --- frightened mode ---------------------------------------------------

    #[test]
    fn the_same_seed_always_produces_the_same_sequence() {
        let mut one = Rng::new(7);
        let mut two = Rng::new(7);
        let first: Vec<u64> = (0..32).map(|_| one.next_u64()).collect();
        let second: Vec<u64> = (0..32).map(|_| two.next_u64()).collect();
        assert_eq!(first, second, "a seeded run must be reproducible");
        assert!(
            first.iter().collect::<std::collections::HashSet<_>>().len() > 30,
            "and must not be a short cycle: {first:?}"
        );
    }

    #[test]
    fn a_zero_seed_still_generates() {
        // Zero is a fixed point of xorshift, so it must not be accepted as-is.
        let mut rng = Rng::new(0);
        let drawn: Vec<u64> = (0..8).map(|_| rng.next_u64()).collect();
        assert!(drawn.iter().any(|&n| n != 0), "got {drawn:?}");
    }

    #[test]
    fn below_stays_in_range() {
        let mut rng = rng();
        for _ in 0..500 {
            assert!(rng.below(4) < 4);
        }
    }

    #[test]
    fn a_frightened_ghost_never_walks_into_a_wall() {
        let m = maze();
        let (_, path) = wander(400, 1);
        for pos in path {
            assert!(
                m.tile(pos).walkable_by_ghost(),
                "wandered into a wall at {pos:?}"
            );
        }
    }

    #[test]
    fn a_frightened_ghost_still_never_reverses() {
        let m = maze();
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 23));
        g.state = GhostState::Frightened;
        g.facing = Direction::Right;
        let mut rng = rng();
        for _ in 0..400 {
            let was = g.facing;
            g.step_wander(&m, &mut rng);
            assert_ne!(
                g.facing,
                was.opposite(),
                "a frightened ghost may not turn back on itself"
            );
        }
    }

    #[test]
    fn a_frightened_ghost_wanders_rather_than_holding_one_heading() {
        let (_, path) = wander(200, 3);
        let visited: std::collections::HashSet<_> = path.iter().collect();
        assert!(
            visited.len() > 10,
            "should roam the maze, only saw {} tiles",
            visited.len()
        );

        // And it must actually change its mind, not run one long straight line.
        let m = maze();
        let mut g = ghost_at(GhostName::Blinky, Position::new(13, 23));
        g.state = GhostState::Frightened;
        let mut rng = Rng::new(3);
        let mut headings = std::collections::HashSet::new();
        for _ in 0..200 {
            g.step_wander(&m, &mut rng);
            headings.insert(g.facing);
        }
        assert!(headings.len() >= 3, "only turned {headings:?}");
    }

    #[test]
    fn different_seeds_send_a_frightened_ghost_different_ways() {
        let (_, one) = wander(60, 11);
        let (_, two) = wander(60, 999);
        assert_ne!(one, two, "the seed must matter");
    }

    #[test]
    fn a_frightened_ghost_takes_the_fallback_order_in_a_corridor() {
        // A dead-end stub off a corridor: from (2,1) heading right, the only
        // legal move is right, whatever the draw says.
        let m = Maze::parse("#####\n#_P_#\n#####\n").expect("valid");
        let mut g = ghost_at(GhostName::Blinky, Position::new(2, 1));
        g.state = GhostState::Frightened;
        g.facing = Direction::Right;
        let mut rng = rng();
        g.step_wander(&m, &mut rng);
        assert_eq!(g.pos, Position::new(3, 1));
        assert_eq!(g.facing, Direction::Right);
    }

    #[test]
    fn only_a_frightened_ghost_is_edible_and_only_a_hunting_one_is_lethal() {
        assert!(GhostState::Frightened.is_edible());
        assert!(!GhostState::Hunting.is_edible());
        assert!(!GhostState::Returning.is_edible());

        assert!(GhostState::Hunting.is_lethal());
        assert!(!GhostState::Frightened.is_lethal());
        assert!(
            !GhostState::Returning.is_lethal(),
            "eyes are harmless on the way home"
        );
    }

    #[test]
    fn resetting_clears_a_frightened_or_eaten_state() {
        let mut g = ghost_at(GhostName::Pinky, Position::new(14, 14));
        g.state = GhostState::Frightened;
        g.reset();
        assert_eq!(g.state, GhostState::Hunting);

        g.state = GhostState::Returning;
        g.reset();
        assert_eq!(g.state, GhostState::Hunting);
    }

    #[test]
    fn eyes_steer_for_the_house_and_get_there() {
        // Greedy stepping with no pathfinding has to actually reach the door, or
        // an eaten ghost would never come back.
        let m = maze();
        let mut rng = rng();
        for start in [
            Position::new(1, 1),
            Position::new(26, 29),
            Position::new(13, 8),
            Position::new(6, 20),
        ] {
            let mut g = ghost_at(GhostName::Blinky, Position::new(13, 14));
            g.pos = start;
            g.state = GhostState::Returning;
            let mut arrived = false;
            for _ in 0..400 {
                g.advance(&m, Steering::Toward(g.home), 1.0, &mut rng);
                if g.pos == g.home {
                    arrived = true;
                    break;
                }
            }
            assert!(arrived, "eyes never got home from {start:?}");
        }
    }

    #[test]
    fn resetting_returns_a_ghost_home_and_back_into_the_house() {
        let m = maze();
        let mut g = ghost_at(GhostName::Clyde, Position::new(14, 15));
        g.advance(&m, Steering::Toward(Position::new(1, 1)), 1.0, &mut rng());
        g.reset();
        assert_eq!(g.pos, Position::new(14, 15));
        assert!(g.in_house, "only Blinky starts outside");

        let mut b = ghost_at(GhostName::Blinky, Position::new(13, 14));
        b.reset();
        assert!(!b.in_house);
    }
}
