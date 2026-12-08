//! The rule, the switch, and the files of the effort saver. All data here is invented.

use super::*;
use crate::meter::Effort;

const NOW: u64 = 1_800_000_000_000;

fn level(effort: Effort, passed: u64, cost: f64, rework: f64) -> LevelStats {
    LevelStats {
        effort,
        passed,
        median_cost_usd: Some(cost),
        rework_share: rework,
    }
}

/// Medium: 20 tasks, 1.00 USD, 30% rework. High: 5 tasks, 1.50 USD, 20% rework. Each value is at
/// the edge of its threshold, so the rule advises medium.
fn edge(medium: u64, high: u64, high_cost: f64, medium_rework: f64) -> EffortStats {
    EffortStats {
        written_ms: NOW,
        all: vec![
            level(Effort::Medium, medium, 1.0, medium_rework),
            level(Effort::High, high, high_cost, 0.2),
        ],
        repos: Vec::new(),
    }
}

fn reason(stats: &EffortStats, current: Effort) -> Result<Advice, NoAdvice> {
    advise(Some(current), Some(stats), None, NOW)
}

#[test]
fn the_edge_values_give_the_advice() {
    let advice = reason(&edge(20, 5, 1.5, 0.3), Effort::High);
    assert_eq!(
        advice,
        Ok(Advice {
            from: Effort::High,
            to: Effort::Medium,
            cost_ratio: Some(1.5)
        })
    );
}

/// Low: 20 tasks, 1.00 USD, 30% rework. The current level has 5 tasks, `cost` USD, 20% rework.
fn low_edge(current: Effort, cost: f64) -> EffortStats {
    EffortStats {
        written_ms: NOW,
        all: vec![
            level(Effort::Low, 20, 1.0, 0.3),
            level(current, 5, cost, 0.2),
        ],
        repos: Vec::new(),
    }
}

#[test]
fn medium_gets_the_advice_low() {
    let advice = reason(&low_edge(Effort::Medium, 1.5), Effort::Medium);
    assert_eq!(
        advice,
        Ok(Advice {
            from: Effort::Medium,
            to: Effort::Low,
            cost_ratio: Some(1.5)
        })
    );
    let small = reason(&low_edge(Effort::Medium, 1.4), Effort::Medium);
    assert_eq!(small, Err(NoAdvice::SmallSaving));
}

#[test]
fn each_level_advises_the_next_level_below() {
    assert_eq!(advised_for(Effort::Max), Some(Effort::Xhigh));
    assert_eq!(advised_for(Effort::Xhigh), Some(Effort::High));
    assert_eq!(advised_for(Effort::High), Some(Effort::Medium));
    assert_eq!(advised_for(Effort::Medium), Some(Effort::Low));
    assert_eq!(advised_for(Effort::Low), None);
}

#[test]
fn each_threshold_one_step_past_its_edge_gives_no_advice() {
    let few_high = reason(&edge(20, 4, 1.5, 0.3), Effort::High);
    assert_eq!(few_high, Err(NoAdvice::FewCurrentTasks));
    let small = reason(&edge(20, 5, 1.49, 0.3), Effort::High);
    assert_eq!(small, Err(NoAdvice::SmallSaving));
    let rework = reason(&edge(20, 5, 1.5, 0.31), Effort::High);
    assert_eq!(rework, Err(NoAdvice::MoreRework));
}

/// A medium-only user has no low tasks. The rule gives an untested advice, so that a test can
/// measure the cost of the lower level.
#[test]
fn too_few_or_no_tasks_at_the_advised_level_give_an_untested_advice() {
    let untested = Ok(Advice {
        from: Effort::High,
        to: Effort::Medium,
        cost_ratio: None,
    });
    assert_eq!(reason(&edge(19, 5, 1.5, 0.3), Effort::High), untested);
    let mut no_medium = edge(20, 5, 1.5, 0.3);
    no_medium.all.remove(0);
    assert_eq!(reason(&no_medium, Effort::High), untested);
    // The checks of the current level stay.
    assert_eq!(
        reason(&edge(0, 4, 1.5, 0.3), Effort::High),
        Err(NoAdvice::FewCurrentTasks)
    );
    let event = ShadowEvent::new(NOW, "s".to_owned(), Some(Effort::High), &untested);
    assert!(event.untested && event.advised == Some(Effort::Medium));
}

