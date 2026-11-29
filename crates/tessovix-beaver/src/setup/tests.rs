use serde_json::{Value, json};

use super::*;

const URL: &str = "http://127.0.0.1:4000";

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("beaver-setup-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Runs setup with HOME (and CODEX_HOME / XDG unset) set to `home`, and with an API key.
fn go(agent: Agent, home: &Path, remove: bool) -> Result<String> {
    let h = home.to_string_lossy().into_owned();
    run_with(agent, URL, remove, false, &move |k| match k {
        "HOME" => Some(h.clone()),
        "ANTHROPIC_API_KEY" => Some("sk-ant-api03-test".to_owned()),
        _ => None,
    })
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn claude_new_file_and_idempotent() {
    let home = tmp();
    go(Agent::ClaudeCode, &home, false).unwrap();
    let p = home.join(".claude/settings.json");
    assert_eq!(read_json(&p), json!({"env": {"ANTHROPIC_BASE_URL": URL}}));
    let msg = go(Agent::ClaudeCode, &home, false).unwrap();
    assert!(msg.contains("already"));
    assert!(!home.join(".claude/settings.json.beaver-bak").exists());
}

#[test]
fn claude_keeps_other_keys_and_backs_up_once() {
    let home = tmp();
    let p = home.join(".claude/settings.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    let orig = r#"{"model":"x","env":{"FOO":"1"}}"#;
    std::fs::write(&p, orig).unwrap();
    let msg = go(Agent::ClaudeCode, &home, false).unwrap();
    assert!(msg.contains("Restart Claude Code"));
    assert_eq!(
        read_json(&p),
        json!({"model":"x","env":{"FOO":"1","ANTHROPIC_BASE_URL":URL}})
    );
    let bak = home.join(".claude/settings.json.beaver-bak");
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), orig);
    go(Agent::ClaudeCode, &home, true).unwrap();
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), orig);
    assert_eq!(read_json(&p), json!({"model":"x","env":{"FOO":"1"}}));
}

#[test]
fn claude_remove_only_when_value_matches() {
    let text = r#"{"env":{"ANTHROPIC_BASE_URL":"http://other"}}"#;
    assert_eq!(
        edit_json(Some(text), &CLAUDE_PATH, URL, true, None).unwrap(),
        None
    );
    let text = format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{URL}"}},"a":1}}"#);
    let out = edit_json(Some(&text), &CLAUDE_PATH, URL, true, None)
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!({"a":1}));
}

