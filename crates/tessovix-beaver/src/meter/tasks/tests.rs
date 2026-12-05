//! Task groups and rework signals. All data here is invented. Costs: Sonnet 4 input is 3 USD for
//! 1M tokens, so 100,000 input tokens cost 0.30 and 50,000 cost 0.15.

use serde_json::{Value, json};

use super::git::{load, parse_log};
use super::{Commit, GitData, TaskRow, summarize};
use crate::meter::breakdown::{breakdown, to_text};
use crate::meter::collect::{Collector, ENTRY_CAP, Filter, Records};
use crate::meter::tests::jsonl;
use crate::meter::time::parse_utc_ms;
use crate::meter::trace::salted_hash;
use crate::price::Prices;

pub(super) const ROOT: &str = "/work/alpha";
const MODEL: &str = "claude-sonnet-4";
const SECOND_MS: u64 = 1_000;

/// The time `hours` and `minutes` after 2026-11-20 00:00 UTC, as a log timestamp.
pub(super) fn at(hours: u64, minutes: u64) -> String {
    format!(
        "2026-11-{:02}T{:02}:{minutes:02}:00.000Z",
        20 + hours / 24,
        hours % 24
    )
}

pub(super) fn ms(hours: u64, minutes: u64) -> u64 {
    parse_utc_ms(&at(hours, minutes)).unwrap_or_default()
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-9)
}

fn base(kind: &str, session: &str, ts: &str, message: Value) -> Value {
    json!({"type": kind, "sessionId": session, "timestamp": ts, "cwd": ROOT, "message": message})
}

pub(super) fn prompt(session: &str, ts: &str, text: &str) -> Value {
    base(
        "user",
        session,
        ts,
        json!({"role": "user", "content": [{"type": "text", "text": text}]}),
    )
}

/// A request with `input` tokens and the Edit calls of `edits` (id, path).
pub(super) fn request(
    session: &str,
    ts: &str,
    id: &str,
    input: u64,
    edits: &[(&str, &str)],
) -> Value {
    let calls: Vec<Value> = edits
        .iter()
        .map(|(id, path)| {
            json!({"type": "tool_use", "id": id, "name": "Edit", "input": {"file_path": path}})
        })
        .collect();
    let mut line = base(
        "assistant",
        session,
        ts,
        json!({"id": id, "model": MODEL, "content": calls,
               "usage": {"input_tokens": input, "output_tokens": 0}}),
    );
    line["requestId"] = json!(format!("req-{id}"));
    line
}

pub(super) fn records(files: &[Vec<Value>]) -> Records {
    let mut collector = Collector::new(Filter::default(), ENTRY_CAP).traced();
    for lines in files {
        collector.add_file(jsonl(lines).as_bytes());
    }
    collector.finish()
}

/// The kind of a commit subject.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Subject {
    Feat,
    Fix,
    Revert,
}

pub(super) fn commit(ts_ms: u64, paths: &[&str], subject: Subject) -> Commit {
    Commit {
        ts_ms,
        files: paths
            .iter()
            .map(|p| salted_hash(&format!("{ROOT}/{p}").as_str()))
            .collect(),
        is_revert: subject == Subject::Revert,
        is_fix: subject == Subject::Fix,
    }
}

pub(super) fn git(commits: Vec<Commit>) -> GitData {
    GitData {
        since_ms: 0,
        root_of: [(ROOT.to_owned(), 0)].into(),
        commits: vec![commits],
        roots: vec![ROOT.to_owned()],
        without_data: 0,
    }
}

pub(super) fn tasks(files: &[Vec<Value>], commits: Vec<Commit>) -> TaskRow {
    summarize(&records(files), &Prices::default(), &git(commits), None).row
}

#[test]
fn two_prompts_then_a_commit_is_one_passed_task() {
    let file = vec![
        prompt("s1", &at(10, 0), "do a"),
        request("s1", &at(10, 1), "m1", 100_000, &[]),
        prompt("s1", &at(10, 5), "do b"),
        request("s1", &at(10, 6), "m2", 50_000, &[]),
        // After the commit at 11:00.
        prompt("s1", &at(12, 0), "do c"),
        request("s1", &at(12, 1), "m3", 100_000, &[]),
    ];
    let row = tasks(&[file], vec![commit(ms(11, 0), &["a.rs"], Subject::Feat)]);
    assert_eq!((row.passed, row.no_commit), (1, 1));
    assert!(close(row.passed_cost_usd, 0.45));
    assert!(close(row.median_passed_cost_usd, 0.45));
    assert!(close(row.mean_passed_cost_usd, 0.45));
    assert!(close(row.no_commit_cost_usd, 0.30));
    assert_eq!(row.passed_with_signal, 0);
}

#[test]
fn a_commit_ends_the_tasks_of_two_sessions() {
    let one = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100_000, &[]),
    ];
    let two = vec![
        prompt("s2", &at(10, 2), "b"),
        request("s2", &at(10, 3), "m2", 50_000, &[]),
    ];
    let row = tasks(
        &[one, two],
        vec![commit(ms(11, 0), &["a.rs"], Subject::Feat)],
    );
    assert_eq!((row.passed, row.no_commit), (2, 0));
    assert!(close(row.passed_cost_usd, 0.45));
    // Median of 0.15 and 0.30.
    assert!(close(row.median_passed_cost_usd, 0.225));
}

