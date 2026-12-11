#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::meter::Source;
use crate::price::Prices;
use crate::telemetry::{Answer, Inputs, collect};

/// 2026-12-05 12:00 UTC, in ISO week 2026-W49.
const NOW: i64 = 1_796_472_000;
const WEEK: &str = "2026-W49";
const ENDPOINT_FOR_TEST: &str = "https://example.invalid/report";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-send-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn week_file(&self) -> PathBuf {
        self.0.join(LAST_FILE)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Fake {
    calls: AtomicUsize,
    result: Result<u16, &'static str>,
    seen: Mutex<Vec<Vec<(&'static str, String)>>>,
}

impl Fake {
    fn new(result: Result<u16, &'static str>) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            result,
            seen: Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Transport for Fake {
    async fn post(&self, request: &Request<'_>) -> Result<u16, &'static str> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.seen.lock().unwrap().push(request.headers.clone());
        self.result
    }
}

fn settings(answer: Answer) -> Settings {
    let mut settings = Settings::default();
    settings.telemetry.answer_now(answer);
    settings
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// Runs `send_due` with the given inputs. `built` counts calls of the body builder.
async fn run(
    fake: &Fake,
    endpoint: Option<&str>,
    settings: Settings,
    env: fn(&str) -> Option<String>,
    dir: &TempDir,
    body: String,
) {
    let data = dir.0.clone();
    let prepare_plan = move || prepare(&settings, &env, &data, NOW, || Some(body));
    send_due(endpoint, prepare_plan, fake).await;
}

fn small_body() -> String {
    r#"{"schema":1}"#.to_owned()
}

#[tokio::test]
async fn disabled_sends_nothing() {
    let dir = TempDir::new();
    for answer in [Answer::Unset, Answer::No] {
        let fake = Fake::new(Ok(200));
        let endpoint = Some(ENDPOINT_FOR_TEST);
        run(
            &fake,
            endpoint,
            settings(answer),
            no_env,
            &dir,
            small_body(),
        )
        .await;
        assert_eq!(fake.calls(), 0);
    }
}

#[tokio::test]
async fn no_endpoint_sends_nothing_and_builds_nothing() {
    let dir = TempDir::new();
    let fake = Fake::new(Ok(200));
    let built = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = built.clone();
    let data = dir.0.clone();
    let prepare_plan = move || {
        prepare(&settings(Answer::Yes), &no_env, &data, NOW, || {
            counter.fetch_add(1, Ordering::SeqCst);
            Some(small_body())
        })
    };
    send_due(None, prepare_plan, &fake).await;
    assert_eq!(fake.calls(), 0);
    assert_eq!(built.load(Ordering::SeqCst), 0);
    assert!(!dir.week_file().exists());
}

#[tokio::test]
async fn a_variable_that_keeps_it_off_sends_nothing() {
    fn do_not_track(name: &str) -> Option<String> {
        (name == "DO_NOT_TRACK").then(|| "1".to_owned())
    }
    let dir = TempDir::new();
    let fake = Fake::new(Ok(200));
    let endpoint = Some(ENDPOINT_FOR_TEST);
    run(
        &fake,
        endpoint,
        settings(Answer::Yes),
        do_not_track,
        &dir,
        small_body(),
    )
    .await;
    assert_eq!(fake.calls(), 0);
}

#[tokio::test]
async fn the_same_week_sends_once() {
    let dir = TempDir::new();
    std::fs::write(dir.week_file(), format!(r#"{{"week":"{WEEK}"}}"#)).unwrap();
    let fake = Fake::new(Ok(200));
    let endpoint = Some(ENDPOINT_FOR_TEST);
    run(
        &fake,
        endpoint,
        settings(Answer::Yes),
        no_env,
        &dir,
        small_body(),
    )
    .await;
    assert_eq!(fake.calls(), 0);
}

#[tokio::test]
async fn a_new_week_sends_one_report_and_saves_the_week() {
    let dir = TempDir::new();
    std::fs::write(dir.week_file(), r#"{"week":"2026-W48"}"#).unwrap();
    let fake = Fake::new(Ok(204));
    let endpoint = Some(ENDPOINT_FOR_TEST);
    run(
        &fake,
        endpoint,
        settings(Answer::Yes),
        no_env,
        &dir,
        small_body(),
    )
    .await;
    assert_eq!(fake.calls(), 1);
    let saved = std::fs::read_to_string(dir.week_file()).unwrap();
    assert_eq!(saved, format!(r#"{{"week":"{WEEK}"}}"#));
    // A second start in the same week sends nothing.
    run(
        &fake,
        endpoint,
        settings(Answer::Yes),
        no_env,
        &dir,
        small_body(),
    )
    .await;
    assert_eq!(fake.calls(), 1);
}

#[tokio::test]
async fn a_failure_does_not_save_the_week_and_does_not_retry() {
    let dir = TempDir::new();
    let endpoint = Some(ENDPOINT_FOR_TEST);
    for result in [Err("timeout"), Ok(500), Ok(302), Ok(404)] {
        let fake = Fake::new(result);
        run(
            &fake,
            endpoint,
            settings(Answer::Yes),
            no_env,
            &dir,
            small_body(),
        )
        .await;
        assert_eq!(fake.calls(), 1);
        assert!(!dir.week_file().exists());
    }
}

#[tokio::test]
async fn a_week_file_that_is_not_valid_counts_as_never_sent() {
    let endpoint = Some(ENDPOINT_FOR_TEST);
    for text in [
        "",
        "not json",
        r#"{"week":"2026-W49","extra":1}"#,
        r#"{"week":49}"#,
        r#"["2026-W49"]"#,
    ] {
        let dir = TempDir::new();
        std::fs::write(dir.week_file(), text).unwrap();
        let fake = Fake::new(Ok(200));
        run(
            &fake,
            endpoint,
            settings(Answer::Yes),
            no_env,
            &dir,
            small_body(),
        )
        .await;
        assert_eq!(fake.calls(), 1, "file: {text}");
    }
}

#[tokio::test]
async fn a_body_over_the_limit_is_not_sent() {
    let dir = TempDir::new();
    let fake = Fake::new(Ok(200));
    let big = "x".repeat(MAX_BODY_BYTES + 1);
    let endpoint = Some(ENDPOINT_FOR_TEST);
    run(&fake, endpoint, settings(Answer::Yes), no_env, &dir, big).await;
    assert_eq!(fake.calls(), 0);
    assert!(!dir.week_file().exists());
    let exact = "x".repeat(MAX_BODY_BYTES);
    run(&fake, endpoint, settings(Answer::Yes), no_env, &dir, exact).await;
    assert_eq!(fake.calls(), 1);
}

#[tokio::test]
async fn the_request_has_only_content_type_and_user_agent() {
    let dir = TempDir::new();
    let fake = Fake::new(Ok(200));
    let endpoint = Some(ENDPOINT_FOR_TEST);
    run(
        &fake,
        endpoint,
        settings(Answer::Yes),
        no_env,
        &dir,
        small_body(),
    )
    .await;
    let seen = fake.seen.lock().unwrap();
    let headers = &seen[0];
    assert_eq!(
        headers,
        &vec![
            ("content-type", "application/json".to_owned()),
            (
                "user-agent",
                format!("beaver/{}", env!("CARGO_PKG_VERSION"))
            ),
        ]
    );
}

#[test]
fn the_user_agent_is_the_name_and_the_version() {
    let agent = user_agent();
    assert_eq!(agent, concat!("beaver/", env!("CARGO_PKG_VERSION")));
    assert!(!agent.contains(std::env::consts::OS));
}

#[test]
fn the_body_is_the_compact_form_of_what_show_prints() {
    let dir = TempDir::new();
    let source = Source::new(vec![dir.0.join("logs")], Prices::default());
    let payload = collect(&Inputs {
        source: &source,
        home: None,
        data: None,
        unix_seconds: NOW,
        effort_mode: crate::saver::EffortMode::Shadow,
    });
    let pretty = serde_json::to_string_pretty(&payload).unwrap();
    let sent = body(&payload).unwrap();
    assert!(!sent.contains('\n'));
    let compact_of_pretty =
        serde_json::to_string(&serde_json::from_str::<serde_json::Value>(&pretty).unwrap())
            .unwrap();
    let compact_of_sent =
        serde_json::to_string(&serde_json::from_str::<serde_json::Value>(&sent).unwrap()).unwrap();
    assert_eq!(compact_of_pretty, compact_of_sent);
    // Removing the indent of the pretty text gives the same bytes as the body.
    let squeezed: String = pretty
        .lines()
        .map(str::trim_start)
        .collect::<Vec<_>>()
        .join("")
        .replace("\": ", "\":");
    assert_eq!(squeezed, sent);
}

#[test]
fn the_sender_source_has_no_unsafe_client_setting() {
    for source in [include_str!("../send.rs"), include_str!("http.rs")] {
        let text = source.to_lowercase();
        for word in [
            "danger_accept_invalid",
            "redirect::policy::limited",
            "cookie",
            "add_root_certificate",
        ] {
            assert!(!text.contains(word), "forbidden: {word}");
        }
    }
}
