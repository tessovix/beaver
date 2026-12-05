//! Skill and agent lists. All data here is invented.

use serde_json::{Value, json};

use super::read::{commands, listing, tool_uses};
use super::{Collected, Event, Kind, Listing, MAX_NAMES, UnusedListings, section, unused_listings};
use crate::meter::collect::{ENTRY_CAP, Filter};
use crate::meter::tests::{collect, collect_with, jsonl, user};

const TS: &str = "2026-11-20T10:00:00.000Z";

fn attachment(session: &str, second: u32, body: Value) -> Value {
    json!({
        "type": "attachment", "sessionId": session, "cwd": "/work/alpha", "isSidechain": false,
        "timestamp": format!("2026-11-20T10:00:{second:02}.000Z"), "attachment": body
    })
}

/// A skill list with one line of `size` characters (newline included) for each name.
fn skills(session: &str, second: u32, initial: bool, names: &[(&str, usize)]) -> Value {
    let content: String = names
        .iter()
        .map(|(name, size)| {
            let head = format!("- {name}: ");
            format!("{head}{}\n", "d".repeat(size - head.len() - 1))
        })
        .collect();
    let names: Vec<&str> = names.iter().map(|(name, _)| *name).collect();
    attachment(
        session,
        second,
        json!({"type": "skill_listing", "content": content.trim_end_matches('\n'),
               "names": names, "isInitial": initial}),
    )
}

fn agents(session: &str, second: u32, initial: bool, added: &[&str], extra: Value) -> Value {
    let lines: Vec<String> = added.iter().map(|n| format!("- {n}: does work")).collect();
    let mut body = json!({"type": "agent_listing_delta", "addedTypes": added,
        "addedLines": lines, "isInitial": initial, "builtInTypes": [], "removedTypes": []});
    for (key, value) in extra.as_object().into_iter().flatten() {
        body[key] = value.clone();
    }
    attachment(session, second, body)
}

fn call(session: &str, name: &str, input: Value) -> Value {
    json!({
        "type": "assistant", "sessionId": session, "timestamp": TS, "cwd": "/work/alpha",
        "message": {"content": [{"type": "tool_use", "id": format!("t-{name}-{input}"),
            "name": name, "input": input}]}
    })
}

fn result(lines: &[Value], median: Option<u64>) -> Option<UnusedListings> {
    unused_listings(&collect(lines).listings, median)
}

#[test]
fn skill_list_gives_the_size_of_each_entry_with_its_extra_lines() {
    let body = json!({"type": "skill_listing", "isInitial": true, "names": ["a", "p:b"],
        "content": "- a: one\nmore text\n- p:b: two"});
    let Some(Event::Listed(Kind::Skill, got)) = listing(&body) else {
        panic!("no skill list");
    };
    assert!(got.initial);
    assert_eq!(
        got.added,
        vec![("a".to_owned(), 19), ("p:b".to_owned(), 11)]
    );
}

#[test]
fn agent_list_gives_names_sizes_removed_and_built_in() {
    let body = json!({"type": "agent_listing_delta", "isInitial": false, "addedTypes": ["x"],
        "addedLines": ["- x: does (Tools: All)"], "removedTypes": ["y"],
        "builtInTypes": ["Explore"]});
    let want = Listing {
        initial: false,
        added: vec![("x".to_owned(), 23)],
        removed: vec!["y".to_owned()],
        built_in: vec!["Explore".to_owned()],
    };
    assert_eq!(listing(&body), Some(Event::Listed(Kind::Agent, want)));
    assert_eq!(listing(&json!({"type": "other"})), None);
}

#[test]
fn skill_agent_and_slash_command_uses_are_read() {
    let message = json!({"content": [
        {"type": "tool_use", "name": "Skill", "input": {"skill": "p:s"}},
        {"type": "tool_use", "name": "Agent", "input": {"subagent_type": "p:a"}},
        {"type": "tool_use", "name": "Task", "input": {}},
        {"type": "tool_use", "name": "Read", "input": {"skill": "no"}},
    ]});
    let want = vec![
        Event::Used(Kind::Skill, "p:s".to_owned()),
        Event::Used(Kind::Agent, "p:a".to_owned()),
        Event::Used(Kind::Agent, "general-purpose".to_owned()),
    ];
    assert_eq!(tool_uses(&message), want);
    let text = json!("<command-name>/own-skill</command-name>\n<command-args></command-args>");
    let want = vec![Event::Used(Kind::Skill, "own-skill".to_owned())];
    assert_eq!(commands(Some(&text)), want);
    let blocks = json!([{"type": "text", "text": "<command-name>/q:r</command-name>"}]);
    assert_eq!(commands(Some(&blocks)).len(), 1);
}

#[test]
fn no_list_gives_none() {
    assert!(result(&[call("s", "Skill", json!({"skill": "a"}))], None).is_none());
}

