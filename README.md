# pacman-tui

A Pac-Man-inspired maze game that runs in your terminal, written in Rust.

## Requirements

- A Rust toolchain (built and tested on 1.88.0)
- A terminal at least **56 columns × 33 rows**

> **The height is the part that catches people.** The arcade maze is 31 tile rows
> and the game draws one row per tile, so 33 rows is a hard floor — and it is
> taller than the defaults on `cmd.exe` (25 rows) and Windows Terminal (~30). If
> you get the "terminal too small" screen, **shrink the font a notch or maximise
> the window**; the screen tells you exactly how many rows you are short.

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

**V1 is complete.** Clone it, run it, learn the controls from the footer, clear
the maze or lose all three lives, restart, quit.

- [x] **1 — Runnable maze.** Terminal setup, tilemap rendering, clean exit.
- [x] **2 — Player and pellets.** Buffered-turn movement, wall collision, tunnel
      wrap, pellet and power-pellet scoring, win state.
- [x] **3 — Ghosts and lives.** Four ghosts with the arcade targeting rules,
      scatter/chase schedule, ghost-house release, collision, lives, game over.
- [x] **4 — Frightened mode.** Power pellets turn the ghosts blue and edible,
      with the doubling bounty and eyes hurrying home.
- [x] **5 — Polish.** An actionable too-small screen, the ghost bounty painted
      where you ate it, and an end panel that tells you how close you got. V1 is
      a single level, so there is no per-level difficulty ramp.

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

### Frightened mode

Eating a power pellet flips every ghost that is not already eaten: they reverse
on the spot, turn blue, slow to 50%, and become edible for six seconds. The HUD
shows the countdown, and the last two seconds blink as a warning.

- **Blue ghosts do not steer.** At each tile they draw a direction from a seeded
  PRNG and fall back through up, left, down, right if the draw is a wall. The
  arcade did the same, so a fixed seed is both authentic *and* what makes
  frightened movement reproducible in a unit test.
- **All four look identical while blue** — as in the arcade, you cannot tell
  which one you are chasing.
- **The bounty doubles:** 200, 400, 800, 1600 per energizer, resetting on the
  next one. The whole gang in one pellet is 3000 points.
- **An eaten ghost becomes eyes**, which are neither lethal nor edible, race home
  at 150% (tunnels do not slow them), and rejoin the hunt on arrival. A fresh
  power pellet does not turn eyes blue again.
- **The scatter/chase clock is paused** for the whole energizer, so frightened
  time never eats into the next chase phase.

Two numbers here are ours rather than sourced: the eyes' 150% return speed, and
the two-second blink window. The Dossier gives the frightened duration, the
speed ratio and the bounty; it does not put a figure on either of those.

The bounty is painted on the tile where you ate the ghost, for one second. Without
it the doubling combo is invisible — your score jumps from 250 to 650 and nothing
tells you that was a 400.

These rules come from Jamey Pittman's [Pac-Man Dossier][dossier], the standard
reference for the original 1980 behaviour. Two deviations worth naming: the
scatter corner tiles are derived from this maze's dimensions rather than copying
the arcade's 36-row coordinates, and the no-upward-turn zones — which appear
only in a Dossier diagram — are maze metadata that v1 leaves empty.

[dossier]: https://www.gamedeveloper.com/design/the-pac-man-dossier

### Terminal cleanup

Quitting with `q`, `Esc` or `Ctrl-C` leaves raw mode, exits the alternate screen
and restores the cursor. A **panic** also restores the terminal first: `ratatui`
installs a hook that calls `restore()` before the original hook runs
(`ratatui-0.30.2/src/init.rs:566`), and `ratatui::run` restores on the way out of
a normal return. So a crash mid-game gives you a usable shell rather than an
invisible cursor in raw mode.

## Architecture

The game rules are render-agnostic, so they are tested without a terminal:

| Module | Responsibility |
|--------|----------------|
| `src/maze.rs` | tiles, positions, directions, ASCII tilemap parsing |
| `src/ghost.rs` | ghost targeting, per-ghost state, the movement rules and the PRNG |
| `src/game.rs` | movement, eating, scoring, lives, frightened clock, win/loss state |
| `src/ui.rs` | the only module that touches `ratatui` |
| `src/main.rs` | terminal setup, input, fixed-step clock |

The maze is stored one cell per tile. Terminal cells are roughly twice as tall
as they are wide, so the renderer draws each tile two cells wide
(`ui::CELLS_PER_TILE`) to keep tiles looking square.

Ghost movement is one greedy rule shared by all four ghosts, so `ghost.rs` stays
small and the per-ghost behaviour lives entirely in the target each one picks.

## Development

```bash
cargo test                    # 125 unit tests, no terminal required
cargo run --example frame     # print one rendered frame to stdout
cargo clippy --all-targets
```

## License

MIT — see [LICENSE](LICENSE).

Pac-Man is a trademark of Bandai Namco Entertainment. This is an independent
reimplementation of the arcade mechanics with no original assets, code, art, or
sound, and is not affiliated with or endorsed by the trademark holder.
