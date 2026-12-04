//! Response tap: builds the profile row when the proxied stream ends or is dropped.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use tokio::sync::mpsc;
use tokio_stream::Stream;

use super::send::UpstreamStream;
use super::{AppState, elapsed_ms, error_response, header_str, is_anthropic, now_ms};
use crate::price::{Price, Seller, row_costs};
use crate::profile::{Api, Features, Row, agent_from_ua};
use crate::providers::Upstream;
use crate::usage::UsageTap;

/// Builds the row when dropped: at stream end, or when the client goes away (`aborted`).
pub(super) struct Guard {
    pub(super) tx: mpsc::Sender<Row>,
    pub(super) st: AppState,
    pub(super) row: Row,
    /// The seller at the upstream of this request.
    pub(super) seller: Option<&'static Seller>,
    /// The price in the model list of the saved provider that gets this request.
    pub(super) listed: Option<Price>,
    pub(super) started: Instant,
    pub(super) tap: Option<UsageTap>,
    pub(super) finished: bool,
}

impl Guard {
    pub(super) fn new(
        st: &AppState,
        api: Api,
        f: &Features,
        headers: &HeaderMap,
        session_hdr: Option<&str>,
        started: Instant,
    ) -> Self {
        let salt = &st.cfg.salt;
        let row = Row {
            ts: now_ms(),
            api,
            agent: agent_from_ua(header_str(headers, "user-agent").unwrap_or_default()).to_owned(),
            model: f.model.clone(),
            stream: f.stream,
            est_input_tokens: f.est_input_tokens,
            system_chars: f.system_chars,
            message_count: f.message_count,
            user_turns: f.user_turns,
            tool_count: f.tool_count,
            tool_result_count: f.tool_result_count,
            has_image: f.has_image,
            max_tokens: f.max_tokens,
            call_type: f.call_type(),
            project: f.project(salt),
            session: f.session(salt, session_hdr),
            turn_index: f.user_turns,
            first_in_session: false,
            status: 0,
            error: None,
            ttft_ms: None,
            duration_ms: 0,
            aborted: false,
            input_tokens: None,
            cache_read_tokens: None,
            cache_write_tokens: None,
            output_tokens: None,
            cost_usd: None,
            route: "frontier".to_owned(),
            route_reason: "passthrough".to_owned(),
            uncached_cost_usd: None,
            list_cost_usd: None,
            script: f.script.map(|(script, _)| script),
            script_chars: f.script.map(|(_, chars)| chars),
        };
        Self {
            tx: st.cfg.rows.clone(),
            st: Arc::clone(st),
            row,
            seller: if is_anthropic(headers) {
                st.anthropic_seller
            } else {
                st.openai_seller
            },
            listed: None,
            started,
            tap: None,
            finished: false,
        }
    }

    /// The request goes to a saved provider: its seller and its list price apply.
    pub(super) fn use_saved(&mut self, upstream: &Upstream) {
        self.seller = upstream.seller;
        let list = upstream.list.as_deref();
        self.listed = list.and_then(|list| list.price(&self.row.model));
    }

    pub(super) fn on_chunk(&mut self, chunk: &[u8]) {
        if self.row.ttft_ms.is_none() {
            self.row.ttft_ms = Some(elapsed_ms(self.started));
        }
        if let Some(tap) = &mut self.tap {
            tap.push(chunk);
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut row = self.row.clone();
        row.duration_ms = elapsed_ms(self.started);
        row.aborted = !self.finished;
        if let Some(tap) = self.tap.take() {
            let u = tap.finish();
            if row.route == super::ROUTE_LOCAL {
                row.cost_usd = Some(0.0);
            } else {
                let prices = &self.st.cfg.prices;
                let costs = row_costs(prices, self.seller, self.listed, &row.model, &u, row.ts);
                row.cost_usd = costs.cost;
                row.uncached_cost_usd = costs.uncached;
                row.list_cost_usd = costs.list;
            }
            row.input_tokens = u.input_tokens;
            row.cache_read_tokens = u.cache_read_tokens;
            row.cache_write_tokens = u.cache_write_tokens;
            row.output_tokens = u.output_tokens;
            row.error = u.error.or(row.error);
        }
        if self.tx.try_send(row).is_err() {
            tracing::warn!("profile queue full or closed; row dropped");
        }
    }
}

const REDIRECT: &str = "The saved provider sent a redirect. Beaver does not follow it. Check \
     the base address of the provider.";

/// The reply to a redirect of a saved provider. The row of the request gets the error. The
/// client must not follow a redirect with its Beaver key to another host.
pub(super) fn refuse_redirect(guard: Option<Guard>) -> Response {
    tracing::warn!("the saved provider sent a redirect");
    if let Some(mut g) = guard {
        g.row.status = StatusCode::BAD_GATEWAY.as_u16();
        g.row.error = Some("upstream_redirect".to_owned());
        g.finished = true;
    }
    error_response(StatusCode::BAD_GATEWAY, REDIRECT, "bad_gateway")
}

/// Response body that passes chunks through untouched while feeding the guard.
pub(super) struct Tapped {
    pub(super) inner: UpstreamStream,
    pub(super) guard: Option<Guard>,
}

impl Stream for Tapped {
    type Item = Result<Bytes, reqwest::Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = &mut *self;
        let poll = this.inner.as_mut().poll_next(cx);
        if let Some(g) = &mut this.guard {
            match &poll {
                Poll::Ready(Some(Ok(b))) => g.on_chunk(b),
                Poll::Ready(None) => g.finished = true,
                _ => {}
            }
        }
        poll
    }
}
