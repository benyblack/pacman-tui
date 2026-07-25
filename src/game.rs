//! Game rules. Render-agnostic: this module has no terminal or `ratatui`
//! dependency, so every rule below is exercised by plain unit tests.

use crate::ghost::{Ghost, GhostName, Mode};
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

/// Cruise Elroy speeds. The research gives the dot thresholds but not the
/// ratios, so these two are our own choice: a bit above normal, then a bit more.
const ELROY1_SPEED: f64 = 0.85;
const ELROY2_SPEED: f64 = 0.95;
const ELROY1_DOTS: u32 = 20;
const ELROY2_DOTS: u32 = 10;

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
        }
    }

    pub const fn pellets_left(&self) -> u32 {
        self.pellets_left
    }

    /// The gang's current target mode.
    pub fn mode(&self) -> Mode {
        SCHEDULE.get(self.phase).map_or(Mode::Chase, |&(m, _)| m)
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

        // A ghost already standing where the player just arrived catches them.
        // Checking here as well as after the ghosts move is what stops a
        // head-on swap from passing straight through.
        if self.ghost_on(self.player.pos) {
            return self.lose_life();
        }

        self.advance_schedule();
        self.release_ghosts();
        if self.move_ghosts() {
            return self.lose_life();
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
                // Frightened mode lands in milestone 4; the pellet already
                // scores and clears so the board can be emptied today.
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

    /// Move every ghost. Returns whether one of them caught the player.
    fn move_ghosts(&mut self) -> bool {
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

        let mut caught = false;
        for index in 0..self.ghosts.len() {
            let ghost = self.ghosts[index];
            let target = ghost.target(mode, &self.maze, player, facing, blinky, elroy);
            let ratio = self.ghost_speed(&ghost, elroy);
            if self.ghosts[index]
                .advance(&self.maze, target, ratio)
                .contains(&player)
            {
                caught = true;
            }
        }
        caught
    }

    /// Speed ratio for one ghost this tick: tunnels slow every ghost right down,
    /// and Cruise Elroy speeds Blinky up. Expressed per player step, because one
    /// tick is one player step.
    fn ghost_speed(&self, ghost: &Ghost, elroy: bool) -> f64 {
        let base = if elroy && ghost.name == GhostName::Blinky {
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

    fn ghost_on(&self, pos: Position) -> bool {
        self.ghosts.iter().any(|g| !g.in_house && g.pos == pos)
    }

    /// Cost a life: reset the board positions, or end the game on the last one.
    fn lose_life(&mut self) -> Outcome {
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
