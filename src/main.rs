//! Terminal setup, input handling and the fixed-step game clock.

use std::io;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::DefaultTerminal;

use pacman_tui::game::Game;
use pacman_tui::maze::Direction;
use pacman_tui::ui;

/// How long the player spends on one tile at this level's speed. The speeds
/// themselves live in the game module, because the scatter/chase clock is
/// measured in these steps too.
///
/// Re-read every loop rather than sampled once: the player speeds up with the
/// level, so a step length cached at startup would keep level 1's pace forever.
fn player_step(game: &Game) -> Duration {
    Duration::from_secs_f64(1.0 / game.steps_per_second())
}

fn main() -> io::Result<()> {
    ratatui::run(run)
}

fn run(terminal: &mut DefaultTerminal) -> io::Result<()> {
    let mut game = Game::new();
    let mut next_step = Instant::now() + player_step(&game);

    loop {
        terminal.draw(|frame| ui::draw(frame, &game))?;

        // Block on input only until the next scheduled step, so input feels
        // immediate while the game advances on a steady clock.
        let timeout = next_step.saturating_duration_since(Instant::now());
        if event::poll(timeout)? {
            if let Event::Key(key) = event::read()? {
                // Windows reports key releases as well as presses.
                if key.kind == KeyEventKind::Press {
                    match handle_key(key) {
                        Action::Quit => return Ok(()),
                        Action::Restart => {
                            game.restart();
                            next_step = Instant::now() + player_step(&game);
                        }
                        Action::Turn(dir) => game.queue_turn(dir),
                        Action::Ignore => {}
                    }
                }
            }
        }

        let now = Instant::now();
        if now >= next_step {
            game.tick();
            // Reschedule from now rather than accumulating, so a stalled
            // terminal cannot bank up a burst of catch-up moves. Read *after*
            // the tick, because the tick is what can change the level, and with
            // it the step length.
            next_step = now + player_step(&game);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Quit,
    Restart,
    Turn(Direction),
    Ignore,
}

fn handle_key(key: KeyEvent) -> Action {
    match key.code {
        KeyCode::Char('c' | 'C') if key.modifiers.contains(KeyModifiers::CONTROL) => Action::Quit,
        KeyCode::Char('q' | 'Q') | KeyCode::Esc => Action::Quit,
        KeyCode::Char('r' | 'R') => Action::Restart,
        KeyCode::Up | KeyCode::Char('w' | 'W') => Action::Turn(Direction::Up),
        KeyCode::Left | KeyCode::Char('a' | 'A') => Action::Turn(Direction::Left),
        KeyCode::Down | KeyCode::Char('s' | 'S') => Action::Turn(Direction::Down),
        KeyCode::Right | KeyCode::Char('d' | 'D') => Action::Turn(Direction::Right),
        _ => Action::Ignore,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> Action {
        handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn press_char(ch: char) -> Action {
        press(KeyCode::Char(ch))
    }

    #[test]
    fn arrows_and_wasd_map_to_the_same_turns() {
        let pairs = [
            (KeyCode::Up, ['w', 'W'], Direction::Up),
            (KeyCode::Left, ['a', 'A'], Direction::Left),
            (KeyCode::Down, ['s', 'S'], Direction::Down),
            (KeyCode::Right, ['d', 'D'], Direction::Right),
        ];
        for (arrow, letters, dir) in pairs {
            assert_eq!(press(arrow), Action::Turn(dir), "arrow {arrow:?}");
            for ch in letters {
                assert_eq!(press_char(ch), Action::Turn(dir), "letter {ch:?}");
            }
        }
    }

    #[test]
    fn quit_and_restart_keys_are_recognised_in_either_case() {
        for ch in ['q', 'Q'] {
            assert_eq!(press_char(ch), Action::Quit);
        }
        assert_eq!(press(KeyCode::Esc), Action::Quit);
        for ch in ['r', 'R'] {
            assert_eq!(press_char(ch), Action::Restart);
        }
    }

    #[test]
    fn ctrl_c_quits_but_a_bare_c_does_not() {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(handle_key(ctrl_c), Action::Quit);
        // A plain 'c' is not a control, and must not be mistaken for one.
        assert_eq!(press_char('c'), Action::Ignore);
    }

    #[test]
    fn unmapped_keys_are_ignored() {
        for code in [KeyCode::Enter, KeyCode::Tab, KeyCode::Char('z')] {
            assert_eq!(press(code), Action::Ignore, "{code:?}");
        }
    }

    #[test]
    fn the_step_length_matches_the_level_one_speed() {
        // 10 tiles/sec base at 80% => 8 tiles/sec => 125ms per tile.
        assert_eq!(player_step(&Game::new()), Duration::from_millis(125));
    }

    #[test]
    fn the_step_shortens_as_the_level_speeds_up() {
        // The whole per-level speed ramp reaches the player through this one
        // number. A step length sampled once at startup would strand the game at
        // level 1's pace no matter what the table said.
        let mut game = Game::from_maze(
            pacman_tui::maze::Maze::parse("#####\n#P.o#\n#####\n").expect("valid tilemap"),
        );
        let level_one = player_step(&game);

        for _ in 0..10_000 {
            if game.level().number == 5 {
                break;
            }
            game.queue_turn(Direction::Right);
            game.tick();
        }
        assert_eq!(game.level().number, 5, "should have reached level 5");

        let level_five = player_step(&game);
        assert!(
            level_five < level_one,
            "level 5 should tick faster: {level_five:?} vs {level_one:?}"
        );
    }
}
