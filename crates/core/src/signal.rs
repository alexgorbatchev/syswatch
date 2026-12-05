//! Ending processes, and sending them other signals.

pub mod labels;
pub mod termination;

use std::collections::HashMap;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// How far the same process's start time may differ between two readings: it is
/// derived from the boot time, which moves when the clock is adjusted.
const START_TOLERANCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    /// Ask it to exit.
    Terminate,
    /// End it without asking.
    Kill,
    /// Ask it to stop what it is doing, as Ctrl-C does.
    Interrupt,
    /// Tell it that its terminal closed.
    HangUp,
    /// End it and have it leave a core dump.
    Quit,
    /// End it as if it had failed.
    Abort,
    /// Halt it until it is resumed.
    Pause,
    /// Let it go on after a halt.
    Resume,
    /// What it means is up to the program.
    User1,
    /// What it means is up to the program.
    User2,
}

impl Signal {
    /// The name `kill -s` knows it by.
    pub fn name(self) -> &'static str {
        self.known_as().0
    }

    fn number(self) -> libc::c_int {
        self.known_as().1
    }

    fn known_as(self) -> (&'static str, libc::c_int) {
        match self {
            Signal::Terminate => ("TERM", libc::SIGTERM),
            Signal::Kill => ("KILL", libc::SIGKILL),
            Signal::Interrupt => ("INT", libc::SIGINT),
            Signal::HangUp => ("HUP", libc::SIGHUP),
            Signal::Quit => ("QUIT", libc::SIGQUIT),
            Signal::Abort => ("ABRT", libc::SIGABRT),
            Signal::Pause => ("STOP", libc::SIGSTOP),
            Signal::Resume => ("CONT", libc::SIGCONT),
            Signal::User1 => ("USR1", libc::SIGUSR1),
            Signal::User2 => ("USR2", libc::SIGUSR2),
        }
    }
}

/// A process as it was shown. The start time tells it from a later process that
/// was given the same PID.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Target {
    pub pid: u32,
    pub start: Option<SystemTime>,
    pub name: String,
}

/// A process that could not be signalled, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub target: Target,
    pub reason: String,
}

/// Signal every target that is still the process it was. One that already
/// exited is not a refusal.
pub fn send(signal: Signal, targets: &[Target]) -> Vec<Refusal> {
    let starts = starts(targets);
    targets
        .iter()
        .filter_map(|target| {
            let reason = match starts.get(&target.pid) {
                _ if target.pid <= 1 => Some("the system depends on it".to_owned()),
                // Gone, or its PID belongs to another process now.
                None => None,
                Some(_) if signal == Signal::Terminate && target.start.is_none() => {
                    Some("Could not verify the process start time".into())
                }
                Some(&start) if !same(target.start, start) => None,
                Some(_) => deliver(signal, target.pid)
                    .err()
                    .map(|error| reason(&error)),
            };
            reason.map(|reason| Refusal {
                target: target.clone(),
                reason,
            })
        })
        .collect()
}

fn starts(targets: &[Target]) -> HashMap<u32, SystemTime> {
    let pids: Vec<Pid> = targets.iter().map(|t| Pid::from_u32(t.pid)).collect();
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    pids.iter()
        .filter_map(|pid| {
            let seconds = system.process(*pid)?.start_time();
            Some((
                pid.as_u32(),
                SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
            ))
        })
        .collect()
}

/// An unknown start time identifies nothing, so it matches no process.
fn same(shown: Option<SystemTime>, now: SystemTime) -> bool {
    shown.is_some_and(|shown| {
        now.duration_since(shown)
            .unwrap_or_else(|earlier| earlier.duration())
            <= START_TOLERANCE
    })
}

fn deliver(signal: Signal, pid: u32) -> std::io::Result<()> {
    let pid = libc::pid_t::try_from(pid).map_err(std::io::Error::other)?;
    // SAFETY: kill takes no pointers. A positive PID names one process, never a
    // process group, and `send` refuses PIDs below 2.
    if unsafe { libc::kill(pid, signal.number()) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // It exited on its own first.
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(()),
        _ => Err(error),
    }
}

