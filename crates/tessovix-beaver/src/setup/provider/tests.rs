#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{edit, run_with};
use crate::container::Place;
use crate::models::Cache;
use crate::providers::{MessagesAuth, Provider, ProviderFile};

const URL: &str = "http://127.0.0.1:4000";
const BASE: &str = "https://api.example.com";

fn tmp() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("beaver-provider-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn saved(selected: bool) -> ProviderFile {
    let mut file = ProviderFile::default();
    file.providers.push(Provider {
        id: "p1".to_owned(),
        name: "Fake".to_owned(),
        base_url: BASE.to_owned(),
        messages_auth: MessagesAuth::default(),
        delegate: false,
        rotate: false,
        keys: Vec::new(),
    });
    if selected {
        file.selected.chat = Some("p1".to_owned());
    }
    file
}

fn lists() -> Cache {
    let model = json!({"free": false, "input": null, "output": null,
        "cache_read": null, "cache_write": null});
    serde_json::from_value(json!({"providers": {"p1": {
        "base_url": BASE, "attempted_ms": 1, "fetched_ms": 1, "error": null,
        "models": {"model-a": model.clone(), "model-b": model}
    }}}))
    .unwrap()
}

fn go(home: &Path, id: &str, remove: bool, file: &ProviderFile, lists: &Cache) -> String {
    try_go(home, id, remove, file, lists).unwrap()
}

fn try_go(
    home: &Path,
    id: &str,
    remove: bool,
    file: &ProviderFile,
    lists: &Cache,
) -> anyhow::Result<String> {
    let home = home.to_string_lossy().into_owned();
    let env = move |name: &str| (name == "HOME").then(|| home.clone());
    run_with(id, URL, remove, (file, lists, &Place::Native), false, &env)
}

fn config(home: &Path) -> PathBuf {
    home.join(".config/opencode/opencode.json")
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn it_writes_the_block_with_the_models_and_no_key() {
    let home = tmp();
    let message = go(&home, "p1", false, &saved(true), &lists());
    assert!(!message.contains("NOTE"), "{message}");
    let root = read(&config(&home));
    let block = &root["providers"]["beaver"];
    assert_eq!(block["settings"]["baseURL"], "http://127.0.0.1:4000/v1");
    assert_eq!(block["env"], json!(["BEAVER_API_KEY"]));
    assert_eq!(block["models"]["model-a"], json!({"name": "model-a"}));
    assert_eq!(block["models"].as_object().unwrap().len(), 2);
    let text = std::fs::read_to_string(config(&home)).unwrap();
    assert!(!text.contains("sk-") && !text.contains("apiKey"), "{text}");
    let again = go(&home, "p1", false, &saved(true), &lists());
    assert!(again.starts_with("Nothing to change"), "{again}");
}

#[test]
fn it_notes_a_provider_that_the_proxy_does_not_use_for_chat() {
    let home = tmp();
    let message = go(&home, "p1", false, &saved(false), &lists());
    assert!(message.contains("NOTE"), "{message}");
}

#[test]
fn it_keeps_the_other_keys_and_makes_one_backup() {
    let home = tmp();
    let path = config(&home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let old = json!({"theme": "dark", "providers": {"other": {"name": "Mine"}}});
    std::fs::write(&path, old.to_string()).unwrap();
    go(&home, "p1", false, &saved(true), &lists());
    let root = read(&path);
    assert_eq!(root["theme"], "dark");
    assert_eq!(root["providers"]["other"], json!({"name": "Mine"}));
    assert!(root["providers"]["beaver"].is_object());
    let backup = path.with_extension("json.beaver-bak");
    assert_eq!(read(&backup), old);
    // Remove takes only the block of Beaver.
    go(&home, "p1", true, &saved(true), &lists());
    assert_eq!(read(&path), old);
}

#[test]
fn remove_deletes_an_empty_group_and_ignores_a_missing_block() {
    let home = tmp();
    go(&home, "p1", false, &saved(true), &lists());
    // The saved provider can be gone: remove still works.
    go(
        &home,
        "gone",
        true,
        &ProviderFile::default(),
        &Cache::default(),
    );
    let root = read(&config(&home));
    assert_eq!(root.get("providers"), None);
    let message = go(
        &home,
        "gone",
        true,
        &ProviderFile::default(),
        &Cache::default(),
    );
    assert!(message.starts_with("Nothing to change"), "{message}");
}

#[test]
fn it_refuses_a_file_that_is_not_json() {
    let home = tmp();
    let path = config(&home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ // a comment").unwrap();
    assert!(try_go(&home, "p1", false, &saved(true), &lists()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ // a comment");
    assert!(!path.with_extension("json.beaver-bak").exists());
}

#[test]
fn it_refuses_an_id_that_is_not_saved_and_a_provider_without_models() {
    let home = tmp();
    let error = try_go(&home, "../x", false, &saved(true), &lists()).unwrap_err();
    assert!(error.to_string().contains("no saved provider"), "{error}");
    let error = try_go(&home, "p1", false, &saved(true), &Cache::default()).unwrap_err();
    assert!(error.to_string().contains("no model list"), "{error}");
    assert!(!config(&home).exists());
}

#[test]
fn it_does_not_replace_a_block_that_beaver_did_not_make() {
    let existing = json!({"providers": {"beaver": {"name": "Mine"}}}).to_string();
    assert!(edit(Some(&existing), Some(&json!({"name": "Beaver"}))).is_err());
    assert!(edit(Some(&existing), None).is_err());
}

#[test]
fn it_refuses_a_jsonc_file_without_a_json_file() {
    let home = tmp();
    let path = config(&home);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path.with_extension("jsonc"), "{}").unwrap();
    assert!(try_go(&home, "p1", false, &saved(true), &lists()).is_err());
}
