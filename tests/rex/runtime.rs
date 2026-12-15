use mpx::rex::runtime::Registration;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::{PermissionsExt, symlink},
};

#[test]
fn runtime_identity_is_private_removed_on_exit_and_never_overwrites_a_replacement() {
    let root = tempfile::tempdir().unwrap();
    let endpoint = format!("unix://{}/control", root.path().display());
    let path = root
        .path()
        .join("rex/servers")
        .join(format!("{:x}", Sha256::digest(endpoint.as_bytes())))
        .join("runtime.json");
    let publish = || Registration::publish(root.path(), &endpoint, "test-server");
    let first = publish().unwrap();
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(value["endpoint"], endpoint);
    assert_eq!(value["instance_id"], "test-server");
    assert_eq!(value["pid"], std::process::id());
    assert!(!value["start_id"].as_str().unwrap().is_empty());
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    drop(first);
    assert!(!path.exists());
    let second = publish().unwrap();
    fs::remove_file(&path).unwrap();
    fs::write(&path, b"another instance").unwrap();
    assert_eq!(publish().err().unwrap().kind(), ErrorKind::AlreadyExists);
    drop(second);
    assert_eq!(fs::read(&path).unwrap(), b"another instance");
}

#[test]
fn runtime_discovery_refuses_redirected_or_writable_parent_directories() {
    let root = tempfile::tempdir().unwrap();
    let other = root.path().join("keep");
    fs::create_dir(&other).unwrap();
    symlink(&other, root.path().join("rex")).unwrap();
    assert!(Registration::publish(root.path(), "unix:///sample", "test").is_err());
    assert!(!other.join("servers").exists());
    fs::set_permissions(&other, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(Registration::publish(&other, "unix:///example", "test").is_err());
    assert!(!other.join("rex").exists());
}
