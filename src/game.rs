//! Game rules. Render-agnostic: this module has no terminal or `ratatui`
//! dependency, so every rule below is exercised by plain unit tests.

use crate::ghost::{Ghost, GhostName, GhostState, Mode, Rng, Steering};
use crate::maze::{Direction, Maze, Position, Tile};

pub const PELLET_SCORE: u32 = 10;
pub const POWER_PELLET_SCORE: u32 = 50;
pub const STARTING_LIVES: u8 = 3;

/// Base speed in tiles per second at 100%.
///
/// The arcade speeds are ratios of an internal constant the research could not
/// verify, so this base is ours to pick; only the ratios below are sourced.
pub const BASE_TILES_PER_SECOND: f64 = 10.0;
/// Level-1 speed ratios from the Dossier tables.
pub const PLAYER_SPEED: f64 = 0.80;
const GHOST_SPEED: f64 = 0.75;
const GHOST_TUNNEL_SPEED: f64 = 0.40;
const GHOST_FRIGHTENED_SPEED: f64 = 0.50;
/// Eyes racing home. The Dossier gives no ratio for this one, so it is our
/// choice: comfortably faster than a hunting ghost, as the arcade eyes look.
const GHOST_RETURNING_SPEED: f64 = 1.50;

/// How long a power pellet frightens the gang, on level 1 (Dossier Table A.1).
pub const FRIGHTENED_SECONDS: f64 = 6.0;
/// The tail of frightened mode during which the ghosts blink a warning.
pub const FRIGHTENED_WARNING_SECONDS: f64 = 2.0;
/// Blinks per second during that warning.
const FLASHES_PER_SECOND: f64 = 2.0;
/// First ghost of an energizer. Each one after doubles: 200, 400, 800, 1600.
pub const GHOST_BASE_SCORE: u32 = 200;
/// How long the bounty for an eaten ghost stays on the board. The arcade freezes
/// the game and shows it; we keep playing, so it is brief.
pub const BOUNTY_SECONDS: f64 = 1.0;

/// Cruise Elroy speeds. The research gives the dot thresholds but not the
/// ratios, so these two are our own choice: a bit above normal, then a bit more.
const ELROY1_SPEED: f64 = 0.85;
const ELROY2_SPEED: f64 = 0.95;
const ELROY1_DOTS: u32 = 20;
const ELROY2_DOTS: u32 = 10;

/// Fixed seed for the frightened-wander PRNG. The arcade used a PRNG too, so a
/// fixed seed is both authentic and what makes a session reproducible.
const RNG_SEED: u64 = 0x5041_434D_414E;

/// If the player eats nothing for this long, the longest-waiting ghost leaves
/// anyway — otherwise standing still would stall the gang indefinitely.
const RELEASE_FAILSAFE_SECONDS: f64 = 4.0;

/// Level-1 scatter/chase schedule, in seconds. Levels start in **scatter**, and
/// the final 1/60s scatter exists only to fire one more forced reversal. After
/// the table runs out the gang chases forever.
const SCHEDULE: [(Mode, f64); 7] = [
    (Mode::Scatter, 7.0),
    (Mode::Chase, 20.0),
    (Mode::Scatter, 7.0),
    (Mode::Chase, 20.0),
    (Mode::Scatter, 5.0),
    (Mode::Chase, 20.0),
    (Mode::Scatter, 1.0 / 60.0),
];

/// Player steps per second — one [`Game::tick`] is one player step, so this is
/// also the tick rate the caller should drive.
pub fn steps_per_second() -> f64 {
    BASE_TILES_PER_SECOND * PLAYER_SPEED
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameState {
    Playing,
    Won,
    GameOver,
}

/// What a single [`Game::tick`] produced.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Nothing,
    AtePellet,
    AtePowerPellet,
    LevelCleared,
    /// The player ate a frightened ghost.
    AteGhost,
    /// A ghost caught the player: costs a life, ends the game on the last one.
    Caught,
}

#[derive(Clone, Copy, Debug)]
pub struct Player {
    pub pos: Position,
    /// The direction the player is currently travelling.
    pub facing: Direction,
    /// A turn the player has asked for that is not legal yet. Held rather than
    /// dropped, so pressing early into a corner still turns — the arcade
    /// "buffered turn" feel.
    pub queued: Option<Direction>,
}

#[derive(Clone, Debug)]
pub struct Game {
    pub maze: Maze,
    pub player: Player,
    pub ghosts: Vec<Ghost>,
    pub score: u32,
    pub lives: u8,
    pub state: GameState,
    /// Scoring tiles left on the board. Cached so the win check is O(1).
    pellets_left: u32,
    /// Index into [`SCHEDULE`]; past the end means chase forever.
    phase: usize,
    /// Seconds spent in the current schedule phase.
    phase_seconds: f64,
    /// Dots eaten, which is what releases ghosts from the house.
    dots_eaten: u32,
    /// Seconds since the last dot, for the release failsafe.
    seconds_since_dot: f64,
    /// After a death the original switches to a global release counter.
    global_counter: Option<u32>,
    /// Seconds of frightened mode left; zero means the ghosts are hunting.
    frightened_seconds: f64,
    /// Ghosts eaten since the current energizer, for the doubling combo.
    ghosts_eaten: u32,
    /// Drives frightened wandering. Seeded, so a replay is reproducible.
    rng: Rng,
    /// The score for the ghost just eaten, shown on the tile it happened on:
    /// `(where, how much, seconds left)`.
    bounty: Option<(Position, u32, f64)>,
}

impl Game {
    /// A fresh game on the v1 maze.
    pub fn new() -> Self {
        Self::from_maze(Maze::standard())
    }

    pub fn from_maze(maze: Maze) -> Self {
        let pellets_left = maze.edible_remaining();
        let start = maze.player_start();
        // A tilemap may declare fewer than four ghosts — the tiny mazes in the
        // tests declare none at all.
        let ghosts = maze
            .ghost_starts()
            .iter()
            .zip(GhostName::ALL)
            .map(|(&home, name)| Ghost::new(name, home))
            .collect();
        Self {
            maze,
            player: Player {
                pos: start,
                facing: Direction::Left,
                queued: None,
            },
            ghosts,
            score: 0,
            lives: STARTING_LIVES,
            state: GameState::Playing,
            pellets_left,
            phase: 0,
            phase_seconds: 0.0,
            dots_eaten: 0,
            seconds_since_dot: 0.0,
            global_counter: None,
            frightened_seconds: 0.0,
            ghosts_eaten: 0,
            rng: Rng::new(RNG_SEED),
            bounty: None,
        }
    }

