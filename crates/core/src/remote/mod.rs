//! Another machine, sampled over SSH.
//!
//! The system's `ssh` carries one connection per machine. At its far end
//! [`serve`] runs the same collector this machine uses and streams its
//! snapshots, so a remote machine shows exactly what a local one does.
//!
//! - [`Host`] is a machine to reach, and [`HostFile`] keeps the saved ones,
//! - [`aliases`] lists those an SSH configuration names,
//! - [`Connection`] reaches one and reports what becomes of it,
//! - [`askpass`] carries the questions `ssh` asks to whoever can answer.

pub mod askpass;
mod config;
mod connection;
mod helper;
mod host;
mod protocol;
mod serve;

pub use config::{aliases, Alias};
pub use connection::{Connection, Event, Ssh, Status};
pub use helper::{Helpers, Platform};
pub use host::{Custom, Destination, Field, Host, HostFile};
pub use protocol::{Reply, Request, PROTOCOL};
pub use serve::serve;
