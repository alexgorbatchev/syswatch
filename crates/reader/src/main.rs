//! `syswatch-reader`: reads every process as root for the SysWatch app.
//!
//! - `daemon --uid UID`: answer UID at the installed socket; launchd runs this.
//! - `session --uid UID --parent PID`: answer UID at its session socket until
//!   process PID, the app, ends.
//! - `install --uid UID`: copy this reader into place and start it as a daemon.
//! - `uninstall`: stop the daemon and remove it.
//! - `read PID...`: print what is read of processes, to check by hand.

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = run(&arguments) {
        eprintln!("syswatch-reader: {error}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "macos"))]
fn run(_arguments: &[String]) -> Result<(), String> {
    Err("reads processes only on macOS".into())
}

#[cfg(target_os = "macos")]
fn run(arguments: &[String]) -> Result<(), String> {
    use std::path::Path;
    use syswatch_reader::{install, macos, serve, session_socket, DAEMON_SOCKET};

    let number = |name: &str| -> Result<u32, String> {
        let at = arguments
            .iter()
            .position(|argument| argument == name)
            .ok_or(format!("{name} is missing"))?;
        arguments
            .get(at + 1)
            .and_then(|value| value.parse().ok())
            .ok_or(format!("{name} needs a number"))
    };
    let launchctl = |arguments: &[&str]| {
        std::process::Command::new("/bin/launchctl")
            .args(arguments)
            .status()
            .map_err(|error| format!("launchctl: {error}"))
    };
    let target = format!("system/{}", install::LABEL);
    match arguments.first().map(String::as_str) {
        Some("daemon") => {
            let uid = number("--uid")?;
            let listener = serve::listen(Path::new(DAEMON_SOCKET)).map_err(|e| e.to_string())?;
            serve::serve(&listener, uid, macos::read);
            Ok(())
        }
        Some("session") => {
            let (uid, parent) = (number("--uid")?, number("--parent")?);
            let socket = session_socket(uid);
            let listener = serve::listen(&socket).map_err(|e| e.to_string())?;
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_secs(2));
                // SAFETY: signal 0 only asks whether the process exists.
                if unsafe { libc::kill(parent as libc::pid_t, 0) } != 0 {
                    let _ = std::fs::remove_file(&socket);
                    std::process::exit(0);
                }
            });
            serve::serve(&listener, uid, macos::read);
            Ok(())
        }
        Some("install") => {
            let uid = number("--uid")?;
            let source = std::env::current_exe().map_err(|e| e.to_string())?;
            let _ = launchctl(&["bootout", &target]);
            install::place(Path::new("/"), &source, uid).map_err(|e| e.to_string())?;
            match launchctl(&["bootstrap", "system", install::PLIST])? {
                status if status.success() => Ok(()),
                status => Err(format!("launchctl bootstrap failed: {status}")),
            }
        }
        Some("uninstall") => {
            let _ = launchctl(&["bootout", &target]);
            install::remove(Path::new("/")).map_err(|e| e.to_string())
        }
        Some("read") => {
            for pid in &arguments[1..] {
                let pid = pid.parse().map_err(|_| format!("{pid} is no PID"))?;
                let reading = macos::read(pid);
                println!("{}", serde_json::to_string(&reading).unwrap_or_default());
            }
            Ok(())
        }
        _ => Err("usage: syswatch-reader daemon|session|install|uninstall|read".into()),
    }
}
