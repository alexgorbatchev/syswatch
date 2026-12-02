use super::*;

#[test]
fn local_and_shell_measure_allocated_space_and_keep_filename_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("nested ' dir");
    let file = folder.join("name\twith\nbreaks");
    fs::create_dir(&folder).unwrap();
    fs::write(&file, vec![1; 8192]).unwrap();
    fs::hard_link(&file, folder.join("second link")).unwrap();
    fs::File::create(folder.join("sparse"))
        .unwrap()
        .set_len(1 << 30)
        .unwrap();
    std::os::unix::fs::symlink("/", folder.join("outside")).unwrap();
    let stop = AtomicBool::new(false);
    let scope = root.path().to_str().unwrap();
    let local = local(scope, &stop).unwrap();
    let mut shell = Command::new("sh");
    shell.arg("-c");
    let remote = scan_shell(shell, scope, &stop).unwrap();
    let expected: u64 = [
        root.path(),
        &folder,
        &file,
        &folder.join("sparse"),
        &folder.join("outside"),
    ]
    .into_iter()
    .map(|path| fs::symlink_metadata(path).unwrap().blocks() * 512)
    .sum();
    for usage in [local, remote] {
        assert!(!usage.partial);
        assert_eq!(usage.entries.len(), 6);
        assert_eq!(usage.entries[0].bytes, expected);
        let folder = &usage.entries[usage.entries[0].children[0]];
        assert_eq!(folder.name, "nested ' dir");
        assert_eq!(folder.children.len(), 4);
        let first = &usage.entries[folder.children[0]];
        assert_eq!(
            first.bytes,
            fs::symlink_metadata(&file).unwrap().blocks() * 512
        );
        assert!(folder
            .children
            .iter()
            .any(|&at| usage.entries[at].name == scrubbed("name\twith\nbreaks".into())));
    }
}

#[test]
fn homes_resolve_in_the_scanner_environment_and_cancellation_stops_work() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("only-on-target"), b"data").unwrap();
    let mut shell = Command::new("sh");
    shell.arg("-c").env("HOME", root.path());
    let stop = AtomicBool::new(false);
    let result = scan_shell(shell, "~", &stop).unwrap();
    assert_eq!(result.entries[1].name, "only-on-target");
    stop.store(true, Ordering::Relaxed);
    assert_eq!(
        local(root.path().to_str().unwrap(), &stop)
            .unwrap_err()
            .kind(),
        io::ErrorKind::Interrupted
    );
    assert!(local("relative", &stop).is_err());
}
