//! Print one rendered frame to stdout, no terminal takeover.
//!
//! Useful for pasting the board into a message or the README, and for eyeballing
//! the layout without playing: `cargo run --example frame`.

use pacman_tui::game::Game;
use pacman_tui::ui;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn main() {
    let game = Game::new();
    let (width, height) = (ui::required_width(&game), ui::required_height(&game));
    // Drawing to the in-memory backend cannot fail, so there is nothing to
    // handle here.
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &game)).unwrap();

    let buffer = terminal.backend().buffer().clone();
    for y in 0..buffer.area.height {
        let row: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        println!("{}", row.trim_end());
    }
}
