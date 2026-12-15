use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mpx::rex::TERMINAL;
use mpx::rex::data::{RETENTION, Reject, Source, Streams, apc};
use serde_json::json;
use std::time::Instant;

fn source(protocol: &str) -> Source {
    Source {
        user: 7,
        client: "c".into(),
        session: "s".into(),
        block: "b".into(),
        data_ref: "terminal".into(),
        protocol: Some(protocol.into()),
    }
}

fn ticket(streams: &mut Streams, protocol: &str, now: Instant) -> Vec<u8> {
    let t = streams.issue(source(protocol), now).unwrap();
    assert_eq!(t["expires_in_ms"], 60_000);
    let mut hello = vec![1];
    hello.extend(
        URL_SAFE_NO_PAD
            .decode(t["ticket"].as_str().unwrap())
            .unwrap(),
    );
    assert_eq!(hello.len(), 17);
    hello
}

fn resume(welcome: &[u8], count: u64) -> Vec<u8> {
    let mut bytes = vec![2];
    bytes.extend_from_slice(&welcome[1..17]);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes
}

#[test]
fn tickets_are_one_use_even_when_rejected_and_tied_to_user_and_protocol() {
    let now = Instant::now();
    let mut s = Streams::default();
    let mut check = |proto: &str, user, at, reason| {
        let t = ticket(&mut s, proto, now);
        assert_eq!(s.open(&t, user, at).err(), Some(reason));
        assert_eq!(s.open(&t, 7, at).err(), Some(Reject::Unknown));
    };
    check(TERMINAL, 3, now, Reject::Unknown);
    check("other", 7, now, Reject::Protocol);
    check(TERMINAL, 7, now + RETENTION, Reject::Unknown);
    assert_eq!(s.open(&[1; 16], 7, now).err(), Some(Reject::Malformed));
    assert_eq!(s.open(&[2; 24], 7, now).err(), Some(Reject::Malformed));
    assert_eq!(s.open(&[7; 25], 7, now).err(), Some(Reject::Malformed));
    assert!(s.issue(source("a b"), now).is_err());
}

#[test]
fn exact_byte_resume_rotates_token_replaces_old_stream_and_preserves_nonce() {
    let now = Instant::now();
    let mut s = Streams::default();
    let mut request = ticket(&mut s, TERMINAL, now);
    request.extend([4, 2]); // forward-compatible extensions
    let mut a = s.open(&request, 7, now).unwrap();
    assert_eq!(a.welcome[0], 0x81);
    assert_eq!(&a.welcome[17..20], &[0; 3]);
    assert_eq!(&a.welcome[20..24], &60000u32.to_le_bytes());
    assert_ne!(a.nonce, 0);
    let second = ticket(&mut s, TERMINAL, now);
    assert_eq!(s.open(&second, 7, now).err(), Some(Reject::Duplicate));
    s.delivered(&a, &[0; 20], None);
    s.delivered(&a, b"abc", Some(132));
    let r = resume(&a.welcome, 23);
    assert_eq!(s.open(&r, 3, now).err(), Some(Reject::Unknown));
    let b = s.open(&r, 7, now).unwrap();
    assert!(a.cancelled.try_recv().is_ok());
    assert_eq!(b.offset, Some(132));
    assert_eq!(b.nonce, a.nonce);
    assert_ne!(a.welcome, b.welcome);
    s.acknowledge(&b);
    assert_eq!(s.open(&r, 7, now).err(), Some(Reject::Unknown));
    s.close(&b, now, true);
    assert_eq!(
        s.open(&resume(&b.welcome, 23), 7, now + RETENTION).err(),
        Some(Reject::Unknown)
    );
    assert_eq!(
        apc(101, &json!({"type":"resize"})),
        b"\x1b_rex1;101;{\"type\":\"resize\"}\x1b\\"
    );
}

