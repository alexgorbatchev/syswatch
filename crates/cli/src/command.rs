//! The command tree and its help metadata.

use cli_command_kit::clap::{value_parser, Arg, Command};
use cli_command_kit::{setup, HelpOptions, Mode, QuickstartItem, SkillSource, TechInfo};
use syswatch_core::collect::worker::{MAX_TICK_MS, MIN_TICK_MS};

use crate::Failure;

pub const INTERVAL: &str = "interval";

/// The full command tree with help screens installed for `mode`.
pub fn command(mode: Mode) -> Result<Command, Failure> {
    setup(tree(), mode, &help_options()).map_err(|error| Failure::Other(error.into()))
}

fn tree() -> Command {
    Command::new("syswatch")
        .about("See which projects and tools are using this computer")
        .version(env!("CARGO_PKG_VERSION"))
        .subcommand_required(true)
        .arg_required_else_help(true)
        .subcommand(
            Command::new("procs")
                .about("Running programs, grouped by project")
                .subcommand_required(true)
                .arg_required_else_help(true)
                .subcommand(
                    Command::new("tree")
                        .about("Show every project, tool and program with its CPU and memory use")
                        .arg(
                            Arg::new(INTERVAL)
                                .long(INTERVAL)
                                .value_name("MS")
                                .help("How long to measure CPU use, in milliseconds")
                                .value_parser(value_parser!(u64).range(MIN_TICK_MS..=MAX_TICK_MS))
                                .default_value("1000"),
                        ),
                ),
        )
}

pub fn help_options() -> HelpOptions {
    let mut options = HelpOptions {
        skill: SkillSource::new("alexgorbatchev/syswatch", "main").ok(),
        ..Default::default()
    };
    options.catalog.insert(
        "syswatch procs tree".into(),
        TechInfo {
            summary: "Print the Dense process tree with every branch expanded".into(),
            description:
                "Rows are repository or directory, checkout, tool, helper and PID. CPU is \
                          a share of the whole machine measured over the interval; memory is \
                          resident memory summed over the row. Read-only."
                    .into(),
            quickstart: vec![QuickstartItem {
                command: "AGENT=1 syswatch procs tree".into(),
                comment: "one compact line per row".into(),
            }],
            ..Default::default()
        },
    );
    options
}
