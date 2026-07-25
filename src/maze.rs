//! Maze data: tiles, positions, directions and ASCII tilemap parsing.
//!
//! Nothing in this module knows about the terminal. The maze is stored one cell
//! per tile; correcting for the terminal's ~2:1 cell aspect ratio is the
//! renderer's job (see `crate::ui::CELLS_PER_TILE`).

use std::error::Error;
use std::fmt;

/// The v1 maze: 28 tiles wide, 31 tall, shaped after the arcade original.
///
/// Legend: `#` wall, `.` pellet, `o` power pellet, `_` empty corridor,
/// `-` ghost-house door (ghosts pass through, the player does not),
/// `P` player start, `1`..`4` ghost start tiles.
///
/// Empty corridor is written `_` rather than a space so that no row depends on
/// trailing whitespace surviving a save. A literal space parses as empty too.
///
/// Row 14 is the tunnel row: it reaches both edges, and horizontal movement
/// wraps there because the edge tiles are not walls.
pub const STANDARD_MAZE: &str = "\
############################
#............##............#
#.####.#####.##.#####.####.#
#o####.#####.##.#####.####o#
#.####.#####.##.#####.####.#
#..........................#
#.####.##.########.##.####.#
#.####.##.########.##.####.#
#......##....##....##......#
######.#####.##.#####.######
######.#####.##.#####.######
######.##..........##.######
######.##.###--###.##.######
######.##.#______#.##.######
__________#__12__#__________
######.##.#__34__#.##.######
######.##.########.##.######
######.##..........##.######
######.#####.##.#####.######
######.#####.##.#####.######
#............##............#
#.####.#####.##.#####.####.#
#.####.#####.##.#####.####.#
#o..##.......P........##..o#
###.##.##.########.##.##.###
###.##.##.########.##.##.###
#......##....##....##......#
#.##########.##.##########.#
#.##########.##.##########.#
#..........................#
############################
";

/// What occupies a single maze tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tile {
    Wall,
    Empty,
    Pellet,
    PowerPellet,
    /// The ghost-house door. Ghosts pass; the player is blocked.
    Door,
}

impl Tile {
    /// Whether the player may occupy this tile.
    pub const fn walkable_by_player(self) -> bool {
        matches!(self, Self::Empty | Self::Pellet | Self::PowerPellet)
    }

    /// Whether a ghost may occupy this tile.
    pub const fn walkable_by_ghost(self) -> bool {
        !matches!(self, Self::Wall)
    }

    /// Whether eating this tile scores.
    pub const fn is_edible(self) -> bool {
        matches!(self, Self::Pellet | Self::PowerPellet)
    }
}

/// A tile coordinate. Signed so that off-grid arithmetic is representable
/// before it is wrapped or rejected.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

impl Position {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Direction {
    Up,
    Left,
    Down,
    Right,
}

impl Direction {
    /// Preference order for ties, per the arcade tie-break rule:
    /// up > left > down > right.
    pub const ALL: [Self; 4] = [Self::Up, Self::Left, Self::Down, Self::Right];

    pub const fn delta(self) -> (i32, i32) {
        match self {
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Down => (0, 1),
            Self::Right => (1, 0),
        }
    }

    pub const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Left => Self::Right,
            Self::Down => Self::Up,
            Self::Right => Self::Left,
        }
    }
}

/// Why an ASCII tilemap could not be turned into a [`Maze`].
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MazeError {
    Empty,
    /// Rows are not all the same width.
    Ragged {
        row: usize,
        width: usize,
        expected: usize,
    },
    UnknownChar {
        row: usize,
        col: usize,
        ch: char,
    },
    NoPlayerStart,
    MultiplePlayerStarts,
    /// A ghost index appeared twice.
    DuplicateGhost(u8),
}

impl fmt::Display for MazeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "tilemap is empty"),
            Self::Ragged {
                row,
                width,
                expected,
            } => {
                write!(f, "row {row} is {width} wide, expected {expected}")
            }
            Self::UnknownChar { row, col, ch } => {
                write!(f, "unknown tile character {ch:?} at row {row}, col {col}")
            }
            Self::NoPlayerStart => write!(f, "tilemap has no 'P' player start"),
            Self::MultiplePlayerStarts => write!(f, "tilemap has more than one 'P' player start"),
            Self::DuplicateGhost(n) => write!(f, "ghost start '{n}' appears more than once"),
        }
    }
}

impl Error for MazeError {}

/// A parsed maze: the tile grid plus the spawn points read out of the tilemap.
#[derive(Clone, Debug)]
pub struct Maze {
    width: i32,
    height: i32,
    tiles: Vec<Tile>,
    player_start: Position,
    ghost_starts: Vec<Position>,
    scatter_corners: [Position; 4],
    no_upward_turn: Vec<Position>,
}

