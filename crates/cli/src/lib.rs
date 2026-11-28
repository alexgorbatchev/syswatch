//! The `syswatch` command: argument parsing and text output over
//! [`syswatch_core`]. Nothing here samples or groups processes itself.

use std::ffi::OsString;
use std::io::Write;
use std::time::Duration;

use cli_command_kit::clap::{self, ArgMatches};
use cli_command_kit::{write_skill, Mode};
use syswatch_core::collect::{Collector, Probes, Snapshot};

mod command;
mod failure;
mod tree;

pub use command::{command, help_options};
pub use failure::Failure;

/// How output should read.
#[derive(Debug, Clone, Copy)]
pub struct Environment {
    pub mode: Mode,
    /// Human output may use terminal colours.
    pub color: bool,
}

/// Measure the machine over `interval`. CPU is a rate, so a single reading
/// needs a baseline: the collector takes one when it is created.
pub fn sample(interval: Duration) -> Snapshot {
    let mut collector = Collector::new(interval.as_millis() as u64, Probes::PROCESSES);
    std::thread::sleep(interval);
    collector.sample()
}

/// Parse `args` and write the result to `out`. `sample` supplies the snapshot.
pub fn run<I, T>(
    args: I,
    environment: Environment,
    sample: impl FnOnce(Duration) -> Snapshot,
    out: &mut impl Write,
) -> Result<(), Failure>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let mut root = command(environment.mode)?;
    let matches = match root.try_get_matches_from_mut(args) {
        Ok(matches) => matches,
        // Help and version are results, not errors.
        Err(error) if !error.use_stderr() => {
            write!(
                out,
                "{}",
                cli_command_kit::display_message(&error.to_string())
            )?;
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    if write_skill(&root, &matches, &help_options(), out)
        .map_err(|error| Failure::Other(error.into()))?
    {
        return Ok(());
    }
    let Some(("procs", procs)) = matches.subcommand() else {
        return Err(unhandled(&matches));
    };
    match procs.subcommand() {
        Some(("tree", tree)) => {
            let millis = *tree
                .get_one::<u64>(command::INTERVAL)
                .expect("the interval has a default");
            let snap = sample(Duration::from_millis(millis));
            Ok(tree::write(&snap, environment, out)?)
        }
        _ => Err(unhandled(procs)),
    }
}

/// clap requires a subcommand at every level, so reaching this means the
/// command tree declares one that nothing handles.
fn unhandled(matches: &ArgMatches) -> Failure {
    clap::Error::raw(
        clap::error::ErrorKind::InvalidSubcommand,
        format!("unhandled command {:?}\n", matches.subcommand_name()),
    )
    .into()
}

#[cfg(test)]
mod tests;
