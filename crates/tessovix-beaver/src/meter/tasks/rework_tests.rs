//! Revert, fix-up, and re-edit tests of the task groups. All data here is invented.

use super::git::parse_log;
use super::rework::rework_flags;
use super::tests::{ROOT, Subject, at, commit, ms, prompt, request, tasks};

const HOUR_MS: u64 = 3_600_000;

#[test]
fn a_revert_subject_is_a_rework_commit() {
    let revert = commit(0, &["a.rs"], Subject::Revert);
    assert_eq!(rework_flags(&[revert]), [true]);
}

#[test]
fn a_fix_of_a_file_of_a_commit_of_the_last_24_hours_is_a_fixup() {
    let near = [
        commit(0, &["a.rs"], Subject::Feat),
        commit(2 * HOUR_MS, &["b.rs", "a.rs"], Subject::Fix),
    ];
    assert_eq!(rework_flags(&near), [false, true]);
    let far = [
        commit(0, &["a.rs"], Subject::Feat),
        commit(30 * HOUR_MS, &["a.rs"], Subject::Fix),
    ];
    assert_eq!(rework_flags(&far), [false, false]);
}

#[test]
fn a_feat_of_a_shared_file_is_no_fixup() {
    let commits = [
        commit(0, &["a.rs"], Subject::Feat),
        commit(2 * HOUR_MS, &["a.rs"], Subject::Feat),
    ];
    assert_eq!(rework_flags(&commits), [false, false]);
}

#[test]
fn the_parser_reads_fix_subjects_and_ignores_lock_files() {
    // Newest first, as git gives it. Only Cargo.lock is in both commits.
    let output = "\u{1e}7200\u{1f}fix(meter): x\nsub/Cargo.lock\nb.rs\n\
                  \u{1e}3600\u{1f}fix: y\nsub/Cargo.lock\na.rs\n\
                  \u{1e}0\u{1f}feat: z\nuv.lock\n";
    let commits = parse_log(output, ROOT);
    assert_eq!(
        commits.iter().map(|c| c.is_fix).collect::<Vec<_>>(),
        [false, true, true]
    );
    assert!(commits[0].files.is_empty());
    assert_eq!(rework_flags(&commits), [false, false, false]);
}

#[test]
fn an_edit_of_a_lock_file_is_no_re_edit() {
    // The commit is at 10:00 and the edit at 10:30. Thus only the lock file rule stops it.
    let secs = ms(10, 0) / 1_000;
    let commits = parse_log(
        &format!("\u{1e}{secs}\u{1f}feat: x\nCargo.lock\na.rs\n"),
        ROOT,
    );
    let edit = |path: &str| {
        let file = vec![
            prompt("s1", &at(10, 0), "a"),
            request(
                "s1",
                &at(10, 30),
                "m1",
                100,
                &[("t1", &format!("{ROOT}/{path}"))],
            ),
        ];
        tasks(&[file], commits.clone()).re_edits
    };
    assert_eq!((edit("Cargo.lock"), edit("a.rs")), (0, 1));
}

#[test]
fn a_fixup_in_a_task_is_a_signal_of_the_task() {
    let file = vec![
        prompt("s1", &at(10, 0), "a"),
        request("s1", &at(10, 1), "m1", 100, &[]),
    ];
    let commits = vec![
        commit(ms(9, 0), &["a.rs"], Subject::Feat),
        commit(ms(11, 0), &["a.rs"], Subject::Fix),
    ];
    let row = tasks(&[file], commits);
    assert_eq!(
        (row.revert_or_fixup_commits, row.passed_with_signal),
        (1, 1)
    );
}
