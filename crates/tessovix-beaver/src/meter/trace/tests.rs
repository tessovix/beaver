//! Events of a transcript. All data here is invented.

use serde_json::json;

use super::{Class, Item, Media, Target, calls, compaction, media_of, results, text_tokens};

fn targets(message: &serde_json::Value) -> Vec<(Class, Option<Target>)> {
    calls(message, 0)
        .filter_map(|item| match item {
            Item::Call { class, target, .. } => Some((class, target)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_read_has_a_file_hash_and_a_range_hash() {
    let message = json!({"content": [
        {"type": "tool_use", "id": "a", "name": "Read", "input": {"file_path": "/p/f.rs"}},
        {"type": "tool_use", "id": "b", "name": "Read", "input": {"file_path": "/p/f.rs"}},
        {"type": "tool_use", "id": "c", "name": "Read",
         "input": {"file_path": "/p/f.rs", "offset": 10, "limit": 20}},
        {"type": "tool_use", "id": "d", "name": "Edit", "input": {"file_path": "/p/f.rs"}},
        {"type": "tool_use", "id": "e", "name": "Read", "input": {"file_path": "/p/g.rs"}},
    ]});
    let list = targets(&message);
    let target = |n: usize| list[n].1.unwrap();
    assert_eq!(list[3].0, Class::Edit);
    assert_eq!(target(0), target(1));
    assert_eq!(target(0).file, target(2).file);
    assert_eq!(target(0).file, target(3).file);
    assert_ne!(target(0).range, target(2).range);
    assert_ne!(target(0).file, target(4).file);
}

#[test]
fn another_tool_has_no_target_and_a_call_without_a_path_has_none() {
    let message = json!({"content": [
        {"type": "tool_use", "id": "a", "name": "Bash", "input": {"file_path": "/p"}},
        {"type": "tool_use", "id": "b", "name": "Read", "input": {}},
        {"type": "tool_use", "name": "Read", "input": {"file_path": "/p"}},
    ]});
    assert_eq!(
        targets(&message),
        [(Class::Other, None), (Class::Read, None)]
    );
}

#[test]
fn media_has_a_count_and_capped_tokens() {
    let list = json!([
        {"type": "image", "source": {"data": "x".repeat(40)}},
        {"type": "image", "source": {"data": "x".repeat(100_000)}},
        {"type": "document", "source": {"data": "x".repeat(40)}},
        {"type": "text", "text": "ignored"},
    ]);
    let media = media_of(Some(&list));
    assert_eq!((media.images, media.documents), (2, 1));
    assert_eq!(media.tokens, 10 + 1_600 + 10);
    assert!(media_of(Some(&json!("text"))).is_empty());
    assert_eq!(media_of(None), Media::default());
}

#[test]
fn a_result_has_its_failure_characters_and_media() {
    let content = json!([
        {"type": "tool_result", "tool_use_id": "a", "is_error": true, "content": "abcd"},
        {"type": "tool_result", "tool_use_id": "b",
         "content": [{"type": "text", "text": "ab"}, {"type": "image", "source": {"data": "xxxx"}}]},
        {"type": "tool_result", "content": "no id"},
    ]);
    let items: Vec<Item> = results(Some(&content)).collect();
    assert_eq!(items.len(), 2);
    assert!(matches!(
        &items[0],
        Item::Result {
            failed: true,
            chars: 4,
            ..
        }
    ));
    assert!(
        matches!(&items[1], Item::Result { failed: false, chars: 2, media, .. }
        if media.images == 1)
    );
}

#[test]
fn a_compaction_keeps_the_counts_that_the_line_has() {
    let metadata = json!({"preTokens": 7, "trigger": "auto"});
    assert!(matches!(
        compaction(Some(&metadata)),
        Item::Compaction {
            before: Some(7),
            after: None
        }
    ));
    assert!(matches!(
        compaction(None),
        Item::Compaction {
            before: None,
            after: None
        }
    ));
    assert_eq!(text_tokens(7), 1);
}
