use mpx::rex::procfs::{children, executable, may_have_sockets};
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::PathBuf;

#[test]
fn a_vanishing_task_retains_only_the_metadata_still_accessible() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    assert_eq!(executable(root, 33), (None, None));
    assert!(children(root, 33).is_err());
    let task = root.join("33/task/33");
    fs::create_dir_all(&task).unwrap();
    let uid = root.join("33").metadata().unwrap().uid();
    assert_eq!(executable(root, 33), (None, Some(uid)));
    symlink("/opt/tool", root.join("33/exe")).unwrap();
    assert_eq!(
        executable(root, 33),
        (Some(PathBuf::from("/opt/tool")), Some(uid))
    );
    let path = task.join("children");
    fs::write(&path, "34  35 \t?\n36 ").unwrap();
    assert_eq!(children(root, 33).unwrap(), [34, 35, 36]);
    let large_job: Vec<u32> = (34..114).collect();
    fs::write(
        &path,
        large_job
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(" "),
    )
    .unwrap();
    assert_eq!(children(root, 33).unwrap(), large_job[..65]);
}

#[test]
fn only_a_complete_non_socket_descriptor_list_rules_out_listeners() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    assert!(may_have_sockets(root, 33));
    let fds = root.join("33/fd");
    fs::create_dir_all(&fds).unwrap();
    assert!(!may_have_sockets(root, 33));
    symlink("/dev/null", fds.join("1")).unwrap();
    assert!(!may_have_sockets(root, 33));
    symlink("socket:[44]", fds.join("2")).unwrap();
    assert!(may_have_sockets(root, 33));
    let fds = root.join("34/fd");
    fs::create_dir_all(&fds).unwrap();
    for i in 0..129 {
        symlink("/dev/null", fds.join(i.to_string())).unwrap();
    }
    assert!(may_have_sockets(root, 34));
}

#[test]
fn process_start_time_is_independent_of_the_command_name() {
    let tmp = tempfile::tempdir().unwrap();
    let ticks = || mpx::rex::procfs::start_ticks(tmp.path(), 22);
    assert_eq!(ticks(), None);
    let task = tmp.path().join("22");
    fs::create_dir(&task).unwrap();
    let stat = task.join("stat");
    fs::write(
        &stat,
        b"22 (name ) \xff (x)) S 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 987654 23",
    )
    .unwrap();
    assert_eq!(ticks(), Some(987654));
    assert_eq!(mpx::rex::procfs::parent(tmp.path(), 22), Some(4));
    fs::write(&stat, b"22 (no records)").unwrap();
    assert_eq!(ticks(), None);
}
