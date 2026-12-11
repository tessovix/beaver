//! `/api/telemetry`: `GET` gives the next usage report and the state of the switch. `POST` saves
//! the answer of the user. The route needs the token of this run, and `POST` needs the origin of
//! the page. It reads local files only and sends nothing.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Json, State};
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::get;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, MAX_BODY_BYTES, Shared, accept, blocking, require_token};
use crate::meter::{self, Source};
use crate::telemetry::{self, Answer, Inputs, Payload, reason};

#[cfg(test)]
mod tests;

#[derive(Clone)]
struct TelemetryState {
    manage: Shared,
    source: Arc<Source>,
}

#[derive(Serialize)]
struct Reply {
    /// True if the report is on now.
    enabled: bool,
    /// Why it is on or off.
    reason: &'static str,
    /// The answer of the user: `unset`, `yes`, or `no`.
    answer: Answer,
    /// True if the page must ask the user: no answer, or an answer to an old question.
    question_due: bool,
    /// One sentence that tells what the report holds.
    summary: &'static str,
    /// The line about the server.
    send_note: &'static str,
    /// The next report.
    payload: Payload,
}

pub(super) fn routes(manage: Shared, source: Arc<Source>) -> Router {
    Router::new()
        .route("/api/telemetry", get(show).post(answer))
        .route_layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .route_layer(middleware::from_fn_with_state(
            Arc::clone(&manage),
            require_token,
        ))
        .with_state(TelemetryState { manage, source })
}

async fn show(State(state): State<TelemetryState>) -> Result<Json<Reply>, Failure> {
    let since_epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| Failure::internal("the clock is before 1970", &e))?;
    let unix_seconds = i64::try_from(since_epoch.as_secs())
        .map_err(|e| Failure::internal("the clock is not valid", &e))?;
    blocking(move || {
        let settings = state.manage.settings()?;
        let machine = &state.manage.machine;
        let why = reason(&settings, &machine.env);
        let home = meter::home_dir();
        let payload = telemetry::collect(&Inputs {
            source: &state.source,
            home: home.as_deref(),
            data: machine.data_dir.as_deref(),
            unix_seconds,
            effort_mode: settings.saver.effort,
        });
        Ok(Json(Reply {
            enabled: why.is_enabled(),
            reason: why.describe(),
            answer: settings.telemetry.answer,
            question_due: settings.telemetry.needs_question(),
            summary: telemetry::SUMMARY,
            send_note: telemetry::send_note(),
            payload,
        }))
    })
    .await
}

/// The body of `POST`: the answer of the user.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    answer: Answer,
}

/// The state after an answer.
#[derive(Serialize)]
struct Saved {
    enabled: bool,
    reason: &'static str,
    answer: Answer,
}

async fn answer(
    State(state): State<TelemetryState>,
    body: Result<Json<Choice>, JsonRejection>,
) -> Result<Json<Saved>, Failure> {
    let choice = accept(body)?;
    if choice.answer == Answer::Unset {
        return Err(Failure::new(
            StatusCode::BAD_REQUEST,
            "the answer must be yes or no",
        ));
    }
    let lock = state.manage.write_lock().await;
    blocking(move || {
        let _lock = lock;
        let mut settings = state.manage.settings()?;
        settings.telemetry.answer_now(choice.answer);
        settings
            .save(&state.manage.machine.settings_path)
            .map_err(|e| Failure::internal(e.to_string(), &format!("{e:?}")))?;
        let why = reason(&settings, &state.manage.machine.env);
        Ok(Json(Saved {
            enabled: why.is_enabled(),
            reason: why.describe(),
            answer: settings.telemetry.answer,
        }))
    })
    .await
}
