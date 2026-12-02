//! Installing the reader as a launchd daemon, and removing it.

use std::io;
use std::path::Path;

/// The daemon's name to launchd.
pub const LABEL: &str = "com.alexgorbatchev.syswatch.reader";

/// Where the installed copy of the reader lives, owned by root.
pub const HELPER: &str = "/Library/PrivilegedHelperTools/com.alexgorbatchev.syswatch.reader";

/// What tells launchd to keep the reader running.
pub const PLIST: &str = "/Library/LaunchDaemons/com.alexgorbatchev.syswatch.reader.plist";

/// The launchd job that runs the installed reader for `uid`.
pub fn plist(uid: u32) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{HELPER}</string>
        <string>daemon</string>
        <string>--uid</string>
        <string>{uid}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>ProcessType</key>
    <string>Background</string>
</dict>
</plist>
"#
    )
}

/// `path` under `root`, which is `/` but in tests.
fn under(root: &Path, path: &str) -> std::path::PathBuf {
    root.join(path.trim_start_matches('/'))
}

/// Copy the reader at `source` into place and describe its job for `uid`, under
/// `root`. The copy is replaced in one step, so a running daemon never sees
/// half of it. Its bytes go into a file this process creates, so the copy belongs
/// to root, never to the owner of the build it came from: a copy that kept that
/// owner, as a cloned file does, would let them change what runs as root.
#[cfg(unix)]
pub fn place(root: &Path, source: &Path, uid: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let helper = under(root, HELPER);
    let plist_path = under(root, PLIST);
    for path in [&helper, &plist_path] {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let staged = helper.with_extension("new");
    match std::fs::remove_file(&staged) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut from = std::fs::File::open(source)?;
    let mut into = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staged)?;
    io::copy(&mut from, &mut into)?;
    into.sync_all()?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&staged, &helper)?;
    std::fs::write(&plist_path, plist(uid))?;
    std::fs::set_permissions(&plist_path, std::fs::Permissions::from_mode(0o644))
}

/// Remove the installed reader and its job under `root`; what is already gone
/// stays gone.
pub fn remove(root: &Path) -> io::Result<()> {
    for path in [HELPER, PLIST, super::DAEMON_SOCKET] {
        match std::fs::remove_file(under(root, path)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}
