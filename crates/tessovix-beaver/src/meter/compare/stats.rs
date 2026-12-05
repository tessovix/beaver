//! The statistics of `compare`: the median and a bootstrap interval of a difference of medians.

/// Number of resamples of the bootstrap.
const RESAMPLES: usize = 2000;
/// The seed of the generator. It is fixed, so the output is the same in each run.
const SEED: u64 = 0x9E37_79B9_7F4A_7C15;
/// The interval holds the middle 95% of the resampled changes: from rank 2.5% to rank 97.5%.
const LOW_RANK: usize = RESAMPLES * 25 / 1000;
const HIGH_RANK: usize = RESAMPLES * 975 / 1000 - 1;

/// A small xorshift64* generator. It is no source of secrets.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// An index below `len` (not 0). The bias of the remainder is below 1e-15 for a list of up
    /// to a million values.
    fn index(&mut self, len: usize) -> usize {
        (self.next() % len as u64) as usize
    }
}

/// The median of `values`, sorted in place. The median of an even count is the mean of the two
/// middle values. An empty list gives 0.
pub(super) fn median_in_place(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => 0.0,
        n if n % 2 == 1 => values[middle],
        _ => (values[middle - 1] + values[middle]) / 2.0,
    }
}

/// The median of `values`.
pub(super) fn median(values: &[f64]) -> f64 {
    median_in_place(&mut values.to_vec())
}

/// The 95% interval of the change `median(after) - median(before)`, by a bootstrap with a fixed
/// seed. Both lists must have values: else the result is (0, 0).
pub(super) fn bootstrap_interval(before: &[f64], after: &[f64]) -> (f64, f64) {
    if before.is_empty() || after.is_empty() {
        return (0.0, 0.0);
    }
    let mut generator = Generator(SEED);
    let mut changes = Vec::with_capacity(RESAMPLES);
    let mut sample_before = vec![0.0; before.len()];
    let mut sample_after = vec![0.0; after.len()];
    for _ in 0..RESAMPLES {
        for slot in &mut sample_before {
            *slot = before[generator.index(before.len())];
        }
        for slot in &mut sample_after {
            *slot = after[generator.index(after.len())];
        }
        changes.push(median_in_place(&mut sample_after) - median_in_place(&mut sample_before));
    }
    changes.sort_unstable_by(f64::total_cmp);
    (changes[LOW_RANK], changes[HIGH_RANK])
}
