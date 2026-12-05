//! Everything syswatch knows that does not depend on how it is shown.
//!
//! - [`collect`] samples the machine into [`collect::Snapshot`]s,
//! - [`process_tree`] groups a snapshot's processes by project and tool,
//! - [`remote`] samples another machine over SSH, and [`signal`] ends
//!   processes,
//! - [`history`] keeps the series graphs draw, and [`recording`] whole moments,
//! - [`config`] is what people set,
//! - [`procs`] and [`panels`] turn those into presentation models: labels,
//!   tones and series a frontend lays out without further arithmetic.
//!
//! Models carry semantic [`tone::Tone`]s rather than colours, so the GUI and
//! the CLI resolve them against their own palettes.

pub mod axis;
pub mod collect;
pub mod config;
pub mod disk_space;
pub mod finder;
pub mod fleet;
pub mod folds;
pub mod format;
pub mod history;
pub mod order;
pub mod panels;
pub mod process_activity;
pub mod process_tree;
pub mod procs;
pub mod recording;
pub mod remote;
pub mod row_history;
pub mod series;
pub mod sessions;
pub mod shortcuts;
pub mod signal;
pub mod tiers;
pub mod tone;
