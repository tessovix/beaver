#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;

use super::{Call, Pending, Summary, append, set_result, summary};

struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-record-{}", uuid::Uuid::new_v4()));
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("data/delegations.jsonl")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn call(id: &str, error: Option<&str>) -> Call {
    Call {
        id: id.to_owned(),
        time_ms: 1,
        provider: "Example".to_owned(),
        model: "m".to_owned(),
        files: 2,
        bytes: 10,
        input_tokens: Some(100),
        output_tokens: Some(50),
        cost_usd: Some(0.25),
        duration_ms: 60_000,
        status: if error.is_some() { "error" } else { "ok" }.to_owned(),
        error: error.map(str::to_owned),
    }
}

#[test]
fn the_summary_counts_calls_and_the_last_result_of_each() {
    let dir = Dir::new();
    let file = dir.file();
    assert_eq!(summary(&file).unwrap(), Summary::default());
    for id in ["a", "b", "c", "d"] {
        append(&file, &call(id, None)).unwrap();
    }
    let mut failed = call("e", Some("http_500"));
    (failed.cost_usd, failed.input_tokens, failed.output_tokens) = (None, None, None);
    append(&file, &failed).unwrap();
    set_result(&file, "a", true, 2).unwrap();
    set_result(&file, "b", false, 3).unwrap();
    set_result(&file, "c", true, 4).unwrap();
    set_result(&file, "c", false, 5).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .and_then(|mut f| std::io::Write::write_all(&mut f, b"broken\n"))
        .unwrap();
    let got = summary(&file).unwrap();
    assert_eq!((got.calls, got.errors), (5, 1));
    assert_eq!((got.passed, got.failed, got.no_result), (1, 2, 1));
    assert_eq!((got.input_tokens, got.output_tokens), (400, 200));
    assert_eq!((got.unknown_cost, got.duration_ms), (1, 300_000));
    assert!((got.cost - 1.0).abs() < 1e-9);
    let text = got.render();
    for part in [
        "delegation:",
        "calls 5  errors 1",
        "passed 1  failed 2  no result 1",
        "tokens: input 400  output 200",
        "cost: $1.0000 (1 call with unknown cost)",
        "minutes: 5.0",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

#[test]
fn a_result_needs_a_known_id() {
    let dir = Dir::new();
    assert!(set_result(&dir.file(), "a", true, 1).is_err());
    append(&dir.file(), &call("a", None)).unwrap();
    assert!(set_result(&dir.file(), "b", true, 1).is_err());
    let text = std::fs::read_to_string(dir.file()).unwrap();
    assert_eq!(text.lines().count(), 1);
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = Dir::new();
    append(&dir.file(), &call("a", None)).unwrap();
    let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_call_that_stops_early_has_a_record_with_an_error() {
    let dir = Dir::new();
    let mut open = call("a", None);
    (open.cost_usd, open.duration_ms) = (None, 0);
    drop(Pending::new(dir.file(), open));
    let mut done = Pending::new(dir.file(), call("b", None));
    done.call.output_tokens = Some(7);
    done.finish(None, 5);
    let text = std::fs::read_to_string(dir.file()).unwrap();
    let lines: Vec<Call> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].status, "error");
    assert_eq!(lines[0].error.as_deref(), Some("cancelled"));
    assert_eq!((lines[1].status.as_str(), lines[1].duration_ms), ("ok", 5));
    assert_eq!(lines[1].output_tokens, Some(7));
}