    pub const fn pellets_left(&self) -> u32 {
        self.pellets_left
    }

    /// The gang's current target mode.
    pub fn mode(&self) -> Mode {
        SCHEDULE.get(self.phase).map_or(Mode::Chase, |&(m, _)| m)
    }

    /// Whether a power pellet is currently in effect.
    pub const fn frightened(&self) -> bool {
        self.frightened_seconds > 0.0
    }

    /// Seconds of frightened mode left, for the HUD.
    pub const fn frightened_seconds_left(&self) -> f64 {
        self.frightened_seconds
    }

    /// Whether the ghosts should be drawn in their about-to-expire blink this
    /// frame. Derived from the remaining time, so the renderer needs no clock of
    /// its own and the blink is reproducible.
    pub fn frightened_flashing(&self) -> bool {
        let left = self.frightened_seconds;
        if left <= 0.0 || left > FRIGHTENED_WARNING_SECONDS {
            return false;
        }
        // Two full blinks a second means four half-cycles; alternate on those.
        (left * FLASHES_PER_SECOND * 2.0) as u64 % 2 == 0
    }

    /// The bounty to paint on the board right now: where it happened and what it
    /// was worth. `None` once it has faded.
    pub fn bounty(&self) -> Option<(Position, u32)> {
        self.bounty.map(|(pos, points, _)| (pos, points))
    }

    /// Seconds the current bounty has left on screen; zero when there is none.
    pub fn bounty_seconds_left(&self) -> f64 {
        self.bounty.map_or(0.0, |(_, _, left)| left)
    }

    /// Points the next ghost eaten in this energizer is worth: 200, 400, 800,
    /// 1600. Capped at the fourth, since only four ghosts can be eaten per
    /// energizer and a wider tilemap should not overflow the shift.
    pub fn next_ghost_score(&self) -> u32 {
        GHOST_BASE_SCORE << self.ghosts_eaten.min(3)
    }

    /// Turn the gang blue: reverse them, start the clock, reset the combo.
    /// Eyes already on their way home are not affected.
    fn frighten(&mut self) {
        self.frightened_seconds = FRIGHTENED_SECONDS;
        self.ghosts_eaten = 0;
        for ghost in &mut self.ghosts {
            if ghost.state == GhostState::Returning {
                continue;
            }
            ghost.state = GhostState::Frightened;
            ghost.facing = ghost.facing.opposite();
        }
    }

    /// Frightened time is up: everyone still blue goes back to work. Eyes stay
    /// eyes until they reach the house.
    fn unfrighten(&mut self) {
        for ghost in &mut self.ghosts {
            if ghost.state == GhostState::Frightened {
                ghost.state = GhostState::Hunting;
            }
        }
    }

    /// Whether Blinky is in Cruise Elroy. Suspended while any ghost is still in
    /// the house, and resumes once the last one leaves.
    pub fn elroy(&self) -> bool {
        !self.ghosts.iter().any(|g| g.in_house) && self.pellets_left <= ELROY1_DOTS
    }

    /// Ask to turn. The turn is taken on the next tick it becomes legal.
    pub fn queue_turn(&mut self, dir: Direction) {
        self.player.queued = Some(dir);
    }

    /// Advance one player step. Called on a fixed timer by the caller, so the
    /// game speed lives in the loop rather than in here.
    pub fn tick(&mut self) -> Outcome {
        if self.state != GameState::Playing {
            return Outcome::Nothing;
        }

        // Take a buffered turn as soon as it is legal, then keep travelling.
        if let Some(dir) = self.player.queued
            && self.can_walk(self.player.pos, dir)
        {
            self.player.facing = dir;
            self.player.queued = None;
        }

        if self.can_walk(self.player.pos, self.player.facing) {
            self.player.pos = self.maze.step(self.player.pos, self.player.facing);
        }

        let outcome = self.eat_here();
        if outcome == Outcome::LevelCleared {
            return outcome;
        }

        // Whatever is already standing where the player just arrived. Checking
        // here as well as after the ghosts move is what stops a head-on swap
        // from passing straight through.
        if let Some(contact) = self.collide_here() {
            return contact;
        }

        self.advance_clocks();
        self.release_ghosts();
        if let Some(contact) = self.move_ghosts() {
            return contact;
        }

        outcome
    }

    /// Reset to a brand-new game, restocking the board.
    pub fn restart(&mut self) {
        *self = Self::new();
    }

    /// Whether the player may leave `from` in `dir`.
    fn can_walk(&self, from: Position, dir: Direction) -> bool {
        self.maze
            .tile(self.maze.step(from, dir))
            .walkable_by_player()
    }

    /// Consume whatever the player is standing on.
    fn eat_here(&mut self) -> Outcome {
        let seconds_per_tick = 1.0 / steps_per_second();
        let pos = self.player.pos;
        let outcome = match self.maze.tile(pos) {
            Tile::Pellet => {
                self.score += PELLET_SCORE;
                Outcome::AtePellet
            }
            Tile::PowerPellet => {
                self.score += POWER_PELLET_SCORE;
                self.frighten();
                Outcome::AtePowerPellet
            }
            _ => {
                self.seconds_since_dot += seconds_per_tick;
                return Outcome::Nothing;
            }
        };

        self.maze.set_tile(pos, Tile::Empty);
        self.pellets_left -= 1;
        self.dots_eaten += 1;
        self.seconds_since_dot = 0.0;
        if let Some(count) = self.global_counter.as_mut() {
            *count += 1;
        }
        if self.pellets_left == 0 {
            self.state = GameState::Won;
            return Outcome::LevelCleared;
        }
        outcome
    }

    /// Run the clocks for one tick.
    ///
    /// Frightened time does **not** count toward the scatter/chase schedule —
    /// the schedule is paused for the whole energizer, which is why a long
    /// frightened stretch does not eat into the next chase phase.
    fn advance_clocks(&mut self) {
        // Outside the branch below, because a bounty is always posted *during*
        // an energizer and would otherwise never tick down.
        if let Some((pos, points, left)) = self.bounty {
            let left = left - 1.0 / steps_per_second();
            self.bounty = (left > 0.0).then_some((pos, points, left));
        }

        if self.frightened_seconds > 0.0 {
            self.frightened_seconds = (self.frightened_seconds - 1.0 / steps_per_second()).max(0.0);
            if self.frightened_seconds == 0.0 {
                self.unfrighten();
            }
            return;
        }
        self.advance_schedule();
    }

