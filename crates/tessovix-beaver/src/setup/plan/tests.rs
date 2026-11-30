use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;
use crate::container::Place;

const URL: &str = "http://127.0.0.1:4000";
const SECRET: &str = "SECRET-MARKER-91c4";
const AGENTS: [Agent; 3] = [Agent::ClaudeCode, Agent::Codex, Agent::Opencode];

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-plan-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn env(&self) -> impl Fn(&str) -> Option<String> {
        let home = self.0.to_string_lossy().into_owned();
        move |name| match name {
            "HOME" => Some(home.clone()),
            "ANTHROPIC_API_KEY" => Some("sk-ant-api03-test".to_owned()),
            _ => None,
        }
    }

    fn path(&self, agent: Agent) -> PathBuf {
        config_path(agent, false, &self.env()).unwrap()
    }

    fn write(&self, agent: Agent, text: &str) -> PathBuf {
        let path = self.path(agent);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    fn plan(&self, agent: Agent, remove: bool) -> Result<Plan> {
        plan(agent, URL, remove, false, &self.env(), &Place::Native)
    }

    fn status(&self, agent: Agent) -> Status {
        status(agent, URL, false, &self.env(), &Place::Native)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// A file of `agent` with a secret and, if given, a value of the Beaver key.
fn config(agent: Agent, value: Option<&str>) -> String {
    match agent {
        Agent::ClaudeCode => {
            let mut env = json!({"ANTHROPIC_API_KEY": SECRET});
            if let Some(value) = value {
                env["ANTHROPIC_BASE_URL"] = json!(value);
            }
            json!({"env": env, "other": SECRET}).to_string()
        }
        Agent::Opencode => {
            let mut settings = json!({"apiKey": SECRET});
            if let Some(value) = value {
                settings["baseURL"] = json!(value);
            }
            json!({"providers": {"anthropic": {"settings": settings}}}).to_string()
        }
        Agent::Codex => {
            let line = value.map_or_else(String::new, |v| {
                format!("openai_base_url = \"{v}\" # {SECRET}\n")
            });
            format!("{line}api_key = \"{SECRET}\"\n[t]\nx = \"{SECRET}\"\n")
        }
    }
}

fn beaver_value(agent: Agent) -> String {
    match agent {
        Agent::Codex => format!("{URL}/v1"),
        _ => URL.to_owned(),
    }
}

#[test]
fn a_plan_holds_no_other_content_and_writes_nothing() {
    for agent in AGENTS {
        let home = Home::new();
        let old = config(agent, Some("http://old.example"));
        let path = home.write(agent, &old);
        for remove in [false, true] {
            let plan = home.plan(agent, remove).unwrap();
            let json = serde_json::to_string(&plan).unwrap();
            assert!(!json.contains(SECRET), "{json}");
            assert!(!format!("{plan:?}").contains(SECRET), "{plan:?}");
            let status = serde_json::to_string(&home.status(agent)).unwrap();
            assert!(!status.contains(SECRET), "{status}");
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), old);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
    }
}

#[test]
fn a_plan_shows_the_old_and_new_value_and_the_backup() {
    for agent in AGENTS {
        let home = Home::new();
        let path = home.write(agent, &config(agent, Some("http://old.example")));
        let plan = home.plan(agent, false).unwrap();
        assert_eq!(plan.path, path);
        assert_eq!(plan.before.as_deref(), Some("http://old.example"));
        assert_eq!(plan.after, Some(beaver_value(agent)));
        assert!(plan.changes && !plan.creates_file);
        let backup = plan.backup.clone().unwrap();
        assert!(backup.to_string_lossy().ends_with(".beaver-bak"));
        apply(&plan).unwrap();
        assert!(backup.is_file());
        // The backup exists, so the next change writes none.
        let next = home.plan(agent, true).unwrap();
        assert_eq!(next.before, Some(beaver_value(agent)));
        assert_eq!((next.after, next.backup), (None, None));
        assert!(next.changes);
    }
}

#[test]
fn a_plan_for_a_new_file_creates_it_without_a_backup() {
    let home = Home::new();
    let plan = home.plan(Agent::Codex, false).unwrap();
    assert_eq!((plan.before.clone(), plan.backup.clone()), (None, None));
    assert!(plan.changes && plan.creates_file);
    assert_eq!(plan.key, "openai_base_url");
    assert!(!plan.path.exists());
    let remove = home.plan(Agent::Codex, true).unwrap();
    assert!(!remove.changes && !remove.creates_file);
}

#[test]
fn a_plan_with_no_change_has_no_backup() {
    let home = Home::new();
    let value = beaver_value(Agent::ClaudeCode);
    home.write(Agent::ClaudeCode, &config(Agent::ClaudeCode, Some(&value)));
    let plan = home.plan(Agent::ClaudeCode, false).unwrap();
    assert!(!plan.changes);
    assert_eq!(plan.backup, None);
    assert!(apply(&plan).unwrap().contains("already"));
}

#[test]
fn a_value_that_is_not_text_is_not_shown() {
    let home = Home::new();
    let text = json!({"env": {"ANTHROPIC_BASE_URL": {"k": SECRET}}}).to_string();
    home.write(Agent::ClaudeCode, &text);
    let toml = format!("openai_base_url = {{ k = \"{SECRET}\" }}\n");
    home.write(Agent::Codex, &toml);
    for agent in [Agent::ClaudeCode, Agent::Codex] {
        let status = home.status(agent);
        assert_eq!(status.state, State::Other, "{agent:?}");
        let value = status.value.unwrap();
        assert!(!value.contains(SECRET), "{value}");
        let plan = home.plan(agent, false).unwrap();
        assert_eq!(plan.before, Some(value));
    }
}

#[test]
fn each_state_of_each_agent() {
    for agent in AGENTS {
        let home = Home::new();
        let state = |value: Option<&str>| {
            home.write(agent, &config(agent, value));
            home.status(agent)
        };
        assert_eq!(home.status(agent).state, State::NotConnected);
        assert_eq!(state(None).state, State::NotConnected);
        let connected = state(Some(&beaver_value(agent)));
        assert_eq!(connected.state, State::Connected);
        assert_eq!(connected.value, Some(beaver_value(agent)));
        assert_eq!(connected.path, Some(home.path(agent)));
        let other = state(Some("http://other.example"));
        assert_eq!(other.state, State::Other);
        assert_eq!(other.value.as_deref(), Some("http://other.example"));
        assert_eq!(other.reason, None);
    }
}

#[test]
fn an_invalid_file_or_jsonc_only_is_unavailable() {
    let home = Home::new();
    for text in [
        format!("{{ {SECRET}"),
        format!("[\"{SECRET}\"]"),
        format!("{{\"env\": \"{SECRET}\"}}"),
    ] {
        home.write(Agent::ClaudeCode, &text);
        let status = home.status(Agent::ClaudeCode);
        assert_eq!(status.state, State::Unavailable, "{text}");
        assert!(!status.reason.unwrap().contains(SECRET));
        assert!(home.plan(Agent::ClaudeCode, false).is_err(), "{text}");
    }
    let codex = home.path(Agent::Codex);
    std::fs::create_dir_all(codex.parent().unwrap()).unwrap();
    std::fs::write(codex, [0xff, 0xfe]).unwrap();
    assert_eq!(home.status(Agent::Codex).state, State::Unavailable);
    let jsonc = home.path(Agent::Opencode).with_extension("jsonc");
    std::fs::create_dir_all(jsonc.parent().unwrap()).unwrap();
    std::fs::write(&jsonc, "{}").unwrap();
    let status = home.status(Agent::Opencode);
    assert_eq!(status.state, State::Unavailable);
    assert!(status.reason.unwrap().contains("JSONC"));
    let none = super::status(Agent::Codex, URL, false, &|_| None, &Place::Native);
    assert_eq!((none.state, none.path), (State::Unavailable, None));
}

fn keys(path: &Path, pointer: &str) -> Vec<String> {
    let root: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let object = root.pointer(pointer).unwrap().as_object().unwrap();
    object.keys().cloned().collect()
}

#[test]
fn setup_keeps_the_key_order_of_the_user() {
    let home = Home::new();
    let text = r#"{"zeta":1,"env":{"Z":"1","ANTHROPIC_API_KEY":"k","A":"2"},"mid":2,"alpha":3}"#;
    let path = home.write(Agent::ClaudeCode, text);
    apply(&home.plan(Agent::ClaudeCode, false).unwrap()).unwrap();
    assert_eq!(keys(&path, ""), ["zeta", "env", "mid", "alpha"]);
    let env = ["Z", "ANTHROPIC_API_KEY", "A", "ANTHROPIC_BASE_URL"];
    assert_eq!(keys(&path, "/env"), env);
    // A removed key in the middle must not move the last key into its place.
    let text =
        format!(r#"{{"zeta":1,"env":{{"ANTHROPIC_BASE_URL":"{URL}","B":"1","A":"2"}},"alpha":3}}"#);
    std::fs::write(&path, text).unwrap();
    apply(&home.plan(Agent::ClaudeCode, true).unwrap()).unwrap();
    assert_eq!(keys(&path, ""), ["zeta", "env", "alpha"]);
    assert_eq!(keys(&path, "/env"), ["B", "A"]);
    // The removal of an empty parent keeps the order too.
    let text = format!(r#"{{"env":{{"ANTHROPIC_BASE_URL":"{URL}"}},"c":1,"b":2}}"#);
    std::fs::write(&path, text).unwrap();
    apply(&home.plan(Agent::ClaudeCode, true).unwrap()).unwrap();
    assert_eq!(keys(&path, ""), ["c", "b"]);
}
