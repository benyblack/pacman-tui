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
/// The score that flashes up on a ghost you just ate.
const BOUNTY_COLOR: Color = Color::LightCyan;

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

    // Over the board, under the end overlay.
    if let Some((pos, points)) = game.bounty() {
        draw_bounty(frame, board, pos, points);
    }

    if let Some(panel) = overlay(game) {
        // Sized from the panel's own text, so adding a line cannot silently
        // push it out of view. +2 for the border rows.
        //
        // Centred in the whole frame rather than in `board_area`: `centered`
        // clamps to the rectangle it is given, so a panel taller than the board
        // was being clipped to the board's height and losing lines with no
        // warning. On any board tall enough to play this lands in the same place.
        let rows = overlay_lines(game).map_or(0, |lines| lines.len() as u16) + 2;
        let popup = centered(area, 34, rows);
        frame.render_widget(Clear, popup);
        frame.render_widget(panel, popup);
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

/// How far short of `needed` this area falls, in words — "6 rows short". Empty
/// when the area is big enough.
fn shortfall(area: Rect, needed: (u16, u16)) -> String {
    let columns = needed.0.saturating_sub(area.width);
    let rows = needed.1.saturating_sub(area.height);
    let plural = |n: u16, unit: &str| {
        if n == 1 {
            format!("1 {unit}")
        } else {
            format!("{n} {unit}s")
        }
    };

    match (columns, rows) {
        (0, 0) => String::new(),
        (0, r) => format!("{} short", plural(r, "row")),
        (c, 0) => format!("{} short", plural(c, "column")),
        (c, r) => format!("{} and {} short", plural(c, "column"), plural(r, "row")),
    }
}

/// The whole too-small screen. Split out from [`draw_too_small`] so a test can
/// check the lines fit the width without going through a terminal.
///
/// Every line is kept under 40 cells: advice that gets truncated is worse than
/// no advice, and 40 columns is narrower than any terminal we still draw this
/// screen in.
fn too_small_lines(area: Rect, needed: (u16, u16)) -> Vec<Line<'static>> {
    vec![
        Line::from("Terminal too small 🐝".bold()),
        Line::from(format!(
            "need {}x{}, have {}x{}",
            needed.0, needed.1, area.width, area.height
        )),
        Line::from(shortfall(area, needed).bold()),
        Line::raw(""),
        // The lever a new player does not think of. The maze is 31 tile rows
        // tall, so on a default terminal the font size is the only way in.
        Line::from("shrink the font, or maximise"),
        Line::from("the window"),
        Line::raw(""),
        Line::styled("q to quit", Style::new().fg(Color::DarkGray)),
    ]
}

/// Where a `label_width`-wide bounty goes for a ghost eaten on tile `pos`.
/// `None` when the tile is off the board. Slid left at the right-hand edge so
/// the number is never cut in half.
fn bounty_rect(board: Rect, pos: Position, label_width: u16) -> Option<Rect> {
    if pos.x < 0 || pos.y < 0 || pos.y >= i32::from(board.height) {
        return None;
    }
    let width = label_width.min(board.width);
    // Widened to i64 first: doubling a large x would overflow the u16 the rect
    // needs, and this is a total function on an unbounded signed `Position`.
    // Slide left rather than clip — half a number is worse than a shifted one.
    let cells = i64::from(pos.x) * i64::from(CELLS_PER_TILE);
    let x = cells.min(i64::from(board.width - width)) as u16;
    Some(Rect {
        x: board.x + x,
        y: board.y + pos.y as u16,
        width,
        height: 1,
    })
}

/// Paint the score for a just-eaten ghost over the board.
fn draw_bounty(frame: &mut Frame, board: Rect, pos: Position, points: u32) {
    let label = points.to_string();
    let Some(rect) = bounty_rect(board, pos, label.len() as u16) else {
        return;
    };
    // Cleared first, so the pellets underneath do not show through the digits.
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(Line::styled(
            label,
            Style::new().fg(BOUNTY_COLOR).add_modifier(Modifier::BOLD),
        )),
        rect,
    );
}

fn draw_too_small(frame: &mut Frame, area: Rect, needed: (u16, u16)) {
    frame.render_widget(
        Paragraph::new(too_small_lines(area, needed)).centered(),
        area,
    );
}

