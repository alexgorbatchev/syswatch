//! Questions `ssh` asks: passwords, passphrases and unknown host keys.
//!
//! `ssh` runs a program to ask each one. That program is this application
//! again, in a process that only calls [`ask`]; it reaches the one that
//! connected through a socket only this user can open. Answers are held in
//! memory until `ssh` has them.

use std::fs::Permissions;
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use serde::{Deserialize, Serialize};

use crate::collect::scrubbed;

/// Names the socket in the environment of the process that asks.
pub const SOCKET: &str = "SYSWATCH_ASKPASS";
/// How `ssh` writes what a confirmation takes.
const CHOICES: [&str; 2] = ["(yes/no/[fingerprint])", "(yes/no)"];
/// More than any question or answer.
const LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    /// Answered with yes or no rather than a secret.
    pub confirm: bool,
}

impl Question {
    /// For a secret, such as a password. `text` may be another machine's.
    pub fn secret(text: &str) -> Self {
        Self {
            text: scrubbed_lines(text),
            confirm: false,
        }
    }

    /// For a yes or no.
    pub fn confirm(text: &str) -> Self {
        Self {
            text: scrubbed_lines(text),
            confirm: true,
        }
    }

    /// `kind` is what `ssh` says it expects, when it says.
    fn new(text: &str, kind: Option<&str>) -> Self {
        // Two buttons stand in for what could be typed.
        let typed = CHOICES.iter().find_map(|choices| text.split_once(choices));
        Self {
            confirm: kind == Some("confirm") || typed.is_some(),
            text: match typed {
                Some((before, after)) => format!("{}{}", before.trim_end(), after.trim()),
                None => text.trim().to_owned(),
            },
        }
    }
}

/// A question waiting for its answer. Dropping it declines.
#[derive(Debug)]
pub struct Prompt {
    pub question: Question,
    answer: Sender<String>,
}

impl Prompt {
    pub(super) fn new(question: Question, answer: Sender<String>) -> Self {
        Self { question, answer }
    }

    pub fn answer(self, text: impl Into<String>) {
        // A connection that ended meanwhile no longer wants it.
        let _ = self.answer.try_send(text.into());
    }
}

/// Listens for questions until dropped.
pub struct Listener {
    directory: tempfile::TempDir,
    stopped: Arc<AtomicBool>,
}

impl Listener {
    /// Calls `on_prompt` with every question, from a thread of its own.
    pub fn new(on_prompt: impl Fn(Prompt) + Clone + Send + 'static) -> io::Result<Self> {
        // Only this user may enter it, whatever the umask.
        let directory = tempfile::Builder::new()
            .prefix("syswatch-")
            .permissions(Permissions::from_mode(0o700))
            .tempdir()?;
        let listener = UnixListener::bind(directory.path().join("ask"))?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let (Ok(stream), on_prompt) = (stream, on_prompt.clone()) else {
                    return;
                };
                std::thread::spawn(move || relay(stream, on_prompt));
            }
        });
        Ok(Self { directory, stopped })
    }

    pub fn socket(&self) -> PathBuf {
        self.directory.path().join("ask")
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wake the thread so it sees that.
        let _ = UnixStream::connect(self.socket());
    }
}

/// Pass on one question and its answer. Closing without one declines.
fn relay(mut stream: UnixStream, on_prompt: impl Fn(Prompt)) {
    let mut text = Vec::new();
    if (&stream).take(LIMIT).read_to_end(&mut text).is_err() {
        return;
    }
    let Ok(question) = serde_json::from_slice::<Question>(&text) else {
        return;
    };
    let (answer, answers): (_, Receiver<String>) = async_channel::bounded(1);
    let question = Question {
        text: scrubbed_lines(&question.text),
        ..question
    };
    on_prompt(Prompt::new(question, answer));
    if let Ok(answer) = answers.recv_blocking() {
        let _ = serde_json::to_writer(&mut stream, &answer);
    }
}

/// Text from elsewhere that may have several lines.
pub(super) fn scrubbed_lines(text: &str) -> String {
    let lines = text.lines().map(|line| scrubbed(line.to_owned()));
    lines.collect::<Vec<_>>().join("\n")
}

