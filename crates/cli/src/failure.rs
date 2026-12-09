//! Errors at the command boundary and how they exit.

use cli_command_kit::{clap, display_message, Mode};

#[derive(Debug)]
pub enum Failure {
    Usage(clap::Error),
    Output(std::io::Error),
    Other(anyhow::Error),
}

impl Failure {
    /// Text for stderr.
    pub fn message(&self, mode: Mode) -> String {
        let text = match self {
            // clap formats its own usage errors.
            Self::Usage(error) => return display_message(&error.to_string()),
            // The reader went away on purpose, as `head` does.
            Self::Output(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {
                return String::new()
            }
            Self::Output(error) => format!("cannot write output: {error}"),
            Self::Other(error) => format!("{error:#}"),
        };
        let prefix = match mode {
            Mode::Agent => "ERR:",
            Mode::Human => "[ERROR]",
        };
        display_message(&format!("{prefix} {text}\n"))
    }

    pub fn status(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Output(error) if error.kind() == std::io::ErrorKind::BrokenPipe => 0,
            Self::Output(_) | Self::Other(_) => 1,
        }
    }
}

impl From<clap::Error> for Failure {
    fn from(error: clap::Error) -> Self {
        Self::Usage(error)
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self::Output(error)
    }
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::Other(error)
    }
}
