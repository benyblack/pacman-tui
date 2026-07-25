//! A Pac-Man-inspired terminal game.
//!
//! The crate is split so the rules can be tested without a terminal:
//!
//! - [`maze`] — tiles, positions, directions, ASCII tilemap parsing
//! - [`ghost`] — ghost targeting and the shared movement rule
//! - [`game`] — movement, eating, scoring, win/loss state
//! - [`ui`] — the only module that touches `ratatui`
//!
//! The binary in `main.rs` owns terminal setup, input and the fixed-step clock.

pub mod game;
pub mod ghost;
pub mod level;
pub mod maze;
pub mod ui;
