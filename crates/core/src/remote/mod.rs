//! Another machine, sampled over SSH.
//!
//! The system's `ssh` carries one connection per machine. The commands the
//! machine already has measure it, so nothing has to be installed. Where it was
//! installed, [`serve`] runs the same collector this machine uses instead, and
//! shows exactly what a local one does. The copy there is kept the same as this
//! program's own.
//!
//! - [`Host`] is a machine to reach, and [`HostFile`] keeps the saved ones,
//! - [`aliases`] lists those an SSH configuration names,
//! - [`Connection`] reaches one and reports what becomes of it,
//! - [`askpass`] carries the questions `ssh` asks to whoever can answer,
//! - [`Route`] tells another device the way to a host, and [`authorize`] lets it
//!   sign in there,
//! - [`Carrier`] is a connection by other means than `ssh`.

pub mod askpass;
mod authorize;
mod carrier;
mod config;
pub(crate) mod connection;
mod helper;
mod host;
mod protocol;
mod route;
mod serve;
mod shell;

pub use authorize::{authorize, authorize_here, Authorized, SignIn};
pub use carrier::{Carrier, Questions, Way};
pub use config::{aliases, Alias};
pub use connection::{Connection, Event, Measure, Measuring, Ssh, Status, BOOTSTRAP};
pub use helper::{Helpers, Platform};
pub use host::{Custom, Destination, Field, Host, HostFile};
pub use protocol::{Reply, Request, PROTOCOL};
pub use route::{Hop, Route};
pub use serve::serve;
