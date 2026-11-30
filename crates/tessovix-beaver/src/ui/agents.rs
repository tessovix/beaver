//! `/api/agents`: the state of each agent, and connect and remove.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Json, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use super::manage::{Failure, Manage, Shared, accept, blocking};
use crate::setup::{self, Agent, Plan, Status, Unmanaged};

#[cfg(test)]
mod tests;

#[derive(Serialize)]
pub(super) struct View {
    id: Agent,
    name: &'static str,
    #[serde(flatten)]
    status: Status,
}

#[derive(Serialize)]
pub(super) struct List {
    url: String,
    agents: Vec<View>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    agent: Agent,
    remove: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Confirmed {
    agent: Agent,
    remove: bool,
    /// The old value that the page showed. The field must be there, also as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    before: Option<String>,
    /// The new value that the page showed. The field must be there, also as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    after: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Done {
    message: String,
}

pub(super) async fn list(State(state): State<Shared>) -> Result<Json<List>, Failure> {
    blocking(move || {
        let url = state.proxy_url()?;
        let machine = &state.machine;
        let agents = Agent::ALL
            .into_iter()
            .map(|id| View {
                id,
                name: id.name(),
                status: setup::status(id, &url, machine.windows, &machine.env, &machine.place),
            })
            .collect();
        Ok(Json(List { url, agents }))
    })
    .await
}

/// The plan for the proxy URL of this run. A setup message is for the user.
fn plan(state: &Manage, agent: Agent, remove: bool) -> Result<Plan, Failure> {
    let url = state.proxy_url()?;
    let machine = &state.machine;
    let (windows, env) = (machine.windows, &machine.env);
    setup::plan(agent, &url, remove, windows, env, &machine.place).map_err(|e| {
        tracing::warn!(error = ?e, "cannot plan the setup");
        let status = if e.is::<Unmanaged>() {
            StatusCode::FORBIDDEN
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        Failure::new(status, e.to_string())
    })
}

pub(super) async fn preview(
    State(state): State<Shared>,
    body: Result<Json<Change>, JsonRejection>,
) -> Result<Json<Plan>, Failure> {
    let change = accept(body)?;
    blocking(move || plan(&state, change.agent, change.remove).map(Json)).await
}

pub(super) async fn apply(
    State(state): State<Shared>,
    body: Result<Json<Confirmed>, JsonRejection>,
) -> Result<Json<Done>, Failure> {
    let confirmed = accept(body)?;
    // The blocking task owns the lock. A client that leaves does not start a second write.
    let lock = state.write_lock().await;
    blocking(move || {
        let _lock = lock;
        let plan = plan(&state, confirmed.agent, confirmed.remove)?;
        if plan.before != confirmed.before || plan.after != confirmed.after {
            let message = "the change is not the same as in the preview: look at it again";
            return Err(Failure::new(StatusCode::CONFLICT, message));
        }
        let message =
            setup::apply(&plan).map_err(|e| Failure::internal(e.to_string(), &format!("{e:#}")))?;
        Ok(Json(Done { message }))
    })
    .await
}
