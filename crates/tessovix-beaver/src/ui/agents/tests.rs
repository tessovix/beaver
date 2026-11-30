use serde_json::{Value, json};

use crate::ui::harness::{Options, Rig, error_of, free_port};

const SECRET: &str = "SECRET-MARKER-77ab";

async fn ok(response: reqwest::Response) -> Value {
    let status = response.status();
    let body: Value = response.json().await.unwrap();
    assert_eq!(status, 200, "{body}");
    assert!(!body.to_string().contains(SECRET), "{body}");
    body
}

/// Writes a Claude Code settings file that holds a secret.
fn claude(rig: &Rig) -> (std::path::PathBuf, String) {
    let path = rig.home.0.join(".claude/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = json!({"env": {"ANTHROPIC_API_KEY": SECRET}, "model": "m"}).to_string();
    std::fs::write(&path, &text).unwrap();
    (path, text)
}

async fn preview(rig: &Rig, agent: &str, remove: bool) -> Value {
    let body = json!({"agent": agent, "remove": remove});
    ok(rig.post("/api/agents/preview", &body).await).await
}

/// Confirms the change that `plan` shows.
async fn apply(rig: &Rig, agent: &str, remove: bool, plan: &Value) -> reqwest::Response {
    let body = json!({"agent": agent, "remove": remove,
        "before": plan["before"], "after": plan["after"]});
    rig.post("/api/agents/apply", &body).await
}

async fn state(rig: &Rig, index: usize) -> Value {
    ok(rig.get("/api/agents").await).await["agents"][index].clone()
}

#[tokio::test]
async fn the_list_has_each_agent_and_the_url_of_the_settings() {
    let rig = Rig::start().await;
    claude(&rig);
    let list = ok(rig.get("/api/agents").await).await;
    let url = format!("http://127.0.0.1:{}", rig.proxy_port);
    assert_eq!(list["url"], url);
    let agents = list["agents"].as_array().unwrap();
    let ids: Vec<&str> = agents.iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["claude-code", "codex", "opencode"]);
    for agent in agents {
        assert_eq!(agent["state"], "not_connected");
        assert_eq!(agent["value"], Value::Null);
        assert_eq!(agent["reason"], Value::Null);
        for field in ["name", "path", "key"] {
            assert!(agent[field].is_string(), "{field}");
        }
    }
}

#[tokio::test]
async fn a_preview_shows_the_change_and_writes_nothing() {
    let rig = Rig::start().await;
    let (path, text) = claude(&rig);
    let plan = preview(&rig, "claude-code", false).await;
    assert_eq!(plan["path"], path.to_str().unwrap());
    assert_eq!(plan["key"], "env.ANTHROPIC_BASE_URL");
    assert_eq!(plan["before"], Value::Null);
    assert_eq!(
        plan["after"],
        format!("http://127.0.0.1:{}", rig.proxy_port)
    );
    assert_eq!(
        (&plan["changes"], &plan["creates_file"]),
        (&json!(true), &json!(false))
    );
    let backup = format!("{}.beaver-bak", path.display());
    assert_eq!(plan["backup"], backup);
    assert_eq!(plan.as_object().unwrap().len(), 7, "{plan}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(!std::path::Path::new(&backup).exists());
}

#[tokio::test]
async fn apply_connects_with_a_backup_and_then_removes() {
    let rig = Rig::start().await;
    let (path, text) = claude(&rig);
    let plan = preview(&rig, "claude-code", false).await;
    let done = ok(apply(&rig, "claude-code", false, &plan).await).await;
    assert!(
        done["message"]
            .as_str()
            .unwrap()
            .contains("Restart Claude Code")
    );
    let backup = format!("{}.beaver-bak", path.display());
    assert_eq!(std::fs::read_to_string(backup).unwrap(), text);
    let connected = state(&rig, 0).await;
    assert_eq!(connected["state"], "connected");

    let plan = preview(&rig, "claude-code", true).await;
    assert_eq!(plan["before"], connected["value"]);
    assert_eq!(
        (&plan["after"], &plan["backup"]),
        (&Value::Null, &Value::Null)
    );
    ok(apply(&rig, "claude-code", true, &plan).await).await;
    assert_eq!(state(&rig, 0).await["state"], "not_connected");
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(now, serde_json::from_str::<Value>(&text).unwrap());
}

#[tokio::test]
async fn a_changed_value_gives_409_and_no_write() {
    let rig = Rig::start().await;
    let plan = preview(&rig, "codex", false).await;
    assert_eq!(plan["creates_file"], true);
    let path = rig.home.0.join(".codex/config.toml");
    assert!(!path.exists());
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let changed = "openai_base_url = \"http://other.example/v1\"\n";
    std::fs::write(&path, changed).unwrap();
    let mut wrong = plan.clone();
    wrong["before"] = json!("http://wrong.example");
    for sent in [&plan, &wrong] {
        error_of(apply(&rig, "codex", false, sent).await, 409).await;
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), changed);
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
    assert_eq!(state(&rig, 1).await["state"], "other");
}

