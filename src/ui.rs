//! Terminal rendering. This is the only module that knows about `ratatui`; it
//! reads game state and never mutates it.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use crate::game::{Game, GameState};
use crate::ghost::{Ghost, GhostName, GhostState};
use crate::maze::{Direction, Position, Tile};

/// Terminal cells are roughly twice as tall as they are wide, so each maze tile
/// is drawn two cells wide to keep it looking square.
pub const CELLS_PER_TILE: u16 = 2;

/// Rows of chrome above and below the board (HUD and controls).
const CHROME_ROWS: u16 = 2;

const WALL_COLOR: Color = Color::Blue;
const DOOR_COLOR: Color = Color::Magenta;
const PELLET_COLOR: Color = Color::White;
const PLAYER_COLOR: Color = Color::Yellow;
/// Edible. Deliberately not [`WALL_COLOR`], so a blue ghost never camouflages
/// itself against the maze.
const FRIGHTENED_COLOR: Color = Color::LightBlue;
/// The about-to-expire blink.
const FRIGHTENED_FLASH_COLOR: Color = Color::White;
const EYES_COLOR: Color = Color::Gray;

/// The arcade ghosts share one silhouette and are told apart purely by colour,
/// so we do the same rather than labelling them.
fn ghost_color(name: GhostName) -> Color {
    match name {
        GhostName::Blinky => Color::Red,
        GhostName::Pinky => Color::LightMagenta,
        GhostName::Inky => Color::Cyan,
        GhostName::Clyde => Color::LightYellow,
    }
}

/// How wide the board needs to be, in terminal cells.
pub fn required_width(game: &Game) -> u16 {
    game.maze.width() as u16 * CELLS_PER_TILE
}

/// How tall the whole UI needs to be, in terminal rows.
pub fn required_height(game: &Game) -> u16 {
    game.maze.height() as u16 + CHROME_ROWS
}

pub fn draw(frame: &mut Frame, game: &Game) {
    let area = frame.area();
    let needed = (required_width(game), required_height(game));
    if area.width < needed.0 || area.height < needed.1 {
        draw_too_small(frame, area, needed);
        return;
    }

    let [hud_area, board_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    frame.render_widget(hud(game), hud_area);
    frame.render_widget(footer(), footer_area);

    let board = centered(board_area, needed.0, game.maze.height() as u16);
    frame.render_widget(Paragraph::new(board_lines(game)), board);

    if let Some(overlay) = end_overlay(game) {
        let popup = centered(board_area, 34, 5);
        frame.render_widget(Clear, popup);
        frame.render_widget(overlay, popup);
    }
}

/// Shrink `area` to `width` x `height`, centred. Never grows past `area`.
fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn draw_too_small(frame: &mut Frame, area: Rect, needed: (u16, u16)) {
    let text = vec![
        Line::from("Terminal too small 🐝".bold()),
        Line::from(format!(
            "need {}x{}, have {}x{}",
            needed.0, needed.1, area.width, area.height
        )),
        Line::from("resize, or press q to quit"),
    ];
    frame.render_widget(Paragraph::new(text).centered(), area);
}

fn hud(game: &Game) -> Paragraph<'static> {
    let lives = if game.lives == 0 {
        "-".to_string()
    } else {
        // One Pac-Man glyph per remaining life.
        vec!["C"; game.lives as usize].join(" ")
    };

    let mut spans = vec![
        Span::styled("SCORE ", Style::new().fg(Color::DarkGray)),
        Span::styled(
            format!("{:>6}", game.score),
            Style::new().fg(Color::White).bold(),
        ),
        Span::raw("   "),
        Span::styled("LIVES ", Style::new().fg(Color::DarkGray)),
        Span::styled(lives, Style::new().fg(PLAYER_COLOR).bold()),
        Span::raw("   "),
        Span::styled("PELLETS ", Style::new().fg(Color::DarkGray)),
        Span::styled(
            game.pellets_left().to_string(),
            Style::new().fg(Color::White),
        ),
    ];

    // Only while it is running, so the HUD does not carry dead weight.
    if game.frightened() {
        let color = if game.frightened_flashing() {
            FRIGHTENED_FLASH_COLOR
        } else {
            FRIGHTENED_COLOR
        };
        spans.push(Span::raw("   "));
        spans.push(Span::styled("POWER ", Style::new().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("{:.1}s", game.frightened_seconds_left()),
            Style::new().fg(color).bold(),
        ));
    }

    Paragraph::new(Line::from(spans)).centered()
}