/// Ask the application listening at `socket`. `None` when it declines or is
/// gone.
pub fn ask(socket: &Path, text: &str, kind: Option<&str>) -> io::Result<Option<String>> {
    let mut stream = UnixStream::connect(socket)?;
    serde_json::to_writer(&mut stream, &Question::new(text, kind))?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = Vec::new();
    stream.take(LIMIT).read_to_end(&mut answer)?;
    if answer.is_empty() {
        return Ok(None);
    }
    Ok(serde_json::from_slice(&answer).map(Some)?)
}

/// Run as the program `ssh` asks through, if that is what started this process:
/// print the answer, or fail to decline.
pub fn run(
    socket: Option<&Path>,
    question: Option<&str>,
    kind: Option<&str>,
    out: &mut impl Write,
) -> Option<io::Result<bool>> {
    let socket = socket?;
    Some(ask(socket, question.unwrap_or_default(), kind).and_then(
        |answer| match answer.as_deref() {
            // `ssh-agent` goes by the exit status alone.
            Some("no") if Question::new(question.unwrap_or_default(), kind).confirm => Ok(false),
            Some(answer) => writeln!(out, "{answer}").map(|()| true),
            None => Ok(false),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen() -> (Listener, Receiver<Prompt>) {
        let (tx, rx) = async_channel::unbounded();
        let listener = Listener::new(move |prompt| {
            let _ = tx.try_send(prompt);
        });
        (listener.unwrap(), rx)
    }

    fn asking(
        socket: PathBuf,
        text: &'static str,
        kind: Option<&'static str>,
    ) -> std::thread::JoinHandle<(bool, String)> {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let given = run(Some(&socket), Some(text), kind, &mut out).unwrap();
            (given.unwrap(), String::from_utf8(out).unwrap())
        })
    }

    #[test]
    fn an_answer_reaches_whoever_asked() {
        let (listener, prompts) = listen();
        let asked = asking(listener.socket(), "me@host's password: ", None);
        let prompt = prompts.recv_blocking().unwrap();
        assert_eq!(prompt.question.text, "me@host's password:");
        assert!(!prompt.question.confirm);
        prompt.answer("pä ss");
        assert_eq!(asked.join().unwrap(), (true, "pä ss\n".into()));
    }

    #[test]
    fn a_dropped_question_is_declined() {
        let (listener, prompts) = listen();
        let asked = asking(listener.socket(), "Password:", None);
        drop(prompts.recv_blocking().unwrap());
        assert_eq!(asked.join().unwrap(), (false, String::new()));
    }

    #[test]
    fn confirmations_are_told_from_secrets() {
        let (listener, prompts) = listen();
        let host_key = "Are you sure you want to continue connecting (yes/no/[fingerprint])?";
        for (text, kind, answer, given) in [
            (host_key, None, "yes", true),
            (host_key, None, "no", false),
            ("Allow use of key?", Some("confirm"), "no", false),
        ] {
            let asked = asking(listener.socket(), text, kind);
            let prompt = prompts.recv_blocking().unwrap();
            assert!(prompt.question.confirm, "{text}");
            assert!(!prompt.question.text.contains("yes"), "{text}");
            assert!(prompt.question.text.ends_with('?'), "{text}");
            prompt.answer(answer);
            assert_eq!(asked.join().unwrap().0, given);
        }
        // A password may be that word.
        let asked = asking(listener.socket(), "Password:", None);
        prompts.recv_blocking().unwrap().answer("no");
        assert_eq!(asked.join().unwrap(), (true, "no\n".into()));
    }

    #[test]
    fn a_question_cannot_carry_control_characters() {
        let (listener, prompts) = listen();
        let _asked = asking(listener.socket(), "a\u{1b}[2Jb\r\nsure?", None);
        let question = prompts.recv_blocking().unwrap().question;
        assert_eq!(question.text, "a·[2Jb\nsure?");
    }

    #[test]
    fn the_socket_is_private_and_goes_with_its_listener() {
        let (listener, prompts) = listen();
        let socket = listener.socket();
        let mode = std::fs::metadata(socket.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
        // Noise is no question.
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(b"noise").unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        assert!(answer.is_empty());
        drop(listener);
        assert!(!socket.exists());
        assert!(ask(&socket, "?", None).is_err());
        assert!(prompts.try_recv().is_err());
    }

    #[test]
    fn without_a_socket_this_is_another_program() {
        assert!(run(None, None, None, &mut Vec::new()).is_none());
    }
}
