use super::*;

#[test]
fn both_scanners_roll_up_the_newest_modification_even_for_shared_files() {
    use std::fs::{File, FileTimes};
    use std::time::SystemTime;

    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    let nested = first.join("nested");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(&second).unwrap();
    let file = nested.join("file");
    fs::write(&file, [1; 8192]).unwrap();
    fs::hard_link(&file, second.join("link")).unwrap();
    let leaves = [
        (&first, SystemTime::UNIX_EPOCH),
        (&second, SystemTime::UNIX_EPOCH),
        (&nested, SystemTime::UNIX_EPOCH),
        (
            &file,
            SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
        ),
    ];
    for (path, time) in leaves {
        File::open(path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(time))
            .unwrap();
    }
    for remote in [false, true] {
        let stop = AtomicBool::new(false);
        let mut usage = Usage::default();
        let publish = |update| usage.apply(update);
        if remote {
            let mut shell = Command::new("sh");
            shell.arg("-c");
            scan_shell(shell, root.path(), &stop, publish).unwrap();
        } else {
            local(root.path(), &stop, publish).unwrap();
        }
        assert_eq!(usage.entries.len(), 2);
        for entry in &usage.entries {
            assert_eq!(entry.modified, 1_700_000_000, "remote = {remote}");
        }
    }
}

#[test]
fn both_scanners_publish_sibling_rows_before_descendant_totals() {
    let root = tempfile::tempdir().unwrap();
    let mut paths = vec![root.path().to_owned()];
    for index in 0..12 {
        let folder = root.path().join(format!("folder-{index}"));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("file");
        fs::write(&file, [1; 8192]).unwrap();
        paths.extend([folder, file]);
    }
    fs::hard_link(
        root.path().join("folder-0/file"),
        root.path().join("folder-1/link"),
    )
    .unwrap();
    let expected = paths
        .iter()
        .map(|path| fs::symlink_metadata(path).unwrap().blocks() * 512)
        .sum::<u64>();
    for remote in [false, true] {
        let stop = AtomicBool::new(false);
        let mut usage = Usage::default();
        let publish = |update: Update| {
            if !update.growth.is_empty() {
                assert_eq!(usage.entries.len(), 12, "remote = {remote}");
            }
            usage.apply(update);
        };
        if remote {
            let mut shell = Command::new("sh");
            shell.arg("-c");
            scan_shell(shell, root.path(), &stop, publish).unwrap();
        } else {
            local(root.path(), &stop, publish).unwrap();
        }
        assert_eq!(usage.entries.len(), 12);
        assert_eq!(usage.bytes, expected);
        assert!(!usage.partial);
    }
}

#[test]
fn local_workers_share_one_large_branch_and_cancel_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let mut paths = vec![root.path().to_owned(), root.path().join("node_modules")];
    fs::create_dir(&paths[1]).unwrap();
    for index in 0..12 {
        let folder = paths[1].join(format!("package-{index}"));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("index.js");
        fs::write(&file, b"export default 1").unwrap();
        paths.extend([folder, file]);
    }
    let expected = paths
        .iter()
        .map(|path| fs::symlink_metadata(path).unwrap().blocks() * 512)
        .sum::<u64>();
    let stop = AtomicBool::new(false);
    let mut usage = Usage::default();
    local_with_workers(root.path(), &stop, 4, |update| usage.apply(update)).unwrap();
    assert_eq!(usage.entries.len(), 1);
    assert_eq!(usage.bytes, expected);

    let mut grew = false;
    let error = local(root.path(), &stop, |update| {
        if !update.growth.is_empty() {
            grew = true;
            stop.store(true, Ordering::Relaxed);
        }
    })
    .unwrap_err();
    assert!(grew);
    assert_eq!(error.kind(), io::ErrorKind::Interrupted);
}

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
    let scope = root.path();
    let mut local_usage = Usage::default();
    local(scope, &stop, |update| local_usage.apply(update)).unwrap();
    let mut shell = Command::new("sh");
    shell.arg("-c");
    let mut remote = Usage::default();
    scan_shell(shell, scope, &stop, |update| remote.apply(update)).unwrap();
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
    for usage in [local_usage, remote] {
        assert!(!usage.partial);
        assert_eq!(usage.entries.len(), 1, "descendant names are rolled up");
        assert_eq!(usage.bytes, expected);
        assert_eq!(usage.entries[0].name, "nested ' dir");
        assert_eq!(
            usage.entries[0].bytes,
            expected - fs::symlink_metadata(root.path()).unwrap().blocks() * 512
        );
    }
    let mut nested = Usage::default();
    let mut shell = Command::new("sh");
    shell.arg("-c");
    scan_shell(shell, &folder, &stop, |update| nested.apply(update)).unwrap();
    assert_eq!(nested.entries.len(), 4);
    nested.rank(1);
    let first = &nested.entries[nested.ranked()[0]];
    assert_eq!(
        first.bytes,
        fs::symlink_metadata(&file).unwrap().blocks() * 512
    );
    assert!(nested
        .entries
        .iter()
        .any(|entry| entry.component == file.file_name().unwrap()));
}

