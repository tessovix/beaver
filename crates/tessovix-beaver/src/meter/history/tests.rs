//! Merge, check and file rules of the saved hours. All data here is invented.

use std::path::PathBuf;

use super::file::update;
use super::*;

/// 2026-11-20T10:00:00Z.
const H0: u64 = 1_795_168_800;
const H1: u64 = H0 + 3600;

/// One saved row with all tokens as new input. Each request has a cost.
fn row(model: &str, requests: u64, tokens: u64, cost_usd: f64) -> ModelHour {
    ModelHour {
        model: model.to_owned(),
        seller: None,
        requests,
        priced_requests: requests,
        tokens: [tokens, 0, 0, 0, 0],
        cost_usd,
    }
}

fn hours(list: &[(u64, ModelHour)]) -> Hours {
    list.iter()
        .map(|(start, row)| (*start, vec![row.clone()]))
        .collect()
}

fn merged(saved: &Hours, scan: &Hours) -> (Hours, Merge) {
    let mut all = saved.clone();
    let merge = merge(&mut all, scan);
    (all, merge)
}

#[test]
fn a_new_hour_is_saved() {
    let scan = hours(&[(H0, row("a", 2, 100, 0.5))]);
    let (all, merge) = merged(&Hours::new(), &scan);
    assert_eq!(all, scan);
    assert!(merge.changed && merge.kept.is_empty());
}

#[test]
fn a_larger_scan_replaces_the_saved_hour() {
    let saved = hours(&[(H0, row("a", 2, 100, 0.5))]);
    let scan = hours(&[(H0, row("a", 3, 120, 0.6))]);
    let (all, merge) = merged(&saved, &scan);
    assert_eq!(all, scan);
    assert!(merge.changed && merge.kept.is_empty());
}

#[test]
fn an_equal_scan_wins_so_that_a_price_correction_applies() {
    let saved = hours(&[(H0, row("a", 2, 100, 0.5))]);
    let scan = hours(&[(H0, row("a", 2, 100, 0.25))]);
    let (all, merge) = merged(&saved, &scan);
    assert_eq!(all[&H0][0].cost_usd, 0.25);
    assert!(merge.changed && merge.kept.is_empty());
}

#[test]
fn an_identical_scan_changes_nothing() {
    let saved = hours(&[(H0, row("a", 2, 100, 0.5))]);
    // A cost that differs only in the last bits is the same cost.
    let scan = hours(&[(H0, row("a", 2, 100, 0.500_000_000_000_000_1))]);
    let (all, merge) = merged(&saved, &scan);
    assert_eq!(all, saved);
    assert!(!merge.changed && merge.kept.is_empty());
}

#[test]
fn a_smaller_scan_keeps_the_saved_hour() {
    let saved = hours(&[(H0, row("a", 2, 100, 0.5))]);
    for (requests, tokens) in [(1, 100), (2, 99), (3, 99), (1, 500)] {
        let scan = hours(&[(H0, row("a", requests, tokens, 9.0))]);
        let (all, merge) = merged(&saved, &scan);
        assert_eq!(all, saved, "{requests} {tokens}");
        assert!(!merge.changed);
        assert_eq!(merge.kept.into_iter().collect::<Vec<_>>(), [H0]);
    }
}

#[test]
fn a_saved_hour_with_no_scan_stays() {
    let saved = hours(&[(H0, row("a", 2, 100, 0.5))]);
    let (all, merge) = merged(&saved, &hours(&[(H1, row("a", 1, 10, 0.1))]));
    assert_eq!(all.len(), 2);
    assert_eq!(all[&H0], saved[&H0]);
    assert!(merge.changed);
    assert_eq!(merge.kept.into_iter().collect::<Vec<_>>(), [H0]);
}

#[test]
fn a_new_model_or_seller_key_does_not_count_twice() {
    let saved = hours(&[(H0, row("old-name", 2, 100, 0.5))]);
    let mut new = row("new-name", 2, 100, 0.5);
    new.seller = Some("deepseek".to_owned());
    let (all, _) = merged(&saved, &hours(&[(H0, new.clone())]));
    assert_eq!(all[&H0], [new]);
}