#[test]
fn claude_invalid_json_fails_and_file_unchanged() {
    let home = tmp();
    let p = home.join(".claude/settings.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, "{ nope").unwrap();
    assert!(go(Agent::ClaudeCode, &home, false).is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ nope");
    std::fs::write(&p, "[1]").unwrap();
    assert!(go(Agent::ClaudeCode, &home, false).is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "[1]");
}

#[test]
fn codex_empty_file_and_tables() {
    assert_eq!(
        edit_toml("", URL, false).unwrap(),
        format!("openai_base_url = \"{URL}/v1\"\n")
    );
    let text = "[profiles.x]\nmodel = \"a\"\n";
    let out = edit_toml(text, URL, false).unwrap();
    assert_eq!(out, format!("openai_base_url = \"{URL}/v1\"\n{text}"));
}

#[test]
fn codex_replaces_top_level_and_ignores_table_key() {
    let text =
        "model = \"m\"\nopenai_base_url = \"http://old/v1\"\n[p]\nopenai_base_url = \"keep\"\n";
    let out = edit_toml(text, URL, false).unwrap();
    assert_eq!(
        out,
        format!("model = \"m\"\nopenai_base_url = \"{URL}/v1\"\n[p]\nopenai_base_url = \"keep\"\n")
    );
    assert_eq!(edit_toml(&out, URL, false), None);
    let only_table = "[p]\nopenai_base_url = \"keep\"\n";
    assert_eq!(edit_toml(only_table, URL, true), None);
}

#[test]
fn codex_remove_and_crlf() {
    let text = format!("a = 1\r\nopenai_base_url = \"{URL}/v1\"\r\n[t]\r\nb = 2\r\n");
    assert_eq!(
        edit_toml(&text, URL, true).unwrap(),
        "a = 1\r\n[t]\r\nb = 2\r\n"
    );
    let other = "openai_base_url = \"http://x/v1\"\n";
    assert_eq!(edit_toml(other, URL, true), None);
    let crlf = "a = 1\r\n[t]\r\n";
    assert_eq!(
        edit_toml(crlf, URL, false).unwrap(),
        format!("openai_base_url = \"{URL}/v1\"\r\na = 1\r\n[t]\r\n")
    );
    let old = "openai_base_url = \"x\"\r\n";
    assert_eq!(
        edit_toml(old, URL, false).unwrap(),
        format!("openai_base_url = \"{URL}/v1\"\r\n")
    );
}

#[test]
fn opencode_new_file_has_schema_and_remove_prunes() {
    let home = tmp();
    go(Agent::Opencode, &home, false).unwrap();
    let p = home.join(".config/opencode/opencode.json");
    let v = read_json(&p);
    assert_eq!(v["$schema"], OPENCODE_SCHEMA);
    assert_eq!(v["providers"]["anthropic"]["settings"]["baseURL"], URL);
    go(Agent::Opencode, &home, true).unwrap();
    assert_eq!(read_json(&p), json!({"$schema": OPENCODE_SCHEMA}));
}

#[test]
fn opencode_keeps_other_keys() {
    let home = tmp();
    let p = home.join(".config/opencode/opencode.json");
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, r#"{"theme":"t","providers":{"openai":{"x":1}}}"#).unwrap();
    go(Agent::Opencode, &home, false).unwrap();
    let v = read_json(&p);
    assert_eq!(v["theme"], "t");
    assert_eq!(v["providers"]["openai"]["x"], 1);
    go(Agent::Opencode, &home, true).unwrap();
    assert_eq!(
        read_json(&p),
        json!({"theme":"t","providers":{"openai":{"x":1}}})
    );
}

#[test]
fn opencode_jsonc_only_is_error() {
    let home = tmp();
    let d = home.join(".config/opencode");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("opencode.jsonc"), "{}").unwrap();
    let err = go(Agent::Opencode, &home, false).unwrap_err().to_string();
    assert!(err.contains("by hand"));
    assert!(!d.join("opencode.json").exists());
}

#[test]
fn config_paths() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| (*v).to_owned())
        }
    };
    let unix = env(&[("HOME", "/h")]);
    let win = env(&[("USERPROFILE", "C:\\u")]);
    let p = |a, w, e: &dyn Fn(&str) -> Option<String>| config_path(a, w, e).unwrap();
    assert_eq!(
        p(Agent::ClaudeCode, false, &unix),
        PathBuf::from("/h/.claude/settings.json")
    );
    assert_eq!(
        p(Agent::ClaudeCode, true, &win),
        PathBuf::from("C:\\u").join(".claude/settings.json")
    );
    assert_eq!(
        p(Agent::Codex, false, &unix),
        PathBuf::from("/h/.codex/config.toml")
    );
    assert_eq!(
        p(Agent::Codex, true, &win),
        PathBuf::from("C:\\u").join(".codex/config.toml")
    );
    assert_eq!(
        p(Agent::Opencode, false, &unix),
        PathBuf::from("/h/.config/opencode/opencode.json")
    );
    assert_eq!(
        p(Agent::Opencode, true, &win),
        PathBuf::from("C:\\u").join(".config/opencode/opencode.json")
    );
    let ov = env(&[
        ("HOME", "/h"),
        ("CODEX_HOME", "/c"),
        ("XDG_CONFIG_HOME", "/x"),
    ]);
    assert_eq!(p(Agent::Codex, false, &ov), PathBuf::from("/c/config.toml"));
    assert_eq!(
        p(Agent::Opencode, false, &ov),
        PathBuf::from("/x/opencode/opencode.json")
    );
    assert!(config_path(Agent::ClaudeCode, false, &|_| None).is_err());
}
