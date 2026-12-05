#![allow(clippy::unwrap_used, reason = "test code")]

use std::collections::{BTreeMap, HashSet};

use super::unchecked::NOTE;
use super::{ROWS, Row, Training, UNCHECKED, by_base_url, suggestions};
use crate::catalog::{Catalog, Limits, Model};
use crate::providers::{MessagesAuth, base_url};

/// The platform ids of the vendor list of freellmapi, commit `2ef10455`.
const VENDORS: [&str; 43] = [
    "aclide",
    "agnes",
    "aihorde",
    "aion",
    "bazaarlink",
    "blaze",
    "blockrun",
    "clod",
    "cloudflare",
    "cohere",
    "dreamprompting",
    "electronhub",
    "gizmo",
    "google",
    "groq",
    "inferbase",
    "jamai",
    "kenari",
    "kilo",
    "kiosapi",
    "llmtr",
    "logfare",
    "mistral",
    "modelscope",
    "moondream",
    "nabh",
    "novai",
    "nvidia",
    "openrouter",
    "ovh",
    "plugsky",
    "radeon",
    "requesty",
    "router9",
    "routeway",
    "sealion",
    "septor",
    "simplellm",
    "typhoon",
    "unorouter",
    "waterfall",
    "xkiro",
    "zhipu",
];

fn all_rows() -> impl Iterator<Item = &'static Row> {
    ROWS.iter().chain(UNCHECKED.iter())
}

#[test]
fn each_base_address_has_its_saved_form() {
    for row in all_rows() {
        assert_eq!(base_url(row.base_url).unwrap(), row.base_url);
        assert!(row.base_url.starts_with("https://"), "{}", row.base_url);
        assert!(!row.base_url.ends_with('/'), "{}", row.base_url);
        if let Some(key_url) = row.key_url {
            assert!(key_url.starts_with("https://"), "{key_url}");
        }
    }
}

#[test]
fn each_platform_and_each_address_occurs_one_time() {
    let ids: HashSet<&str> = all_rows().map(|row| row.platform).collect();
    let addresses: HashSet<&str> = all_rows().map(|row| row.base_url).collect();
    let total = ROWS.len() + UNCHECKED.len();
    assert_eq!((ids.len(), addresses.len()), (total, total));
}

#[test]
fn each_row_has_a_name_and_a_known_platform_id() {
    for row in all_rows() {
        assert!(!row.name.trim().is_empty(), "{}", row.platform);
        assert!(VENDORS.contains(&row.platform), "{}", row.platform);
    }
}

#[test]
fn no_row_uses_an_excluded_platform() {
    for excluded in ["aclide", "aihorde", "google", "zhipu", "jamai"] {
        assert!(all_rows().all(|row| row.platform != excluded), "{excluded}");
    }
}

#[test]
fn an_unchecked_row_has_no_label_and_has_the_note() {
    for row in UNCHECKED {
        assert_eq!(row.training, Training::Unknown, "{}", row.platform);
        assert_eq!(row.messages_auth, MessagesAuth::Bearer, "{}", row.platform);
        assert!(row.retention.is_none() && row.source.is_none() && row.checked.is_none());
        assert_eq!(row.note, Some(NOTE), "{}", row.platform);
        assert!(row.key_url.is_some(), "{}", row.platform);
    }
}

#[test]
fn a_known_label_has_a_source_and_a_date() {
    for row in all_rows() {
        if row.training != Training::Unknown || row.retention.is_some() {
            assert!(row.source.is_some(), "{}", row.platform);
        }
        assert_eq!(
            row.source.is_some(),
            row.checked.is_some(),
            "{}",
            row.platform
        );
        if let Some(source) = row.source {
            assert!(source.starts_with("https://"), "{source}");
        }
        if let Some(date) = row.checked {
            assert!(date.parse::<jiff::civil::Date>().is_ok(), "{date}");
        }
    }
}

#[test]
fn only_xkiro_gets_the_key_in_its_own_header() {
    for row in all_rows() {
        let own = row.messages_auth == MessagesAuth::XApiKey;
        assert_eq!(own, row.platform == "xkiro", "{}", row.platform);
    }
}