fn footer() -> Paragraph<'static> {
    Paragraph::new(Line::styled(
        "arrows / WASD move   ·   r restart   ·   q quit",
        Style::new().fg(Color::DarkGray),
    ))
    .centered()
}

/// The maze, one [`Line`] per tile row, with ghosts drawn over the tiles and the
/// player drawn over everything.
fn board_lines(game: &Game) -> Vec<Line<'static>> {
    (0..game.maze.height())
        .map(|y| {
            let spans = (0..game.maze.width())
                .map(|x| {
                    let pos = Position::new(x, y);
                    if pos == game.player.pos {
                        player_span(game.player.facing)
                    } else if let Some(g) = game.ghosts.iter().find(|g| g.pos == pos) {
                        // Ghosts waiting in the house are drawn too — seeing them
                        // bob in there is part of reading the game.
                        ghost_span(g, game.frightened_flashing())
                    } else {
                        tile_span(game.maze.tile(pos))
                    }
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

/// Every glyph pair below is exactly [`CELLS_PER_TILE`] cells wide and uses
/// narrow characters only, so the grid stays aligned in any terminal.
fn tile_span(tile: Tile) -> Span<'static> {
    match tile {
        Tile::Wall => Span::styled("██", Style::new().fg(WALL_COLOR)),
        Tile::Door => Span::styled("──", Style::new().fg(DOOR_COLOR)),
        Tile::Empty => Span::raw("  "),
        Tile::Pellet => Span::styled("· ", Style::new().fg(PELLET_COLOR)),
        Tile::PowerPellet => Span::styled(
            "O ",
            Style::new().fg(PELLET_COLOR).add_modifier(Modifier::BOLD),
        ),
    }
}

/// Deliberately narrow characters, for the same reason as the tiles below.
///
/// `flashing` is the game's expiry warning, so the blink is driven by the
/// frightened clock rather than by a timer of the renderer's own.
fn ghost_span(ghost: &Ghost, flashing: bool) -> Span<'static> {
    let (glyph, color) = match ghost.state {
        // Hunting: told apart by colour alone, as in the arcade.
        GhostState::Hunting => ("M ", ghost_color(ghost.name)),
        // Blue: all four look identical on purpose — you cannot tell which one
        // you are chasing.
        GhostState::Frightened if flashing => ("M ", FRIGHTENED_FLASH_COLOR),
        GhostState::Frightened => ("M ", FRIGHTENED_COLOR),
        // Eaten: just the eyes, hurrying home.
        GhostState::Returning => ("\"\"", EYES_COLOR),
    };
    Span::styled(glyph, Style::new().fg(color).add_modifier(Modifier::BOLD))
}

fn player_span(facing: Direction) -> Span<'static> {
    // Deliberately narrow characters: an ambiguous-width glyph here would
    // render double-wide in some terminals and shear the whole grid.
    let glyph = match facing {
        Direction::Right => "C ",
        Direction::Left => "Ɔ ",
        Direction::Up => "U ",
        Direction::Down => "n ",
    };
    Span::styled(
        glyph,
        Style::new().fg(PLAYER_COLOR).add_modifier(Modifier::BOLD),
    )
}

fn end_overlay(game: &Game) -> Option<Paragraph<'static>> {
    let (headline, color) = match game.state {
        GameState::Playing => return None,
        GameState::Won => ("MAZE CLEARED 🐝", Color::Green),
        GameState::GameOver => ("GAME OVER", Color::Red),
    };

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(color);
    let text = vec![
        Line::from(headline.bold()).centered(),
        Line::from(format!("score {}", game.score)).centered(),
        Line::styled("r restart   ·   q quit", Style::new().fg(Color::DarkGray)).centered(),
    ];
    Some(Paragraph::new(text).block(block))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use unicode_width::UnicodeWidthStr;

    /// Render a full frame off-screen and read it back as plain text rows.
    fn render(game: &Game, width: u16, height: u16) -> Vec<String> {
        let mut terminal =
            Terminal::new(TestBackend::new(width, height)).expect("test terminal starts");
        terminal
            .draw(|frame| draw(frame, game))
            .expect("drawing succeeds");
        let buffer = terminal.backend().buffer().clone();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn a_full_frame_renders_the_hud_the_board_and_the_controls() {
        let game = Game::new();
        let (w, h) = (required_width(&game), required_height(&game));
        let rows = render(&game, w, h);

        assert_eq!(rows.len() as u16, h);
        assert!(rows[0].contains("SCORE"), "HUD row was {:?}", rows[0]);
        assert!(rows[0].contains("PELLETS"));
        assert!(
            rows[h as usize - 1].contains("q quit"),
            "footer row was {:?}",
            rows[h as usize - 1]
        );

        // Board rows sit between the HUD and the footer.
        let top_wall = "█".repeat(w as usize);
        assert_eq!(rows[1], top_wall, "maze should open with a solid wall row");
        assert_eq!(rows[h as usize - 2], top_wall);

        // The player is on screen exactly once.
        let player = player_span(game.player.facing).content.to_string();
        let glyph = player.trim_end();
        let hits: usize = rows.iter().map(|row| row.matches(glyph).count()).sum();
        assert_eq!(hits, 1, "expected one {glyph:?} on screen, found {hits}");
    }

    #[test]
    fn a_cramped_terminal_asks_to_be_resized_instead_of_drawing_a_broken_board() {
        let game = Game::new();
        let rows = render(&game, 40, 10).join("\n");
        assert!(rows.contains("Terminal too small"), "got:\n{rows}");
        assert!(rows.contains("need 56x33"), "got:\n{rows}");
        assert!(!rows.contains('█'), "no partial board should be drawn");
    }

    #[test]
    fn the_win_overlay_is_drawn_on_top_of_the_board() {
        let mut game = Game::new();
        game.state = GameState::Won;
        let (w, h) = (required_width(&game), required_height(&game));
        let rows = render(&game, w, h).join("\n");
        assert!(rows.contains("MAZE CLEARED"), "got:\n{rows}");
        assert!(rows.contains("r restart"));
    }

    #[test]
    fn every_glyph_is_exactly_one_tile_wide() {
        let tiles = [
            Tile::Wall,
            Tile::Door,
            Tile::Empty,
            Tile::Pellet,
            Tile::PowerPellet,
        ];
        for tile in tiles {
            let span = tile_span(tile);
            assert_eq!(
                span.content.width(),
                CELLS_PER_TILE as usize,
                "{tile:?} renders {:?}, which is {} cells wide",
                span.content,
                span.content.width()
            );
        }
        for facing in Direction::ALL {
            let span = player_span(facing);
            assert_eq!(
                span.content.width(),
                CELLS_PER_TILE as usize,
                "player facing {facing:?} renders {:?}",
                span.content
            );
        }
        // Every ghost, in every state, including the expiry blink.
        for name in GhostName::ALL {
            for state in [
                GhostState::Hunting,
                GhostState::Frightened,
                GhostState::Returning,
            ] {
                for flashing in [false, true] {
                    let mut ghost = Ghost::new(name, Position::new(1, 1));
                    ghost.state = state;
                    let span = ghost_span(&ghost, flashing);
                    assert_eq!(
                        span.content.width(),
                        CELLS_PER_TILE as usize,
                        "{name:?} {state:?} flashing={flashing} renders {:?}",
                        span.content
                    );
                }
            }
        }
    }

    fn ghost_in(name: GhostName, state: GhostState) -> Ghost {
        let mut ghost = Ghost::new(name, Position::new(1, 1));
        ghost.state = state;
        ghost
    }

    #[test]
    fn a_frightened_ghost_turns_blue_and_blinks_white_before_it_expires() {
        let hunting = ghost_span(&ghost_in(GhostName::Blinky, GhostState::Hunting), false);
        let blue = ghost_span(&ghost_in(GhostName::Blinky, GhostState::Frightened), false);
        let blink = ghost_span(&ghost_in(GhostName::Blinky, GhostState::Frightened), true);

        assert_ne!(
            blue.style.fg, hunting.style.fg,
            "an edible ghost must not look like a lethal one"
        );
        assert_ne!(
            blue.style.fg,
            Some(WALL_COLOR),
            "and must not disappear into the walls"
        );
        assert_ne!(
            blink.style.fg, blue.style.fg,
            "the expiry warning has to be visible"
        );
    }

    #[test]
    fn all_four_ghosts_look_the_same_while_they_are_blue() {
        // The arcade makes them indistinguishable on purpose — you cannot tell
        // which one you are chasing.
        let spans: Vec<_> = GhostName::ALL
            .iter()
            .map(|&name| ghost_span(&ghost_in(name, GhostState::Frightened), false))
            .collect();
        for span in &spans[1..] {
            assert_eq!(span.style.fg, spans[0].style.fg);
            assert_eq!(span.content, spans[0].content);
        }
    }

    #[test]
    fn an_eaten_ghost_is_drawn_as_eyes() {
        let whole = ghost_span(&ghost_in(GhostName::Inky, GhostState::Hunting), false);
        let blue = ghost_span(&ghost_in(GhostName::Inky, GhostState::Frightened), false);
        let eyes = ghost_span(&ghost_in(GhostName::Inky, GhostState::Returning), false);

        assert_ne!(
            eyes.content, whole.content,
            "eyes must not read as a whole ghost"
        );
        assert_ne!(eyes.content, blue.content, "nor as an edible one");
    }

    #[test]
    fn the_hud_shows_the_power_timer_only_while_it_is_running() {
        let mut game = Game::new();
        let (w, h) = (required_width(&game), required_height(&game));
        assert!(
            !render(&game, w, h)[0].contains("POWER"),
            "no timer before a power pellet is eaten"
        );

        // Row 23 carries a power pellet at x=1; step onto it.
        game.player.pos = Position::new(2, 23);
        game.player.facing = Direction::Left;
        game.tick();
        assert!(game.frightened(), "the pellet should have landed");

        let row = render(&game, w, h)[0].clone();
        assert!(row.contains("POWER"), "HUD row was {row:?}");
    }

    #[test]
    fn all_four_ghosts_are_drawn_in_distinct_colours() {
        let game = Game::new();
        let lines = board_lines(&game);
        for ghost in &game.ghosts {
            let span = &lines[ghost.pos.y as usize].spans[ghost.pos.x as usize];
            assert_eq!(
                span.content,
                ghost_span(ghost, false).content,
                "{:?} should be on the board at {:?}",
                ghost.name,
                ghost.pos
            );
        }

        let colors: Vec<Color> = GhostName::ALL.iter().map(|&n| ghost_color(n)).collect();
        for (i, a) in colors.iter().enumerate() {
            for b in &colors[i + 1..] {
                assert_ne!(a, b, "ghosts must be told apart by colour");
            }
        }
    }

    #[test]
    fn the_player_is_drawn_over_a_ghost_on_the_same_tile() {
        let mut game = Game::new();
        game.ghosts[0].pos = game.player.pos;
        let lines = board_lines(&game);
        let span = &lines[game.player.pos.y as usize].spans[game.player.pos.x as usize];
        assert_eq!(span.content, player_span(game.player.facing).content);
    }

    #[test]
    fn the_board_is_one_line_per_row_and_full_width() {
        let game = Game::new();
        let lines = board_lines(&game);
        assert_eq!(lines.len(), game.maze.height() as usize);
        for line in &lines {
            assert_eq!(line.width(), required_width(&game) as usize);
        }
    }

    #[test]
    fn the_player_is_drawn_over_the_maze() {
        let game = Game::new();
        let lines = board_lines(&game);
        let row = &lines[game.player.pos.y as usize];
        let span = &row.spans[game.player.pos.x as usize];
        assert_eq!(span.content, player_span(game.player.facing).content);
    }

    #[test]
    fn centering_never_overflows_a_small_area() {
        let area = Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 4,
        };
        let inner = centered(area, 40, 40);
        assert_eq!(inner, area);
    }

    #[test]
    fn the_overlay_only_appears_once_the_game_ends() {
        let mut game = Game::new();
        assert!(end_overlay(&game).is_none());
        game.state = GameState::Won;
        assert!(end_overlay(&game).is_some());
        game.state = GameState::GameOver;
        assert!(end_overlay(&game).is_some());
    }
}
