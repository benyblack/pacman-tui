//! Game rules. Render-agnostic: this module has no terminal or `ratatui`
//! dependency, so every rule below is exercised by plain unit tests.

use crate::maze::{Direction, Maze, Position, Tile};

pub const PELLET_SCORE: u32 = 10;
pub const POWER_PELLET_SCORE: u32 = 50;
pub const STARTING_LIVES: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameState {
    Playing,
    Won,
    GameOver,
}

/// What a single [`Game::tick`] produced. The renderer ignores this today; it
/// exists so sound and ghost reactions have something to hang off later.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Nothing,
    AtePellet,
    AtePowerPellet,
    LevelCleared,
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
    pub score: u32,
    pub lives: u8,
    pub state: GameState,
    /// Scoring tiles left on the board. Cached so the win check is O(1).
    pellets_left: u32,
}

impl Game {
    /// A fresh game on the v1 maze.
    pub fn new() -> Self {
        Self::from_maze(Maze::standard())
    }

    pub fn from_maze(maze: Maze) -> Self {
        let pellets_left = maze.edible_remaining();
        let start = maze.player_start();
        Self {
            maze,
            player: Player {
                pos: start,
                facing: Direction::Left,
                queued: None,
            },
            score: 0,
            lives: STARTING_LIVES,
            state: GameState::Playing,
            pellets_left,
        }
    }

    pub const fn pellets_left(&self) -> u32 {
        self.pellets_left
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

        self.eat_here()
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
            _ => return Outcome::Nothing,
        };

        self.maze.set_tile(pos, Tile::Empty);
        self.pellets_left -= 1;
        if self.pellets_left == 0 {
            self.state = GameState::Won;
            return Outcome::LevelCleared;
        }
        outcome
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

    /// A three-tile corridor: player, pellet, power pellet.
    fn tiny() -> Game {
        Game::from_maze(Maze::parse("#####\n#P.o#\n#####\n").expect("valid tilemap"))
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
        let mut game = Game::new();
        // Drop the player onto the left mouth of the tunnel row and head left.
        game.player.pos = Position::new(0, 14);
        game.player.facing = Direction::Left;
        game.player.queued = None;

        game.tick();
        assert_eq!(game.player.pos, Position::new(27, 14));
    }

    #[test]
    fn restarting_restocks_the_board_and_resets_the_score() {
        let mut game = Game::new();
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
}
