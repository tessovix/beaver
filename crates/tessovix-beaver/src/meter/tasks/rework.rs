//! The rework tests of the task groups: re-edits, reverts, and fix-up commits.

use std::collections::HashMap;

use super::{Commit, REWORK_WINDOW_MS};

/// The commit times of each changed file, oldest first.
pub(super) fn edit_index(commits: &[Vec<Commit>]) -> HashMap<u64, Vec<u64>> {
    let mut index: HashMap<u64, Vec<u64>> = HashMap::new();
    for commit in commits.iter().flatten() {
        for file in &commit.files {
            index.entry(*file).or_default().push(commit.ts_ms);
        }
    }
    for times in index.values_mut() {
        times.sort_unstable();
    }
    index
}

/// True if a commit changed `file` in the 24 hours before `ts_ms`.
pub(super) fn is_re_edit(index: &HashMap<u64, Vec<u64>>, file: u64, ts_ms: u64) -> bool {
    let Some(times) = index.get(&file) else {
        return false;
    };
    let before = times.partition_point(|t| *t < ts_ms);
    before > 0 && times[before - 1] >= ts_ms.saturating_sub(REWORK_WINDOW_MS)
}

/// For each commit (oldest first): true if it is a revert, or if it changes a file that an
/// earlier commit of the same repository changed in the 24 hours before.
pub(super) fn rework_flags(commits: &[Commit]) -> Vec<bool> {
    let mut last: HashMap<u64, u64> = HashMap::new();
    commits
        .iter()
        .map(|commit| {
            let window = commit.ts_ms.saturating_sub(REWORK_WINDOW_MS);
            let mut fixup = false;
            for file in &commit.files {
                fixup |= last
                    .insert(*file, commit.ts_ms)
                    .is_some_and(|t| t >= window);
            }
            commit.is_revert || (commit.is_fix && fixup)
        })
        .collect()
}
