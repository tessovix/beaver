use std::path::PathBuf;

use super::*;
use crate::container::Place;
use crate::setup::{Agent, State, apply, plan, status};

const URL: &str = "http://127.0.0.1:4000";
const AGENTS: [Agent; 3] = [Agent::ClaudeCode, Agent::Codex, Agent::Opencode];

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-manual-{}", uuid::Uuid::new_v4()));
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

    fn container(&self, mounted: &[&str]) -> Place {
        Place::Container {
            mounts: mounted.iter().map(|dir| self.0.join(dir)).collect(),
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn an_agent_that_is_not_mounted_is_manual_and_nothing_changes() {
    let home = Home::new();
    let place = home.container(&[".claude/projects", ".config/beaver"]);
    for agent in AGENTS {
        let status = status(agent, URL, false, &home.env(), &place);
        assert_eq!(status.state, State::Manual, "{agent:?}");
        let path = status.path.unwrap();
        assert!(path.starts_with("~"), "{path:?}");
        assert!(status.value.unwrap().starts_with(URL));
        for remove in [false, true] {
            let error = plan(agent, URL, remove, false, &home.env(), &place).unwrap_err();
            assert!(error.is::<Unmanaged>(), "{error}");
            let text = error.to_string();
            assert!(text.contains("On the host"), "{text}");
            assert!(text.contains(URL), "{text}");
        }
    }
    assert_eq!(std::fs::read_dir(&home.0).unwrap().count(), 0);
}

#[test]
fn the_message_has_the_line_for_each_agent() {
    let home = Home::new();
    let place = home.container(&[]);
    let message = |agent, remove| {
        plan(agent, URL, remove, false, &home.env(), &place)
            .unwrap_err()
            .to_string()
    };
    let codex = message(Agent::Codex, false);
    assert!(codex.contains("~/.codex/config.toml"), "{codex}");
    let line = format!("openai_base_url = \"{URL}/v1\"");
    assert!(codex.contains(&line), "{codex}");
    assert!(!codex.contains("API"), "{codex}");
    let claude = message(Agent::ClaudeCode, false);
    let line = format!("\"env\": {{\"ANTHROPIC_BASE_URL\": \"{URL}\"}}");
    assert!(claude.contains(&line), "{claude}");
    assert!(claude.contains("apiKeyHelper"), "{claude}");
    let opencode = message(Agent::Opencode, false);
    assert!(opencode.contains("~/.config/opencode/opencode.json"));
    assert!(opencode.contains(&format!("\"baseURL\": \"{URL}\"")));
    let removal = message(Agent::ClaudeCode, true);
    assert!(removal.contains("remove"), "{removal}");
    assert!(!removal.contains("apiKeyHelper"), "{removal}");
}

#[test]
fn only_claude_code_has_a_note() {
    let home = Home::new();
    let place = home.container(&[]);
    for agent in AGENTS {
        let reason = status(agent, URL, false, &home.env(), &place).reason;
        match agent {
            Agent::ClaudeCode => assert!(reason.unwrap().contains("apiKeyHelper")),
            _ => assert_eq!(reason, None),
        }
    }
}

#[test]
fn a_mounted_agent_works_as_on_the_host() {
    let home = Home::new();
    let place = home.container(&[".codex"]);
    let plan = plan(Agent::Codex, URL, false, false, &home.env(), &place).unwrap();
    apply(&plan).unwrap();
    let status_of = |agent| status(agent, URL, false, &home.env(), &place);
    assert_eq!(status_of(Agent::Codex).state, State::Connected);
    assert_eq!(status_of(Agent::ClaudeCode).state, State::Manual);
}

#[test]
fn a_path_outside_the_home_directory_stays_complete() {
    let home = Home::new();
    let env = |name: &str| match name {
        "HOME" => Some("/home/beaver".to_owned()),
        "CODEX_HOME" => Some("/srv/codex".to_owned()),
        _ => None,
    };
    let status = status(Agent::Codex, URL, false, &env, &home.container(&[]));
    assert_eq!(status.path, Some(PathBuf::from("/srv/codex/config.toml")));
}