#[test]
fn groups_count_uses_and_sort_by_unused_tokens() {
    let lines = [
        skills(
            "s",
            1,
            true,
            &[("own-a", 40), ("ecc:x", 400), ("ecc:y", 80)],
        ),
        agents("s", 1, true, &["ecc:planner", "mine"], json!({})),
        call("s", "Skill", json!({"skill": "own-a"})),
        call("s", "Agent", json!({"subagent_type": "mine"})),
        user("s", json!("<command-name>/ecc:y</command-name>")),
    ];
    let got = result(&lines, Some(1000)).unwrap();
    let names: Vec<&str> = got.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["ecc", "own"]);
    let ecc = &got.groups[0];
    assert_eq!(
        (ecc.skills, ecc.skills_used, ecc.agents, ecc.agents_used),
        (2, 1, 1, 0)
    );
    // 400 / 4 + "- ecc:planner: does work\n" (25 chars) / 4, rounded up.
    assert_eq!((ecc.unused, ecc.unused_tokens), (2, 107));
    assert_eq!(ecc.largest_unused, ["ecc:x", "ecc:planner"]);
    let own = &got.groups[1];
    assert_eq!(
        (own.skills, own.skills_used, own.agents, own.agents_used),
        (1, 1, 1, 1)
    );
    assert_eq!(got.unused_tokens, 107);
    assert_eq!(got.share_of_median_first_prompt, Some(0.107));
}

#[test]
fn at_most_five_unused_names_by_size() {
    let names: Vec<(String, usize)> = (1..=7).map(|n| (format!("p:s{n}"), 20 * n)).collect();
    let refs: Vec<(&str, usize)> = names.iter().map(|(n, s)| (n.as_str(), *s)).collect();
    let got = result(&[skills("s", 1, true, &refs)], None).unwrap();
    assert_eq!(
        got.groups[0].largest_unused,
        ["p:s7", "p:s6", "p:s5", "p:s4", "p:s3"]
    );
    assert_eq!(got.share_of_median_first_prompt, None);
}

#[test]
fn newest_initial_list_wins_and_its_later_lists_add() {
    let lines = [
        skills("new", 5, true, &[("b", 40)]),
        skills("new", 6, false, &[("c", 40)]),
        skills("old", 1, true, &[("a", 40)]),
        // A later list of the old session does not change the newest list.
        skills("old", 9, false, &[("d", 40)]),
    ];
    let got = result(&lines, None).unwrap();
    assert_eq!(got.groups[0].skills, 2);
    assert_eq!(got.groups[0].largest_unused, ["c", "b"]);
}

#[test]
fn removed_and_built_in_agents_are_not_counted() {
    let lines = [
        agents(
            "s",
            1,
            true,
            &["Explore", "gone", "kept"],
            json!({"builtInTypes": ["Explore"]}),
        ),
        agents("s", 2, false, &[], json!({"removedTypes": ["gone"]})),
    ];
    let got = result(&lines, None).unwrap();
    assert_eq!(got.groups[0].agents, 1);
    assert_eq!(got.groups[0].largest_unused, ["kept"]);
}

#[test]
fn long_names_control_characters_and_too_many_names_are_skipped() {
    let long = "x".repeat(101);
    let lines = [skills(
        "s",
        1,
        true,
        &[(&long, 120), ("a\u{1b}b", 40), ("ok", 40)],
    )];
    let got = result(&lines, None).unwrap();
    assert_eq!(got.groups[0].largest_unused, ["ok"]);
    let mut collected = Collected::default();
    let added = (0..MAX_NAMES + 10).map(|n| (format!("s{n}"), 4)).collect();
    let many = Listing {
        initial: true,
        added,
        ..Listing::default()
    };
    collected.add(Event::Listed(Kind::Skill, many), 1, "s");
    for n in 0..MAX_NAMES + 10 {
        collected.add(Event::Used(Kind::Agent, format!("u{n}")), 1, "s");
    }
    assert_eq!(collected.skills.entries.len(), MAX_NAMES);
    assert_eq!(collected.used_agents.len(), MAX_NAMES);
}

#[test]
fn project_filter_and_subagent_lines_apply() {
    let mut elsewhere = skills("s", 1, true, &[("b", 40)]);
    elsewhere["cwd"] = json!("/work/beta");
    let mut subagent = skills("s", 2, true, &[("c", 40)]);
    subagent["isSidechain"] = json!(true);
    let text = jsonl(&[skills("s", 0, true, &[("a", 40)]), elsewhere, subagent]);
    let filter = Filter {
        since_ms: 0,
        project: Some("alpha".to_owned()),
    };
    let records = collect_with(filter, ENTRY_CAP, &[&text]);
    let got = unused_listings(&records.listings, None).unwrap();
    assert_eq!(got.groups[0].largest_unused, ["a"]);
}

#[test]
fn text_block_shows_groups_total_and_note() {
    let lines = [skills("s", 1, true, &[("ecc:x", 40_000), ("own-a", 400)])];
    let mut text = String::new();
    section(&mut text, result(&lines, Some(100_000)).as_ref());
    assert!(
        text.contains("not used in this period (estimate):\n"),
        "{text}"
    );
    assert!(text.contains("ecc skills 1 (used 0)"), "{text}");
    assert!(text.contains("unused ~10,000 tokens"), "{text}");
    assert!(text.contains("Total unused: ~10,100 tokens in each request, 10% of the median"));
    assert!(text.contains("claude plugin disable NAME"));
    let mut empty = String::new();
    section(&mut empty, None);
    assert!(empty.is_empty());
}
