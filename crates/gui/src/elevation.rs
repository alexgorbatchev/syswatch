//! Reading every process of this Mac: `syswatch-reader`, which SysWatch starts
//! as root with an administrator's password, installed for good or for this
//! session. Without it other users' processes are read through `ps`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{Context, Task};
use syswatch_reader::{install, own_uid, Status};

/// What the person can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Install the reader as a daemon, or replace an older one.
    Install,
    /// Start the reader until SysWatch quits.
    Session,
    /// Stop the installed reader and remove it.
    Remove,
}

impl Action {
    pub fn label(self, status: Status) -> &'static str {
        match self {
            Action::Install if status.installed => "Reinstall helper",
            Action::Install => "Install helper",
            Action::Session => "Allow until SysWatch quits",
            Action::Remove => "Remove helper",
        }
    }

    /// Whether `status` shows it done.
    fn done(self, status: Status) -> bool {
        match self {
            Action::Install => status.current,
            Action::Session => status.session,
            Action::Remove => !status.installed,
        }
    }
}

/// How long a reader may take to answer after it was started.
const STARTING: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(200);

/// How the last action ended, to tell the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Done(String),
    Failed(String),
}

/// What the app knows about the readers, and what it is doing about them.
#[derive(Default)]
pub struct Elevation {
    status: Option<Status>,
    busy: Option<Action>,
    told: Option<Told>,
    work: Option<Task<()>>,
    /// How to look at the readers, instead of asking them; for pictures of a
    /// made-up computer.
    look: Option<fn(u32) -> Status>,
}

impl Elevation {
    /// Take what `look` tells instead of asking the readers.
    pub fn look_with(&mut self, look: fn(u32) -> Status) {
        self.look = Some(look);
    }

    /// The readers as last read; `None` before the first look.
    pub fn status(&self) -> Option<Status> {
        self.status
    }

    pub fn busy(&self) -> Option<Action> {
        self.busy
    }

    /// How the last action ended, until the readers are looked at again.
    pub fn told(&self) -> Option<&Told> {
        self.told.as_ref()
    }

    /// Look again at which readers answer.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.told = None;
        let look = self.look.unwrap_or(syswatch_reader::status);
        let looking = cx
            .background_executor()
            .spawn(async move { look(own_uid()) });
        self.work = Some(cx.spawn(async move |this, cx| {
            let status = looking.await;
            let _ = this.update(cx, |this, cx| {
                this.status = Some(status);
                cx.notify();
            });
        }));
    }

    /// Ask for an administrator's password and do `action`.
    pub fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(action);
        self.told = None;
        let again = self.status.is_some_and(|status| status.installed);
        cx.notify();
        let executor = cx.background_executor().clone();
        let doing = cx.background_executor().spawn(async move {
            let outcome = perform(action);
            let mut status = syswatch_reader::status(own_uid());
            let mut waited = Duration::ZERO;
            while outcome.is_ok() && !action.done(status) && waited < STARTING {
                executor.timer(POLL).await;
                waited += POLL;
                status = syswatch_reader::status(own_uid());
            }
            (outcome, status)
        });
        self.work = Some(cx.spawn(async move |this, cx| {
            let (outcome, status) = doing.await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                this.status = Some(status);
                this.told = told(action, again, outcome, status);
                cx.notify();
            });
        }));
    }
}

/// What to tell when `action`, done `again` over an installed helper, ended
/// with `outcome` and `status`. Nothing when the password was not given.
fn told(action: Action, again: bool, outcome: Result<(), Refused>, status: Status) -> Option<Told> {
    match outcome {
        Err(Refused::Canceled) => None,
        Err(Refused::Failed(why)) => Some(Told::Failed(why)),
        Ok(()) if action.done(status) => Some(Told::Done(match action {
            Action::Install if again => "The helper was reinstalled and answers.".into(),
            Action::Install => "The helper was installed and answers.".into(),
            Action::Session => "The helper answers until SysWatch quits.".into(),
            Action::Remove => "The helper was removed.".into(),
        })),
        Ok(()) => Some(Told::Failed(match action {
            Action::Install => "The helper was installed but does not answer.".into(),
            Action::Session => "The helper was started but does not answer.".into(),
            Action::Remove => "The helper is still installed.".into(),
        })),
    }
}

