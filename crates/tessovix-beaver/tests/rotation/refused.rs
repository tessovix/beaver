//! The replies 401 and 403: which key Beaver turns off.

use tessovix_beaver::providers::OffCause;

use super::mock::{Reply, status};
use super::{CHAT, ONE, THREE, TWO, chat, ready, saved_keys, send, state_file, wait_for};

#[tokio::test]
async fn a_401_then_a_success_turns_the_first_key_off() {
    let (rig, mock) = ready(true).await;
    mock.script(ONE, [status(401)]);
    assert_eq!(chat(&rig).await, 200);
    assert_eq!(mock.keys(), [ONE, TWO]);
    // The proxy skips the key at once.
    assert_eq!(chat(&rig).await, 200);
    assert_eq!(mock.keys(), [TWO]);
    let keys = wait_for(|| Some(saved_keys(&rig)).filter(|keys| !keys[0].enabled)).await;
    let reason = keys[0].off_reason.unwrap();
    assert_eq!(reason.cause, OffCause::Unauthorized);
    assert!(keys[1].enabled && keys[1].off_reason.is_none());
}

#[tokio::test]
async fn only_401_replies_turn_no_key_off() {
    let (rig, mock) = ready(true).await;
    for key in [ONE, TWO, THREE] {
        mock.script(key, [status(401)]);
    }
    assert_eq!(chat(&rig).await, 401);
    assert_eq!(mock.keys(), [ONE, TWO, THREE]);
    let (_, state) = state_file(&rig, 3).await;
    assert_eq!(state[&saved_keys(&rig)[2].id]["status"], 401);
    assert_eq!(chat(&rig).await, 429);
    assert!(mock.take().is_empty());
    let keys = saved_keys(&rig);
    assert!(keys.iter().all(|k| k.enabled && k.off_reason.is_none()));
}

#[tokio::test]
async fn a_401_before_a_500_gets_a_pause_and_stays_on() {
    let (rig, mock) = ready(true).await;
    mock.script(ONE, [status(401)]);
    mock.script(TWO, [status(500)]);
    assert_eq!(chat(&rig).await, 500);
    assert_eq!(mock.keys(), [ONE, TWO]);
    state_file(&rig, 1).await;
    assert!(saved_keys(&rig)[0].enabled);
}

#[tokio::test]
async fn a_403_with_a_block_word_turns_the_key_off() {
    let (rig, mock) = ready(true).await;
    let body = r#"{"error":{"message":"This account is Suspended."}}"#.to_owned();
    mock.script(
        ONE,
        [Reply {
            body,
            ..status(403)
        }],
    );
    assert_eq!(chat(&rig).await, 200);
    assert_eq!(mock.keys(), [ONE, TWO]);
    let keys = wait_for(|| Some(saved_keys(&rig)).filter(|keys| !keys[0].enabled)).await;
    assert_eq!(keys[0].off_reason.unwrap().cause, OffCause::Blocked);
}

#[tokio::test]
async fn each_other_403_comes_back_unchanged() {
    let (rig, mock) = ready(true).await;
    // The second body is longer than the part that Beaver reads.
    let long = format!("{}suspended", "no plan ".repeat(40_000));
    for body in ["no access to this model".to_owned(), long] {
        let reply = Reply {
            body: body.clone(),
            header: Some(("x-reason", "plan".to_owned())),
            ..status(403)
        };
        mock.script(ONE, [reply]);
        let (code, headers, got) = send(&rig, CHAT, &rig.beaver).await;
        assert_eq!(code, 403);
        assert_eq!(headers["x-reason"], "plan");
        assert!(got == body, "{} {}", got.len(), body.len());
        assert_eq!(mock.keys(), [ONE]);
    }
    assert!(saved_keys(&rig)[0].enabled);
}
