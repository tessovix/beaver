//! The tools `beaver-delegate` and `beaver-result`.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::files::{self, Loaded};
use super::prompt::{Outcome, request_body, result_text};
use super::record::{Call, Pending, set_result};
use super::rules::MAX_FILES;
use super::{Context, DelegateError, allowed, now_ms, secrets, send};
use crate::models::{Cache, ModelList};
use crate::providers::{ApiKind, Provider, ProviderFile, Route, Snapshot, Upstream};
use crate::settings::Settings;
use crate::usage::Usage;

const MAX_TASK_CHARS: usize = 50_000;
const MAX_MODEL_BYTES: usize = 200;
const DEFAULT_OUTPUT: u32 = 8000;
const MAX_OUTPUT: u32 = 32_000;
/// The port of a proxy with no setting.
const DEFAULT_PORT: u16 = 4000;

/// The arguments of `beaver-delegate`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    task: String,
    model: String,
    provider: Option<String>,
    #[serde(default)]
    files: Vec<String>,
    max_output_tokens: Option<u32>,
}

impl Task {
    /// Checks the limits of each value, and returns the output limit.
    fn check(&self) -> Result<u32, DelegateError> {
        let refuse = |ok: bool, text| {
            if ok {
                Ok(())
            } else {
                Err(DelegateError::Input(text))
            }
        };
        let length = self.task.chars().take(MAX_TASK_CHARS + 1).count();
        refuse(
            !self.task.trim().is_empty() && length <= MAX_TASK_CHARS,
            "\"task\" must have 1 to 50000 characters",
        )?;
        let id = self.model.bytes().all(|b| b.is_ascii_graphic());
        refuse(
            id && !self.model.is_empty() && self.model.len() <= MAX_MODEL_BYTES,
            "\"model\" must be a model id of 1 to 200 visible ASCII characters",
        )?;
        refuse(
            self.files.len() <= MAX_FILES,
            "\"files\" must have 20 paths at the most",
        )?;
        let output = self.max_output_tokens.unwrap_or(DEFAULT_OUTPUT);
        refuse(
            (1..=MAX_OUTPUT).contains(&output),
            "\"max_output_tokens\" must be from 1 to 32000",
        )?;
        Ok(output)
    }
}

/// A request that passed each check.
struct Plan {
    upstream: Upstream,
    list: Option<ModelList>,
    keys: Vec<String>,
    body: Value,
    call: Call,
}

/// The ports that the proxy of this machine can use.
fn proxy_ports(context: &Context) -> Vec<u16> {
    let saved = Settings::load(&context.settings_path).ok().map(|s| s.port);
    let variable = context.proxy_port.as_ref().and_then(|v| v.parse().ok());
    [Some(DEFAULT_PORT), saved, variable]
        .into_iter()
        .flatten()
        .collect()
}

/// Each saved key as text. It fails if one key cannot open.
fn saved_keys(context: &Context, file: &ProviderFile) -> Result<Vec<String>, DelegateError> {
    if !file.has_keys() {
        return Ok(Vec::new());
    }
    let master = context.store.master()?;
    let master = master.as_ref().ok_or(DelegateError::Unreadable)?;
    file.key_texts(master).ok_or(DelegateError::Unreadable)
}

fn choose<'a>(file: &'a ProviderFile, wanted: Option<&str>) -> Result<&'a Provider, DelegateError> {
    match allowed(file, wanted)?.as_slice() {
        [one] => Ok(one),
        several => {
            // Two providers can have one name, so each name has its id.
            let names = several.iter().map(|p| format!("{} ({})", p.name, p.id));
            Err(DelegateError::Choose(names.collect::<Vec<_>>().join(", ")))
        }
    }
}

