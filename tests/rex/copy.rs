use mpx::rex::copy::{Counts, Destination, Inputs, path};
use std::{fs, path::Path};

#[test]
fn a_remote_path_is_resolved_on_the_host_that_owns_the_file() {
    let base = Path::new("/workspace");
    let home = Path::new("/home/me");
    for (input, expected) in [
        ("~", "/home/me"),
        ("~/pic", "/home/me/pic"),
        ("name", "/workspace/name"),
        ("", "/workspace"),
        ("/absolute", "/absolute"),
    ] {
        assert_eq!(path(base, home, input).unwrap(), Path::new(expected))
    }
    assert!(path(base, home, "x\0y").is_err());
    assert!(
        Counts {
            roots: 4,
            entries: 1,
            size: 0
        }
        .validate()
        .is_err()
    )
}

#[test]
fn incomplete_or_conflicting_archive_does_not_overwrite_an_existing_file() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("a");
    let other = temp.path().join("b");
    let dest = temp.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(&file, "replace").unwrap();
    fs::write(&other, "other").unwrap();
    fs::write(dest.join("a"), "original").unwrap();
    let input = Inputs::collect(&[file, other], false, false).unwrap();
    let counts = input.counts;
    let mut bytes = Vec::new();
    input.write(&mut bytes).unwrap();
    let receive = |data: &[u8]| {
        Destination::new(dest.clone(), counts)
            .unwrap()
            .receive(data)
    };
    for end in [100, bytes.len() / 2, bytes.len() - 512, bytes.len() - 1] {
        assert!(receive(&bytes[..end]).is_err());
        assert_eq!(fs::read(dest.join("a")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
    }
    fs::create_dir(dest.join("b")).unwrap();
    assert!(receive(&bytes).is_err());
    assert_eq!(fs::read(dest.join("a")).unwrap(), b"original");
    fs::rename(dest.join("b"), dest.join("unrelated")).unwrap();
    receive(&bytes).unwrap();
    assert_eq!(fs::read(dest.join("a")).unwrap(), b"replace");
    assert_eq!(fs::read(dest.join("b")).unwrap(), b"other");
    assert!(dest.join("unrelated").is_dir());
}

#[cfg(unix)]
#[test]
fn neither_incoming_nor_existing_links_can_redirect_extraction() {
    let dir = tempfile::tempdir().unwrap();
    let tree = dir.path().join("source");
    let out = dir.path().join("out");
    let outside = dir.path().join("outside");
    for p in [&tree, &out, &outside] {
        fs::create_dir(p).unwrap()
    }
    fs::write(outside.join("value"), b"original").unwrap();
    std::os::unix::fs::symlink("../outside", tree.join("link")).unwrap();
    let copy = || {
        let inputs = Inputs::collect(std::slice::from_ref(&tree), true, false).unwrap();
        let counts = inputs.counts;
        let mut buf = Vec::new();
        inputs.write(&mut buf).unwrap();
        Destination::new(out.clone(), counts)
            .unwrap()
            .receive(buf.as_slice())
    };
    assert!(copy().is_err());
    assert!(!out.join("source").exists());
    fs::rename(tree.join("link"), dir.path().join("moved")).unwrap();
    fs::write(tree.join("value"), b"changed").unwrap();
    std::os::unix::fs::symlink(&outside, out.join("source")).unwrap();
    assert!(copy().is_err());
    assert_eq!(fs::read(outside.join("value")).unwrap(), b"original");
}

#[test]
fn a_destination_change_at_end_of_stream_rolls_back_earlier_replacements() {
    use std::io::{self, Read};

    // Simulate another writer creating the second file after the tar entries
    // have been staged, immediately before the sender closes its stream.
    struct ConcurrentWriter<'a> {
        stream: &'a [u8],
        destination: &'a Path,
    }

    impl Read for ConcurrentWriter<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.stream.is_empty() {
                fs::write(self.destination, b"other writer")?;
            }
            self.stream.read(buf)
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out");
    fs::create_dir(&dest).unwrap();
    let paths = ["a", "b"].map(|name| dir.path().join(name));
    for path in &paths {
        fs::write(path, b"new").unwrap()
    }
    fs::write(dest.join("a"), b"original").unwrap();
    let input = Inputs::collect(&paths, false, false).unwrap();
    let recv = Destination::new(dest.clone(), input.counts).unwrap();
    let mut bytes = Vec::new();
    input.write(&mut bytes).unwrap();
    let result = recv.receive(ConcurrentWriter {
        stream: &bytes,
        destination: &dest.join("b"),
    });
    assert!(result.is_err());
    assert_eq!(fs::read(dest.join("a")).unwrap(), b"original");
    assert_eq!(fs::read(dest.join("b")).unwrap(), b"other writer");
}