fn reason(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "permission denied".into(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command};

    /// A child that is ended and reaped with the test.
    struct Sleeper(Child);

    impl Sleeper {
        fn new() -> Self {
            Self(Command::new("sleep").arg("60").spawn().unwrap())
        }

        fn target(&self) -> Target {
            let pid = self.0.id();
            let known = starts(&[Target {
                pid,
                start: None,
                name: String::new(),
            }]);
            Target {
                pid,
                start: Some(known[&pid]),
                name: "sleep".into(),
            }
        }
    }

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn each_signal_ends_every_target() {
        for (signal, number) in [
            (Signal::Terminate, libc::SIGTERM),
            (Signal::Kill, libc::SIGKILL),
            (Signal::Interrupt, libc::SIGINT),
            (Signal::HangUp, libc::SIGHUP),
            (Signal::Quit, libc::SIGQUIT),
            (Signal::Abort, libc::SIGABRT),
            (Signal::User1, libc::SIGUSR1),
            (Signal::User2, libc::SIGUSR2),
        ] {
            let mut sleepers = [Sleeper::new(), Sleeper::new()];
            let targets: Vec<_> = sleepers.iter().map(Sleeper::target).collect();
            assert_eq!(send(signal, &targets), []);
            for sleeper in &mut sleepers {
                assert_eq!(sleeper.0.wait().unwrap().signal(), Some(number));
            }
        }
    }

    #[test]
    fn names_are_those_kill_knows() {
        for signal in [
            Signal::Terminate,
            Signal::Kill,
            Signal::Interrupt,
            Signal::HangUp,
            Signal::Quit,
            Signal::Abort,
            Signal::Pause,
            Signal::Resume,
            Signal::User1,
            Signal::User2,
        ] {
            let mut sh = Command::new("sh");
            let sh = sh.arg("-c").arg(format!("kill -l {}", signal.number()));
            let known = String::from_utf8(sh.output().unwrap().stdout).unwrap();
            assert_eq!(known.trim(), signal.name());
        }
    }

    #[test]
    fn a_process_halts_until_it_is_resumed() {
        let sleeper = Sleeper::new();
        let target = [sleeper.target()];
        let pid = libc::pid_t::try_from(sleeper.0.id()).unwrap();
        let changed = |to: libc::c_int| {
            let mut status = 0;
            // SAFETY: `status` outlives the call, and the child is this test's.
            let waited = unsafe { libc::waitpid(pid, &mut status, to) };
            assert_eq!(waited, pid);
            status
        };
        assert_eq!(send(Signal::Pause, &target), []);
        assert!(libc::WIFSTOPPED(changed(libc::WUNTRACED)));
        assert_eq!(send(Signal::Resume, &target), []);
        assert!(libc::WIFCONTINUED(changed(libc::WCONTINUED)));
    }

    #[test]
    fn a_reused_pid_is_left_alone() {
        let mut sleeper = Sleeper::new();
        let known = sleeper.target();
        for start in [None, known.start.map(|s| s - Duration::from_secs(60))] {
            let target = Target {
                start,
                ..known.clone()
            };
            assert_eq!(send(Signal::Kill, &[target]), []);
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(sleeper.0.try_wait().unwrap(), None, "it was ended");
    }

    #[test]
    fn termination_reports_an_unverified_process_identity() {
        let mut sleeper = Sleeper::new();
        let target = Target {
            start: None,
            ..sleeper.target()
        };
        assert_eq!(
            send(Signal::Terminate, std::slice::from_ref(&target)),
            [Refusal {
                target,
                reason: "Could not verify the process start time".into(),
            }]
        );
        assert_eq!(sleeper.0.try_wait().unwrap(), None);
    }

    #[test]
    fn an_exited_process_is_no_refusal() {
        let mut sleeper = Sleeper::new();
        let target = sleeper.target();
        sleeper.0.kill().unwrap();
        sleeper.0.wait().unwrap();
        assert_eq!(send(Signal::Terminate, &[target]), []);
    }

    #[test]
    fn the_first_process_is_refused_by_name() {
        for pid in [0, 1] {
            let target = Target {
                pid,
                start: None,
                name: "init".into(),
            };
            let refusals = send(Signal::Kill, std::slice::from_ref(&target));
            assert_eq!(refusals.len(), 1);
            assert_eq!(refusals[0].target, target);
        }
    }

    #[test]
    fn refusals_say_why() {
        let denied = std::io::Error::from_raw_os_error(libc::EPERM);
        assert_eq!(reason(&denied), "permission denied");
        let invalid = std::io::Error::from_raw_os_error(libc::EINVAL);
        assert!(reason(&invalid).contains("nvalid"));
        assert!(deliver(Signal::Kill, u32::MAX).is_err(), "no such PID");
    }

    #[test]
    fn clock_adjustments_do_not_change_a_process() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        assert!(same(Some(start), start + Duration::from_secs(2)));
        assert!(same(Some(start + Duration::from_secs(2)), start));
        assert!(!same(Some(start), start + Duration::from_secs(3)));
    }
}