#[test]
fn homes_resolve_in_the_scanner_environment_and_cancellation_stops_work() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("only-on-target"), b"data").unwrap();
    let mut shell = Command::new("sh");
    shell.arg("-c").env("HOME", root.path());
    let stop = AtomicBool::new(false);
    let mut result = Usage::default();
    scan_shell(shell, Path::new("~"), &stop, |update| result.apply(update)).unwrap();
    assert_eq!(result.entries[0].name, "only-on-target");
    stop.store(true, Ordering::Relaxed);
    assert_eq!(
        local(root.path(), &stop, |_| {}).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    assert!(local(Path::new("relative"), &stop, |_| {}).is_err());
}

#[test]
fn rolls_up_more_than_two_million_descendants_into_one_row() {
    let mut usage = Usage::default();
    let mut rollup = Rollup::new(|update| usage.apply(update));
    for path in [".", "./large"] {
        rollup
            .add(
                Path::new(path),
                Blocks {
                    device: 1,
                    inode: 1,
                    links: 1,
                    directory: true,
                    count: 1,
                    modified: 0,
                },
            )
            .unwrap();
    }
    for inode in 2..=2_000_002 {
        rollup
            .add(
                Path::new("./large/nested/file"),
                Blocks {
                    device: 1,
                    inode,
                    links: 1,
                    directory: false,
                    count: 1,
                    modified: 0,
                },
            )
            .unwrap();
    }
    rollup.finish().unwrap();
    assert_eq!(usage.entries.len(), 1);
    assert_eq!(usage.entries[0].bytes, 2_000_002 * 512);
    assert_eq!(usage.bytes, 2_000_003 * 512);
}

#[test]
#[cfg(target_os = "linux")]
fn ssh_drill_preserves_non_unicode_directory_names() {
    let root = tempfile::tempdir().unwrap();
    let name = OsStr::from_bytes(b"project\xff'\n");
    let folder = root.path().join(name);
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("archive"), b"data").unwrap();
    let stop = AtomicBool::new(false);
    let mut shell = Command::new("sh");
    let mut usage = Usage::default();
    shell.arg("-c").env("HOME", root.path());
    scan_shell(shell, Path::new("~"), &stop, |update| usage.apply(update)).unwrap();
    assert_eq!(usage.entries[0].component, name);
    let mut shell = Command::new("sh");
    shell.arg("-c").env("HOME", root.path());
    let mut child = Usage::default();
    scan_shell(
        shell,
        &Path::new("~").join(&usage.entries[0].component),
        &stop,
        |update| {
            child.apply(update);
        },
    )
    .unwrap();
    assert_eq!(child.entries[0].name, "archive");
}
