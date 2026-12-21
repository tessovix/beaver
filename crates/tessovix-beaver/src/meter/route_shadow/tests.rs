use super::*;
use crate::route::{TaskKind, append_route};

fn event(session: &str, kind: TaskKind, model: Option<&str>, advised: Advice) -> RouteEvent {
    RouteEvent::new(1_000, session.to_owned(), "Explore", kind, model, advised)
}

fn text(route: Option<&RouteShadow>) -> String {
    let mut out = String::new();
    section(&mut out, route);
    out
}

#[test]
fn no_record_gives_no_section() {
    assert!(of_events(&[]).is_none());
    assert_eq!(text(None), "");
}

#[test]
fn one_record_is_counted() {
    let route = of_events(&[event("s1", TaskKind::Search, None, Advice::Haiku)]).unwrap();
    assert_eq!((route.records, route.sessions, route.cheaper), (1, 1, 1));
    assert_eq!(route.by_kind["search"], 1);
    assert_eq!(route.by_advice["haiku"], 1);
    let out = text(Some(&route));
    assert!(out.contains("records: 1, sessions: 1"));
    assert!(out.contains("1 of 1 (100.0%)"));
    assert!(out.lines().count() <= 40);
}

#[test]
fn many_records_split_by_kind_advice_and_cheaper() {
    let events = [
        event("s1", TaskKind::Search, None, Advice::Haiku),
        event("s1", TaskKind::Test, None, Advice::Sonnet),
        event("s2", TaskKind::Review, None, Advice::KeepMain),
        event("s2", TaskKind::Docs, Some("haiku"), Advice::Haiku),
        event("s3", TaskKind::Docs, Some("opus"), Advice::Haiku),
    ];
    let route = of_events(&events).unwrap();
    assert_eq!((route.records, route.sessions), (5, 3));
    assert_eq!(route.cheaper, 3);
    assert!((route.cheaper_share - 0.6).abs() < 1e-9);
    assert_eq!(route.by_kind["docs"], 2);
    assert_eq!(route.by_advice["haiku"], 3);
    let json = serde_json::to_value(&route).unwrap();
    for key in [
        "records",
        "sessions",
        "by_kind",
        "by_advice",
        "cheaper",
        "cheaper_share",
    ] {
        assert!(json.get(key).is_some(), "{key}");
    }
}

#[test]
fn unknown_caller_model_is_not_cheaper() {
    let events = [event("s", TaskKind::Docs, Some("zzz"), Advice::Haiku)];
    assert_eq!(of_events(&events).unwrap().cheaper, 0);
}

#[test]
fn reads_the_file_and_filters_by_time() {
    let dir = std::env::temp_dir().join(format!("beaver-route-shadow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = route_path(&dir);
    let _ = std::fs::remove_file(&path);
    assert!(of_dir(&dir, 0).is_none());
    append_route(&path, &event("s", TaskKind::Search, None, Advice::Haiku)).unwrap();
    assert_eq!(of_dir(&dir, 0).unwrap().records, 1);
    assert!(of_dir(&dir, 2_000).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
