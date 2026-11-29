use super::writer::SeenSessions;
use super::*;
use serde_json::json;

#[test]
fn anthropic_features() {
    let body = json!({
        "model": "claude-sonnet-4", "stream": true, "max_tokens": 32000,
        "metadata": {"user_id": "u1"},
        "system": [{"type": "text", "text": "Primary working directory: /w/proj/src\nmore"}],
        "tools": [{"name": "a"}, {"name": "b"}],
        "messages": [
            {"role": "user", "content": "hello"},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "1"}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "1"}]},
            {"role": "user", "content": [
                {"type": "image", "source": {"data": "AAAAAAAAAAAAAAAAAAAAAAAA"}},
                {"type": "text", "text": "see"}]},
        ]
    });
    let f = extract(Api::AnthropicMessages, &body);
    assert_eq!(f.model, "claude-sonnet-4");
    assert!(f.stream && f.has_image);
    assert_eq!((f.message_count, f.user_turns), (4, 2));
    assert_eq!((f.tool_count, f.tool_result_count), (2, 1));
    assert_eq!(f.max_tokens, Some(32000));
    assert_eq!(f.system_chars, 43);
    assert_eq!(f.working_dir.as_deref(), Some("/w/proj/src"));
    assert_eq!(f.metadata_user_id.as_deref(), Some("u1"));
    assert_eq!(f.call_type(), CallType::Main);
    assert!(f.est_input_tokens > 0 && f.est_input_tokens < 100);
}

#[test]
fn responses_features() {
    let body = json!({
        "model": "gpt-5-codex", "instructions": "Working directory: /x",
        "tools": [{"type": "function"}],
        "input": [
            {"type": "message", "role": "user",
             "content": [{"type": "input_text", "text": "hi"}]},
            {"type": "function_call", "name": "sh"},
            {"type": "function_call_output", "output": "ok"},
        ]
    });
    let f = extract(Api::OpenaiResponses, &body);
    assert_eq!(
        (f.message_count, f.user_turns, f.tool_result_count),
        (3, 1, 1)
    );
    assert_eq!(f.tool_count, 1);
    assert_eq!(f.working_dir.as_deref(), Some("/x"));
    let s = extract(Api::OpenaiResponses, &json!({"input": "plain"}));
    assert_eq!((s.message_count, s.user_turns), (1, 1));
    assert_eq!(s.call_type(), CallType::Auxiliary);
}

#[test]
fn chat_features() {
    let body = json!({
        "model": "gpt-5", "max_completion_tokens": 100,
        "messages": [
            {"role": "system", "content": "sys prompt"},
            {"role": "user", "content": [
                {"type": "text", "text": "q"},
                {"type": "image_url", "image_url": {"url": "data:..."}}]},
            {"role": "assistant", "tool_calls": [{"id": "c"}]},
            {"role": "tool", "tool_call_id": "c", "content": "res"},
        ],
        "tools": [{"type": "function"}]
    });
    let f = extract(Api::OpenaiChat, &body);
    assert_eq!(f.system_chars, 10);
    assert_eq!(
        (f.message_count, f.user_turns, f.tool_result_count),
        (3, 1, 1)
    );
    assert!(f.has_image);
    assert_eq!(f.max_tokens, Some(100));
    assert_eq!(f.working_dir, None);
    assert_eq!(f.project("salt"), None);
}

#[test]
fn call_type_rule() {
    assert_eq!(call_type(0, Some(4096), 10), CallType::Auxiliary);
    assert_eq!(call_type(0, Some(4097), 1), CallType::Main);
    assert_eq!(call_type(1, Some(10), 1), CallType::Main);
    assert_eq!(call_type(0, None, 2), CallType::Auxiliary);
    assert_eq!(call_type(0, None, 3), CallType::Main);
}

#[test]
fn agent_detection() {
    assert_eq!(agent_from_ua("claude-cli/2.0 (external)"), "claude-code");
    assert_eq!(agent_from_ua("codex_cli_rs/0.5"), "codex");
    assert_eq!(agent_from_ua("opencode/1.0"), "opencode");
    assert_eq!(agent_from_ua("curl/8"), "other");
}

#[test]
fn project_walks_up_to_git_and_hashes_with_salt() {
    let root = std::env::temp_dir().join(format!("beaver-proj-{}", uuid::Uuid::new_v4()));
    let deep = root.join("a/b");
    std::fs::create_dir_all(&deep).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let f = |dir: &Path| Features {
        working_dir: Some(dir.to_string_lossy().into_owned()),
        ..Features::default()
    };
    let p = f(&deep).project("s1");
    assert_eq!(p, f(&root).project("s1"));
    assert_ne!(p, f(&root).project("s2"));
    assert_eq!(p.as_ref().map(String::len), Some(64));
    // No .git anywhere: the dir itself.
    let lone = std::env::temp_dir().join(format!("beaver-lone-{}", uuid::Uuid::new_v4()));
    assert_eq!(project_root(&lone, |_| false), lone);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn session_key_precedence() {
    let mut f = extract(
        Api::OpenaiChat,
        &json!({"messages": [{"role": "system", "content": "s"},
                             {"role": "user", "content": "first"}]}),
    );
    let fallback = f.session("k", None);
    assert_eq!(fallback, f.session("k", None));
    assert_ne!(fallback, f.session("k", Some("hdr")));
    assert_eq!(f.session("k", Some("hdr")), salted_hash("k", "hdr"));
    f.metadata_user_id = Some("meta".into());
    assert_eq!(f.session("k", Some("hdr")), salted_hash("k", "meta"));
}

#[test]
fn seen_sessions_first_and_bounded() {
    let mut s = SeenSessions::default();
    assert!(s.first("a"));
    assert!(!s.first("a"));
    for i in 0..SEEN_CAP {
        s.first(&i.to_string());
    }
    assert!(s.0.len() <= SEEN_CAP);
}
