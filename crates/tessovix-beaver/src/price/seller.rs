//! The sellers that have their own prices and peak hours. A price and a peak rule belong to the
//! seller, not to the model name.

use reqwest::Url;

use super::Price;
use super::peak::PeakHours;

#[cfg(test)]
mod tests;

/// A seller whose own prices Beaver knows. A next seller is one more row of [`SELLERS`].
#[derive(Debug, PartialEq)]
pub struct Seller {
    /// The ids that the agent logs give.
    ids: &'static [&'static str],
    /// The host of the API.
    host: &'static str,
    /// Off-peak prices of full model names: input, cache read, cache write, output.
    rows: &'static [(&'static str, [f64; 4])],
    peak: PeakHours,
    /// The page of the prices and of the peak hours.
    #[allow(dead_code, reason = "a record for the person who checks the table")]
    source: &'static str,
    /// The date of the last check of that page.
    #[allow(dead_code, reason = "a record for the person who checks the table")]
    checked: &'static str,
}

/// The weekdays that are Chinese public holidays, as UTC dates. The peak windows fall on the same
/// date in Beijing. Source: State Council notices, with data from
/// github.com/NateScarlet/holiday-cn (MIT), compared with the notices on 2026-11-30.
///
/// **NOTE:** A year with no list has no holiday here: only the weekday rule applies.
const CHINA_HOLIDAYS: &[&str] = &[
    // 2026
    "2026-01-01",
    "2026-01-02",
    "2026-02-16",
    "2026-02-17",
    "2026-02-18",
    "2026-02-19",
    "2026-02-20",
    "2026-02-23",
    "2026-04-06",
    "2026-05-01",
    "2026-05-04",
    "2026-05-05",
    "2026-06-19",
    "2026-09-25",
    "2026-10-01",
    "2026-10-02",
    "2026-10-05",
    "2026-10-06",
    "2026-10-07",
    // 2027
    "2027-01-01",
    "2027-02-05",
    "2027-02-08",
    "2027-02-09",
    "2027-02-10",
    "2027-02-11",
    "2027-02-12",
    "2027-04-05",
    "2027-05-03",
    "2027-05-04",
    "2027-05-05",
    "2027-06-09",
    "2027-09-15",
    "2027-10-01",
    "2027-10-04",
    "2027-10-05",
    "2027-10-06",
    "2027-10-07",
];

/// The page gives no cache write price, so each DeepSeek row has the input price.
static SELLERS: [Seller; 1] = [Seller {
    ids: &["deepseek", "deepseek-official"],
    host: "api.deepseek.com",
    rows: &[
        ("deepseek-flash", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-flash", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-flash-vision-exp", [0.15, 0.003, 0.15, 0.60]),
        ("deepseek-v4-pro", [0.66, 0.022, 0.66, 1.98]),
    ],
    peak: PeakHours {
        windows: &[1..4, 6..10],
        // Monday to Friday.
        days: &[0, 1, 2, 3, 4],
        factor: 2.0,
        holidays: CHINA_HOLIDAYS,
    },
    source: "https://api-docs.deepseek.com/quick_start/pricing",
    checked: "2026-11-30",
}];

impl Seller {
    /// The seller with exactly this id. `None`: Beaver does not know the seller.
    pub fn from_id(id: &str) -> Option<&'static Self> {
        SELLERS.iter().find(|seller| seller.ids.contains(&id))
    }

    /// The main id of the seller. The saved hours of the meter use it.
    pub(crate) fn id(&self) -> &'static str {
        self.ids.first().copied().unwrap_or_default()
    }

    /// The seller whose API has the host of this address. `None`: Beaver does not know the seller.
    pub fn from_base_url(base: &str) -> Option<&'static Self> {
        let url = Url::parse(base).ok()?;
        let host = url.host_str()?;
        SELLERS.iter().find(|seller| seller.host == host)
    }

    /// True if a seller has a row for this full model name.
    pub(crate) fn any_sells(model: &str) -> bool {
        SELLERS
            .iter()
            .any(|seller| seller.rows.iter().any(|(name, _)| *name == model))
    }

    /// The row of this full model name, with the peak hours of the seller.
    pub(super) fn row(&'static self, model: &str) -> Option<(&'static str, Price)> {
        let (name, [input, cache_read, cache_write, output]) =
            *self.rows.iter().find(|(name, _)| *name == model)?;
        let price = Price {
            input,
            cache_read,
            cache_write,
            output,
            long_prompt: None,
            peak: Some(&self.peak),
        };
        Some((name, price))
    }
}