#[tokio::test]
async fn a_port_change_after_the_preview_gives_409_and_no_write() {
    let rig = Rig::start().await;
    let (path, text) = claude(&rig);
    let plan = preview(&rig, "claude-code", false).await;
    let new = json!({"port": free_port().await, "ui_port": rig.port});
    ok(rig.post("/api/settings", &new).await).await;
    error_of(apply(&rig, "claude-code", false, &plan).await, 409).await;
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
    // A new preview shows the new value, and its confirmation works.
    let plan = preview(&rig, "claude-code", false).await;
    ok(apply(&rig, "claude-code", false, &plan).await).await;
    assert_eq!(state(&rig, 0).await["state"], "connected");
}

#[tokio::test]
async fn apply_needs_both_value_fields() {
    let rig = Rig::start().await;
    for body in [
        json!({"agent": "codex", "remove": false}),
        json!({"agent": "codex", "remove": false, "before": null}),
        json!({"agent": "codex", "remove": false, "after": null}),
    ] {
        error_of(rig.post("/api/agents/apply", &body).await, 422).await;
    }
    let body = json!({"agent": "other", "remove": false});
    error_of(rig.post("/api/agents/preview", &body).await, 422).await;
    assert!(!rig.home.0.join(".codex").exists());
}

#[tokio::test]
async fn a_setup_message_goes_to_the_user_without_file_content() {
    let options = Options {
        no_api_key: true,
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let body = json!({"agent": "claude-code", "remove": false});
    let message = error_of(rig.post("/api/agents/preview", &body).await, 422).await;
    assert!(message.contains("API key"), "{message}");
    let (path, _) = claude(&rig);
    std::fs::write(&path, format!("{{ {SECRET}")).unwrap();
    let message = error_of(rig.post("/api/agents/preview", &body).await, 422).await;
    assert!(!message.contains(SECRET), "{message}");
    assert_eq!(state(&rig, 0).await["state"], "unavailable");
}

#[tokio::test]
async fn an_invalid_settings_file_stops_the_agent_routes() {
    let rig = Rig::start().await;
    std::fs::write(rig.settings_file(), format!("{{ {SECRET}")).unwrap();
    let message = error_of(rig.get("/api/agents").await, 500).await;
    assert!(message.contains("settings file"), "{message}");
    assert!(!message.contains(SECRET), "{message}");
    let plan = json!({"before": null, "after": null});
    error_of(apply(&rig, "codex", false, &plan).await, 500).await;
    assert!(!rig.home.0.join(".codex").exists());
}

#[tokio::test]
async fn in_a_container_an_agent_that_is_not_mounted_is_manual() {
    let options = Options {
        container: Some(vec![".codex"]),
        ..Options::default()
    };
    let rig = Rig::with(options).await;
    let (path, text) = claude(&rig);
    let url = format!("http://127.0.0.1:{}", rig.proxy_port);
    let manual = state(&rig, 0).await;
    assert_eq!(manual["state"], "manual");
    assert_eq!(manual["path"], "~/.claude/settings.json");
    assert_eq!(manual["key"], "env.ANTHROPIC_BASE_URL");
    assert_eq!(manual["value"], url.as_str());
    assert!(manual["reason"].as_str().unwrap().contains("apiKeyHelper"));
    for remove in [false, true] {
        let body = json!({"agent": "claude-code", "remove": remove});
        let response = rig.post("/api/agents/preview", &body).await;
        let message = error_of(response, 403).await;
        assert!(message.contains("On the host"), "{message}");
        assert!(!message.contains(SECRET), "{message}");
        // A correct confirmation does not help: the server refuses the write.
        let plan = json!({"before": null, "after": (!remove).then_some(&url)});
        error_of(apply(&rig, "claude-code", remove, &plan).await, 403).await;
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
    // The mounted agent works as on the host.
    assert_eq!(state(&rig, 1).await["state"], "not_connected");
    let plan = preview(&rig, "codex", false).await;
    ok(apply(&rig, "codex", false, &plan).await).await;
    assert_eq!(state(&rig, 1).await["state"], "connected");
}
