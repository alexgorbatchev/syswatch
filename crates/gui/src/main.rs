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
            #[cfg(target_os = "macos")]
            set_standalone_dock_icon();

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

#[cfg(target_os = "macos")]
fn set_standalone_dock_icon() {
    use objc2::{AnyThread as _, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{NSBundle, NSData, NSSize, NSString};

    // A packaged app gets its icon from its bundle. Direct launches need one.
    let icon_key = NSString::from_str("CFBundleIconFile");
    if NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&icon_key)
        .is_some()
    {
        return;
    }

    let bytes = NSData::with_bytes(include_bytes!("../packaging/dock-icon.png"));
    let Some(icon) = NSImage::initWithData(NSImage::alloc(), &bytes) else {
        return;
    };
    // The embedded bitmap is 2×. Keep AppKit from upscaling it for a Retina Dock.
    icon.setSize(NSSize::new(128., 128.));
    let main_thread = MainThreadMarker::new().expect("GPUI launches on the main thread");
    let app = NSApplication::sharedApplication(main_thread);
    // SAFETY: A decoded image is passed on the AppKit main thread.
    unsafe { app.setApplicationIconImage(Some(&icon)) };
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
