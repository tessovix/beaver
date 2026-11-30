//! The saved hours of `beaver meter` and of a running proxy. All data here is invented.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const SECRET: &str = "SECRET-MARKER-4c7a";
/// A window that holds the invented lines on each date of the test run.
const ALL_DAYS: &str = "100000";
/// 2026-11-20T10:00:00Z and one day later.
const FIRST_HOUR: u64 = 1_795_168_800;
const SECOND_HOUR: u64 = 1_795_255_200;
const WAIT: Duration = Duration::from_secs(60);

/// A temporary home. Each directory that the program uses is in it.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-history-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_beaver"));
        let dir = |name: &str| -> PathBuf { self.0.join(name) };
        for (name, path) in [
            ("HOME", self.0.as_path()),
            ("USERPROFILE", self.0.as_path()),
            ("XDG_CONFIG_HOME", &dir("config")),
            ("APPDATA", &dir("config")),
            ("XDG_DATA_HOME", &dir("data")),
            ("LOCALAPPDATA", &dir("data")),
            ("CLAUDE_CONFIG_DIR", &dir("claude")),
        ] {
            command.env::<&str, &Path>(name, path);
        }
        for name in [
            "BEAVER_CONTAINER",
            "BEAVER_PORT",
            "BEAVER_UI_PORT",
            "BEAVER_LOCAL_URL",
            "BEAVER_LOCAL_MODEL",
            "CODEX_HOME",
            "OPENCODE_DB",
            "DSH_HOME",
            "RUST_LOG",
        ] {
            command.env_remove(name);
        }
        command.stdin(Stdio::null());
        command
    }

    /// A Claude Code session file with one request.
    fn log(&self, name: &str, time: &str) -> PathBuf {
        let value = json!({
            "type": "assistant", "sessionId": SECRET, "requestId": name,
            "timestamp": time, "cwd": format!("/w/{SECRET}"),
            "message": {"id": name, "model": "claude-sonnet-4",
                "content": [{"type": "text", "text": SECRET}],
                "usage": {"input_tokens": 1000, "output_tokens": 10}}
        });
        let path = self
            .0
            .join("claude/projects/p")
            .join(format!("{name}.jsonl"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("{value}\n")).unwrap();
        path
    }

    fn history(&self) -> PathBuf {
        self.0.join("data/beaver/hours.json")
    }

    /// The standard output of a successful `beaver meter`.
    fn meter(&self, args: &[&str]) -> String {
        let mut command = self.command();
        command.args(["meter", "--days", ALL_DAYS]).args(args);
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn report(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.meter(&[args, &["--json"]].concat())).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// (start, requests) of each hour of a report.
fn hours(report: &Value) -> Vec<(u64, u64)> {
    let number = |v: &Value| v.as_u64().unwrap();
    report["hours"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (number(&h["start"]), number(&h["requests"])))
        .collect()
}

#[test]
fn the_hours_stay_after_a_log_is_deleted() {
    let home = Home::new();
    let old = home.log("m1", "2026-11-20T10:15:00Z");
    home.log("m2", "2026-11-21T10:45:00Z");
    let both = [(FIRST_HOUR, 1), (SECOND_HOUR, 1)];
    let first = home.report(&[]);
    assert_eq!(hours(&first), both);
    assert!(first.get("saved_only_requests").is_none());
    std::fs::remove_file(old).unwrap();
    let second = home.report(&[]);
    assert_eq!(second["totals"]["requests"], 1);
    assert_eq!(hours(&second), both);
    assert_eq!(second["saved_only_requests"], 1);
    assert!(second.get("history_note").is_none());
    let text = home.meter(&[]);
    assert!(
        text.contains("saved hours: their logs are gone or changed: 1."),
        "{text}"
    );
    assert!(text.contains("activity by weekday and hour"), "{text}");
    let saved = std::fs::read_to_string(home.history()).unwrap();
    assert!(!saved.contains(SECRET) && !saved.contains("/w/"), "{saved}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(home.history()).unwrap().permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }
    // A project filter does not show the saved hour.
    let filtered = home.report(&["--project", SECRET]);
    assert_eq!(hours(&filtered), [(SECOND_HOUR, 1)]);
}

#[test]
fn a_project_filter_and_a_given_directory_write_nothing() {
    let home = Home::new();
    home.log("m1", "2026-11-20T10:15:00Z");
    home.report(&["--project", SECRET]);
    let dir = home.0.join("claude/projects");
    let report = home.report(&["--dir", dir.to_str().unwrap()]);
    assert_eq!(hours(&report), [(FIRST_HOUR, 1)]);
    assert!(!home.history().exists());
}

#[test]
fn a_file_that_is_not_valid_gives_a_note_and_stays() {
    let home = Home::new();
    home.log("m1", "2026-11-20T10:15:00Z");
    std::fs::create_dir_all(home.history().parent().unwrap()).unwrap();
    std::fs::write(home.history(), "not json").unwrap();
    let report = home.report(&[]);
    assert_eq!(hours(&report), [(FIRST_HOUR, 1)]);
    let note = report["history_note"].as_str().unwrap();
    assert!(note.contains("hours.json"), "{note}");
    assert!(home.meter(&[]).contains(note));
    assert_eq!(std::fs::read_to_string(home.history()).unwrap(), "not json");
}

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn spawn(mut command: Command) -> Running {
    command.stdout(Stdio::null()).stderr(Stdio::null());
    Running(command.spawn().unwrap())
}

fn wait_for(path: &Path) -> String {
    let start = Instant::now();
    loop {
        // The program renames a complete file to this name.
        if let Ok(text) = std::fs::read_to_string(path) {
            return text;
        }
        assert!(start.elapsed() < WAIT, "no file: {}", path.display());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn only_the_process_that_runs_the_proxy_saves_the_hours() {
    let (server, second) = (Home::new(), Home::new());
    // The save reads the last 3650 days.
    server.log("m1", "2026-11-20T10:15:00Z");
    second.log("m1", "2026-11-20T10:15:00Z");
    let port = free_port().to_string();
    let mut serve = server.command();
    serve.args(["serve", "--listen", &format!("127.0.0.1:{port}")]);
    let _serve = spawn(serve);
    let saved: Value = serde_json::from_str(&wait_for(&server.history())).unwrap();
    assert_eq!(
        saved["agents"]["claude-code"][FIRST_HOUR.to_string()][0]["requests"],
        1
    );
    // A second `beaver` finds the proxy and runs only the page. It saves nothing by itself.
    let mut page = second.command();
    let ui_port = free_port().to_string();
    page.args(["--no-open", "--port", &port, "--ui-port", &ui_port]);
    let mut page = spawn(page);
    // Longer than the time to the first save.
    std::thread::sleep(Duration::from_secs(8));
    assert!(page.0.try_wait().unwrap().is_none(), "the page stopped");
    assert!(!second.history().exists());
}

#[test]
fn beaver_with_no_command_saves_the_hours() {
    let home = Home::new();
    home.log("m1", "2026-11-20T10:15:00Z");
    let (port, ui_port) = (free_port().to_string(), free_port().to_string());
    let mut command = home.command();
    command.args(["--no-open", "--port", &port, "--ui-port", &ui_port]);
    let _running = spawn(command);
    assert!(wait_for(&home.history()).contains("claude-code"));
}