/// Does each check, and reads the files. Blocking. Nothing goes out before the end of it.
fn prepare(context: &Context, task: &Task, now_ms: u64) -> Result<Plan, DelegateError> {
    let max_output = task.check()?;
    let file = context.store.read()?.unwrap_or_default();
    let provider = choose(&file, task.provider.as_deref())?;
    let master = context.store.master()?;
    let Route::Ready(upstream) = Snapshot::route_of(provider, ApiKind::Chat, master.as_ref())
    else {
        return Err(DelegateError::NoKey);
    };
    let ports = proxy_ports(context);
    if upstream
        .local_port
        .is_some_and(|port| ports.contains(&port))
    {
        return Err(DelegateError::OwnAddress);
    }
    let lists = Cache::read(&context.store.models_path());
    // Only "free only" needs a list. For another key, a list gives only the price.
    let lists = if upstream.free_only {
        lists?
    } else {
        lists.unwrap_or_default()
    };
    let list = lists.list(&provider.id, &provider.base_url);
    let list = list.filter(|list| list.fetched_ms.is_some()).cloned();
    if upstream.free_only {
        let fresh = list.as_ref().filter(|list| list.is_fresh(now_ms));
        if !fresh.ok_or(DelegateError::OldList)?.is_free(&task.model) {
            return Err(DelegateError::NotFree);
        }
    }
    let keys = saved_keys(context, &file)?;
    if let Some(kind) = secrets::find(&task.task, &keys) {
        return Err(DelegateError::TaskSecret(kind));
    }
    let files = load_files(context, task, &keys)?;
    let call = Call {
        id: Uuid::new_v4().simple().to_string(),
        time_ms: now_ms,
        provider: provider.name.clone(),
        model: task.model.clone(),
        files: files.len() as u64,
        bytes: files.iter().map(|file| file.text.len() as u64).sum(),
        input_tokens: None,
        output_tokens: None,
        cost_usd: None,
        duration_ms: 0,
        status: String::new(),
        error: None,
    };
    let body = request_body(&task.model, &task.task, &files, max_output);
    Ok(Plan {
        upstream,
        list,
        keys,
        body,
        call,
    })
}

/// A task with no file needs no project directory.
fn load_files(
    context: &Context,
    task: &Task,
    keys: &[String],
) -> Result<Vec<Loaded>, DelegateError> {
    if task.files.is_empty() {
        return Ok(Vec::new());
    }
    let root = files::project_root(
        context.project_dir.as_deref(),
        context.current_dir.as_deref(),
        context.home.as_deref(),
    )?;
    files::load(&root, &task.files, keys)
}

/// The prompt tokens (with the cache) and the reply tokens.
fn tokens(usage: &Usage) -> (Option<u64>, Option<u64>) {
    let parts = [
        usage.input_tokens,
        usage.cache_read_tokens,
        usage.cache_write_tokens,
    ];
    let input = parts.iter().any(Option::is_some).then(|| {
        let known = parts.into_iter().flatten();
        known.fold(0, u64::saturating_add)
    });
    (input, usage.output_tokens)
}

/// `beaver-delegate`: sends the task to the provider, records the request, and returns the
/// result text.
pub async fn delegate(context: Arc<Context>, task: Task) -> Result<String, DelegateError> {
    let files = Arc::clone(&context);
    let plan = tokio::task::spawn_blocking(move || prepare(&files, &task, now_ms()))
        .await
        .map_err(|_| DelegateError::Stopped)??;
    // The port list of `prepare` knows only some ports. This probe finds a proxy on any port.
    if crate::serve::is_local_beaver(&plan.upstream).await {
        return Err(DelegateError::OwnAddress);
    }
    let (id, time_ms) = (plan.call.id.clone(), plan.call.time_ms);
    let mut pending = Pending::new(context.records.clone(), plan.call);
    let sent = send::send(&plan.upstream, &plan.body, &plan.keys, send::TIMEOUT);
    let (usage, reply) = sent.await;
    let (input, output) = tokens(&usage);
    // The price is the price of the model list of the provider.
    let price = plan.list.and_then(|list| list.price(&pending.call.model));
    let cost = price.and_then(|price| price.cost(&usage, time_ms));
    pending.call.input_tokens = input;
    pending.call.output_tokens = output;
    pending.call.cost_usd = cost;
    let duration_ms = pending.elapsed_ms();
    let (model, provider) = (pending.call.model.clone(), pending.call.provider.clone());
    pending.finish(reply.as_ref().err().map(send::SendError::kind), duration_ms);
    let reply = reply.map_err(|error| DelegateError::Send {
        id: id.clone(),
        error,
    })?;
    // A provider can put the key in its reply.
    let reply = plan
        .keys
        .iter()
        // A very short key is not a secret that a search can find.
        .filter(|key| key.len() >= secrets::MIN_SAVED_BYTES)
        .fold(reply, |reply, key| {
            reply.replace(key.as_str(), "[key removed]")
        });
    Ok(result_text(&Outcome {
        id: &id,
        model: &model,
        provider: &provider,
        tokens: input.zip(output),
        cost,
        duration_ms,
        reply: &reply,
    }))
}

/// `beaver-result`: records the pass or fail of a delegated task. Blocking.
pub fn verdict(context: &Context, id: &str, passed: bool) -> Result<String, DelegateError> {
    set_result(&context.records, id, passed, now_ms())?;
    let result = if passed { "passed" } else { "failed" };
    Ok(format!("Recorded: the delegated task {id} {result}."))
}