    /// Walk the scatter/chase clock. Every mode change forces all ghosts to
    /// reverse, which is the visible tell that a phase flipped.
    fn advance_schedule(&mut self) {
        let Some(&(_, length)) = SCHEDULE.get(self.phase) else {
            return; // chasing forever; nothing left to advance
        };
        self.phase_seconds += 1.0 / steps_per_second();
        if self.phase_seconds >= length {
            self.phase += 1;
            self.phase_seconds = 0.0;
            for ghost in &mut self.ghosts {
                ghost.facing = ghost.facing.opposite();
            }
        }
    }

    /// Release ghosts whose dot counter is satisfied, plus the failsafe.
    fn release_ghosts(&mut self) {
        let (counter, global) = match self.global_counter {
            Some(count) => (count, true),
            None => (self.dots_eaten, false),
        };

        for ghost in &mut self.ghosts {
            if !ghost.in_house {
                continue;
            }
            let needed = if global {
                ghost.name.global_release_dots()
            } else {
                ghost.name.release_dots()
            };
            if counter >= needed {
                ghost.in_house = false;
            }
        }

        if self.seconds_since_dot >= RELEASE_FAILSAFE_SECONDS {
            // Longest-waiting means the lowest threshold still in the house.
            if let Some(ghost) = self
                .ghosts
                .iter_mut()
                .filter(|g| g.in_house)
                .min_by_key(|g| g.name.release_dots())
            {
                ghost.in_house = false;
            }
            self.seconds_since_dot = 0.0;
        }
    }

    /// Move every ghost. Returns the outcome of any contact with the player.
    fn move_ghosts(&mut self) -> Option<Outcome> {
        let mode = self.mode();
        let elroy = self.elroy();
        let player = self.player.pos;
        let facing = self.player.facing;
        // Only Inky reads this, and that single dependency is what makes the
        // four of them look like they are cooperating.
        let blinky = self
            .ghosts
            .iter()
            .find(|g| g.name == GhostName::Blinky)
            .map_or(player, |g| g.pos);

        // Lifted out of the loop so the borrow checker will let `ghost_speed`
        // read `self` while the generator is being drawn from.
        let mut rng = self.rng.clone();
        let mut touched = Vec::new();
        for index in 0..self.ghosts.len() {
            let ghost = self.ghosts[index];
            let steering = match ghost.state {
                // Blue ghosts do not steer at all; they pick and wander.
                GhostState::Frightened => Steering::Wander,
                GhostState::Returning => Steering::Toward(ghost.home),
                GhostState::Hunting => {
                    Steering::Toward(ghost.target(mode, &self.maze, player, facing, blinky, elroy))
                }
            };
            let ratio = self.ghost_speed(&ghost, elroy);
            let hit = self.ghosts[index]
                .advance(&self.maze, steering, ratio, &mut rng)
                .contains(&player);

            // Recorded with the state the ghost had *while* it touched the
            // player. Eyes that cross the player and reach the house on the same
            // tick were harmless in transit, and reviving below must not
            // retroactively make that contact lethal.
            if hit {
                touched.push((index, self.ghosts[index].state));
            }

            // Eyes that reached the house are revived and rejoin the hunt.
            let ghost = &mut self.ghosts[index];
            if ghost.state == GhostState::Returning && ghost.pos == ghost.home {
                ghost.state = GhostState::Hunting;
            }
        }
        self.rng = rng;

        self.resolve_contact(&touched)
    }

    /// What contact with each `(ghost index, state it was in on contact)` does.
    ///
    /// A lethal ghost wins over an edible one, so a ghost catching the player is
    /// never turned into a bonus by a blue one standing on the same tile.
    fn resolve_contact(&mut self, contacts: &[(usize, GhostState)]) -> Option<Outcome> {
        if contacts.iter().any(|(_, state)| state.is_lethal()) {
            return Some(self.lose_life());
        }

        let mut ate = false;
        for &(index, state) in contacts {
            if state.is_edible() {
                let points = self.next_ghost_score();
                self.score += points;
                self.ghosts_eaten += 1;
                self.ghosts[index].state = GhostState::Returning;
                // Painted on the tile the contact happened on, so the doubling
                // combo is visible rather than only implied by the score.
                self.bounty = Some((self.player.pos, points, BOUNTY_SECONDS));
                ate = true;
            }
        }
        ate.then_some(Outcome::AteGhost)
    }

    /// Contact with whatever is standing on the player's own tile.
    fn collide_here(&mut self) -> Option<Outcome> {
        let pos = self.player.pos;
        let here: Vec<(usize, GhostState)> = self
            .ghosts
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.in_house && g.pos == pos)
            .map(|(index, g)| (index, g.state))
            .collect();
        self.resolve_contact(&here)
    }

    /// Speed ratio for one ghost this tick: frightened ghosts crawl, tunnels slow
    /// every ghost right down, and Cruise Elroy speeds Blinky up. Expressed per
    /// player step, because one tick is one player step.
    fn ghost_speed(&self, ghost: &Ghost, elroy: bool) -> f64 {
        // Eyes race home, and are not slowed by tunnels on the way.
        if ghost.state == GhostState::Returning {
            return GHOST_RETURNING_SPEED / PLAYER_SPEED;
        }

        let base = if ghost.state == GhostState::Frightened {
            GHOST_FRIGHTENED_SPEED
        } else if elroy && ghost.name == GhostName::Blinky {
            if self.pellets_left <= ELROY2_DOTS {
                ELROY2_SPEED
            } else {
                ELROY1_SPEED
            }
        } else {
            GHOST_SPEED
        };
        let ratio = if self.maze.is_tunnel(ghost.pos) {
            GHOST_TUNNEL_SPEED.min(base)
        } else {
            base
        };
        ratio / PLAYER_SPEED
    }

    /// Cost a life: reset the board positions, or end the game on the last one.
    fn lose_life(&mut self) -> Outcome {
        // A death ends the energizer, whatever was left of it.
        self.frightened_seconds = 0.0;
        self.ghosts_eaten = 0;
        self.bounty = None;

        self.lives = self.lives.saturating_sub(1);
        if self.lives == 0 {
            self.state = GameState::GameOver;
            return Outcome::Caught;
        }

        self.player.pos = self.maze.player_start();
        self.player.facing = Direction::Left;
        self.player.queued = None;
        for ghost in &mut self.ghosts {
            ghost.reset();
        }
        self.phase = 0;
        self.phase_seconds = 0.0;
        self.seconds_since_dot = 0.0;
        // The original switches to a global counter for the rest of the level.
        self.global_counter = Some(0);
        Outcome::Caught
    }
}