#[test]
fn the_oldest_hours_go_when_an_agent_has_too_many() {
    let scan: Hours = (0..100_001)
        .map(|n| (n * 3600, vec![row("a", 1, 1, 0.0)]))
        .collect();
    let (all, merge) = merged(&Hours::new(), &scan);
    assert_eq!(all.len(), 100_000);
    assert_eq!(all.keys().next(), Some(&3600));
    assert!(merge.changed);
}

#[test]
fn the_report_takes_the_boundary_hour_from_the_scan_only() {
    let scan = hours(&[(H0, row("a", 1, 10, 0.1))]);
    let saved = hours(&[
        (H0, row("a", 5, 50, 0.5)),
        (H1, row("a", 3, 30, 0.3)),
        (H0 - 3600, row("a", 7, 70, 0.7)),
    ]);
    let (all, merge) = merged(&saved, &scan);
    // The period starts 1 millisecond after the start of the first hour.
    let (rows, saved_only) = report_rows(&scan, &all, &merge.kept, H0 * 1000 + 1);
    let got: Vec<(u64, u64)> = rows.iter().map(|r| (r.start, r.requests)).collect();
    assert_eq!(got, [(H0, 1), (H1, 3)]);
    assert_eq!(saved_only, 3);
    // The period starts at the start of the hour: the saved hour counts.
    let (rows, saved_only) = report_rows(&scan, &all, &merge.kept, H0 * 1000);
    let got: Vec<(u64, u64)> = rows.iter().map(|r| (r.start, r.requests)).collect();
    assert_eq!(got, [(H0, 5), (H1, 3)]);
    assert_eq!(saved_only, 8);
}

#[test]
fn a_file_of_a_different_version_or_form_is_not_valid() {
    for text in [
        "",
        "not json",
        "[]",
        r#"{"version":2,"agents":{}}"#,
        r#"{"agents":{}}"#,
        r#"{"version":1}"#,
        r#"{"version":1,"agents":{"codex":{"x":[]}}}"#,
    ] {
        assert!(parse(text.as_bytes()).is_none(), "{text}");
    }
    assert!(parse(br#"{"version":1,"agents":{}}"#).is_some());
}

#[test]
fn values_of_the_file_are_checked() {
    let long = "m".repeat(200);
    let item = |model: &str, requests: u64, priced: u64, cost: f64| {
        serde_json::json!({"model": model, "seller": "s\u{1b}", "requests": requests,
            "priced_requests": priced, "tokens": [1, 2, 3, 4, 5], "cost_usd": cost,
            "path": "/w/extra"})
    };
    let file = serde_json::json!({"version": 1, "agents": {"codex": {
        "3600": [item("a\u{7}b", 2, 9, -1.0), item("empty", 0, 0, 1.0), item(&long, 1, 1, 2.0)],
        "3601": [item("odd", 1, 1, 1.0)],
        "7200": [item("empty", 0, 0, 1.0)],
    }}});
    let agents = parse(file.to_string().as_bytes()).unwrap();
    let hours = &agents["codex"];
    assert_eq!(hours.keys().collect::<Vec<_>>(), [&3600]);
    let rows = &hours[&3600];
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].model, "ab");
    assert_eq!(rows[0].seller.as_deref(), Some("s"));
    // A negative cost does not count.
    assert_eq!((rows[0].priced_requests, rows[0].cost_usd), (0, 0.0));
    assert_eq!(rows[1].model.len(), 128);
    let text = String::from_utf8(to_bytes(&agents).unwrap()).unwrap();
    assert!(!text.contains("/w/extra"), "{text}");
}

