use std::io::{BufReader, IsTerminal, Write};
use std::process::ExitCode;

use syswatch_cli::phone::Here;
use syswatch_cli::{run, sample, Environment, Failure};

fn main() -> ExitCode {
    let environment = Environment {
        mode: cli_command_kit::Mode::from_env(),
        color: std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
    };
    let mut stdout = std::io::stdout().lock();
    let input = BufReader::new(std::io::stdin());
    let here = Here::of_this_computer;
    let result = run(
        std::env::args_os(),
        environment,
        sample,
        here,
        input,
        &mut stdout,
    )
    .and_then(|()| stdout.flush().map_err(Failure::from));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprint!("{}", failure.message(environment.mode));
            ExitCode::from(failure.status())
        }
    }
}
