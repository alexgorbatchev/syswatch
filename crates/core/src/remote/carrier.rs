//! What carries a connection: the system's `ssh`, or whatever else takes a
//! command to the other machine and its output back.

use std::io::{self, Read, Write};
use std::process::{Child, ExitStatus};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use async_channel::{Receiver, Sender};

use super::askpass::{Prompt, Question};
use super::connection::Event;

/// A command running on another machine.
pub struct Carrier {
    pub input: Box<dyn Write + Send>,
    /// Ends when the command does, or the way there.
    pub output: Box<dyn Read + Send>,
    /// What goes wrong, in lines of text.
    pub problems: Box<dyn Read + Send>,
    pub way: Box<dyn Way>,
}

/// The way to the other machine.
pub trait Way: Send + Sync {
    /// Have it end.
    fn end(&self);

    /// Wait until it has ended. The command's status, where it is known.
    fn wait(&self) -> Option<i32>;
}

impl Carrier {
    /// A process with its three streams piped.
    pub(super) fn process(mut child: Child) -> Self {
        Self {
            input: Box::new(child.stdin.take().expect("stdin is piped")),
            output: Box::new(child.stdout.take().expect("stdout is piped")),
            problems: Box::new(child.stderr.take().expect("stderr is piped")),
            way: Box::new(Process(Mutex::new(child))),
        }
    }
}

struct Process(Mutex<Child>);

impl Process {
    fn try_wait(&self) -> io::Result<Option<ExitStatus>> {
        let mut child = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        child.try_wait()
    }
}

impl Way for Process {
    fn end(&self) {
        let mut child = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = child.kill();
    }

    /// Without holding it, so that it can always be ended.
    fn wait(&self) -> Option<i32> {
        loop {
            match self.try_wait() {
                Ok(Some(status)) => return status.code(),
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(_) => return None,
            }
        }
    }
}

/// Where a way asks what it has to know of people.
#[derive(Clone)]
pub struct Questions(pub(super) Sender<Event>);

impl Questions {
    /// Ask. What comes is the answer; nothing comes where that was declined.
    pub fn ask(&self, question: Question) -> Receiver<String> {
        let (answer, answers) = async_channel::bounded(1);
        let prompt = Prompt::new(question, answer);
        // Nobody may be left to answer.
        let _ = self.0.try_send(Event::Prompt(prompt));
        answers
    }
}
