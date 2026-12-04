use super::script::of_messages;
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

fn of_text(text: &str) -> Option<(Script, u64)> {
    let mut scan = Scan::default();
    scan.push(text);
    scan.finish()
}

#[test]
fn script_classes() {
    let cases = [
        ("Please fix the failing test.", Script::Latin),
        (
            "Tôi muốn học tiếng Việt vì nó rất thú vị",
            Script::Vietnamese,
        ),
        ("请修复这个失败的测试", Script::Cjk),
        ("テストを直してください", Script::Cjk),
        ("Исправь этот тест, пожалуйста", Script::Cyrillic),
        ("أصلح هذا الاختبار", Script::Arabic),
        ("इस परीक्षण को ठीक करें", Script::Devanagari),
        ("Hello мир 你好 привет", Script::Mixed),
        ("12345 !!! 😀", Script::Other),
        ("שלום עולם", Script::Other),
        // French has accents but no Vietnamese letter.
        ("Où est la clé de l'été ?", Script::Latin),
    ];
    for (text, class) in cases {
        let (found, chars) = of_text(text).unwrap();
        assert_eq!(found, class, "{text}");
        assert_eq!(chars, text.chars().count() as u64);
    }
}

#[test]
fn script_empty_text_has_no_class() {
    assert_eq!(of_text(""), None);
    assert_eq!(of_messages(&json!([])), None);
    assert_eq!(of_messages(&json!(7)), None);
}

#[test]
fn script_scan_stops_at_the_cap() {
    let huge = "a".repeat(1_000_000);
    assert_eq!(of_text(&huge), Some((Script::Latin, SCAN_CAP as u64)));
    let wide = "你".repeat(1_000_000);
    assert_eq!(of_text(&wide), Some((Script::Cjk, SCAN_CAP as u64)));
    // The cap is for the whole request, not for each text.
    let mut scan = Scan::default();
    scan.push(&"a".repeat(SCAN_CAP - 1));
    scan.push("bbbb");
    assert_eq!(scan.finish().map(|(_, n)| n), Some(SCAN_CAP as u64));
}

#[test]
fn script_uses_the_newest_user_text_and_skips_tool_results() {
    let body = json!({
        "model": "m",
        "messages": [
            {"role": "user", "content": "Исправь этот тест"},
            {"role": "assistant", "content": [{"type": "text", "text": "你好你好你好你好"}]},
            {"role": "user", "content": [{"type": "tool_result", "content": "你好你好"}]},
            {"role": "user", "content": [{"type": "text", "text": "fix it"}]},
        ]
    });
    let f = extract(Api::AnthropicMessages, &body);
    // The Cyrillic turn is older, so its letters count after the newer English text.
    assert_eq!(f.script, Some((Script::Mixed, 23)));
    let only_new = json!({"model": "m", "messages": [{"role": "user", "content": "fix it"}]});
    let f = extract(Api::AnthropicMessages, &only_new);
    assert_eq!(f.script, Some((Script::Latin, 6)));
    let plain = extract(Api::OpenaiResponses, &json!({"input": "привет"}));
    assert_eq!(plain.script, Some((Script::Cyrillic, 6)));
}

#[test]
fn row_with_old_fields_still_parses_and_new_fields_are_optional() {
    let row = json!({
        "ts": 1, "api": "openai_chat", "agent": "a", "model": "m", "stream": false,
        "est_input_tokens": 1, "system_chars": 0, "message_count": 1, "user_turns": 1,
        "tool_count": 0, "tool_result_count": 0, "has_image": false, "max_tokens": null,
        "call_type": "main", "project": null, "session": "s", "turn_index": 1,
        "first_in_session": true, "status": 200, "error": null, "ttft_ms": null,
        "duration_ms": 1, "aborted": false, "input_tokens": null, "cache_read_tokens": null,
        "cache_write_tokens": null, "output_tokens": null, "cost_usd": null,
        "route": "frontier", "route_reason": "passthrough"
    });
    let parsed: Row = serde_json::from_value(row).unwrap();
    assert!(parsed.script.is_none() && parsed.uncached_cost_usd.is_none());
    let text = serde_json::to_string(&parsed).unwrap();
    assert!(!text.contains("script") && !text.contains("list_cost_usd"));
}