#[test]
fn numbers_of_7_days_give_advice_and_older_numbers_do_not() {
    let stats = edge(20, 5, 1.5, 0.3);
    let at = |now| advise(Some(Effort::High), Some(&stats), None, now);
    assert!(at(NOW + MAX_STATS_AGE_MS).is_ok());
    assert_eq!(at(NOW + MAX_STATS_AGE_MS + 1), Err(NoAdvice::OldStats));
}

#[test]
fn low_and_unknown_levels_give_no_advice() {
    let stats = edge(20, 5, 1.5, 0.3);
    assert_eq!(reason(&stats, Effort::Low), Err(NoAdvice::AlreadyLowest));
    let none = advise(None, Some(&stats), None, NOW);
    assert_eq!(none, Err(NoAdvice::NoEffort));
}

#[test]
fn no_numbers_give_no_advice() {
    let none = advise(Some(Effort::High), None, None, NOW);
    assert_eq!(none, Err(NoAdvice::NoStats));
    // The numbers have no xhigh row.
    let stats = edge(20, 5, 1.5, 0.3);
    assert_eq!(reason(&stats, Effort::Xhigh), Err(NoAdvice::NoStats));
}

#[test]
fn a_level_with_no_cost_gives_no_advice() {
    let mut stats = edge(20, 5, 1.5, 0.3);
    stats.all[0].median_cost_usd = None;
    assert_eq!(reason(&stats, Effort::High), Err(NoAdvice::NoCost));
    stats.all[0].median_cost_usd = Some(0.0);
    assert_eq!(reason(&stats, Effort::High), Err(NoAdvice::NoCost));
}

#[test]
fn the_repository_numbers_win_and_a_missing_repository_uses_all() {
    let mut stats = edge(20, 5, 1.5, 0.3);
    stats.repos.push(RepoStats {
        repo: "r1".to_owned(),
        levels: vec![level(Effort::Medium, 2, 1.0, 0.0)],
    });
    let with_repo = advise(Some(Effort::High), Some(&stats), Some("r1"), NOW);
    assert_eq!(with_repo, Err(NoAdvice::NoStats));
    let other = advise(Some(Effort::High), Some(&stats), Some("r2"), NOW);
    assert!(other.is_ok());
    assert!(stats.has_repo("r1") && !stats.has_repo("r2"));
}

