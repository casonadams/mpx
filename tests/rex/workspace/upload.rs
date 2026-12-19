use mpx::rex::workspace::Upload;
use std::{fs, path::PathBuf};

#[test]
fn clipboard_upload_rejects_non_images_missing_data_and_invalid_encoding() {
    for uri in [
        "file:///tmp/clipboard.png",
        "data:text/plain;base64,YQ==",
        "data:image/png;base64,",
        "data:image/png;base64,%%%%",
    ] {
        assert!(Upload::clipboard_image(uri).is_err(), "{uri}");
    }
}

#[test]
fn an_upload_is_reviewed_as_a_whole_and_keeps_the_selection_order() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("two words");
    let second = dir.path().join("blank");
    fs::write(&first, "one").unwrap();
    fs::write(&second, []).unwrap();
    let selected = Upload::prepare(vec![second.clone(), first.clone()]).unwrap();
    assert_eq!(
        selected.files().collect::<Vec<_>>(),
        [(second.to_str().unwrap(), 0), (first.to_str().unwrap(), 3)]
    );
    assert!(Upload::prepare(vec![first.clone(), dir.path().to_owned()]).is_err());
    assert!(Upload::prepare(vec![first.clone(); 257]).is_err());
    assert!(Upload::prepare(vec![]).is_err());
    assert!(Upload::prepare(vec![PathBuf::from("relative")]).is_err());
    #[cfg(unix)]
    {
        let link = dir.path().join("alias");
        std::os::unix::fs::symlink(&first, &link).unwrap();
        assert!(Upload::prepare(vec![link]).is_err());
    }
}

#[test]
fn dropped_urls_must_describe_unambiguous_files_on_this_device() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a #100%.txt");
    fs::write(&file, b"1234").unwrap();
    let folder = dir
        .path()
        .to_str()
        .unwrap()
        .replace('\\', "/")
        .replace(' ', "%20");
    let base = format!("file:///{}", folder.trim_start_matches('/'));
    let url = format!("{base}/a%20%23100%25.txt");
    let selected = Upload::dropped(std::slice::from_ref(&url)).unwrap();
    assert_eq!(
        selected.files().collect::<Vec<_>>(),
        [(file.to_str().unwrap(), 4)]
    );
    for value in [
        url.replacen("file://", "file://server", 1),
        url.replacen("file:", "https:", 1),
        format!("{base}/../a"),
        format!("{base}/a%2Ffile"),
        format!("{base}/a%00file"),
        format!("{base}/%E2%80%AEtxt"),
    ] {
        assert!(Upload::dropped(&[url.clone(), value]).is_err());
    }
    assert!(Upload::dropped(&vec![url; 257]).is_err());
    let disguised = dir.path().join("image\u{202e}txt");
    fs::write(&disguised, []).unwrap();
    assert!(Upload::prepare(vec![disguised]).is_err());
}
