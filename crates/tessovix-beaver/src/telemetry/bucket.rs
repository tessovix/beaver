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

/// The rule ignores differences smaller than this, which come from the rounding of floats.
const EDGE_TOLERANCE: f64 = 1e-9;

/// True if `value` is below `edge`. A value on the edge, within the rounding of floats, is not.
fn is_below(value: f64, edge: f64) -> bool {
    value + EDGE_TOLERANCE < edge
}

/// The step of the cost change of the show arm (0.1 is +10%). The lower edge is in the step.
/// `None` or a value that is not a number: `unknown`.
pub(super) fn cost_change(change: Option<f64>) -> &'static str {
    match change.filter(|c| c.is_finite()) {
        None => "unknown",
        Some(c) if is_below(c, -0.30) => "below -30%",
        Some(c) if is_below(c, -0.15) => "-30% to -15%",
        Some(c) if is_below(c, 0.0) => "-15% to 0%",
        Some(c) if is_below(c, 0.15) => "0% to 15%",
        Some(_) => "above 15%",
    }
}

/// The step of the rework change of the show arm, in points (0.1 is 10 points). The lower edge is
/// in the step. `None` or a value that is not a number: `unknown`.
pub(super) fn rework_change(change: Option<f64>) -> &'static str {
    match change.filter(|c| c.is_finite()).map(|c| c * 100.0) {
        None => "unknown",
        Some(c) if is_below(c, -10.0) => "below -10 pts",
        Some(c) if is_below(c, 0.0) => "-10 to 0 pts",
        Some(c) if is_below(c, 10.0) => "0 to 10 pts",
        Some(_) => "above 10 pts",
    }
}
