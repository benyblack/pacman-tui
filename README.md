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

The HUD carries `SCORE`, `LIVES`, `DOTS` left on the board, `LEVEL`, and — only
while an energizer is running — a `POWER` countdown. It is sized to fit the
56-cell minimum board width, which is why the labels are terse.

## Status

**V1 is complete, and V2 milestone 1 is in.** The game no longer stops when you
clear the board: it restocks, steps the difficulty up, and keeps going until you
run out of lives.

- [x] **1 — Runnable maze.** Terminal setup, tilemap rendering, clean exit.
- [x] **2 — Player and pellets.** Buffered-turn movement, wall collision, tunnel
      wrap, pellet and power-pellet scoring, win state.
- [x] **3 — Ghosts and lives.** Four ghosts with the arcade targeting rules,
      scatter/chase schedule, ghost-house release, collision, lives, game over.
- [x] **4 — Frightened mode.** Power pellets turn the ghosts blue and edible,
      with the doubling bounty and eyes hurrying home.
- [x] **5 — Polish.** An actionable too-small screen, the ghost bounty painted
      where you ate it, and an end panel that tells you how close you got.

### V2

- [x] **1 — Levels and the difficulty ramp.** A level counter, board restock on
      clear with score and lives carried over, per-level speeds and frightened
      duration, and the READY / death / cleared beats.
- [ ] **2 — Bonus fruit.** Deferred: the research has "value rises by level
      (Table A.1)" and no table, and inventing a scoring table is worse than
      waiting for one.

### Levels and difficulty

Clearing the board restocks the same maze, keeps your score and lives, and moves
you up a level. The per-level numbers come from the Dossier speed table:

| Level | Pac-Man | Ghost | Frightened ghost | Tunnel |
|---|---|---|---|---|
| 1 | 80% | 75% | 50% | 40% |
| 2–4 | 90% | 85% | 55% | 45% |
| 5–20 | 100% | 95% | 60% | 50% |
| 21+ | 90% | 95% | — | 50% |

An energizer lasts **6s** on level 1, then 5s, 4s, 3s, **2s from level 5**, and
**0s from level 17** on. (The bands do not line up with the speed bands above,
which is why they are listed separately.)

Because one tick is one player step, the player's speed **is** the tick rate: at
level 1 the game runs at 8 steps a second and at level 5 it runs at 10, so the
whole board speeds up by a quarter. From level 17 on the energizer duration is
zero — an energizer still clears the tile and scores, but nobody turns blue,
which really is what the arcade does up there.

**Two rows in that table are clamps, not data.** The research verified levels 1–5
and the zeroes at 17/19/20+, and explicitly did not verify the frightened
duration for levels 6–16 or 18, nor the Cruise Elroy thresholds past level 1.
Rather than invent them, each unsourced level carries the last sourced value
forward — 6–16 hold level 5's 2s, and Elroy stays at 20/10 dots at every level.
Tests assert those clamps deliberately, so dropping the real Table A.1 rows in
later is a data change with no logic behind it. Levels 6–16 are known to be wrong
in *direction* (the research notes level 6 jumps back up), which makes the middle
game harder than the arcade rather than easier.

One arcade mechanic is deliberately **not** modelled: eating a dot costs Pac-Man a
frame of movement, which is what genuinely lets ghosts out-run him through a
pellet corridor from level 5. Our player moves one whole tile per tick, so adding
that needs sub-tick player movement — a bigger change than this milestone.

### The beats: READY, death, cleared

Three short interludes freeze the board and run down a clock:

- **READY!** (2s) opens every level and follows every death. A direction pressed
  during the beat is remembered and fires the moment play starts.
- **A death** (1.5s) holds the board **exactly where the ghost caught you**, with
  no panel over it. That is the whole point — it is the only way to see what went
  wrong, and once ghosts out-pace you at level 5 an instant cut reads as the game
  cheating.
- **MAZE CLEARED** (2s) shows your score and which level is next.

Those three durations are ours; the Dossier does not put figures on them. Only
the game-over panel offers `r restart` — the interludes clear themselves, so
prompting for a key there would be a lie.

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
  house. The boost is an increment on the level's ghost speed rather than an
  absolute figure, and that matters: from level 5 an ordinary ghost runs at 95%,
  so the fixed 85% that served as Elroy's first gear on level 1 would have made
  him *slower* than the ghost next to him.
- **Tunnels are the escape hatch** — ghosts crawl through them at 40% speed on
  level 1, rising to 50% by level 5. Deliberate arcade design, and still the best
  place to shake Blinky.

### Frightened mode

Eating a power pellet flips every ghost that is not already eaten: they reverse
on the spot, turn blue, slow to 50%, and become edible for six seconds **on level 1** — the
duration and both speeds shorten with the level. The HUD shows the countdown, and
the last two seconds blink as a warning.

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
only in a Dossier diagram — are maze metadata that is still left empty.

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
| `src/level.rs` | the per-level difficulty table, and which rows are clamps |
| `src/game.rs` | movement, eating, scoring, lives, frightened clock, level and interlude state |
| `src/ui.rs` | the only module that touches `ratatui` |
| `src/main.rs` | terminal setup, input, fixed-step clock |

The maze is stored one cell per tile. Terminal cells are roughly twice as tall
as they are wide, so the renderer draws each tile two cells wide
(`ui::CELLS_PER_TILE`) to keep tiles looking square.

Ghost movement is one greedy rule shared by all four ghosts, so `ghost.rs` stays
small and the per-ghost behaviour lives entirely in the target each one picks.

## Development

```bash
cargo test                    # 165 unit tests, no terminal required
cargo run --example frame     # print one rendered frame to stdout
cargo clippy --all-targets
```

## License

MIT — see [LICENSE](LICENSE).

Pac-Man is a trademark of Bandai Namco Entertainment. This is an independent
reimplementation of the arcade mechanics with no original assets, code, art, or
sound, and is not affiliated with or endorsed by the trademark holder.