impl Maze {
    /// Parse an ASCII tilemap. See [`STANDARD_MAZE`] for the legend.
    pub fn parse(tilemap: &str) -> Result<Self, MazeError> {
        let rows: Vec<&str> = tilemap.lines().collect();
        if rows.is_empty() || rows[0].is_empty() {
            return Err(MazeError::Empty);
        }

        let width = rows[0].chars().count();
        let mut tiles = Vec::with_capacity(width * rows.len());
        let mut player_start = None;
        // (index, position) pairs so ghosts end up ordered 1..4 regardless of
        // where they sit in the tilemap.
        let mut ghosts: Vec<(u8, Position)> = Vec::new();

        for (y, row) in rows.iter().enumerate() {
            let row_width = row.chars().count();
            if row_width != width {
                return Err(MazeError::Ragged {
                    row: y,
                    width: row_width,
                    expected: width,
                });
            }
            for (x, ch) in row.chars().enumerate() {
                let pos = Position::new(x as i32, y as i32);
                let tile = match ch {
                    '#' => Tile::Wall,
                    '.' => Tile::Pellet,
                    'o' => Tile::PowerPellet,
                    '_' | ' ' => Tile::Empty,
                    '-' => Tile::Door,
                    'P' => {
                        if player_start.replace(pos).is_some() {
                            return Err(MazeError::MultiplePlayerStarts);
                        }
                        Tile::Empty
                    }
                    '1'..='4' => {
                        let index = ch as u8 - b'0';
                        if ghosts.iter().any(|(i, _)| *i == index) {
                            return Err(MazeError::DuplicateGhost(index));
                        }
                        ghosts.push((index, pos));
                        Tile::Empty
                    }
                    _ => return Err(MazeError::UnknownChar { row: y, col: x, ch }),
                };
                tiles.push(tile);
            }
        }

        ghosts.sort_by_key(|(index, _)| *index);

        let (w, h) = (width as i32, rows.len() as i32);
        Ok(Self {
            width: w,
            height: h,
            tiles,
            player_start: player_start.ok_or(MazeError::NoPlayerStart)?,
            ghost_starts: ghosts.into_iter().map(|(_, pos)| pos).collect(),
            // The arcade corners are outside the playfield, which is fine — a
            // target tile is never required to be reachable. Derived from the
            // grid rather than hardcoded, because the original's y values are
            // for a 36-row maze and ours is shorter.
            scatter_corners: [
                Position::new(w - 3, 0),     // Blinky, top right
                Position::new(2, 0),         // Pinky, top left
                Position::new(w - 1, h - 1), // Inky, bottom right
                Position::new(0, h - 1),     // Clyde, bottom left
            ],
            // Tiles where ghosts may not turn upward. The original has two such
            // zones, but they only appear in a Dossier diagram and are specific
            // to its grid, so v1 ships without them (see RESEARCH notes). Kept
            // as data the movement rule already consults, so adding them later
            // is a tilemap concern rather than a code change.
            no_upward_turn: Vec::new(),
        })
    }

    /// The v1 maze. Panics only if [`STANDARD_MAZE`] itself is malformed, which
    /// the unit tests rule out.
    pub fn standard() -> Self {
        Self::parse(STANDARD_MAZE).expect("STANDARD_MAZE is a valid tilemap")
    }

    pub const fn width(&self) -> i32 {
        self.width
    }

    pub const fn height(&self) -> i32 {
        self.height
    }

    pub const fn player_start(&self) -> Position {
        self.player_start
    }

    pub fn ghost_starts(&self) -> &[Position] {
        &self.ghost_starts
    }

    /// The tile each ghost heads for while scattering, in `GhostName::ALL` order.
    pub const fn scatter_corners(&self) -> &[Position; 4] {
        &self.scatter_corners
    }

    /// Tiles a ghost may not leave in an upward direction.
    pub fn no_upward_turn(&self) -> &[Position] {
        &self.no_upward_turn
    }

    /// The tile at `pos`. Anything off the grid reads as [`Tile::Wall`], so
    /// callers never need their own bounds checks.
    pub fn tile(&self, pos: Position) -> Tile {
        if pos.x < 0 || pos.x >= self.width || pos.y < 0 || pos.y >= self.height {
            return Tile::Wall;
        }
        self.tiles[(pos.y * self.width + pos.x) as usize]
    }

    /// Overwrite a tile. Off-grid writes are ignored.
    pub fn set_tile(&mut self, pos: Position, tile: Tile) {
        if pos.x < 0 || pos.x >= self.width || pos.y < 0 || pos.y >= self.height {
            return;
        }
        self.tiles[(pos.y * self.width + pos.x) as usize] = tile;
    }

