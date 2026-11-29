//! Pure text edits for agent config files (JSON and TOML).

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use super::CODEX_KEY;

/// Edits JSON text so that `path` holds `value`, or removes it. Returns the new text, or `None`
/// if nothing changes. `existing` is `None` when the file is missing.
pub fn edit_json(
    existing: Option<&str>,
    path: &[&str],
    value: &str,
    remove: bool,
    schema: Option<&str>,
) -> Result<Option<String>> {
    let mut root = match existing {
        Some(text) => {
            serde_json::from_str::<Value>(text).context("config file is not valid JSON")?
        }
        None => match schema {
            Some(s) => json!({ "$schema": s }),
            None => json!({}),
        },
    };
    let Some(obj) = root.as_object_mut() else {
        bail!("config file root is not a JSON object");
    };
    let changed = if remove {
        remove_path(obj, path, value)
    } else {
        set_path(obj, path, value)?
    };
    if !changed {
        return Ok(None);
    }
    let mut text = serde_json::to_string_pretty(&root).context("cannot write JSON")?;
    text.push('\n');
    Ok(Some(text))
}

fn set_path(obj: &mut Map<String, Value>, path: &[&str], value: &str) -> Result<bool> {
    let (key, rest) = path
        .split_first()
        .ok_or_else(|| anyhow!("empty key path"))?;
    if rest.is_empty() {
        let new = Value::String(value.to_owned());
        if obj.get(*key) == Some(&new) {
            return Ok(false);
        }
        obj.insert((*key).to_owned(), new);
        return Ok(true);
    }
    let child = obj
        .entry((*key).to_owned())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(child) = child.as_object_mut() else {
        bail!("config key `{key}` is not a JSON object");
    };
    set_path(child, rest, value)
}

/// Removes the leaf if it equals `value`, then prunes empty parents. Returns true on change.
fn remove_path(obj: &mut Map<String, Value>, path: &[&str], value: &str) -> bool {
    let Some((key, rest)) = path.split_first() else {
        return false;
    };
    if rest.is_empty() {
        if obj.get(*key).and_then(Value::as_str) != Some(value) {
            return false;
        }
        obj.remove(*key);
        return true;
    }
    let Some(child) = obj.get_mut(*key).and_then(Value::as_object_mut) else {
        return false;
    };
    if !remove_path(child, rest, value) {
        return false;
    }
    if child.is_empty() {
        obj.remove(*key);
    }
    true
}

/// Edits Codex TOML text with line edits. Returns the new text, or `None` if nothing changes.
pub fn edit_toml(text: &str, url: &str, remove: bool) -> Option<String> {
    let value = format!("{url}/v1");
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
    let table_start = lines
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    let key_idx = lines[..table_start].iter().position(|l| is_key_line(l));
    let new_line = format!("{CODEX_KEY} = \"{value}\"");
    if remove {
        let idx = key_idx.filter(|&i| line_value(lines[i]) == value)?;
        lines.remove(idx);
        return Some(lines.concat());
    }
    let Some(idx) = key_idx else {
        return Some(format!("{new_line}{eol}{text}"));
    };
    if line_value(lines[idx]) == value {
        return None;
    }
    let old = lines[idx];
    let ending = &old[old.trim_end_matches(['\r', '\n']).len()..];
    let replaced = format!("{new_line}{ending}");
    lines[idx] = &replaced;
    Some(lines.concat())
}

fn is_key_line(line: &str) -> bool {
    line.trim_start()
        .strip_prefix(CODEX_KEY)
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

fn line_value(line: &str) -> String {
    let rhs = line.split_once('=').map_or("", |(_, v)| v);
    rhs.trim().trim_matches('"').to_owned()
}
