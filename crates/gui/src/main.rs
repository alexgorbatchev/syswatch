use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;

fn main() -> ExitCode {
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