/// Why nothing was done.
#[derive(Debug, PartialEq)]
enum Refused {
    /// The person closed the password dialog.
    Canceled,
    Failed(String),
}

/// The reader that comes with this app: beside it in a bundle or a build,
/// or on the `PATH`.
pub fn bundled() -> Option<PathBuf> {
    let name = "syswatch-reader";
    let beside = std::env::current_exe().ok()?.with_file_name(name);
    if beside.is_file() {
        return Some(beside);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|directory| directory.join(name))
        .find(|path| path.is_file())
}

/// The shell command that does `action` as root.
fn command(action: Action, reader: &Path, uid: u32, parent: u32) -> String {
    let reader = quote(&reader.to_string_lossy());
    match action {
        Action::Install => format!("{reader} install --uid {uid}"),
        // `do shell script` waits for what keeps its output open.
        Action::Session => {
            format!("{reader} session --uid {uid} --parent {parent} >/dev/null 2>&1 &")
        }
        Action::Remove => format!("{} uninstall", quote(install::HELPER)),
    }
}

/// `text` as one word to a shell.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// An AppleScript that runs `command` as root, after the system asks for an
/// administrator's password.
fn script(command: &str) -> String {
    let string = |text: &str| format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""));
    format!(
        "do shell script {} with prompt {} with administrator privileges",
        string(command),
        string("SysWatch wants to read the processes of every user."),
    )
}

/// What `osascript` ended with.
fn outcome(success: bool, stderr: &str) -> Result<(), Refused> {
    match () {
        _ if success => Ok(()),
        // errAEEventCanceled: the password dialog was closed.
        _ if stderr.contains("(-128)") => Err(Refused::Canceled),
        _ => Err(Refused::Failed(
            match stderr.trim() {
                "" => "The helper could not be started.",
                why => why,
            }
            .to_owned(),
        )),
    }
}

fn perform(action: Action) -> Result<(), Refused> {
    let reader = match action {
        Action::Remove => PathBuf::from(install::HELPER),
        _ => bundled()
            .ok_or_else(|| Refused::Failed("The helper is missing beside SysWatch.".into()))?,
    };
    let script = script(&command(action, &reader, own_uid(), std::process::id()));
    let output = std::process::Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .map_err(|error| Refused::Failed(format!("osascript: {error}")))?;
    outcome(
        output.status.success(),
        &String::from_utf8_lossy(&output.stderr),
    )
}

/// What the settings tell of `status`.
pub fn describe(status: Status) -> &'static str {
    match status {
        Status { current: true, .. } => {
            "The helper is installed. SysWatch sees every program, with its folder, command and disk use. The helper only reads, and shows what it reads to you alone."
        }
        Status { session: true, .. } => {
            "The helper runs until SysWatch quits. Install it to keep it after that."
        }
        Status {
            installed: true, ..
        } => "The helper is installed but does not answer, or is from another version of SysWatch. Reinstall it to see every program again.",
        _ => {
            "On its own, SysWatch sees only the CPU, memory, owner and age of programs that other accounts and macOS run, and nothing of the macOS kernel. A helper with administrator rights shows them in full, with their folders, commands and disk use. The helper only reads, and shows what it reads to you alone."
        }
    }
}

