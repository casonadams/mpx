use mpx::rex::ports::{Listener, listeners};

#[test]
fn a_terminal_lists_only_its_own_tcp_listeners_with_numeric_addresses() {
    let fields = "p45
tIPv4
n127.0.0.1:9011
n127.0.0.1:9011
n127.0.0.1:55->127.0.0.1:80
nlocal:66
n*:0
n*:3000
p99
tIPv6
n[::1]:9999
p50
tIPv6
n*:3000
n[::1]:1443
n[::1]:65536
n[::1]:http
pbad
n[::1]:22";
    let found = listeners(fields, &[45, 50]);
    let expected = [
        (45, "127.0.0.1", 9011),
        (45, "0.0.0.0", 3000),
        (50, "::", 3000),
        (50, "::1", 1443),
    ];
    assert_eq!(found.len(), expected.len());
    for (pid, address, port) in expected {
        assert!(found.contains(&Listener {
            pid,
            address: address.parse().unwrap(),
            port
        }));
    }
}