    /// One tile in `dir`, wrapping horizontally so tunnel rows join up.
    /// Vertical movement does not wrap; it runs into the border wall instead.
    pub fn step(&self, pos: Position, dir: Direction) -> Position {
        let (dx, dy) = dir.delta();
        Position::new((pos.x + dx).rem_euclid(self.width), pos.y + dy)
    }

    /// Whether `pos` is inside a wrap-around tunnel: on a row that reaches both
    /// edges, walled above and below. Ghosts are slowed right down in here,
    /// which is what makes tunnels the intended escape hatch.
    pub fn is_tunnel(&self, pos: Position) -> bool {
        if self.tile(pos) == Tile::Wall {
            return false;
        }
        let row_wraps = self.tile(Position::new(0, pos.y)) != Tile::Wall
            && self.tile(Position::new(self.width - 1, pos.y)) != Tile::Wall;
        row_wraps
            && self.tile(Position::new(pos.x, pos.y - 1)) == Tile::Wall
            && self.tile(Position::new(pos.x, pos.y + 1)) == Tile::Wall
    }

    /// How many scoring tiles are left on the board.
    pub fn edible_remaining(&self) -> u32 {
        self.tiles.iter().filter(|t| t.is_edible()).count() as u32
    }

    /// Every tile coordinate, row-major. Handy for rendering and for tests.
    pub fn positions(&self) -> impl Iterator<Item = Position> + '_ {
        (0..self.height).flat_map(move |y| (0..self.width).map(move |x| Position::new(x, y)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Flood fill from `start`, treating any tile that fails `passable` as
    /// solid. Used to prove the tilemap is actually connected.
    fn reachable(maze: &Maze, start: Position, passable: fn(Tile) -> bool) -> HashSet<Position> {
        let mut seen = HashSet::new();
        let mut queue = vec![start];
        seen.insert(start);
        while let Some(pos) = queue.pop() {
            for dir in Direction::ALL {
                let next = maze.step(pos, dir);
                if passable(maze.tile(next)) && seen.insert(next) {
                    queue.push(next);
                }
            }
        }
        seen
    }

    #[test]
    fn standard_maze_has_expected_dimensions() {
        let maze = Maze::standard();
        assert_eq!(maze.width(), 28);
        assert_eq!(maze.height(), 31);
    }

    #[test]
    fn standard_maze_spawn_points() {
        let maze = Maze::standard();
        assert_eq!(maze.player_start(), Position::new(13, 23));
        assert_eq!(
            maze.ghost_starts(),
            [
                Position::new(13, 14),
                Position::new(14, 14),
                Position::new(13, 15),
                Position::new(14, 15),
            ]
        );
        // Spawn markers are corridor, not food.
        assert_eq!(maze.tile(maze.player_start()), Tile::Empty);
        for &pos in maze.ghost_starts() {
            assert_eq!(maze.tile(pos), Tile::Empty);
        }
    }

    #[test]
    fn standard_maze_has_four_power_pellets_and_a_full_board() {
        let maze = Maze::standard();
        let power = maze
            .positions()
            .filter(|&p| maze.tile(p) == Tile::PowerPellet)
            .count();
        assert_eq!(power, 4, "the arcade maze has exactly four power pellets");
        assert!(
            maze.edible_remaining() > 200,
            "expected a well-stocked board, got {}",
            maze.edible_remaining()
        );
    }

    #[test]
    fn standard_maze_border_is_sealed_except_the_tunnel_row() {
        let maze = Maze::standard();
        for y in 0..maze.height() {
            let open_left = maze.tile(Position::new(0, y)) != Tile::Wall;
            let open_right = maze.tile(Position::new(maze.width() - 1, y)) != Tile::Wall;
            assert_eq!(open_left, open_right, "row {y} is open on only one side");
            assert_eq!(open_left, y == 14, "unexpected border opening on row {y}");
        }
        for x in 0..maze.width() {
            assert_eq!(maze.tile(Position::new(x, 0)), Tile::Wall);
            assert_eq!(maze.tile(Position::new(x, maze.height() - 1)), Tile::Wall);
        }
    }

    #[test]
    fn every_pellet_is_reachable_by_the_player() {
        let maze = Maze::standard();
        let open = reachable(&maze, maze.player_start(), Tile::walkable_by_player);
        let unreachable: Vec<Position> = maze
            .positions()
            .filter(|&p| maze.tile(p).is_edible() && !open.contains(&p))
            .collect();
        assert!(unreachable.is_empty(), "walled-off food at {unreachable:?}");
    }

    #[test]
    fn player_cannot_enter_the_ghost_house_but_ghosts_can_leave_it() {
        let maze = Maze::standard();
        let house = maze.ghost_starts()[0];

        let player_open = reachable(&maze, maze.player_start(), Tile::walkable_by_player);
        assert!(
            !player_open.contains(&house),
            "the door should block the player"
        );

        let ghost_open = reachable(&maze, house, Tile::walkable_by_ghost);
        assert!(
            ghost_open.contains(&maze.player_start()),
            "ghosts must be able to get out"
        );
    }

    #[test]
    fn horizontal_movement_wraps_through_the_tunnel() {
        let maze = Maze::standard();
        let left_edge = Position::new(0, 14);
        assert_eq!(maze.step(left_edge, Direction::Left), Position::new(27, 14));
        assert_eq!(
            maze.step(Position::new(27, 14), Direction::Right),
            left_edge
        );
        assert!(maze.tile(left_edge).walkable_by_player());
    }

    #[test]
    fn scatter_corners_sit_at_the_four_corners_of_this_grid() {
        let maze = Maze::standard();
        assert_eq!(
            maze.scatter_corners(),
            &[
                Position::new(25, 0),  // Blinky
                Position::new(2, 0),   // Pinky
                Position::new(27, 30), // Inky
                Position::new(0, 30),  // Clyde
            ]
        );
        // Derived from the grid, so a differently-sized tilemap still gets sane
        // corners rather than the arcade's 36-row coordinates.
        let small = Maze::parse("#####\n#P..#\n#####\n").expect("valid");
        assert_eq!(
            small.scatter_corners(),
            &[
                Position::new(2, 0),
                Position::new(2, 0),
                Position::new(4, 2),
                Position::new(0, 2),
            ]
        );
    }

    #[test]
    fn v1_declares_no_no_upward_turn_zones() {
        assert!(Maze::standard().no_upward_turn().is_empty());
    }

    #[test]
    fn the_tunnel_is_the_walled_stretch_of_the_wrap_row() {
        let maze = Maze::standard();
        // Both mouths of row 14 are tunnel.
        assert!(maze.is_tunnel(Position::new(0, 14)));
        assert!(maze.is_tunnel(Position::new(27, 14)));
        assert!(maze.is_tunnel(Position::new(5, 14)));

        // Inside the ghost house on the same row is not walled above and below.
        assert!(!maze.is_tunnel(Position::new(13, 14)));
        // Ordinary corridors elsewhere are not tunnels.
        assert!(!maze.is_tunnel(Position::new(13, 20)));
        assert!(!maze.is_tunnel(Position::new(1, 1)));
        // Walls are never tunnel.
        assert!(!maze.is_tunnel(Position::new(0, 0)));
    }

    #[test]
    fn off_grid_reads_as_wall_and_off_grid_writes_are_ignored() {
        let mut maze = Maze::standard();
        let above = Position::new(5, -1);
        assert_eq!(maze.tile(above), Tile::Wall);
        maze.set_tile(above, Tile::Pellet);
        assert_eq!(maze.tile(above), Tile::Wall);
    }

    #[test]
    fn ghost_starts_are_ordered_by_index_not_by_layout() {
        // '2' appears before '1' in reading order; parsing must still order them.
        let maze = Maze::parse("#####\n#2 1#\n# P #\n#####\n").expect("valid");
        assert_eq!(
            maze.ghost_starts(),
            [Position::new(3, 1), Position::new(1, 1)]
        );
    }

    #[test]
    fn ragged_tilemaps_are_rejected() {
        let err = Maze::parse("###\n#P#\n####\n").unwrap_err();
        assert_eq!(
            err,
            MazeError::Ragged {
                row: 2,
                width: 4,
                expected: 3
            }
        );
    }

    #[test]
    fn unknown_characters_are_rejected() {
        let err = Maze::parse("###\n#P%\n###\n").unwrap_err();
        assert_eq!(
            err,
            MazeError::UnknownChar {
                row: 1,
                col: 2,
                ch: '%'
            }
        );
    }

    #[test]
    fn a_tilemap_needs_exactly_one_player_start() {
        assert_eq!(
            Maze::parse("###\n#.#\n###\n").unwrap_err(),
            MazeError::NoPlayerStart
        );
        assert_eq!(
            Maze::parse("####\n#PP#\n####\n").unwrap_err(),
            MazeError::MultiplePlayerStarts
        );
    }

    #[test]
    fn duplicate_ghost_indices_are_rejected() {
        assert_eq!(
            Maze::parse("####\n#11#\n#P.#\n####\n").unwrap_err(),
            MazeError::DuplicateGhost(1)
        );
    }

    #[test]
    fn empty_tilemaps_are_rejected() {
        assert_eq!(Maze::parse("").unwrap_err(), MazeError::Empty);
        assert_eq!(Maze::parse("\n").unwrap_err(), MazeError::Empty);
    }
}