/// What can be asked for in `status`. An installed helper can always be put in
/// again, as a newer build of the same version cannot be told from the one there.
pub fn offered(status: Status) -> Vec<Action> {
    match status {
        Status {
            installed: true, ..
        } => vec![Action::Install, Action::Remove],
        Status { session: true, .. } => vec![Action::Install],
        _ => vec![Action::Install, Action::Session],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Status = Status {
        installed: false,
        current: false,
        session: false,
    };

    #[test]
    fn commands_quote_the_reader_and_name_the_user_and_app() {
        let reader = Path::new("/Applications/Sys Watch's.app/Contents/MacOS/syswatch-reader");
        assert_eq!(
            command(Action::Install, reader, 501, 77),
            r"'/Applications/Sys Watch'\''s.app/Contents/MacOS/syswatch-reader' install --uid 501"
        );
        assert!(command(Action::Session, reader, 501, 77)
            .ends_with("' session --uid 501 --parent 77 >/dev/null 2>&1 &"));
        assert_eq!(
            command(Action::Remove, reader, 501, 77),
            format!("'{}' uninstall", install::HELPER)
        );
    }

    #[test]
    fn scripts_keep_quotes_and_backslashes_in_their_string() {
        assert_eq!(
            script(r#"say "hi" \ there"#),
            r#"do shell script "say \"hi\" \\ there" with prompt "SysWatch wants to read the processes of every user." with administrator privileges"#
        );
    }

    #[test]
    fn a_closed_password_dialog_is_no_failure() {
        assert_eq!(outcome(true, ""), Ok(()));
        assert_eq!(
            outcome(false, "execution error: User canceled. (-128)\n"),
            Err(Refused::Canceled)
        );
        assert_eq!(
            outcome(false, "boom\n"),
            Err(Refused::Failed("boom".into()))
        );
        assert_eq!(
            outcome(false, ""),
            Err(Refused::Failed("The helper could not be started.".into()))
        );
    }

    #[test]
    fn what_is_offered_follows_what_answers() {
        let current = Status {
            installed: true,
            current: true,
            session: false,
        };
        let stale = Status {
            current: false,
            ..current
        };
        let session = Status {
            session: true,
            ..NONE
        };
        assert_eq!(offered(NONE), [Action::Install, Action::Session]);
        assert_eq!(offered(session), [Action::Install]);
        assert_eq!(offered(stale), [Action::Install, Action::Remove]);
        assert_eq!(offered(current), [Action::Install, Action::Remove]);
        assert_eq!(Action::Install.label(current), "Reinstall helper");
        assert!(describe(NONE).contains("On its own"));
        assert!(describe(session).contains("until SysWatch quits"));
        assert!(describe(stale).contains("another version"));
        assert!(describe(current).contains("is installed"));
        assert_eq!(Action::Install.label(NONE), "Install helper");
        assert_eq!(Action::Install.label(stale), "Reinstall helper");
        assert_eq!(Action::Session.label(NONE), "Allow until SysWatch quits");
        assert_eq!(Action::Remove.label(current), "Remove helper");
    }

    #[test]
    fn each_press_tells_what_happened() {
        let current = Status {
            installed: true,
            current: true,
            session: false,
        };
        let session = Status {
            session: true,
            ..NONE
        };
        let done = |action, again, status| match told(action, again, Ok(()), status) {
            Some(Told::Done(text)) => text,
            other => panic!("{action:?}: {other:?}"),
        };
        assert_eq!(
            done(Action::Install, true, current),
            "The helper was reinstalled and answers."
        );
        assert_eq!(
            done(Action::Install, false, current),
            "The helper was installed and answers."
        );
        assert!(done(Action::Session, false, session).contains("until SysWatch quits"));
        assert_eq!(done(Action::Remove, true, NONE), "The helper was removed.");
        // Closing the password dialog is no news.
        assert_eq!(
            told(Action::Install, true, Err(Refused::Canceled), NONE),
            None
        );
        assert_eq!(
            told(
                Action::Install,
                false,
                Err(Refused::Failed("no".into())),
                NONE
            ),
            Some(Told::Failed("no".into()))
        );
        for (action, status) in [
            (Action::Install, NONE),
            (Action::Session, NONE),
            (Action::Remove, current),
        ] {
            match told(action, false, Ok(()), status) {
                Some(Told::Failed(text)) => assert!(text.contains("helper"), "{text}"),
                other => panic!("{action:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn the_reader_beside_the_app_is_found() {
        // Tests run from target/<profile>/deps, beside no reader; the PATH
        // decides, and whatever is found is a file named for the reader.
        if let Some(found) = bundled() {
            assert!(found.is_file());
            assert_eq!(found.file_name().unwrap(), "syswatch-reader");
        }
    }
}
