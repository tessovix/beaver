//! The tries of one request with rotation. Nothing goes to the client before the last try.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use tokio_stream::StreamExt as _;

use super::Keeper;
use super::classify::{Verdict, can_start, says_blocked, verdict};
use super::keeper::Refused;
use crate::providers::{Candidate, OffCause, Upstream};
use crate::serve::now_ms;
use crate::serve::send::{Reply, UpstreamStream};

/// Beaver reads this much of a 403 body at the most.
const BLOCK_BODY_BYTES: usize = 64 * 1024;
/// The wait for that part of the body.
const BLOCK_BODY_TIMEOUT: Duration = Duration::from_secs(10);

/// Reads the start of a body and looks for a word of a block. The returned body has the same
/// content as `body`.
async fn read_block(body: UpstreamStream) -> (UpstreamStream, bool) {
    let mut rest = body.fuse();
    let mut head = Vec::new();
    let mut text = Vec::new();
    let read = async {
        while text.len() < BLOCK_BODY_BYTES {
            let Some(chunk) = rest.next().await else {
                break;
            };
            if let Ok(bytes) = &chunk {
                let room = BLOCK_BODY_BYTES - text.len();
                text.extend_from_slice(&bytes[..bytes.len().min(room)]);
            }
            let failed = chunk.is_err();
            head.push(chunk);
            if failed {
                break;
            }
        }
    };
    // After the timeout, the part that arrived decides.
    tokio::time::timeout(BLOCK_BODY_TIMEOUT, read).await.ok();
    let blocked = says_blocked(&text);
    (Box::pin(tokio_stream::iter(head).chain(rest)), blocked)
}

/// Sends the request with the key at `first`, then with each next usable key, until a reply is
/// final. If no further key can be used, the result is the last reply of the provider. A
/// network error ends the tries.
pub(in crate::serve) async fn tries<F>(
    keeper: &Arc<Keeper>,
    upstream: &Upstream,
    first: usize,
    started: Instant,
    send: impl Fn(&Candidate) -> F,
) -> Result<Reply, reqwest::Error>
where
    F: Future<Output = Result<Reply, reqwest::Error>>,
{
    let provider = upstream.provider.as_str();
    let mut refused = Refused::new(keeper, provider);
    let mut index = first;
    loop {
        let key = &upstream.keys[index];
        let mut reply = send(key).await?;
        let now = now_ms();
        match verdict(reply.status, &reply.headers, now) {
            Verdict::Accepted => {
                keeper.accept(&key.id, now);
                refused.accepted();
                return Ok(reply);
            }
            Verdict::Limit(wait) => keeper.limit(&key.id, wait, now),
            Verdict::Payment => {
                keeper.pause(&key.id, StatusCode::PAYMENT_REQUIRED.as_u16(), now);
            }
            Verdict::Unauthorized => refused.add(key),
            Verdict::Forbidden => {
                let (body, blocked) = read_block(reply.body).await;
                reply.body = body;
                if !blocked {
                    return Ok(reply);
                }
                keeper.turn_off(provider, key, OffCause::Blocked, now);
            }
            Verdict::Final => return Ok(reply),
        }
        let status = reply.status.as_u16();
        tracing::warn!(%provider, key = %key.id, status, "the provider did not accept the key");
        let next = can_start(started.elapsed())
            .then(|| keeper.next(&upstream.keys, index + 1, now_ms()))
            .flatten();
        match next {
            Some(next) => index = next,
            None => return Ok(reply),
        }
    }
}