#[test]
fn the_switch_takes_off_and_shadow_and_refuses_on() {
    assert_eq!(EffortMode::parse("off"), Ok(EffortMode::Off));
    assert_eq!(EffortMode::parse("shadow"), Ok(EffortMode::Shadow));
    assert_eq!(EffortMode::parse("on"), Err(ModeError::OnNotBuilt));
    assert!(
        ModeError::OnNotBuilt
            .to_string()
            .contains("on needs an A/B result")
    );
    assert_eq!(EffortMode::parse("ON"), Err(ModeError::Unknown));
    assert_eq!(SaverSettings::default().effort, EffortMode::Shadow);
    let on = serde_json::from_str::<SaverSettings>(r#"{"effort":"on"}"#);
    assert!(on.is_err());
}

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-saver-{}", uuid::Uuid::new_v4()));
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn event(ts_ms: u64) -> ShadowEvent {
    ShadowEvent::new(
        ts_ms,
        "h".repeat(64),
        Some(Effort::High),
        &Err(NoAdvice::SmallSaving),
    )
}

#[test]
fn the_shadow_line_has_the_fields_and_null_for_no_advice() {
    let line = serde_json::to_value(event(7)).unwrap_or_default();
    assert_eq!(line["ts_ms"], 7);
    assert_eq!(line["current"], "high");
    assert!(line["advised"].is_null());
    assert_eq!(line["reason"], "small_saving");
    let advised = ShadowEvent::new(
        1,
        "s".to_owned(),
        Some(Effort::Max),
        &reason(&edge(20, 5, 1.5, 0.3), Effort::High),
    );
    let advised = serde_json::to_value(advised).unwrap_or_default();
    assert_eq!(advised["advised"], "medium");
    assert!(advised["reason"].is_null());
    assert!(advised.get("untested").is_none());
    let untested = ShadowEvent::new(
        1,
        "s".to_owned(),
        Some(Effort::High),
        &reason(&edge(0, 5, 1.5, 0.3), Effort::High),
    );
    let untested = serde_json::to_value(untested).unwrap_or_default();
    assert_eq!(untested["untested"], true);
    let old = r#"{"ts_ms":1,"session":"s","current":"high","advised":"medium","reason":null}"#;
    let old = serde_json::from_str::<ShadowEvent>(old).map(|event| event.untested);
    assert_eq!(old.ok(), Some(false));
}

/// Lines of older builds with a removed reason are skipped; the other lines stay.
#[test]
fn the_shadow_file_skips_lines_with_a_removed_reason() {
    let tmp = TempDir::new();
    let path = shadow_path(&tmp.0);
    let old = r#"{"ts_ms":1,"session":"s","current":"medium","advised":null,"reason":"few_medium_tasks"}"#;
    let older =
        r#"{"ts_ms":2,"session":"s","current":"medium","advised":null,"reason":"not_high"}"#;
    let new = serde_json::to_string(&event(3)).unwrap_or_default();
    std::fs::create_dir_all(&tmp.0).unwrap_or_default();
    std::fs::write(&path, format!("{old}\n{older}\n{new}\n")).unwrap_or_default();
    let times: Vec<u64> = read_shadow(&path).iter().map(|e| e.ts_ms).collect();
    assert_eq!(times, vec![3]);
}

#[test]
fn the_shadow_file_keeps_the_newest_lines() {
    let tmp = TempDir::new();
    let path = shadow_path(&tmp.0);
    // Each line is about 130 bytes, so the line cap acts before the byte cap.
    let start: String = (0..MAX_SHADOW_LINES as u64)
        .map(|ts| serde_json::to_string(&event(ts)).unwrap_or_default() + "\n")
        .collect();
    assert!(start.len() < MAX_SHADOW_BYTES);
    std::fs::create_dir_all(&tmp.0).unwrap_or_default();
    std::fs::write(&path, start).unwrap_or_default();
    assert!(append_shadow(&path, &event(99_999)).is_ok());
    let events = read_shadow(&path);
    assert_eq!(events.len(), MAX_SHADOW_LINES);
    assert_eq!(events.first().map(|e| e.ts_ms), Some(1));
    assert_eq!(events.last().map(|e| e.ts_ms), Some(99_999));
}

#[test]
fn the_shadow_file_keeps_at_most_2_mib() {
    let tmp = TempDir::new();
    let path = shadow_path(&tmp.0);
    let mut big = event(1);
    big.session = "x".repeat(1024 * 1024);
    assert!(append_shadow(&path, &big).is_ok());
    assert!(append_shadow(&path, &big).is_ok());
    assert!(append_shadow(&path, &event(2)).is_ok());
    let size = std::fs::metadata(&path)
        .map(|m| m.len())
        .unwrap_or(u64::MAX);
    assert!(size <= MAX_SHADOW_BYTES as u64);
    let events = read_shadow(&path);
    assert_eq!(events.last().map(|e| e.ts_ms), Some(2));
    assert_eq!(events.len(), 2);
}

#[test]
fn the_numbers_file_saves_and_loads_with_at_most_64_repositories() {
    let tmp = TempDir::new();
    let path = stats_path(&tmp.0);
    let mut stats = edge(20, 5, 1.5, 0.3);
    stats.repos = (0..70)
        .map(|n| RepoStats {
            repo: format!("r{n}"),
            levels: Vec::new(),
        })
        .collect();
    assert!(save_stats(&path, &stats).is_ok());
    let loaded = load_stats(&path);
    assert_eq!(loaded.as_ref().map(|s| s.repos.len()), Some(MAX_REPOS));
    assert_eq!(loaded.map(|s| s.all), Some(stats.all));
    assert_eq!(load_stats(&tmp.0.join("missing.json")), None);
}
