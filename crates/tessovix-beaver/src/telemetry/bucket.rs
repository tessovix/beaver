//! Ranges that hide exact numbers.

const KIBI: u128 = 1 << 10;
const UNITS: [(u128, &str); 4] = [
    (KIBI.pow(4), "T"),
    (KIBI.pow(3), "G"),
    (KIBI.pow(2), "M"),
    (KIBI, "K"),
];

/// A number with a binary unit: K is 1024, M is 1024 squared.
fn label(n: u128) -> String {
    for (size, unit) in UNITS {
        if n >= size {
            return format!("{}{unit}", n / size);
        }
    }
    n.to_string()
}

/// The power-of-two range of `n`, such as `1M-2M`. Zero gives `0`.
pub(super) fn range(n: u64) -> String {
    if n == 0 {
        return "0".to_owned();
    }
    let low = 1u128 << n.ilog2();
    format!("{}-{}", label(low), label(low * 2))
}

/// The step of 10 percent of `share` (0 to 1), such as `40-50%`. A value outside 0 to 1, or not
/// a number, counts as the nearest end. Only 100 percent gives `100%`.
pub(super) fn share(share: f64) -> String {
    let percent = if share.is_nan() {
        0.0
    } else {
        // The small term keeps a value such as 0.3 in its step.
        (share.clamp(0.0, 1.0) * 100.0 + 1e-9).floor()
    };
    let low = (percent / 10.0).floor() as u32 * 10;
    if low >= 100 {
        return "100%".to_owned();
    }
    format!("{low}-{}%", low + 10)
}
