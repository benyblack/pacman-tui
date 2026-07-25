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

Playable and hostile: you can move through the maze, eat pellets, score, clear
the board — and get eaten.

- [x] **1 — Runnable maze.** Terminal setup, tilemap rendering, clean exit.
- [x] **2 — Player and pellets.** Buffered-turn movement, wall collision, tunnel
      wrap, pellet and power-pellet scoring, win state.
- [x] **3 — Ghosts and lives.** Four ghosts with the arcade targeting rules,
      scatter/chase schedule, ghost-house release, collision, lives, game over.
- [ ] **4 — Frightened mode.** Power pellets turn the tables.
- [ ] **5 — Polish.** Level speed-up and display refinements.

Power pellets score but do not yet frighten the ghosts — that is milestone 4.

### How the ghosts behave

There is no pathfinding. All four run the same greedy rule — at each tile, take
whichever non-reverse direction lands closest to *their own* target tile, ties
breaking up > left > down > right. Only the target differs, and that is the
whole personality system:

| Ghost | Colour | Chase target |
|-------|--------|--------------|
| Blinky | red | the player's tile |
| Pinky | pink | 4 tiles ahead of the player |
| Inky | cyan | the tile 2 ahead of the player, with the vector from Blinky to it doubled |
| Clyde | orange | the player if further than 8 tiles, else his own corner |

Details worth knowing:

- **The original's overflow bug is reproduced deliberately.** Facing up, Pinky's
  and Inky's lookahead shifts left as well as up. A correct Pinky is a worse
  game — turning up into her face is supposed to break the ambush.
- **Levels open in scatter, not chase**, and every mode change forces all ghosts
  to reverse.
- **Ghosts leave the house on a dot counter** (Inky at 30, Clyde at 60), with a
  4-second failsafe so a player who stops eating cannot stall them.
- **Cruise Elroy:** below 20 dots remaining Blinky speeds up and keeps hunting
  through scatter phases; again below 10. Suspended while any ghost is in the
  house.
- **Tunnels are the escape hatch** — ghosts crawl through them at 40% speed.

Rules and sourcing live in `../../RESEARCH/PACMAN_GHOST_AI.md`. Scatter corners
and the no-upward-turn zones are maze metadata rather than constants; v1 ships
with no restricted zones.

## Architecture

The game rules are render-agnostic, so they are tested without a terminal:

| Module | Responsibility |
|--------|----------------|
| `src/maze.rs` | tiles, positions, directions, ASCII tilemap parsing |
| `src/ghost.rs` | ghost targeting and the shared movement rule |
| `src/game.rs` | movement, eating, scoring, lives, win/loss state |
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
cargo test                    # 73 unit tests, no terminal required
cargo run --example frame     # print one rendered frame to stdout
cargo clippy --all-targets
```
