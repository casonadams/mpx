use super::*;

#[tokio::test]
async fn cp_roundtrips_binary_trees_and_patterns_and_does_not_leave_blocks() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        f.create_session().await;
        let root = f.dir.path();
        std::fs::create_dir_all(root.join("source/bin")).unwrap();
        let data: Vec<u8> = (0..300000).map(|i| i as u8).collect();
        std::fs::write(root.join("source/bin/file.bin"), &data).unwrap();
        std::fs::write(root.join("source/bin/two.bin"), b"hello").unwrap();
        std::os::unix::fs::symlink("bin/file.bin", root.join("source/link")).unwrap();
        f.run(&["cp", "-s", "project", "-r", "source", ":remote"], 0)
            .await;
        f.run(&["cp", "-s", "project", "-r", ":remote", "dest"], 0)
            .await;
        assert!(root.join("dest/link").is_symlink());
        assert_eq!(std::fs::read(root.join("dest/link")).unwrap(), data);
        std::fs::create_dir(root.join("files")).unwrap();
        f.run(
            &[
                "cp",
                "--progress",
                "-s",
                "project",
                ":remote/bin/*.bin",
                "files",
            ],
            0,
        )
        .await;
        assert_eq!(std::fs::read(root.join("files/file.bin")).unwrap(), data);
        assert_eq!(std::fs::read(root.join("files/two.bin")).unwrap(), b"hello");
        let blocks = f
            .json(&["api", "call", "session.list_blocks", "-s", "project"])
            .await;
        assert_eq!(blocks["blocks"].as_array().unwrap().len(), 1);
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn open_selects_one_live_app_and_waits_for_permission_without_blocking_its_other_actions() {
    use rex::remote::Endpoint;
    use rex::workspace::{Command as Edit, Connect, Update};
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let (handle, mut inbox) = Connect {
            endpoints: vec![Endpoint::parse(&fx.ep).unwrap()],
            pin: None,
            preferred: None,
            autostart: false,
        }
        .start();
        let Some(Update::State(board)) = inbox.recv().await else {
            panic!("missing workspace")
        };
        for (alias, accepted) in [(false, true), (true, false)] {
            let url = "https://example.invalid/test?q=1#commit";
            let mut cli = if alias {
                let mut named = fx.command(&["-C", &board.client, url]);
                named.arg0("rex-open");
                named
            } else {
                fx.command(&["open", url])
            };
            let result = cli.spawn().unwrap();
            let Some(Update::Open(link)) = inbox.recv().await else {
                panic!("no approval request")
            };
            assert_eq!(link.link.url(), url);
            assert_eq!(link.link.destination(), "https://example.invalid");
            handle.send(Edit::Refresh).unwrap();
            assert!(matches!(inbox.recv().await, Some(Update::State(_))));
            assert!(link.active());
            link.respond(accepted);
            let end = result.wait_with_output().await.unwrap();
            assert_eq!(
                end.status.success(),
                accepted,
                "{:?}",
                String::from_utf8_lossy(&end.stderr)
            );
            if !accepted {
                assert!(String::from_utf8_lossy(&end.stderr).contains("declined"));
            }
        }
        fx.run(
            &["open", "https://example.invalid", "file://other/tmp/no"],
            2,
        )
        .await;
        assert!(inbox.try_recv().is_err());
        drop(inbox);
        fx.close().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn open_file_waits_for_an_explicit_new_destination_and_never_overwrites() {
    use rex::remote::Endpoint;
    use rex::workspace::{Connect, Update};
    let check = async {
        let fx = Fixture::start().await;
        let session = fx.create_session().await;
        let root = fx.dir.path();
        let name = "résumé 100%#.txt";
        let source = root.join(name);
        let copy = root.join("saved");
        let bytes = b"a\0b\n\xff";
        std::fs::write(&source, bytes).unwrap();
        // Filesystems may return a different Unicode normalization from realpath.
        let resolved = source.canonicalize().unwrap();
        let resolved_name = resolved.file_name().unwrap().to_str().unwrap();
        let encoded_name = resolved_name.bytes().fold(String::new(), |mut url, b| {
            use std::fmt::Write;
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                url.push(b as char);
            } else {
                write!(url, "%{b:02X}").unwrap();
            }
            url
        });
        let (_handle, mut inbox) = Connect {
            endpoints: vec![Endpoint::parse(&fx.ep).unwrap()],
            pin: None,
            preferred: Some(session["session_id"].as_str().unwrap().to_owned()),
            autostart: false,
        }
        .start_desktop(None);
        let Some(Update::State(board)) = inbox.recv().await else {
            panic!("missing workspace");
        };
        let mut url = String::new();
        for action in ["decline", "save", "existing", "missing"] {
            if action == "existing" {
                std::fs::write(&source, b"replacement").unwrap();
            }
            if action == "missing" {
                std::fs::remove_file(&source).unwrap();
            }
            let input = if url.is_empty() { name } else { &url };
            let cli = fx
                .command(&["-C", &board.client, "open", input])
                .spawn()
                .unwrap();
            let link = loop {
                match inbox.recv().await {
                    Some(Update::State(_)) => continue,
                    Some(Update::Open(link)) => break link,
                    other => panic!("expected file request, got {other:?}"),
                }
            };
            assert!(
                link.link
                    .destination()
                    .ends_with(&format!("/{encoded_name}"))
            );
            assert_eq!(Path::new(link.link.file_source().unwrap()), resolved);
            url = link.link.url().to_owned();
            match action {
                "decline" => link.respond(false),
                "save" => link.save(copy.clone()).await.unwrap(),
                _ => {
                    link.save(copy.clone()).await.unwrap_err();
                }
            }
            let end = cli.wait_with_output().await.unwrap();
            assert_eq!(
                end.status.success(),
                action == "save",
                "{action}: {}",
                String::from_utf8_lossy(&end.stderr)
            );
            if action == "decline" {
                assert!(!copy.exists());
            } else {
                assert_eq!(std::fs::read(&copy).unwrap(), bytes);
            }
        }
        fx.run(&["open", name], 3).await;
        fx.run(&["open", "."], 2).await;
        while let Ok(update) = inbox.try_recv() {
            assert!(
                matches!(update, Update::State(_)),
                "unexpected update: {update:?}"
            );
        }
        drop(inbox);
        fx.close().await;
    };
    timeout(LIMIT, check).await.unwrap();
}