#[test]
fn sums_of_the_file_do_not_overflow() {
    let mut large = row("a", u64::MAX, u64::MAX, f64::MAX);
    large.tokens = [u64::MAX; 5];
    let row = hour_row(H0, &[large.clone(), large]);
    assert_eq!((row.requests, row.tokens), (u64::MAX, u64::MAX));
    assert_eq!(row.cost_usd, Some(f64::MAX));
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-hours-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        history_path(&self.0)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn a_missing_file_is_made_and_keeps_each_agent_apart() {
    let dir = TempDir::new();
    let one = hours(&[(H0, row("a", 1, 10, 0.1))]);
    let two = hours(&[(H0, row("b", 2, 20, 0.2))]);
    assert_eq!(update(&dir.file(), "codex", &one).note, None);
    let second = update(&dir.file(), "opencode", &two);
    assert_eq!(second.note, None);
    assert!(second.saved.unwrap().1.kept.is_empty());
    let agents = parse(&std::fs::read(dir.file()).unwrap()).unwrap();
    assert_eq!(agents["codex"], one);
    assert_eq!(agents["opencode"], two);
    // No temporary file stays.
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn no_data_makes_no_file() {
    let dir = TempDir::new();
    assert_eq!(update(&dir.file(), "codex", &Hours::new()).note, None);
    assert!(!dir.file().exists());
}

#[test]
fn a_file_with_no_new_data_is_not_written() {
    let dir = TempDir::new();
    // The spaces show a new write.
    let text = r#"{ "version": 1, "agents": { "codex": { "1795168800": [
        { "model": "a", "requests": 1, "priced_requests": 1,
          "tokens": [10, 0, 0, 0, 0], "cost_usd": 0.1 } ] } } }"#;
    std::fs::write(dir.file(), text).unwrap();
    let scan = hours(&[(H0, row("a", 1, 10, 0.1))]);
    assert_eq!(update(&dir.file(), "codex", &scan).note, None);
    assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), text);
}

#[test]
fn a_file_that_beaver_cannot_use_stays_unchanged() {
    let scan = hours(&[(H0, row("a", 1, 10, 0.1))]);
    for text in ["not json", r#"{"version":2,"agents":{}}"#] {
        let dir = TempDir::new();
        std::fs::write(dir.file(), text).unwrap();
        let result = update(&dir.file(), "codex", &scan);
        assert_eq!(result.note, Some(READ_NOTE));
        assert!(result.saved.is_none());
        assert_eq!(std::fs::read_to_string(dir.file()).unwrap(), text);
    }
}

#[test]
fn a_file_that_is_too_long_or_unreadable_stays() {
    let scan = hours(&[(H0, row("a", 1, 10, 0.1))]);
    let dir = TempDir::new();
    let length = 64 * 1024 * 1024 + 1;
    std::fs::File::create(dir.file())
        .unwrap()
        .set_len(length)
        .unwrap();
    assert_eq!(update(&dir.file(), "codex", &scan).note, Some(READ_NOTE));
    assert_eq!(std::fs::metadata(dir.file()).unwrap().len(), length);
    // A directory with the name of the file cannot be read.
    let dir = TempDir::new();
    std::fs::create_dir(dir.file()).unwrap();
    assert_eq!(update(&dir.file(), "codex", &scan).note, Some(READ_NOTE));
    assert!(dir.file().is_dir());
}

#[test]
fn a_failed_write_gives_a_note_and_keeps_the_merged_hours() {
    let dir = TempDir::new();
    // The name is short enough for the file, and too long with the temporary suffix.
    let path = dir.0.join("h".repeat(240));
    let scan = hours(&[(H0, row("a", 1, 10, 0.1))]);
    let result = update(&path, "codex", &scan);
    assert_eq!(result.note, Some(WRITE_NOTE));
    assert_eq!(result.saved.unwrap().0, scan);
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new();
    let mode = || std::fs::metadata(dir.file()).unwrap().permissions().mode() & 0o777;
    update(&dir.file(), "codex", &hours(&[(H0, row("a", 1, 10, 0.1))]));
    assert_eq!(mode(), 0o600);
    // A new write corrects the mode of an old file.
    std::fs::set_permissions(dir.file(), std::fs::Permissions::from_mode(0o644)).unwrap();
    update(&dir.file(), "codex", &hours(&[(H1, row("a", 1, 10, 0.1))]));
    assert_eq!(mode(), 0o600);
}
