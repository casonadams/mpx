use mpx::buffer::RingBuffer;
use mpx::vt::continuation::{Continuation, valid};

fn checkpoint(data: &[u8]) -> String {
    let mut log = RingBuffer::new(512);
    for part in data.chunks(3) {
        log.write(part);
    }
    Continuation::capture(&log).as_str().to_owned()
}

#[test]
fn saves_only_unfinished_state_and_omits_committed_actions() {
    for tail in [
        "\x1b",
        "\x1b(",
        "\x1b[33;4",
        "\x1b]2;Some name",
        "\x1bPzexample",
        "\x1b_Gi=700;hello",
        "\x1b]2;há界",
    ] {
        let input = format!("title\x1b[2Jwork{tail}");
        assert_eq!(checkpoint(input.as_bytes()), tail);
    }
    assert_eq!(checkpoint(b"\x1b[3\x071;4"), "\x1b[31;4");
    assert_eq!(checkpoint(b"\x1b]0;title\x1b"), "\x1b");
    for input in [
        b"\x1b[3\x181".as_slice(),
        b"\x1b[0m",
        b"\x1b]0;title\x07",
        b"\x1b[Hmore",
        b"\x1bc",
        b"\x1b_X\x1b\\",
        b"\x1bPq\x1a",
        b"\x1b]2;\xff",
    ] {
        assert_eq!(checkpoint(input), "");
    }
}

#[test]
fn accepts_only_a_single_unfinished_scalar_or_control() {
    for b in [
        b"\xf0".as_slice(),
        b"\xf0\x9f",
        b"\xf0\x9f\x90",
        b"\xe4\xb8",
        b"\xc2",
        b"",
        b"\x1b[",
        b"\x1b]0;",
    ] {
        assert!(valid(b), "{b:?}");
    }
    for b in [
        b"\x1b[31m".as_slice(),
        b"\xf0\x9f\x90\x80",
        b"a\xe2",
        b"\xff",
        b"\x1b[3\x071",
        b"\x1b]a\x1b",
        b"\x1b_X\x9b1",
        b"\x1b\x07",
    ] {
        assert!(!valid(b), "{b:?}");
    }
    let mut huge = vec![b'a'; (1 << 20) + 1];
    huge[..2].copy_from_slice(b"\x1b]");
    assert!(!valid(&huge));
}

#[test]
fn stream_controls_wait_for_the_end_of_each_escape_across_chunks() {
    use mpx::vt::continuation::Boundary;
    for cmd in [
        b"\x1b[4;3H".as_slice(),
        b"\x1b[7\x07;1m",
        b"\x1b]abc\x07",
        b"\x1b]abc\x1b\\",
        b"\x1b_G;\x1b\\",
        b"\x1bPq\x07ab\x1b\\",
        b"\x1b(0",
        b"\x1b]abc\x18",
        b"\x1b#8",
    ] {
        for cut in 1..cmd.len() {
            let mut log = RingBuffer::new(64);
            log.write(b"line\x1b[H");
            log.write(&cmd[..cut]);
            let mut state = Boundary::at(&log);
            assert_ne!(state, Boundary::Ground, "{cmd:?} at {cut}");
            state.advance(&cmd[cut..]);
            assert_eq!(state, Boundary::Ground);
            state.advance(b"no controls in this output");
            assert_eq!(state, Boundary::Ground);
        }
    }
}