#[test]
fn closed_channels_free_the_slot_without_reusing_credentials() {
    let now = Instant::now();
    let mut s = Streams::default();
    let t = ticket(&mut s, TERMINAL, now);
    let a = s.open(&t, 7, now).unwrap();
    s.delivered(&a, &[1; 111], Some(0));
    s.close(&a, now, false);
    assert_eq!(
        s.open(&resume(&a.welcome, 111), 7, now).err(),
        Some(Reject::Lost)
    );
    assert_eq!(
        s.open(&resume(&a.welcome, 111), 8, now).err(),
        Some(Reject::Unknown)
    );
    let t = ticket(&mut s, TERMINAL, now);
    assert!(s.open(&t, 7, now).is_ok());
}

#[test]
fn lost_acknowledgements_replay_only_missing_wire_bytes_and_enforce_the_window() {
    let mut s = Streams::default();
    let now = Instant::now();
    let t = ticket(&mut s, TERMINAL, now);
    let a = s.open(&t, 7, now).unwrap();
    s.delivered(&a, &[0; 65536], Some(510));
    s.delivered(&a, b"abcdef", Some(516));
    s.close(&a, now, true);
    let b = s.open(&resume(&a.welcome, 65538), 7, now).unwrap();
    assert_eq!(b.offset, Some(516));
    assert_eq!(b.replay.as_ref(), b"cdef");
    s.delivered(&b, b"more", Some(520));
    let c = s.open(&resume(&b.welcome, 65541), 7, now).unwrap();
    assert_eq!(c.replay.as_ref(), b"fmore");
    assert_eq!(c.offset, Some(520));
}

#[test]
fn a_bad_byte_count_or_incomplete_snapshot_ends_only_that_stream() {
    let now = Instant::now();
    let mut s = Streams::default();
    for (count, offset, error) in [
        (65_542, None, Reject::Lost),
        (65_543, Some(516), Reject::Malformed),
        (5, Some(516), Reject::Lost),
    ] {
        let t = ticket(&mut s, TERMINAL, now);
        let mut a = s.open(&t, 7, now).unwrap();
        s.delivered(&a, &[0; 65_542], offset);
        assert_eq!(
            s.open(&resume(&a.welcome, count), 7, now).err(),
            Some(error)
        );
        assert!(a.cancelled.try_recv().is_ok());
        let corrected = resume(&a.welcome, 65_542);
        assert_eq!(s.open(&corrected, 7, now).err(), Some(Reject::Lost));
        assert_eq!(
            s.open(&corrected, 7, now + RETENTION).err(),
            Some(Reject::Unknown)
        );
    }
}

#[test]
fn retry_after_losing_the_welcome_is_valid_until_ack_or_a_fresh_ticket() {
    let now = Instant::now();
    let mut s = Streams::default();
    let t = ticket(&mut s, TERMINAL, now);
    let first = s.open(&t, 7, now).unwrap();
    s.delivered(&first, b"hello", Some(5));
    let request = resume(&first.welcome, 4);
    let dropped = s.open(&request, 7, now).unwrap();
    s.close(&dropped, now, true);
    let retry = s.open(&request, 7, now).unwrap();
    assert_eq!(retry.nonce, first.nonce);
    assert_eq!(retry.replay.as_ref(), b"o");
    s.acknowledge(&retry);
    assert_eq!(s.open(&request, 7, now).err(), Some(Reject::Unknown));
    s.close(&retry, now, true);
    let t = ticket(&mut s, TERMINAL, now);
    let fresh = s.open(&t, 7, now).unwrap();
    assert_ne!(fresh.nonce, first.nonce);
    assert_eq!(
        s.open(&resume(&retry.welcome, 5), 7, now).err(),
        Some(Reject::Lost)
    );
    let duplicate = ticket(&mut s, TERMINAL, now);
    assert_eq!(s.open(&duplicate, 7, now).err(), Some(Reject::Duplicate));
}
