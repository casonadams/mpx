use mpx::rex::ownership::{Action::*, Claims};

#[test]
fn restore_requires_no_intervening_owner_change() {
    let mut claims = Claims::default();
    claims.change("desktop", Take);
    claims.change("phone", Take);
    claims.change("phone", Lost);
    assert_eq!(claims.owner(), Some("desktop"));
    claims.change("desktop", Take);
    claims.change("phone", Restore);
    assert_eq!(claims.owner(), Some("phone"));

    claims.change("phone", Lost);
    claims.change("other", Take);
    claims.change("phone", Restore);
    assert_eq!(claims.owner(), Some("other"));
    claims.change("other", Disown);
    assert_eq!(claims.owner(), Some("desktop"));
    claims.change("desktop", Disconnect);
    assert_eq!(claims.owner(), Some("phone"));
}

#[test]
fn only_connected_claims_are_eligible_and_a_take_precedes_a_later_request() {
    let mut claims = Claims::default();
    claims.change("one", Take);
    claims.change("two", Take);
    claims.change("three", Request);
    claims.change("two", Lost);
    assert_eq!(claims.owner(), Some("one"));
    claims.change("one", Lost);
    assert_eq!(claims.owner(), Some("three"));
    claims.change("two", Restore);
    assert_eq!(claims.owner(), Some("three"));
    claims.change("one", Restore);
    assert_eq!(claims.owner(), Some("one"));
    claims.change("one", Lost);
    claims.change("one", Disconnect);
    claims.change("one", Restore);
    assert_eq!(claims.owner(), Some("two"));
    claims.change("two", Disconnect);
    assert_eq!(claims.owner(), Some("three"));
}

#[test]
fn reconnect_after_someone_requests_an_unowned_block_waits_in_line() {
    let mut claims = Claims::default();
    claims.change("phone", Take);
    claims.change("phone", Lost);
    assert_eq!(claims.owner(), None);
    claims.change("desktop", Request);
    claims.change("phone", Restore);
    assert_eq!(claims.owner(), Some("desktop"));
    claims.change("desktop", Disown);
    assert_eq!(claims.owner(), Some("phone"));
}