#[test]
fn subagent_requests_join_the_task_of_their_session() {
    let parent = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100_000, &[]),
    ];
    let mut sub = request("s1", &at(10, 2), "m2", 50_000, &[]);
    sub["isSidechain"] = json!(true);
    let row = tasks(
        &[parent, vec![sub]],
        vec![commit(ms(11, 0), &[], Subject::Feat)],
    );
    assert_eq!((row.passed, row.no_commit), (1, 0));
    assert!(close(row.passed_cost_usd, 0.45));
}

#[test]
fn a_request_after_a_commit_and_before_a_prompt_joins_the_ended_task() {
    let file = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100_000, &[]),
        request("s1", &at(11, 1), "m2", 50_000, &[]),
    ];
    let row = tasks(&[file], vec![commit(ms(11, 0), &[], Subject::Feat)]);
    assert_eq!((row.passed, row.no_commit), (1, 0));
    assert!(close(row.passed_cost_usd, 0.45));
}

fn re_edits(edit_hours: u64, path: &str) -> TaskRow {
    let file = vec![
        prompt("s1", &at(10, 0), "a"),
        request(
            "s1",
            &at(edit_hours, 30),
            "m1",
            100,
            &[("t1", &format!("{ROOT}/{path}"))],
        ),
    ];
    tasks(
        &[file],
        vec![commit(ms(10, 0), &["src/a.rs"], Subject::Feat)],
    )
}

#[test]
fn an_edit_in_24_hours_after_a_commit_of_the_file_is_a_re_edit() {
    let row = re_edits(11, "src/a.rs");
    assert_eq!(row.re_edits, 1);
    assert_eq!(re_edits(35, "src/a.rs").re_edits, 0);
    assert_eq!(re_edits(11, "src/b.rs").re_edits, 0);
}

#[test]
fn the_interrupt_marker_is_a_user_interrupt() {
    let file = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100, &[]),
        prompt(
            "s1",
            &at(10, 2),
            "[Request interrupted by user for tool use]",
        ),
    ];
    let row = tasks(&[file], vec![commit(ms(11, 0), &[], Subject::Feat)]);
    assert_eq!((row.user_interrupts, row.passed_with_signal), (1, 1));
    let plain = vec![
        prompt("s1", &at(10, 0), "please stop the request"),
        request("s1", &at(10, 1), "m1", 100, &[]),
    ];
    assert_eq!(tasks(&[plain], Vec::new()).user_interrupts, 0);
}

#[test]
fn the_parser_reads_commits_oldest_first() {
    let output = "\u{1e}1700000100\u{1f}Revert \"x\"\n\nsrc/my file.rs\nb.rs\n\
                  \u{1e}1700000000\u{1f}fix: add a\n\na.rs\n";
    let commits = parse_log(output, ROOT);
    let hash = |p: &str| salted_hash(&format!("{ROOT}/{p}").as_str());
    assert_eq!(
        commits,
        [
            Commit {
                ts_ms: 1_700_000_000 * SECOND_MS + 999,
                files: vec![hash("a.rs")],
                is_revert: false,
                is_fix: true,
            },
            Commit {
                ts_ms: 1_700_000_100 * SECOND_MS + 999,
                files: vec![hash("src/my file.rs"), hash("b.rs")],
                is_revert: true,
                is_fix: false,
            },
        ]
    );
    assert!(parse_log("", ROOT).is_empty());
}

#[test]
fn the_parser_skips_garbage_lines() {
    let output = "stray.rs\n\u{1e}not-a-time\u{1f}x\nlost.rs\n\u{1e}12\n\
                  \u{1e}5\u{1f}ok\n\"quoted\\tname\"\nkept.rs\n";
    let commits = parse_log(output, ROOT);
    let kept = salted_hash(&format!("{ROOT}/kept.rs").as_str());
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].files, [kept]);
}

#[test]
fn load_dedupes_roots_and_counts_failures() {
    let run = |args: &[&str]| match (args[1], args.contains(&"log")) {
        ("/work/alpha" | "/work/alpha/sub", false) => Some("/work/alpha\n".to_owned()),
        ("/work/alpha", true) => Some("\u{1e}5\u{1f}x\na.rs\n".to_owned()),
        _ => None,
    };
    let cwds = ["/work/alpha", "/work/alpha/sub", "/work/no-git", "/gone"];
    let data = load(&cwds, 0, run, |cwd| cwd != "/gone");
    assert_eq!(data.commits.len(), 1);
    assert_eq!(data.root_of.get("/work/alpha/sub"), Some(&0));
    assert_eq!(data.without_data, 2);
}

#[test]
fn a_git_failure_still_shows_the_other_numbers() {
    let file = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100, &[]),
    ];
    let records = records(&[file]);
    let data = load(&[ROOT], 0, |_| None, |_| true);
    let mut result = breakdown(&records, &Prices::default());
    result.set_tasks(summarize(&records, &Prices::default(), &data, None).row);
    let text = to_text(&result);
    assert!(text.contains("working directories with no git data: 1"));
    assert!(text.contains("passed (end with a commit): 0"));
    assert!(text.contains("large reads"));
    assert!(!text.contains(ROOT));
}
