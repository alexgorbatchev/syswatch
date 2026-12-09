//! The command tree and its help metadata.

use cli_command_kit::clap::{value_parser, Arg, ArgAction, Command};
use cli_command_kit::{setup, HelpOptions, Mode, QuickstartItem, SkillSource, TechInfo};
use syswatch_core::collect::{MAX_TICK_MS, MIN_TICK_MS};
use syswatch_core::remote::PROTOCOL;

use crate::Failure;

pub const INTERVAL: &str = "interval";
pub const PROTOCOL_ARG: &str = "protocol";
pub const CHECK: &str = "check";
pub const ADDRESS: &str = "address";
pub const SSH_PORT: &str = "ssh-port";
pub const LET_IN: &str = "let-in";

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
                        .arg(interval("How long to measure CPU use, in milliseconds")),
                ),
        )
        .subcommand(
            Command::new("serve")
                .about("Let the app on another computer watch this one")
                .arg(interval("How often to measure, in milliseconds"))
                .arg(
                    Arg::new(PROTOCOL_ARG)
                        .long(PROTOCOL_ARG)
                        .value_name("VERSION")
                        .help("The protocol the app speaks")
                        .value_parser(
                            value_parser!(u32).range(i64::from(PROTOCOL)..=i64::from(PROTOCOL)),
                        ),
                )
                .arg(
                    Arg::new(CHECK)
                        .long(CHECK)
                        .help("Only tell whether the protocol is spoken")
                        .action(ArgAction::SetTrue),
                ),
        )
        .subcommand(
            Command::new("phone")
                .about("Hand this computer and its saved hosts to the phone app")
                .arg(
                    Arg::new(ADDRESS)
                        .long(ADDRESS)
                        .value_name("HOST")
                        .help("Where the phone reaches this computer [default: its own address]"),
                )
                .arg(
                    Arg::new(SSH_PORT)
                        .long(SSH_PORT)
                        .value_name("PORT")
                        .help("The port of this computer's SSH server")
                        .value_parser(value_parser!(u16).range(1..))
                        .default_value("22"),
                )
                .arg(
                    Arg::new(LET_IN)
                        .long(LET_IN)
                        .help("Let the phone sign in without asking")
                        .action(ArgAction::SetTrue),
                ),
        )
}

fn interval(help: &'static str) -> Arg {
    Arg::new(INTERVAL)
        .long(INTERVAL)
        .value_name("MS")
        .help(help)
        .value_parser(value_parser!(u64).range(MIN_TICK_MS..=MAX_TICK_MS))
        .default_value("1000")
}

pub fn help_options() -> HelpOptions {
    let mut options = HelpOptions {
        skill: SkillSource::new("alexgorbatchev/syswatch", "main").ok(),
        ..Default::default()
    };
    options.catalog.insert(
        "syswatch procs tree".into(),
        TechInfo {
            summary: "Print the process tree with every branch expanded".into(),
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
    options.catalog.insert(
        "syswatch serve".into(),
        TechInfo {
            summary: "Stream samples to the app over SSH".into(),
            description: "The app starts this at the far end of an SSH connection. It writes one \
                          JSON object per line to standard output, reads requests from standard \
                          input and exits when that ends. A request can pause sampling or signal \
                          processes of the connecting user."
                .into(),
            quickstart: vec![QuickstartItem {
                command: "AGENT=1 syswatch serve --check".into(),
                comment: "exit status 0 when the protocol is spoken".into(),
            }],
            ..Default::default()
        },
    );
    options.catalog.insert(
        "syswatch phone".into(),
        TechInfo {
            summary: "Pair the phone app with this computer".into(),
            description: "Shows a code and listens on port 7227, or another it tells, until a \
                          phone that was told the code takes this computer and the hosts saved \
                          here. Then, when agreed or with --let-in, adds the phone's key to \
                          ~/.ssh/authorized_keys here and on those hosts, restricted to \
                          running commands."
                .into(),
            quickstart: vec![QuickstartItem {
                command: "AGENT=1 syswatch phone --let-in".into(),
                comment: "prints the code, then what became of each host".into(),
            }],
            ..Default::default()
        },
    );
    options
}
