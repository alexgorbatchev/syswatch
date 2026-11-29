use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use syswatch_core::remote::askpass;

fn main() -> ExitCode {
    // `ssh` runs this program to ask for a password.
    if let Some(answered) = answer_ssh() {
        return answered;
    }
    // The application loop owns the thread, so a launch failure is carried out
    // of it to become the exit status.
    let failure = Rc::new(RefCell::new(None));
    let launch_failure = Rc::clone(&failure);
    gpui_platform::application()
        .with_assets(ely_core::Assets)
        .run(move |cx| {
            if let Err(error) = syswatch_gui::launch(cx) {
                *launch_failure.borrow_mut() = Some(error);
                cx.quit();
            }
        });
    let failure = failure.borrow_mut().take();
    match failure {
        Some(error) => {
            eprintln!("syswatch-gui: {error:#}");
            ExitCode::FAILURE
        }
        None => ExitCode::SUCCESS,
    }
}

fn answer_ssh() -> Option<ExitCode> {
    let socket = std::env::var_os(askpass::SOCKET).map(PathBuf::from);
    let question = std::env::args().nth(1);
    let kind = std::env::var("SSH_ASKPASS_PROMPT").ok();
    let answered = askpass::run(
        socket.as_deref(),
        question.as_deref(),
        kind.as_deref(),
        &mut std::io::stdout(),
    )?;
    Some(match answered {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("syswatch-gui: cannot ask: {error}");
            ExitCode::FAILURE
        }
    })
}
