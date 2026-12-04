//! The tool `beaver-models`: the models of each provider with delegation on.

use std::fmt::Write as _;

use serde::Deserialize;

use super::{Context, DelegateError, allowed};
use crate::models::{Cache, Model, ModelList};
use crate::providers::Provider;

const DEFAULT_LIMIT: usize = 40;
const MAX_LIMIT: usize = 200;
const MAX_QUERY_BYTES: usize = 200;
const HOUR_MS: u64 = 3_600_000;
const DATA_USE: &str =
    "Data use: unknown. Treat it as: the provider can keep and train on the data.";

/// The arguments of `beaver-models`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    provider: Option<String>,
    query: Option<String>,
    free: Option<bool>,
    limit: Option<usize>,
}

fn age(list: &ModelList, now_ms: u64) -> String {
    let Some(at) = list.fetched_ms else {
        return "no list yet".to_owned();
    };
    let hours = now_ms.saturating_sub(at) / HOUR_MS;
    let old = if list.is_fresh(now_ms) {
        ""
    } else {
        " (older than 24 hours)"
    };
    format!("{hours} h{old}")
}

fn price(model: &Model) -> String {
    let one = |price: Option<f64>| match price {
        Some(price) => format!("${price}"),
        None => "unknown".to_owned(),
    };
    let (input, output) = if model.free {
        (Some(0.0), Some(0.0))
    } else {
        (model.input, model.output)
    };
    format!("input {}, output {}", one(input), one(output))
}

/// The text for these providers. Pure.
fn render(providers: &[&Provider], lists: &Cache, query: &Query, now_ms: u64) -> String {
    let text = query.query.as_deref().unwrap_or_default().to_lowercase();
    let free_only = query.free.unwrap_or(false);
    let mut left = query.limit.unwrap_or(DEFAULT_LIMIT);
    let (mut found, mut shown) = (0, 0);
    let mut out = String::from("Prices are in USD for 1M tokens.\n");
    for provider in providers {
        let list = lists.list(&provider.id, &provider.base_url);
        let age = list.map_or_else(|| "no list yet".to_owned(), |list| age(list, now_ms));
        let _ = writeln!(
            out,
            "\nProvider: {} (id {}). Model list age: {age}.",
            provider.name, provider.id
        );
        match provider.usable_keys().next() {
            None => out.push_str("No usable key exists, so a task cannot go to this provider.\n"),
            Some(key) if key.free_only => {
                out.push_str("The key is \"Free only\": only free models work.\n");
            }
            Some(_) => {}
        }
        let models = list.into_iter().flat_map(|list| &list.models);
        for (id, model) in models {
            let wanted = id.to_lowercase().contains(&text) && (!free_only || model.free);
            // The file is on the disk, so a control character is possible.
            if !wanted || id.chars().any(char::is_control) {
                continue;
            }
            found += 1;
            if left == 0 {
                continue;
            }
            left -= 1;
            shown += 1;
            let mark = if model.free { "free" } else { "paid" };
            let _ = writeln!(out, "- {id} | {mark} | {}", price(model));
        }
    }
    let _ = write!(out, "\n{shown} of {found} models shown.\n{DATA_USE}");
    out
}

/// `beaver-models`: reads the files, and returns the text. Blocking.
pub fn list(context: &Context, query: &Query, now_ms: u64) -> Result<String, DelegateError> {
    if query.limit.is_some_and(|n| !(1..=MAX_LIMIT).contains(&n)) {
        return Err(DelegateError::Input("\"limit\" must be from 1 to 200"));
    }
    if query
        .query
        .as_ref()
        .is_some_and(|q| q.len() > MAX_QUERY_BYTES)
    {
        return Err(DelegateError::Input(
            "\"query\" must be 200 bytes at the most",
        ));
    }
    let file = context.store.read()?.unwrap_or_default();
    let providers = allowed(&file, query.provider.as_deref())?;
    let lists = Cache::read(&context.store.models_path())?;
    Ok(render(&providers, &lists, query, now_ms))
}

#[cfg(test)]
mod tests;