/// Gap between HUD fields.
///
/// Two cells rather than three, and `DOTS` rather than `PELLETS`, because adding
/// `LEVEL` pushed the full HUD past the 56 cells the board itself needs — and at
/// that width the tail is silently truncated, so the power timer was the field
/// that disappeared. `the_hud_fits_the_narrowest_board_it_is_drawn_on` holds the
/// line on this.
const HUD_GAP: &str = "  ";

fn hud(game: &Game) -> Paragraph<'static> {
    let lives = if game.lives == 0 {
        "-".to_string()
    } else {
        // One Pac-Man glyph per remaining life, packed rather than spaced: the
        // two cells that separator cost are two the HUD needs at minimum width.
        "C".repeat(game.lives as usize)
    };

    let mut spans = vec![
        Span::styled("SCORE ", Style::new().fg(Color::DarkGray)),
        Span::styled(
            format!("{:>6}", game.score),
            Style::new().fg(Color::White).bold(),
        ),
        Span::raw(HUD_GAP),
        Span::styled("LIVES ", Style::new().fg(Color::DarkGray)),
        Span::styled(lives, Style::new().fg(PLAYER_COLOR).bold()),
        Span::raw(HUD_GAP),
        Span::styled("DOTS ", Style::new().fg(Color::DarkGray)),
        Span::styled(
            game.pellets_left().to_string(),
            Style::new().fg(Color::White),
        ),
        Span::raw(HUD_GAP),
        // Always shown: how far you have got is the score's other half now that
        // clearing the board no longer ends the game.
        Span::styled("LEVEL ", Style::new().fg(Color::DarkGray)),
        Span::styled(
            game.level().number.to_string(),
            Style::new().fg(Color::White).bold(),
        ),
    ];

    // Only while it is running, so the HUD does not carry dead weight.
    if game.frightened() {
        let color = if game.frightened_flashing() {
            FRIGHTENED_FLASH_COLOR
        } else {
            FRIGHTENED_COLOR
        };
        spans.push(Span::raw(HUD_GAP));
        spans.push(Span::styled("POWER ", Style::new().fg(Color::DarkGray)));
        // Whole seconds: the tenth of a second the decimal bought is noise at
        // eight frames a second, and it costs two cells the HUD does not have.
        spans.push(Span::styled(
            format!("{}s", game.frightened_seconds_left().ceil()),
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

/// The lines of whichever panel is over the board, so [`draw`] can size the
/// popup from its own content rather than a hardcoded height.
///
/// `None` while the board should be read on its own — during play, and
/// deliberately during the death pause too: a panel there would cover the tile
/// the ghost caught you on, which is the only thing that beat exists to show.
fn overlay_lines(game: &Game) -> Option<Vec<Line<'static>>> {
    let level = game.level().number;
    let mut lines = match game.state {
        GameState::Playing | GameState::Dying => return None,
        GameState::Ready => vec![
            Line::from("READY!".bold()).centered(),
            Line::styled(format!("LEVEL {level}"), Style::new().fg(Color::DarkGray)).centered(),
        ],
        GameState::LevelCleared => vec![
            // No bee here, however tempting: 🐝 is double-width, this panel has a
            // right-hand border, and centring counted it as one cell — so the
            // border and the wall behind it were pushed a column right. The rule
            // `player_span` follows for glyphs applies to bordered text too.
            Line::from("MAZE CLEARED".bold()).centered(),
            Line::from(format!("score {}", game.score)).centered(),
            Line::raw(""),
            // What comes next, rather than a restart prompt: this panel clears
            // itself and the next level is already on its way.
            Line::styled(
                format!("LEVEL {} next", level + 1),
                Style::new().fg(Color::DarkGray),
            )
            .centered(),
        ],
        GameState::GameOver => vec![
            Line::from("GAME OVER".bold()).centered(),
            Line::from(format!("score {}", game.score)).centered(),
            // How close you got is the part worth knowing; the score alone
            // does not tell you whether you nearly cleared it.
            Line::styled(
                format!("{} pellets left", game.pellets_left()),
                Style::new().fg(Color::DarkGray),
            )
            .centered(),
            Line::styled(
                format!("reached level {level}"),
                Style::new().fg(Color::DarkGray),
            )
            .centered(),
        ],
    };

    // Only the game-over panel is waiting on the player. The interludes clear
    // themselves, so offering keys there would be a lie.
    if game.state == GameState::GameOver {
        lines.push(Line::raw(""));
        lines.push(
            Line::styled("r restart   ·   q quit", Style::new().fg(Color::DarkGray)).centered(),
        );
    }
    Some(lines)
}

fn overlay(game: &Game) -> Option<Paragraph<'static>> {
    let color = match game.state {
        GameState::Playing | GameState::Dying => return None,
        GameState::Ready => PLAYER_COLOR,
        GameState::LevelCleared => Color::Green,
        GameState::GameOver => Color::Red,
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(color);
    Some(Paragraph::new(overlay_lines(game)?).block(block))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use unicode_width::UnicodeWidthStr;

    /// A fresh game already past its READY beat, so a test renders the live
    /// board rather than the beat overlay sitting on top of it.
    fn started() -> Game {
        let mut game = Game::new();
        for _ in 0..10_000 {
            if !game.state.is_interlude() {
                break;
            }
            game.tick();
        }
        assert_eq!(
            game.state,
            GameState::Playing,
            "READY beat should have ended"
        );
        game
    }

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
        let game = started();
        let (w, h) = (required_width(&game), required_height(&game));
        let rows = render(&game, w, h);

        assert_eq!(rows.len() as u16, h);
        assert!(rows[0].contains("SCORE"), "HUD row was {:?}", rows[0]);
        assert!(rows[0].contains("DOTS"));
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
        let game = started();
        let rows = render(&game, 40, 10).join("\n");
        assert!(rows.contains("Terminal too small"), "got:\n{rows}");
        assert!(rows.contains("need 56x33"), "got:\n{rows}");
        assert!(!rows.contains('█'), "no partial board should be drawn");
    }

    fn area(width: u16, height: u16) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    #[test]
    fn the_too_small_screen_names_exactly_what_is_missing() {
        // A terminal that is only short vertically should not be told about
        // columns, and vice versa — the whole point is a one-glance diagnosis.
        assert_eq!(shortfall(area(105, 27), (56, 33)), "6 rows short");
        assert_eq!(shortfall(area(40, 33), (56, 33)), "16 columns short");
        assert_eq!(
            shortfall(area(40, 10), (56, 33)),
            "16 columns and 23 rows short"
        );
        assert_eq!(
            shortfall(area(56, 33), (56, 33)),
            "",
            "an adequate terminal has no shortfall to report"
        );
    }

    #[test]
    fn one_missing_column_or_row_is_not_pluralised() {
        assert_eq!(shortfall(area(55, 33), (56, 33)), "1 column short");
        assert_eq!(shortfall(area(56, 32), (56, 33)), "1 row short");
    }

    #[test]
    fn the_too_small_screen_says_how_to_fix_it() {
        // This is the screen behnam actually hit at 105x27, and "resize" alone
        // does not tell a new player that the font size is the lever.
        let game = started();
        let rows = render(&game, 105, 27).join("\n");
        assert!(rows.contains("6 rows short"), "got:\n{rows}");
        assert!(
            rows.contains("font") && rows.contains("maximise"),
            "must name the remedy, got:\n{rows}"
        );
        assert!(rows.contains("q to quit"), "got:\n{rows}");
        assert!(!rows.contains('█'), "no partial board should be drawn");
    }

    #[test]
    fn the_remedy_line_fits_a_narrow_terminal() {
        // Truncated advice is worse than none; it has to fit the width we still
        // claim to render this screen at.
        for line in too_small_lines(area(40, 10), (56, 33)) {
            assert!(
                line.width() <= 40,
                "{:?} is {} cells wide",
                line,
                line.width()
            );
        }
    }

    #[test]
    fn the_win_overlay_is_drawn_on_top_of_the_board() {
        let mut game = started();
        game.state = GameState::LevelCleared;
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

    /// Eat the power pellet on row 23, then eat a ghost standing on the player's
    /// own tile — the player is against the left wall, so it cannot step away.
    fn after_eating_a_ghost() -> Game {
        let mut game = started();
        game.player.pos = Position::new(2, 23);
        game.player.facing = Direction::Left;
        game.player.queued = None;
        game.tick(); // onto the power pellet at (1,23); the gang turns blue

        game.ghosts[0].in_house = false;
        game.ghosts[0].state = GhostState::Frightened;
        game.ghosts[0].pos = game.player.pos;
        game.tick();
        game
    }

    /// Screen row that maze row `y` lands on: one HUD row above a board that
    /// fits exactly.
    const fn board_row(y: i32) -> usize {
        y as usize + 1
    }

    #[test]
    fn the_bounty_is_painted_on_the_board_where_the_ghost_died() {
        let game = after_eating_a_ghost();
        assert_eq!(
            game.bounty(),
            Some((Position::new(1, 23), 200)),
            "test setup should have eaten a ghost at (1,23)"
        );

        let (w, h) = (required_width(&game), required_height(&game));
        let rows = render(&game, w, h);
        let row = &rows[board_row(23)];
        assert!(
            row.contains("200"),
            "the bounty belongs on the board, row was {row:?}"
        );
    }

    #[test]
    fn a_quiet_board_carries_no_stray_digits() {
        // Guards the test above against passing on something incidental.
        let game = started();
        let (w, h) = (required_width(&game), required_height(&game));
        let rows = render(&game, w, h);
        for y in 0..game.maze.height() {
            let row = &rows[board_row(y)];
            assert!(
                !row.chars().any(char::is_numeric),
                "row {y} has digits on it: {row:?}"
            );
        }
    }

    #[test]
    fn a_bounty_against_the_right_edge_is_shifted_in_rather_than_clipped() {
        // A 28-tile board is 56 cells wide. "1600" is four of them, and the
        // far-right tile starts at cell 54, so it has to slide left to fit.
        let board = area(56, 31);
        let far_right = bounty_rect(board, Position::new(27, 23), 4).expect("on screen");
        assert_eq!(far_right.width, 4, "no digit may be dropped");
        assert_eq!(
            far_right.x + far_right.width,
            56,
            "it should sit flush to the edge, not past it"
        );

        // Anywhere with room, it starts exactly on its own tile.
        let middle = bounty_rect(board, Position::new(10, 5), 3).expect("on screen");
        assert_eq!((middle.x, middle.y, middle.width), (20, 5, 3));
    }

    #[test]
    fn a_bounty_off_the_bottom_of_the_board_is_not_drawn() {
        let board = area(56, 31);
        assert_eq!(bounty_rect(board, Position::new(4, 31), 3), None);
    }

    #[test]
    fn an_absurd_position_clamps_instead_of_overflowing() {
        // `Position` is signed and unbounded; doubling a large x to get cells
        // would overflow a u16. Nothing reachable feeds this in today, but the
        // function should be total rather than a debug-build panic waiting for
        // a future caller.
        let board = area(56, 31);
        let rect = bounty_rect(board, Position::new(40_000, 5), 4).expect("clamped on screen");
        assert_eq!(rect.x + rect.width, 56);
        assert_eq!(
            bounty_rect(board, Position::new(i32::MAX, 5), 4)
                .expect("still clamped")
                .width,
            4
        );
        assert_eq!(bounty_rect(board, Position::new(5, i32::MAX), 4), None);
    }

    #[test]
    fn the_hud_shows_the_power_timer_only_while_it_is_running() {
        let mut game = started();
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
        let game = started();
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
        let mut game = started();
        game.ghosts[0].pos = game.player.pos;
        let lines = board_lines(&game);
        let span = &lines[game.player.pos.y as usize].spans[game.player.pos.x as usize];
        assert_eq!(span.content, player_span(game.player.facing).content);
    }

    #[test]
    fn the_board_is_one_line_per_row_and_full_width() {
        let game = started();
        let lines = board_lines(&game);
        assert_eq!(lines.len(), game.maze.height() as usize);
        for line in &lines {
            assert_eq!(line.width(), required_width(&game) as usize);
        }
    }

    #[test]
    fn the_player_is_drawn_over_the_maze() {
        let game = started();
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
        let mut game = started();
        assert!(overlay(&game).is_none());
        game.state = GameState::LevelCleared;
        assert!(overlay(&game).is_some());
        game.state = GameState::GameOver;
        assert!(overlay(&game).is_some());
    }

    fn overlay_text(game: &Game) -> String {
        overlay_lines(game)
            .expect("the game has ended")
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn losing_tells_you_how_close_you_got() {
        // "GAME OVER, score 70" leaves out the thing a player actually wants to
        // know, which is how much of the board was left.
        let mut game = started();
        game.state = GameState::GameOver;
        let text = overlay_text(&game);

        assert!(text.contains("GAME OVER"), "got:\n{text}");
        assert!(
            text.contains(&game.pellets_left().to_string()),
            "must name the pellets left, got:\n{text}"
        );
        assert!(text.contains("r restart"), "got:\n{text}");
    }

    #[test]
    fn clearing_the_board_is_not_told_what_it_left_behind() {
        let mut game = started();
        game.state = GameState::LevelCleared;
        let text = overlay_text(&game);

        assert!(text.contains("MAZE CLEARED"), "got:\n{text}");
        assert!(!text.contains("left"), "nothing was left; got:\n{text}");
        // The restart prompt this used to carry is gone on purpose — clearing the
        // board now leads into the next level rather than ending the game. See
        // `a_cleared_board_does_not_offer_restart_because_it_carries_on`.
    }

    #[test]
    fn the_overlay_popup_is_tall_enough_for_its_own_text() {
        // A hardcoded popup height silently swallows any line added later.
        for state in [GameState::LevelCleared, GameState::GameOver] {
            let mut game = started();
            game.state = state;
            let lines = overlay_lines(&game).expect("ended");
            let (w, h) = (required_width(&game), required_height(&game));
            let rendered = render(&game, w, h).join("\n");
            for line in &lines {
                let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                if text.is_empty() {
                    continue;
                }
                assert!(
                    rendered.contains(text.trim()),
                    "{state:?} overlay dropped {text:?}"
                );
            }
        }
    }

    // --- v2: the level in the HUD, and the interlude overlays ---------------

    /// A game on `tilemap`, past its READY beat. Rendered wide, because the HUD
    /// is much wider than a test-sized maze and would otherwise be truncated.
    fn tiny_playing(tilemap: &str) -> Game {
        let mut game = Game::from_maze(crate::maze::Maze::parse(tilemap).expect("valid tilemap"));
        for _ in 0..10_000 {
            if !game.state.is_interlude() {
                break;
            }
            game.tick();
        }
        game
    }

    /// Wide enough for the whole HUD, tall enough for the maze plus chrome.
    fn render_wide(game: &Game) -> Vec<String> {
        render(game, 60, required_height(game))
    }

    #[test]
    fn the_hud_names_the_level() {
        let game = started();
        let hud_row = &render(&game, required_width(&game), required_height(&game))[0];
        assert!(hud_row.contains("LEVEL"), "HUD row was {hud_row:?}");
        assert!(hud_row.contains('1'), "HUD row was {hud_row:?}");
    }

    #[test]
    fn the_hud_level_climbs_when_the_board_is_cleared() {
        let mut game = tiny_playing("#####\n#P.o#\n#####\n");
        assert!(render_wide(&game)[0].contains("LEVEL 1"));

        // Clear the corridor, then sit out the cleared pause and the next beat.
        game.queue_turn(crate::maze::Direction::Right);
        for _ in 0..10_000 {
            game.tick();
            if game.level().number == 2 && !game.state.is_interlude() {
                break;
            }
        }
        assert_eq!(game.level().number, 2, "should have advanced");

        let hud_row = &render_wide(&game)[0];
        assert!(hud_row.contains("LEVEL 2"), "HUD row was {hud_row:?}");
    }

    #[test]
    fn the_ready_beat_is_announced_over_the_board() {
        let game = Game::new(); // fresh games open on the beat
        assert_eq!(game.state, GameState::Ready);
        let text = overlay_text(&game);
        assert!(text.contains("READY"), "got:\n{text}");
    }

    #[test]
    fn the_ready_overlay_names_the_level_you_are_about_to_play() {
        let game = Game::new();
        let text = overlay_text(&game);
        assert!(text.contains("LEVEL 1"), "got:\n{text}");
    }

    #[test]
    fn the_ready_overlay_does_not_offer_restart_or_quit() {
        // Those belong on a screen the game is waiting on the player at, and this
        // one clears itself.
        let game = Game::new();
        let text = overlay_text(&game);
        assert!(!text.contains("restart"), "got:\n{text}");
    }

    #[test]
    fn the_death_pause_draws_no_overlay_at_all() {
        // The frozen board *is* the feedback — a panel over it would hide the
        // tile the ghost caught you on, which is the only thing worth seeing.
        let mut game = started();
        game.state = GameState::Dying;
        assert!(
            overlay_lines(&game).is_none(),
            "the death beat must leave the board visible"
        );
    }

    #[test]
    fn a_cleared_board_says_which_level_comes_next() {
        let mut game = started();
        game.state = GameState::LevelCleared;
        let text = overlay_text(&game);

        assert!(text.contains("MAZE CLEARED"), "got:\n{text}");
        assert!(text.contains("LEVEL 2"), "got:\n{text}");
    }

    #[test]
    fn a_cleared_board_does_not_offer_restart_because_it_carries_on() {
        let mut game = started();
        game.state = GameState::LevelCleared;
        let text = overlay_text(&game);
        assert!(!text.contains("restart"), "got:\n{text}");
    }

    #[test]
    fn game_over_is_the_only_panel_that_waits_for_the_player() {
        let mut game = started();
        game.state = GameState::GameOver;
        let text = overlay_text(&game);
        assert!(text.contains("r restart"), "got:\n{text}");
        assert!(text.contains('q'), "got:\n{text}");
    }

    #[test]
    fn the_hud_fits_the_narrowest_board_it_is_drawn_on() {
        // The regression this pins: adding LEVEL pushed the HUD past the board's
        // own 56 cells, and a centred Paragraph truncates its tail silently — so
        // the field that vanished was the power timer, at exactly the moment it
        // mattered. Worst case: a six-digit score with the timer running.
        let mut game = started();
        // Seven digits: the score field pads to six, and a marathon game passes a
        // million, so the widest realistic score is one digit wider than the pad.
        game.score = 9_999_000;
        game.player.pos = Position::new(2, 23);
        game.player.facing = Direction::Left;
        game.tick(); // onto the power pellet at (1,23)
        assert!(game.frightened(), "the timer should be running");

        let width = required_width(&game);
        let hud_row = &render(&game, width, required_height(&game))[0];
        assert!(
            hud_row.contains("POWER"),
            "the timer must survive at minimum width, row was {hud_row:?}"
        );

        let used = hud_row.trim().width() as u16;
        assert!(
            used + 2 <= width,
            "leave two cells for a three-digit level: used {used} of {width} in {hud_row:?}"
        );
    }

    #[test]
    fn every_panel_fits_at_the_minimum_playable_size() {
        // The guarantee that matters: at exactly the size the game refuses to draw
        // below, no panel loses a line. Rendering a cleared board on a three-row
        // test maze showed the popup being clamped to the *board* rather than the
        // frame — harmless there only because a three-row maze is unplayable, but
        // it threw away rows the frame actually had, so the popup is now centred in
        // the frame. Every panel gained lines this milestone, which is exactly when
        // this is worth pinning.
        for state in [
            GameState::Ready,
            GameState::LevelCleared,
            GameState::GameOver,
        ] {
            let mut game = started();
            game.state = state;
            let lines = overlay_lines(&game).expect("every one of these has a panel");
            let (w, h) = (required_width(&game), required_height(&game));
            let rendered = render(&game, w, h).join(
                "
",
            );
            for line in &lines {
                let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                if text.trim().is_empty() {
                    continue;
                }
                assert!(
                    rendered.contains(text.trim()),
                    "{state:?} dropped {:?} from:
{rendered}",
                    text.trim()
                );
            }
        }
    }

    #[test]
    fn no_panel_shears_the_frame_it_is_drawn_over() {
        // The bee is double-width, and a panel whose text miscounts cells pushes
        // its own right-hand border sideways — which on a grid this dense reads as
        // the whole board tearing. Every rendered row must stay exactly the frame
        // width, for every panel.
        for state in [
            GameState::Ready,
            GameState::LevelCleared,
            GameState::GameOver,
        ] {
            let mut game = started();
            game.state = state;
            let (w, h) = (required_width(&game), required_height(&game));
            for (y, row) in render(&game, w, h).iter().enumerate() {
                assert_eq!(
                    row.width(),
                    w as usize,
                    "{state:?} row {y} is {} cells, not {w}: {row:?}",
                    row.width()
                );
            }
        }
    }
}
