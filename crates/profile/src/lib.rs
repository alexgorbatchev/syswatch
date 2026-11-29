//! What SysWatch costs while nobody touches it, and the most it may.
//!
//! - [`meter`] measures a thread's CPU time and allocations, and how fast this
//!   computer is, so that a budget means the same on each,
//! - [`machine`] makes up a machine, the same one every time,
//! - [`work`] is what the app does again and again, and its budgets,
//! - [`report`] compares the two.

pub mod machine;
pub mod meter;
pub mod report;
pub mod work;

#[global_allocator]
static ALLOCATOR: meter::Counting = meter::Counting;
