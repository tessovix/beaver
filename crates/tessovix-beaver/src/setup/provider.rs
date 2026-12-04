//! `beaver setup opencode --provider ID`: adds the `beaver` provider block to the opencode config.
//! The block has the proxy address and the model list of a saved provider. It has no API key.

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

use super::manual::from_home;
use super::{
    Agent, Env, OPENCODE_SCHEMA, config_path, non_empty_env, read_optional, write_with_backup,
};
use crate::container::Place;
use crate::models::Cache;
use crate::providers::{ApiKind, ProviderFile};

#[cfg(test)]
mod tests;

const GROUP: &str = "providers";
const BLOCK: &str = "beaver";
const BLOCK_NAME: &str = "Beaver";
const PACKAGE: &str = "@opencode/ai/providers/openai-compatible";
const KEY_VARIABLE: &str = "BEAVER_API_KEY";

/// The block that Beaver adds. A model id with a control character does not go in.
fn block(url: &str, model_ids: &[&String]) -> Value {
    let models: Map<String, Value> = model_ids
        .iter()
        .filter(|id| !id.is_empty() && !id.chars().any(char::is_control))
        .map(|id| ((*id).clone(), json!({ "name": id })))
        .collect();
    json!({
        "name": BLOCK_NAME,
        "env": [KEY_VARIABLE],
        "package": PACKAGE,
        "settings": { "baseURL": format!("{}/v1", url.trim_end_matches('/')) },
        "models": models,
    })
}

/// True if Beaver made this block: it has the name and the package of Beaver.
fn is_beaver_block(block: &Value) -> bool {
    block.get("name").and_then(Value::as_str) == Some(BLOCK_NAME)
        && block.get("package").and_then(Value::as_str) == Some(PACKAGE)
}

/// Sets the Beaver block in JSON text, or removes it (`block` is `None`). Returns the new text,
/// or `None` if nothing changes. Fails if the text is not a JSON object, or if a block that
/// Beaver did not make has the same key.
fn edit(existing: Option<&str>, block: Option<&Value>) -> Result<Option<String>> {
    let mut root = match existing {
        Some(text) => {
            serde_json::from_str::<Value>(text).context("config file is not valid JSON")?
        }
        None => json!({ "$schema": OPENCODE_SCHEMA }),
    };
    let Some(object) = root.as_object_mut() else {
        bail!("config file root is not a JSON object");
    };
    let group = match object.get_mut(GROUP) {
        Some(group) => group
            .as_object_mut()
            .with_context(|| format!("config key `{GROUP}` is not a JSON object"))?,
        None if block.is_none() => return Ok(None),
        None => object
            .entry(GROUP)
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .context("cannot add the provider group")?,
    };
    let old = group.get(BLOCK);
    if old.is_some_and(|old| !is_beaver_block(old)) {
        bail!("`{GROUP}.{BLOCK}` exists and Beaver did not make it; rename or remove it first");
    }
    match block {
        Some(block) if old == Some(block) => return Ok(None),
        Some(block) => {
            group.insert(BLOCK.to_owned(), block.clone());
        }
        None if old.is_none() => return Ok(None),
        None => {
            group.shift_remove(BLOCK);
            if group.is_empty() {
                object.shift_remove(GROUP);
            }
        }
    }
    let mut text = serde_json::to_string_pretty(&root).context("cannot write JSON")?;
    text.push('\n');
    Ok(Some(text))
}

/// Adds the block of the saved provider `id` to the opencode config, or removes the block of
/// Beaver (`remove`). Returns a message for the user. `id` must be in `file`, except on removal.
pub fn run_provider(
    id: &str,
    url: &str,
    remove: bool,
    file: &ProviderFile,
    lists: &Cache,
    place: &Place,
) -> Result<String> {
    run_with(
        id,
        url,
        remove,
        (file, lists, place),
        cfg!(windows),
        &non_empty_env,
    )
}

fn run_with(
    id: &str,
    url: &str,
    remove: bool,
    (file, lists, place): (&ProviderFile, &Cache, &Place),
    windows: bool,
    env: Env,
) -> Result<String> {
    let path = config_path(Agent::Opencode, windows, env)?;
    if !place.manages(&path) {
        bail!(
            "Beaver cannot edit {} in a container: mount the opencode directory, or edit the file \
             on the host",
            from_home(&path, env).display()
        );
    }
    if !path.exists() && path.with_extension("jsonc").exists() {
        bail!("found a .jsonc file but no .json file; Beaver cannot edit JSONC");
    }
    let new_block = if remove {
        None
    } else {
        let Some(provider) = file.providers.iter().find(|provider| provider.id == id) else {
            let known: Vec<&str> = file.providers.iter().map(|p| p.id.as_str()).collect();
            bail!(
                "no saved provider has the id `{id}`; known ids: {}",
                known.join(", ")
            );
        };
        let list = lists.list(&provider.id, &provider.base_url);
        let Some(list) = list.filter(|list| !list.models.is_empty()) else {
            bail!("provider `{id}` has no model list; update it on the Providers page");
        };
        let ids: Vec<&String> = list.models.keys().collect();
        Some(block(url, &ids))
    };
    let existing = read_optional(&path)?;
    let Some(text) = edit(existing.as_deref(), new_block.as_ref())? else {
        return Ok(format!("Nothing to change in {}.", path.display()));
    };
    write_with_backup(&path, &text)?;
    if remove {
        return Ok(format!(
            "Removed the Beaver provider in {}.\nRestart opencode to stop using it.",
            path.display()
        ));
    }
    let selected = file.selected.of(ApiKind::Chat) == Some(id);
    let note = if selected {
        ""
    } else {
        "\nNOTE: This provider is not selected for chat completions. The proxy uses the selected one."
    };
    Ok(format!(
        "Added the Beaver provider to {}.\nSet {KEY_VARIABLE} to your Beaver key, then run \
         `opencode run --model beaver/<model id>`.{note}",
        path.display()
    ))
}
