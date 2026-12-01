//! With no store and no runtime, the keeper holds each change in memory.

use axum::http::HeaderValue;

use super::{Keeper, Refused};
use crate::providers::{Candidate, OffCause};
use crate::serve::now_ms;

const HOUR: u64 = 3_600_000;

fn keys() -> [Candidate; 2] {
    ["a", "b"].map(|id| Candidate {
        id: id.to_owned(),
        ciphertext: id.to_owned(),
        auth: HeaderValue::from_static("x"),
    })
}

#[test]
fn with_each_key_paused_the_wait_is_in_full_seconds_to_the_first_free_key() {
    let (keeper, keys) = (Keeper::new(None), keys());
    assert_eq!(keeper.first(&keys, 0), Ok(0));
    keeper.pause("a", 402, 0);
    assert_eq!(keeper.first(&keys, 0), Ok(1));
    keeper.limit("b", Some(1500), 0);
    assert_eq!(keeper.first(&keys, 0), Err(2));
    assert_eq!(keeper.first(&keys, 1499), Err(1));
    assert_eq!(keeper.first(&keys, 1500), Ok(1));
    keeper.limit("b", Some(2 * HOUR), 0);
    assert_eq!(keeper.first(&keys, 0), Err(3600));
}

#[test]
fn a_401_key_gets_one_hour_if_the_request_ends_with_no_success() {
    let (keeper, keys) = (Keeper::new(None), keys());
    let before = now_ms();
    let mut refused = Refused::new(&keeper, "p");
    refused.add(&keys[0]);
    assert_eq!(keeper.first(&keys, before), Ok(0));
    // Also a client that goes away ends the request.
    drop(refused);
    assert_eq!(keeper.first(&keys, before), Ok(1));
    assert_eq!(keeper.first(&keys, now_ms() + HOUR), Ok(0));
}

#[test]
fn a_401_key_is_off_after_a_later_success() {
    let (keeper, keys) = (Keeper::new(None), keys());
    let mut refused = Refused::new(&keeper, "p");
    refused.add(&keys[0]);
    refused.accepted();
    assert_eq!(keeper.first(&keys, now_ms() + 100 * HOUR), Ok(1));
}

#[test]
fn a_wait_for_keys_that_are_off_has_a_limit() {
    let (keeper, keys) = (Keeper::new(None), keys());
    for key in &keys {
        keeper.turn_off("p", key, OffCause::Blocked, 0);
    }
    assert_eq!(keeper.first(&keys, 0), Err(24 * 3600));
}