impl Default for Game {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A three-tile corridor: player, pellet, power pellet. No ghosts.
    fn tiny() -> Game {
        Game::from_maze(Maze::parse("#####\n#P.o#\n#####\n").expect("valid tilemap"))
    }

    /// The standard maze with every ghost shut in the house, so a test can
    /// exercise the player without being eaten.
    fn caged() -> Game {
        let mut game = Game::new();
        for ghost in &mut game.ghosts {
            ghost.in_house = true;
        }
        game
    }

    fn ghost(game: &Game, name: GhostName) -> &Ghost {
        game.ghosts.iter().find(|g| g.name == name).expect("ghost")
    }

    #[test]
    fn a_new_game_starts_at_the_spawn_point_with_a_full_board() {
        let game = Game::new();
        assert_eq!(game.score, 0);
        assert_eq!(game.lives, STARTING_LIVES);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.player.pos, game.maze.player_start());
        assert_eq!(game.pellets_left(), game.maze.edible_remaining());
        assert!(game.pellets_left() > 200);
    }

    #[test]
    fn walking_into_a_wall_leaves_the_player_put() {
        let mut game = tiny();
        game.queue_turn(Direction::Left);
        let before = game.player.pos;
        assert_eq!(game.tick(), Outcome::Nothing);
        assert_eq!(game.player.pos, before);
        assert_eq!(game.score, 0);
    }

    #[test]
    fn walking_down_a_corridor_eats_pellets_and_scores() {
        let mut game = tiny();
        game.queue_turn(Direction::Right);

        assert_eq!(game.tick(), Outcome::AtePellet);
        assert_eq!(game.player.pos, Position::new(2, 1));
        assert_eq!(game.score, PELLET_SCORE);
        assert_eq!(game.pellets_left(), 1);
        assert_eq!(game.maze.tile(Position::new(2, 1)), Tile::Empty);
    }

    #[test]
    fn a_pellet_only_scores_once() {
        let mut game = tiny();
        game.queue_turn(Direction::Right);
        game.tick();
        game.queue_turn(Direction::Left);
        game.tick(); // back onto the now-empty tile
        assert_eq!(game.score, PELLET_SCORE);
    }

    #[test]
    fn clearing_the_board_wins_the_level() {
        let mut game = tiny();
        game.queue_turn(Direction::Right);
        assert_eq!(game.tick(), Outcome::AtePellet);
        assert_eq!(game.tick(), Outcome::LevelCleared);

        assert_eq!(game.state, GameState::Won);
        assert_eq!(game.score, PELLET_SCORE + POWER_PELLET_SCORE);
        assert_eq!(game.pellets_left(), 0);
    }

    #[test]
    fn ticks_after_the_level_is_won_do_nothing() {
        let mut game = tiny();
        game.queue_turn(Direction::Right);
        game.tick();
        game.tick();
        let frozen = game.player.pos;

        assert_eq!(game.tick(), Outcome::Nothing);
        assert_eq!(game.player.pos, frozen);
        assert_eq!(game.score, PELLET_SCORE + POWER_PELLET_SCORE);
    }

    #[test]
    fn the_player_keeps_travelling_without_new_input() {
        // A four-pellet corridor; one keypress should carry the player along it.
        let mut game = Game::from_maze(Maze::parse("######\n#P...#\n######\n").expect("valid"));
        game.queue_turn(Direction::Right);
        for expected_x in 2..=4 {
            game.tick();
            assert_eq!(game.player.pos, Position::new(expected_x, 1));
        }
        assert_eq!(game.score, 3 * PELLET_SCORE);
    }

    #[test]
    fn a_turn_pressed_early_is_buffered_until_it_is_legal() {
        // Corridor right along row 1, with the only opening downwards at x=3.
        let tilemap = "#####\n#P..#\n###.#\n###.#\n#####\n";
        let mut game = Game::from_maze(Maze::parse(tilemap).expect("valid"));

        game.queue_turn(Direction::Right);
        game.tick();
        assert_eq!(game.player.pos, Position::new(2, 1));

        // Ask to go down one tile too early: still walled off at x=2.
        game.queue_turn(Direction::Down);
        game.tick();
        assert_eq!(
            game.player.pos,
            Position::new(3, 1),
            "should carry on right"
        );
        assert_eq!(
            game.player.queued,
            Some(Direction::Down),
            "turn must be held"
        );

        // Now the opening is there, so the buffered turn fires.
        game.tick();
        assert_eq!(game.player.pos, Position::new(3, 2));
        assert_eq!(game.player.facing, Direction::Down);
        assert_eq!(game.player.queued, None);
    }

    #[test]
    fn reversing_is_immediate() {
        let mut game = Game::from_maze(Maze::parse("#####\n#.P.#\n#####\n").expect("valid"));
        game.queue_turn(Direction::Right);
        game.tick();
        assert_eq!(game.player.pos, Position::new(3, 1));

        game.queue_turn(Direction::Left);
        game.tick();
        assert_eq!(game.player.pos, Position::new(2, 1));
        assert_eq!(game.player.facing, Direction::Left);
    }

    #[test]
    fn the_player_wraps_through_the_tunnel() {
        let mut game = caged();
        // Drop the player onto the left mouth of the tunnel row and head left.
        game.player.pos = Position::new(0, 14);
        game.player.facing = Direction::Left;
        game.player.queued = None;

        game.tick();
        assert_eq!(game.player.pos, Position::new(27, 14));
    }

    #[test]
    fn restarting_restocks_the_board_and_resets_the_score() {
        let mut game = caged();
        game.queue_turn(Direction::Left);
        game.tick();
        assert!(game.score > 0);

        game.restart();
        assert_eq!(game.score, 0);
        assert_eq!(game.lives, STARTING_LIVES);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.player.pos, game.maze.player_start());
        assert_eq!(game.pellets_left(), game.maze.edible_remaining());
    }

    // --- ghosts ------------------------------------------------------------

    #[test]
    fn the_standard_maze_starts_with_four_ghosts_and_only_blinky_outside() {
        let game = Game::new();
        assert_eq!(game.ghosts.len(), 4);
        for g in &game.ghosts {
            assert_eq!(g.pos, g.home);
            assert_eq!(
                g.in_house,
                g.name != GhostName::Blinky,
                "{:?} house state",
                g.name
            );
        }
    }

    #[test]
    fn the_level_opens_in_scatter_not_chase() {
        // Several secondary sources have this backwards, so it is worth pinning.
        assert_eq!(Game::new().mode(), Mode::Scatter);
    }

    #[test]
    fn the_schedule_walks_scatter_then_chase_then_chases_forever() {
        let mut game = caged();
        let rate = steps_per_second();

        for _ in 0..(7.0 * rate) as usize {
            game.advance_schedule();
        }
        assert_eq!(game.mode(), Mode::Chase, "7s of scatter, then chase");

        // Run well past the end of the table; it should still be chasing.
        for _ in 0..(200.0 * rate) as usize {
            game.advance_schedule();
        }
        assert!(game.phase >= SCHEDULE.len());
        assert_eq!(game.mode(), Mode::Chase);
    }

    #[test]
    fn every_mode_change_reverses_the_ghosts() {
        let mut game = Game::new();
        let before: Vec<Direction> = game.ghosts.iter().map(|g| g.facing).collect();
        for _ in 0..(7.0 * steps_per_second()) as usize {
            game.advance_schedule();
        }
        let after: Vec<Direction> = game.ghosts.iter().map(|g| g.facing).collect();
        for (b, a) in before.iter().zip(&after) {
            assert_eq!(*a, b.opposite(), "a mode change must force a reversal");
        }
    }

    #[test]
    fn ghosts_leave_the_house_on_their_dot_counters() {
        let mut game = Game::new();

        game.release_ghosts();
        assert!(!ghost(&game, GhostName::Blinky).in_house);
        assert!(
            !ghost(&game, GhostName::Pinky).in_house,
            "Pinky needs no dots"
        );
        assert!(
            ghost(&game, GhostName::Inky).in_house,
            "Inky waits for 30 dots"
        );

        game.dots_eaten = 30;
        game.release_ghosts();
        assert!(!ghost(&game, GhostName::Inky).in_house);
        assert!(
            ghost(&game, GhostName::Clyde).in_house,
            "Clyde waits for 60 dots"
        );

        game.dots_eaten = 60;
        game.release_ghosts();
        assert!(!ghost(&game, GhostName::Clyde).in_house);
    }

    #[test]
    fn a_player_who_stops_eating_still_gets_a_ghost_released() {
        let mut game = Game::new();
        // Inky is waiting on 30 dots and nothing has been eaten.
        game.seconds_since_dot = RELEASE_FAILSAFE_SECONDS;
        game.release_ghosts();
        assert!(
            !ghost(&game, GhostName::Inky).in_house,
            "the failsafe must break the stalemate"
        );
        assert_eq!(game.seconds_since_dot, 0.0, "and reset the timer");
    }

    #[test]
    fn walking_into_a_ghost_costs_a_life_and_resets_positions() {
        let mut game = caged();
        // Park Blinky on the tile the player is about to walk into.
        let next = game.maze.step(game.player.pos, Direction::Left);
        game.ghosts[0].in_house = false;
        game.ghosts[0].pos = next;

        assert_eq!(game.tick(), Outcome::Caught);
        assert_eq!(game.lives, STARTING_LIVES - 1);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.player.pos, game.maze.player_start());
        assert_eq!(game.ghosts[0].pos, game.ghosts[0].home);
    }

    #[test]
    fn a_ghost_that_reaches_the_player_catches_them() {
        let mut game = caged();
        // Blinky released, one tile along the corridor the player is walking, so
        // the movement rule walks him into the player.
        game.ghosts[0].in_house = false;
        game.ghosts[0].pos = Position::new(game.player.pos.x - 2, game.player.pos.y);
        game.ghosts[0].facing = Direction::Right;
        game.player.facing = Direction::Left;

        let mut outcome = Outcome::Nothing;
        for _ in 0..4 {
            outcome = game.tick();
            if outcome == Outcome::Caught {
                break;
            }
        }
        assert_eq!(outcome, Outcome::Caught);
        assert_eq!(game.lives, STARTING_LIVES - 1);
    }

    #[test]
    fn a_ghost_in_the_house_cannot_catch_the_player() {
        let mut game = caged();
        game.ghosts[0].pos = game.player.pos; // same tile, but still shut in
        assert_ne!(game.tick(), Outcome::Caught);
        assert_eq!(game.lives, STARTING_LIVES);
    }

    #[test]
    fn losing_the_last_life_ends_the_game() {
        let mut game = caged();
        game.lives = 1;
        game.ghosts[0].in_house = false;
        game.ghosts[0].pos = game.maze.step(game.player.pos, Direction::Left);

        assert_eq!(game.tick(), Outcome::Caught);
        assert_eq!(game.lives, 0);
        assert_eq!(game.state, GameState::GameOver);
        assert_eq!(game.tick(), Outcome::Nothing, "the game is over");
    }

    #[test]
    fn a_death_switches_the_house_to_the_global_counter() {
        let mut game = caged();
        game.ghosts[0].in_house = false;
        game.ghosts[0].pos = game.maze.step(game.player.pos, Direction::Left);
        assert_eq!(game.tick(), Outcome::Caught);

        assert_eq!(game.global_counter, Some(0));
        game.release_ghosts();
        assert!(
            ghost(&game, GhostName::Pinky).in_house,
            "the global counter holds Pinky until 7 dots"
        );
    }

    #[test]
    fn ghosts_actually_close_in_on_the_player() {
        // The whole point of the milestone: released and chasing, they converge.
        let mut game = Game::new();
        game.phase = SCHEDULE.len(); // chase forever
        for g in &mut game.ghosts {
            g.in_house = false;
        }
        let player = game.player.pos;
        let spread = |g: &Game| -> f64 {
            g.ghosts
                .iter()
                .map(|gh| {
                    let (dx, dy) = ((gh.pos.x - player.x) as f64, (gh.pos.y - player.y) as f64);
                    (dx * dx + dy * dy).sqrt()
                })
                .sum()
        };
        let before = spread(&game);

        for _ in 0..12 {
            if game.tick() == Outcome::Caught {
                return; // being caught is an even stronger result
            }
        }
        let after = spread(&game);
        assert!(
            after < before,
            "ghosts should close in: {before} -> {after}"
        );
    }

    #[test]
    fn cruise_elroy_waits_for_the_house_to_empty_then_engages() {
        let mut game = Game::new();
        game.pellets_left = ELROY1_DOTS;
        assert!(
            !game.elroy(),
            "suspended while any ghost is still in the house"
        );

        for g in &mut game.ghosts {
            g.in_house = false;
        }
        assert!(game.elroy(), "engages once the house is empty");

        game.pellets_left = ELROY1_DOTS + 1;
        assert!(!game.elroy(), "and only below the dot threshold");
    }

    #[test]
    fn elroy_blinky_outruns_a_normal_ghost_and_speeds_up_again() {
        let mut game = Game::new();
        for g in &mut game.ghosts {
            g.in_house = false;
        }
        let blinky = game.ghosts[0];
        let pinky = game.ghosts[1];

        game.pellets_left = ELROY1_DOTS + 1;
        let normal = game.ghost_speed(&blinky, game.elroy());

        game.pellets_left = ELROY1_DOTS;
        let elroy1 = game.ghost_speed(&blinky, game.elroy());
        assert!(
            elroy1 > normal,
            "Elroy 1 must be faster: {elroy1} vs {normal}"
        );

        game.pellets_left = ELROY2_DOTS;
        let elroy2 = game.ghost_speed(&blinky, game.elroy());
        assert!(elroy2 > elroy1, "Elroy 2 must be faster still");

        assert_eq!(
            game.ghost_speed(&pinky, game.elroy()),
            normal,
            "the other three are unaffected"
        );
    }

    #[test]
    fn ghosts_crawl_through_the_tunnel() {
        let mut game = Game::new();
        let mut blinky = game.ghosts[0];
        blinky.in_house = false;

        blinky.pos = Position::new(13, 20); // ordinary corridor
        let open = game.ghost_speed(&blinky, false);
        blinky.pos = Position::new(0, 14); // tunnel mouth
        let tunnel = game.ghost_speed(&blinky, false);
        assert!(
            tunnel < open,
            "the tunnel is the intended escape hatch: {tunnel} vs {open}"
        );

        // Even an Elroy Blinky is slowed down in there.
        for g in &mut game.ghosts {
            g.in_house = false;
        }
        game.pellets_left = ELROY2_DOTS;
        assert!(game.ghost_speed(&blinky, game.elroy()) < open);
    }

    // --- power pellets and frightened mode ---------------------------------

    /// A caged game with the player parked on the empty tunnel row, so a test
    /// can walk into a ghost without pellets muddying the score.
    fn on_the_empty_row() -> Game {
        let mut game = caged();
        game.player.pos = Position::new(6, 14);
        game.player.facing = Direction::Left;
        game.player.queued = None;
        game
    }

    /// Park the ghost at `index` frightened on the tile the player is about to
    /// walk into, and take that step.
    fn walk_into_ghost(game: &mut Game, index: usize, state: GhostState) -> Outcome {
        game.ghosts[index].in_house = false;
        game.ghosts[index].state = state;
        game.ghosts[index].pos = game.maze.step(game.player.pos, Direction::Left);
        game.queue_turn(Direction::Left);
        game.tick()
    }

    #[test]
    fn eating_a_power_pellet_frightens_the_whole_gang() {
        let mut game = caged();
        // Row 23 carries a power pellet at x=1; start one tile to its right.
        game.player.pos = Position::new(2, 23);
        game.player.facing = Direction::Left;
        game.player.queued = None;

        assert_eq!(game.tick(), Outcome::AtePowerPellet);
        assert!(game.frightened());
        // The tick that ate the pellet also spends one step of the timer.
        assert_eq!(
            game.frightened_seconds_left(),
            FRIGHTENED_SECONDS - 1.0 / steps_per_second()
        );
        for g in &game.ghosts {
            assert_eq!(g.state, GhostState::Frightened, "{:?}", g.name);
        }
    }

    #[test]
    fn an_ordinary_pellet_frightens_nobody() {
        let mut game = caged();
        game.queue_turn(Direction::Left);
        assert_eq!(game.tick(), Outcome::AtePellet);
        assert!(!game.frightened());
        for g in &game.ghosts {
            assert_eq!(g.state, GhostState::Hunting);
        }
    }

    #[test]
    fn frightening_the_gang_turns_them_round() {
        let mut game = Game::new();
        for g in &mut game.ghosts {
            g.in_house = false;
        }
        let before: Vec<Direction> = game.ghosts.iter().map(|g| g.facing).collect();

        game.frighten();
        for (g, b) in game.ghosts.iter().zip(&before) {
            assert_eq!(
                g.facing,
                b.opposite(),
                "{:?} must reverse when the pellet lands",
                g.name
            );
        }
    }

    #[test]
    fn frightened_mode_runs_out_after_the_level_one_duration() {
        let mut game = caged();
        game.frighten();
        assert!(game.frightened());

        let ticks = (FRIGHTENED_SECONDS * steps_per_second()).ceil() as usize;
        for _ in 0..ticks - 1 {
            game.tick();
        }
        assert!(game.frightened(), "should still be blue just before expiry");

        game.tick();
        assert!(!game.frightened());
        assert_eq!(game.frightened_seconds_left(), 0.0);
        for g in &game.ghosts {
            assert_eq!(
                g.state,
                GhostState::Hunting,
                "{:?} must go back to work",
                g.name
            );
        }
    }

    #[test]
    fn the_scatter_chase_clock_pauses_while_the_ghosts_are_frightened() {
        // Sourced: frightened time does not count toward the scatter/chase clock.
        let mut game = caged();
        game.frighten();
        let ticks = (5.0 * steps_per_second()) as usize;
        for _ in 0..ticks {
            game.tick();
        }
        assert!(game.frightened(), "still inside the 6s window");
        assert_eq!(
            game.phase_seconds, 0.0,
            "not one tick of frightened time may reach the schedule"
        );

        // A plain game of the same length does advance it.
        let mut plain = caged();
        for _ in 0..ticks {
            plain.tick();
        }
        assert!(plain.phase_seconds > 4.0, "got {}", plain.phase_seconds);
    }

    #[test]
    fn touching_a_frightened_ghost_eats_it_instead_of_costing_a_life() {
        let mut game = on_the_empty_row();
        game.frighten();

        assert_eq!(
            walk_into_ghost(&mut game, 0, GhostState::Frightened),
            Outcome::AteGhost
        );
        assert_eq!(game.lives, STARTING_LIVES);
        assert_eq!(game.state, GameState::Playing);
        assert_eq!(game.score, GHOST_BASE_SCORE);
        assert_eq!(game.ghosts[0].state, GhostState::Returning);
    }

    #[test]
    fn eating_the_gang_in_one_energizer_doubles_the_bounty_each_time() {
        let mut game = on_the_empty_row();
        game.frighten();

        let mut awarded = Vec::new();
        for index in 0..4 {
            let before = game.score;
            assert_eq!(
                walk_into_ghost(&mut game, index, GhostState::Frightened),
                Outcome::AteGhost,
                "ghost {index}"
            );
            awarded.push(game.score - before);
            // Stow the eyes so they cannot wander back into the next step.
            game.ghosts[index].in_house = true;
        }

        assert_eq!(awarded, vec![200, 400, 800, 1600]);
        assert_eq!(game.score, 3000, "the whole gang in one energizer is 3000");
    }

    #[test]
    fn a_fresh_power_pellet_starts_the_bounty_over_at_200() {
        let mut game = on_the_empty_row();
        game.frighten();
        assert_eq!(game.next_ghost_score(), 200);

        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        game.ghosts[0].in_house = true;
        assert_eq!(game.next_ghost_score(), 400);

        game.frighten();
        assert_eq!(
            game.next_ghost_score(),
            200,
            "the combo resets on every energizer"
        );
    }

    #[test]
    fn eyes_on_their_way_home_can_neither_kill_nor_be_eaten() {
        let mut game = on_the_empty_row();
        let before = game.score;

        let outcome = walk_into_ghost(&mut game, 0, GhostState::Returning);
        assert_ne!(outcome, Outcome::Caught);
        assert_ne!(outcome, Outcome::AteGhost);
        assert_eq!(game.lives, STARTING_LIVES);
        assert_eq!(game.score, before);
        assert_eq!(game.ghosts[0].state, GhostState::Returning);
    }

    #[test]
    fn a_power_pellet_does_not_re_frighten_eyes_already_heading_home() {
        let mut game = caged();
        game.ghosts[0].state = GhostState::Returning;
        game.frighten();

        assert_eq!(
            game.ghosts[0].state,
            GhostState::Returning,
            "an eaten ghost stays eaten"
        );
        for g in &game.ghosts[1..] {
            assert_eq!(g.state, GhostState::Frightened, "{:?}", g.name);
        }
    }

    #[test]
    fn eyes_that_reach_the_house_come_back_as_a_hunting_ghost() {
        let mut game = caged();
        // Pinky, eaten, one tile above the ghost-house door.
        game.ghosts[1].in_house = false;
        game.ghosts[1].state = GhostState::Returning;
        game.ghosts[1].pos = Position::new(13, 11);

        let mut revived = false;
        for _ in 0..200 {
            game.tick();
            if game.ghosts[1].state == GhostState::Hunting {
                revived = true;
                break;
            }
        }
        assert!(revived, "eyes never made it home: {:?}", game.ghosts[1].pos);
        assert!(
            !game.ghosts[1].in_house,
            "a revived ghost rejoins the hunt rather than parking in the house"
        );
    }

    #[test]
    fn a_frightened_ghost_crawls_and_eyes_race() {
        let game = Game::new();
        let mut g = game.ghosts[0];
        g.in_house = false;
        g.pos = Position::new(13, 20); // ordinary corridor

        let hunting = game.ghost_speed(&g, false);
        g.state = GhostState::Frightened;
        let frightened = game.ghost_speed(&g, false);
        g.state = GhostState::Returning;
        let eyes = game.ghost_speed(&g, false);

        assert!(
            frightened < hunting,
            "frightened must be slower: {frightened} vs {hunting}"
        );
        assert!(eyes > hunting, "eyes must be faster: {eyes} vs {hunting}");
    }

    #[test]
    fn the_tunnel_slows_a_frightened_ghost_but_not_eyes() {
        let game = Game::new();
        let mut g = game.ghosts[0];
        g.in_house = false;

        g.state = GhostState::Frightened;
        g.pos = Position::new(13, 20);
        let open = game.ghost_speed(&g, false);
        g.pos = Position::new(0, 14);
        assert!(game.ghost_speed(&g, false) < open, "the tunnel still bites");

        g.state = GhostState::Returning;
        g.pos = Position::new(13, 20);
        let eyes_open = game.ghost_speed(&g, false);
        g.pos = Position::new(0, 14);
        assert_eq!(
            game.ghost_speed(&g, false),
            eyes_open,
            "eyes are not slowed on their way home"
        );
    }

    #[test]
    fn a_hunting_ghost_still_kills_during_frightened_mode() {
        // Frightened is per-ghost: a revived one is lethal even while the timer
        // is still running for the others.
        let mut game = on_the_empty_row();
        game.frighten();

        assert_eq!(
            walk_into_ghost(&mut game, 0, GhostState::Hunting),
            Outcome::Caught
        );
        assert_eq!(game.lives, STARTING_LIVES - 1);
    }

    #[test]
    fn losing_a_life_clears_frightened_mode() {
        let mut game = on_the_empty_row();
        game.frighten();
        walk_into_ghost(&mut game, 0, GhostState::Hunting);

        assert!(!game.frightened());
        assert_eq!(game.next_ghost_score(), 200);
        for g in &game.ghosts {
            assert_eq!(g.state, GhostState::Hunting, "{:?}", g.name);
        }
    }

    #[test]
    fn restarting_clears_frightened_mode() {
        let mut game = on_the_empty_row();
        game.frighten();
        walk_into_ghost(&mut game, 0, GhostState::Frightened);

        game.restart();
        assert!(!game.frightened());
        assert_eq!(game.frightened_seconds_left(), 0.0);
        assert_eq!(game.next_ghost_score(), 200);
        for g in &game.ghosts {
            assert_eq!(g.state, GhostState::Hunting, "{:?}", g.name);
        }
    }

    #[test]
    fn eating_a_ghost_posts_its_bounty_where_it_happened() {
        let mut game = on_the_empty_row();
        game.frighten();
        assert_eq!(game.bounty(), None, "nothing to show yet");

        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        assert_eq!(
            game.bounty(),
            Some((game.player.pos, GHOST_BASE_SCORE)),
            "the 200 belongs on the tile the player is standing on"
        );
    }

    #[test]
    fn the_bounty_fades_on_its_own() {
        let mut game = on_the_empty_row();
        game.frighten();
        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        assert!(game.bounty().is_some());

        let ticks = (BOUNTY_SECONDS * steps_per_second()).ceil() as usize;
        for _ in 0..ticks {
            game.tick();
        }
        assert_eq!(game.bounty(), None, "it should not linger");
    }

    #[test]
    fn the_bounty_counts_down_even_though_the_energizer_clock_is_running() {
        // The frightened branch of the clock returns early, so this is the one
        // place a timer could quietly never advance.
        let mut game = on_the_empty_row();
        game.frighten();
        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        game.ghosts[0].in_house = true;

        let before = game.bounty_seconds_left();
        game.tick();
        assert!(game.frightened(), "still inside the energizer");
        assert!(
            game.bounty_seconds_left() < before,
            "bounty timer stalled at {before} while frightened"
        );
    }

    #[test]
    fn a_second_ghost_replaces_the_first_bounty_with_the_doubled_one() {
        let mut game = on_the_empty_row();
        game.frighten();

        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        game.ghosts[0].in_house = true;
        walk_into_ghost(&mut game, 1, GhostState::Frightened);

        assert_eq!(
            game.bounty().map(|(_, points)| points),
            Some(400),
            "the visible number has to track the combo"
        );
    }

    #[test]
    fn dying_and_restarting_both_clear_the_bounty() {
        let mut game = on_the_empty_row();
        game.frighten();
        walk_into_ghost(&mut game, 0, GhostState::Frightened);
        assert!(game.bounty().is_some());

        walk_into_ghost(&mut game, 1, GhostState::Hunting);
        assert_eq!(game.bounty(), None, "a death wipes it");

        game.frighten();
        walk_into_ghost(&mut game, 2, GhostState::Frightened);
        assert!(game.bounty().is_some());
        game.restart();
        assert_eq!(game.bounty(), None, "and so does a restart");
    }

    #[test]
    fn eyes_that_cross_the_player_on_the_tick_they_get_home_are_still_harmless() {
        // Contact has to be judged on the state the ghost had when it touched
        // the player, not on the state it ended the tick in. In the standard
        // maze the player cannot reach the house, so this needs its own tilemap.
        let mut game = Game::from_maze(Maze::parse("#####\n#P1_#\n#####\n").expect("valid"));
        game.player.pos = Position::new(2, 1); // the ghost's home tile
        // Facing a wall, so the player is still standing there when the eyes
        // arrive rather than having stepped clear of them.
        game.player.facing = Direction::Up;
        game.player.queued = None;

        game.ghosts[0].in_house = false;
        game.ghosts[0].state = GhostState::Returning;
        game.ghosts[0].pos = Position::new(3, 1);
        game.ghosts[0].facing = Direction::Left;

        let outcome = game.tick();
        assert_eq!(
            game.ghosts[0].pos, game.ghosts[0].home,
            "the eyes should have arrived this tick"
        );
        assert_eq!(
            game.ghosts[0].state,
            GhostState::Hunting,
            "and been revived"
        );
        assert_ne!(
            outcome,
            Outcome::Caught,
            "but they were harmless in transit"
        );
        assert_eq!(game.lives, STARTING_LIVES);
    }

    #[test]
    fn a_long_game_full_of_energizers_keeps_every_ghost_on_walkable_ground() {
        // Frightened wandering is the one movement rule that does not aim at a
        // tile, so it gets a soak test inside the real loop rather than only the
        // unit test on the rule itself.
        let mut game = Game::new();
        for g in &mut game.ghosts {
            g.in_house = false;
        }

        let mut turn = 0;
        for step in 0..4_000 {
            // Re-frighten regularly so all three states are live throughout.
            if step % 300 == 0 {
                game.frighten();
            }
            // Wander the player about so the ghosts get varied targets.
            if step % 7 == 0 {
                game.queue_turn(Direction::ALL[turn % 4]);
                turn += 1;
            }
            game.tick();
            if game.state != GameState::Playing {
                game.restart();
                for g in &mut game.ghosts {
                    g.in_house = false;
                }
            }

            assert!(
                game.maze.tile(game.player.pos).walkable_by_player(),
                "player stood on {:?} at step {step}",
                game.maze.tile(game.player.pos)
            );
            for ghost in &game.ghosts {
                assert!(
                    game.maze.tile(ghost.pos).walkable_by_ghost(),
                    "{:?} stood in a wall at {:?} on step {step}",
                    ghost.name,
                    ghost.pos
                );
                assert!(
                    ghost.pos.x >= 0
                        && ghost.pos.x < game.maze.width()
                        && ghost.pos.y >= 0
                        && ghost.pos.y < game.maze.height(),
                    "{:?} left the grid at {:?}",
                    ghost.name,
                    ghost.pos
                );
            }
        }
    }

    #[test]
    fn no_ghost_can_be_stranded_as_eyes_forever() {
        // Eyes revive only by reaching the house, so a run of ordinary play must
        // never leave one wandering as eyes indefinitely.
        let mut game = Game::new();
        for g in &mut game.ghosts {
            g.in_house = false;
            g.state = GhostState::Returning;
            g.pos = Position::new(1, 1);
        }

        for _ in 0..500 {
            game.tick();
        }
        for ghost in &game.ghosts {
            assert_ne!(
                ghost.state,
                GhostState::Returning,
                "{:?} never found its way home from the far corner",
                ghost.name
            );
        }
    }

    #[test]
    fn the_expiry_warning_blinks_only_at_the_end() {
        let mut game = caged();
        assert!(
            !game.frightened_flashing(),
            "nothing to warn about when nobody is frightened"
        );

        game.frighten();
        let mut seen = std::collections::HashSet::new();
        while game.frightened() {
            if game.frightened_seconds_left() <= FRIGHTENED_WARNING_SECONDS {
                seen.insert(game.frightened_flashing());
            } else {
                assert!(
                    !game.frightened_flashing(),
                    "steady blue until the last {FRIGHTENED_WARNING_SECONDS}s, but blinked at {}",
                    game.frightened_seconds_left()
                );
            }
            game.tick();
        }
        assert_eq!(
            seen.len(),
            2,
            "the warning has to actually blink on and off"
        );
        assert!(
            !game.frightened_flashing(),
            "and stop once the mode has ended"
        );
    }

    #[test]
    fn a_restart_puts_the_ghosts_back_in_the_house() {
        let mut game = Game::new();
        for g in &mut game.ghosts {
            g.in_house = false;
        }
        game.dots_eaten = 99;
        game.phase = 5;

        game.restart();
        assert_eq!(game.dots_eaten, 0);
        assert_eq!(game.phase, 0);
        assert_eq!(game.mode(), Mode::Scatter);
        assert_eq!(game.ghosts.len(), 4);
        for g in &game.ghosts {
            assert_eq!(g.in_house, g.name != GhostName::Blinky);
        }
    }
}
