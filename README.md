# pacman-tui

A Pac-Man-inspired maze game that runs in your terminal, written in Rust.

## Requirements

- A Rust toolchain (built and tested on 1.88.0)
- A terminal at least **56 columns × 33 rows**; the game asks to be resized rather than drawing a broken board

## Run

```bash
cargo run
```

## Controls

| Key | Action |
|-----|--------|
| arrow keys / `WASD` | move |
| `r` | restart |
| `q` / `Esc` / `Ctrl-C` | quit |

Turns are buffered: press a direction slightly before the opening and the turn
fires as soon as it is legal, like the arcade original.

## Status

Playable: you can move through the maze, eat pellets and power pellets, score,
clear the board, and restart.

- [x] **1 — Runnable maze.** Terminal setup, tilemap rendering, clean exit.
- [x] **2 — Player and pellets.** Buffered-turn movement, wall collision, tunnel
      wrap, pellet and power-pellet scoring, win state.
- [ ] **3 — Ghosts and lives.** Ghost movement and player collision.
- [ ] **4 — Frightened mode.** Power pellets turn the tables.
- [ ] **5 — Polish.** Level speed-up and display refinements.

Ghosts do not move yet, so the board can currently be cleared unopposed.

## Architecture

The game rules are render-agnostic, so they are tested without a terminal:

| Module | Responsibility |
|--------|----------------|
| `src/maze.rs` | tiles, positions, directions, ASCII tilemap parsing |
| `src/game.rs` | movement, eating, scoring, win/loss state |
| `src/ui.rs` | the only module that touches `ratatui` |
| `src/main.rs` | terminal setup, input, fixed-step clock |

The maze is stored one cell per tile. Terminal cells are roughly twice as tall
as they are wide, so the renderer draws each tile two cells wide
(`ui::CELLS_PER_TILE`) to keep tiles looking square.

Ghost behaviour will follow the sourced arcade rules in
`../../RESEARCH/PACMAN_GHOST_AI.md`; the scope for v1 is in
`../../PLANS/PACMAN.md`.

## Development

```bash
cargo test                    # 38 unit tests, no terminal required
cargo run --example frame     # print one rendered frame to stdout
cargo clippy --all-targets
```
