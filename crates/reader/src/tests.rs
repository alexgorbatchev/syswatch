use super::*;

#[test]
fn each_user_has_a_session_socket_where_only_root_creates_files() {
    assert_eq!(
        session_socket(501),
        PathBuf::from("/var/run/syswatch-reader-501.sock")
    );
    assert!(DAEMON_SOCKET.starts_with("/var/run/"));
}

#[test]
fn the_job_runs_the_installed_copy_for_one_user() {
    let job = install::plist(501);
    assert!(job.contains(&format!("<string>{}</string>", install::LABEL)));
    assert!(job.contains(&format!(
        "<string>{}</string>\n        <string>daemon</string>\n        <string>--uid</string>\n        <string>501</string>",
        install::HELPER
    )));
    assert!(job.contains("<key>KeepAlive</key>\n    <true/>"));
}

#[cfg(unix)]
mod sockets {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    fn reading(pid: u32) -> Option<Reading> {
        (pid != 13).then(|| Reading {
            pid,
            name: format!("p{pid}"),
            cmd: vec!["p".into(), "--flag".into()],
            ..Reading::default()
        })
    }

    /// A reader for `allowed` at a socket in a fresh directory.
    fn reader(allowed: u32) -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::Builder::new()
            .prefix("swr")
            .tempdir_in("/tmp")
            .unwrap();
        let path = directory.path().join("r.sock");
        let listener: UnixListener = serve::listen(&path).unwrap();
        std::thread::spawn(move || serve::serve(&listener, allowed, reading));
        (directory, path)
    }

    #[test]
    fn the_allowed_user_is_answered_with_what_is_read() {
        let (_directory, path) = reader(own_uid());
        let answer = ask(&path, &[1, 13, 42], TIMEOUT).unwrap();
        assert_eq!(answer.version, VERSION);
        let pids: Vec<u32> = answer.readings.iter().map(|r| r.pid).collect();
        assert_eq!(pids, [1, 42]);
        assert_eq!(answer.readings[1], reading(42).unwrap());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o666);
    }

    #[test]
    fn other_users_and_bad_questions_get_nothing() {
        let other = own_uid().wrapping_add(1);
        let (_directory, path) = reader(if own_uid() == 0 { u32::MAX } else { other });
        if own_uid() != 0 {
            assert!(ask(&path, &[1], TIMEOUT).is_err());
        }

        let (_directory, path) = reader(own_uid());
        let too_many: Vec<u32> = (0..=MAX_PIDS as u32).collect();
        assert!(ask(&path, &too_many, TIMEOUT).is_err());
        let mut stream = std::os::unix::net::UnixStream::connect(&path).unwrap();
        use std::io::{Read, Write};
        stream.write_all(b"not json\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        assert_eq!(answer, "");
        // It still answers afterwards.
        assert!(ask(&path, &[1], TIMEOUT).is_ok());
    }

    #[test]
    fn listening_replaces_a_stale_socket() {
        let directory = tempfile::tempdir_in("/tmp").unwrap();
        let path = directory.path().join("r.sock");
        drop(serve::listen(&path).unwrap());
        assert!(path.exists());
        serve::listen(&path).unwrap();
        let blocked = directory.path().join("missing").join("r.sock");
        assert!(serve::listen(&blocked).is_err());
    }

    #[test]
    fn the_installed_reader_is_asked_before_one_of_this_session() {
        let (_one, installed) = reader(own_uid());
        let (_two, session) = reader(own_uid());
        let missing = PathBuf::from("/tmp/syswatch-reader-missing.sock");
        let pick = |sockets: &[(Elevation, &Path)]| ask_at(sockets, &[1]).map(|(at, _)| at);
        assert_eq!(
            pick(&[
                (Elevation::Installed, &installed),
                (Elevation::Session, &session)
            ]),
            Some(Elevation::Installed)
        );
        assert_eq!(
            pick(&[
                (Elevation::Installed, &missing),
                (Elevation::Session, &session)
            ]),
            Some(Elevation::Session)
        );
        assert_eq!(
            pick(&[
                (Elevation::Installed, &missing),
                (Elevation::Session, &missing)
            ]),
            None
        );
        // This machine's own readers, whichever are there. Each look waits for
        // them on its own, so a busy machine can answer one and not the other.
        let looks = || {
            let here = status(own_uid());
            assert_eq!(here.installed, Path::new(install::PLIST).exists());
            let answered = ask_any(own_uid(), &[]).is_some();
            (answered, here.current || here.session)
        };
        let agree = (0..3).map(|_| looks()).find(|(asked, told)| asked == told);
        assert!(agree.is_some(), "{:?}", looks());
    }

    #[test]
    fn status_tells_what_is_installed_and_what_answers() {
        let (directory, daemon) = reader(own_uid());
        let plist = directory.path().join("job.plist");
        let missing = Path::new("/tmp/syswatch-reader-missing.sock");
        assert_eq!(
            status_at(&plist, &daemon, missing),
            Status {
                installed: false,
                current: true,
                session: false
            }
        );
        std::fs::write(&plist, "").unwrap();
        assert_eq!(
            status_at(&plist, missing, &daemon),
            Status {
                installed: true,
                current: false,
                session: true
            }
        );
    }

    #[test]
    fn installing_places_the_reader_and_its_job_and_removing_undoes_it() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("built-reader");
        std::fs::write(&source, "reader").unwrap();
        install::place(root.path(), &source, 501).unwrap();
        let at = |path: &str| root.path().join(path.trim_start_matches('/'));
        assert_eq!(
            std::fs::read_to_string(at(install::HELPER)).unwrap(),
            "reader"
        );
        let mode = |path: &str| std::fs::metadata(at(path)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(install::HELPER), 0o755);
        assert_eq!(mode(install::PLIST), 0o644);
        assert_eq!(
            std::fs::read_to_string(at(install::PLIST)).unwrap(),
            install::plist(501)
        );
        // Replacing leaves nothing staged.
        std::fs::write(&source, "newer").unwrap();
        install::place(root.path(), &source, 501).unwrap();
        assert_eq!(
            std::fs::read_to_string(at(install::HELPER)).unwrap(),
            "newer"
        );
        assert!(!at(install::HELPER).with_extension("new").exists());

        // A file left where the copy is staged is replaced, not written through,
        // and the copy belongs to whoever placed it.
        let elsewhere = root.path().join("elsewhere");
        std::fs::write(&elsewhere, "untouched").unwrap();
        std::os::unix::fs::symlink(&elsewhere, at(install::HELPER).with_extension("new")).unwrap();
        install::place(root.path(), &source, 501).unwrap();
        assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "untouched");
        assert_eq!(
            std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(at(install::HELPER)).unwrap()),
            unsafe { libc::geteuid() }
        );

        install::remove(root.path()).unwrap();
        assert!(!at(install::HELPER).exists() && !at(install::PLIST).exists());
        install::remove(root.path()).unwrap();
        assert!(install::place(root.path(), &root.path().join("missing"), 501).is_err());
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    #[test]
    fn the_own_process_is_read_in_full() {
        let pid = std::process::id();
        let read = macos::read(pid).expect("its own process");
        assert_eq!(read.pid, pid);
        assert!(read.resident > 0 && read.size >= read.resident);
        assert!(read.threads >= 1);
        assert!(read.start_micros > 1_600_000_000_000_000);
        assert_eq!(read.state, 'R');
        assert_eq!(
            read.cwd.as_deref(),
            std::env::current_dir().unwrap().to_str()
        );
        assert_eq!(
            read.exe.as_deref(),
            std::env::current_exe().unwrap().to_str()
        );
        assert_eq!(read.cmd.first(), std::env::args().next().as_ref());
        assert_eq!(read.cmd.len(), std::env::args().count());
        assert!(!read.user.is_empty() && !read.name.is_empty());
        // Spin, so that CPU time passes.
        let until = std::time::Instant::now() + std::time::Duration::from_millis(30);
        while std::time::Instant::now() < until {}
        assert!(macos::read(pid).unwrap().cpu_ns >= read.cpu_ns + 20_000_000);
    }

    #[test]
    fn processes_that_are_not_there_are_not_read() {
        assert_eq!(macos::read(u32::MAX >> 1), None);
    }

    #[test]
    fn states_take_the_letters_ps_gives_them() {
        let letters: String = (0..=6).map(macos::state).collect();
        assert_eq!(letters, "?IRSTZ?");
    }

    #[test]
    fn arguments_follow_the_executable_and_its_padding() {
        let mut buffer = 2i32.to_ne_bytes().to_vec();
        buffer.extend_from_slice(b"/bin/tool\0\0\0\0tool\0--flag\0PATH=/bin\0");
        assert_eq!(macos::arguments(&buffer), ["tool", "--flag"]);
        assert!(macos::arguments(b"\x01\0").is_empty());
        let mut unterminated = 1i32.to_ne_bytes().to_vec();
        unterminated.extend_from_slice(b"/bin/tool");
        assert!(macos::arguments(&unterminated).is_empty());
    }
}