#[test]
fn an_address_with_an_account_id_finds_its_row() {
    let base = "https://api.cloudflare.com/client/v4/accounts/0123abcd/ai";
    assert_eq!(by_base_url(base).unwrap().platform, "cloudflare");
    for other in [
        "https://api.cloudflare.com/client/v4/accounts//ai",
        "https://api.cloudflare.com/client/v4/accounts/a/b/ai",
        "https://api.cloudflare.com/client/v4/accounts/a/ai/x",
        "https://other.example/client/v4/accounts/a/ai",
    ] {
        assert!(by_base_url(other).is_none(), "{other}");
    }
}

#[test]
fn an_address_finds_its_row() {
    let row = by_base_url("https://openrouter.ai/api").unwrap();
    assert_eq!(row.platform, "openrouter");
    assert_eq!(row.messages_auth, MessagesAuth::Bearer);
    let row = by_base_url("https://api.xkiro.com").unwrap();
    assert_eq!(row.messages_auth, MessagesAuth::XApiKey);
    for other in ["https://openrouter.ai", "https://openrouter.ai/api/x", ""] {
        assert!(by_base_url(other).is_none(), "{other}");
    }
}

#[test]
fn an_address_finds_an_unchecked_row() {
    let row = by_base_url("https://router.requesty.ai").unwrap();
    assert_eq!(row.platform, "requesty");
    assert_eq!(row.training, Training::Unknown);
}

const fn row(platform: &'static str, name: &'static str, training: Training) -> Row {
    Row {
        platform,
        name,
        base_url: "https://api.example.com",
        key_url: None,
        messages_auth: MessagesAuth::Bearer,
        training,
        retention: None,
        source: None,
        checked: None,
        note: None,
    }
}

#[test]
fn suggestions_have_models_and_the_best_label_is_first() {
    let rows = [
        row("a", "A", Training::Yes),
        row("b", "B", Training::Unknown),
        row("c", "C", Training::No),
        row("d", "D", Training::No),
        row("empty", "E", Training::No),
        row("absent", "F", Training::No),
    ];
    let model = Model {
        id: "m".to_owned(),
        name: "M".to_owned(),
        context: None,
        limits: Limits::default(),
        tools: false,
    };
    let mut platforms: BTreeMap<String, Vec<Model>> = ["a", "b", "c", "d", "not-in-table"]
        .map(|id| (id.to_owned(), vec![model.clone()]))
        .into();
    platforms.insert("empty".to_owned(), Vec::new());
    let catalog = Catalog {
        version: "2026.11.30".to_owned(),
        tier: "monthly".to_owned(),
        platforms,
    };
    let found = suggestions(catalog, &rows, &[]);
    let names: Vec<&str> = found.iter().map(|s| s.row.name).collect();
    assert_eq!(names, ["C", "D", "B", "A"]);
    assert_eq!(found[0].models, [model]);
    assert!(found.iter().all(|s| s.reviewed));
}

#[test]
fn reviewed_rows_come_before_unreviewed_rows() {
    let reviewed = [row("a", "A", Training::Yes)];
    let unreviewed = [
        row("b", "B", Training::No),
        row("c", "C", Training::Unknown),
    ];
    let model = Model {
        id: "m".to_owned(),
        name: "M".to_owned(),
        context: None,
        limits: Limits::default(),
        tools: false,
    };
    let platforms: BTreeMap<String, Vec<Model>> = ["a", "b", "c"]
        .map(|id| (id.to_owned(), vec![model.clone()]))
        .into();
    let catalog = Catalog {
        version: "2026.11.30".to_owned(),
        tier: "monthly".to_owned(),
        platforms,
    };
    let found = suggestions(catalog, &reviewed, &unreviewed);
    let order: Vec<(&str, bool)> = found.iter().map(|s| (s.row.name, s.reviewed)).collect();
    assert_eq!(order, [("A", true), ("B", false), ("C", false)]);
}
