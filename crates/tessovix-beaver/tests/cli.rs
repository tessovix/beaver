//! The `beaver` program: no command starts the proxy and the web page.

#![allow(clippy::unwrap_used, reason = "test code")]

use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(30);

/// A temporary home. Each directory that the program uses is in it.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-cli-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("config/beaver")).unwrap();
        Self(dir)
    }

    fn settings(&self, text: &str) {
        std::fs::write(self.0.join("config/beaver/settings.json"), text).unwrap();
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
        ] {
            command.env::<&str, &Path>(name, path);
        }
        for name in [
            "BEAVER_CONTAINER",
            "BEAVER_PORT",
            "BEAVER_UI_PORT",
            "BEAVER_LOCAL_URL",
            "BEAVER_LOCAL_MODEL",
            "CLAUDE_CONFIG_DIR",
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
}

impl Drop for Home {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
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

/// Reads standard output until the line that starts with `start`, and returns all lines.
fn lines_until(child: &mut Child, start: &str) -> Vec<String> {
    let output = child.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    let mut lines = Vec::new();
    loop {
        let line = receiver.recv_timeout(WAIT).unwrap();
        let last = line.starts_with(start);
        lines.push(line);
        if last {
            return lines;
        }
    }
}

/// A running `beaver` with the address of its page and its token.
struct Started {
    _child: Running,
    page: String,
    token: String,
}

fn start(mut command: Command) -> Started {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = Running(command.spawn().unwrap());
    let lines = lines_until(&mut child.0, "Press Ctrl-C");
    assert!(lines.last().unwrap().contains("also stops the proxy"));
    let address = lines[0].strip_prefix("Beaver UI: ").unwrap();
    let (page, token) = address.split_once("/#token=").unwrap();
    assert_eq!(token.len(), 64, "{token}");
    Started {
        page: page.to_owned(),
        token: token.to_owned(),
        _child: child,
    }
}

/// Checks the proxy at `port` and the page, and returns the settings view.
async fn check(started: &Started, port: u16, ui_port: u16) -> serde_json::Value {
    assert_eq!(started.page, format!("http://127.0.0.1:{ui_port}"));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(WAIT)
        .build()
        .unwrap();
    let health = format!("http://127.0.0.1:{port}/_beaver/health");
    let health = client.get(health).send().await.unwrap();
    assert_eq!(health.text().await.unwrap(), "ok");
    let html = client
        .get(format!("{}/", started.page))
        .send()
        .await
        .unwrap();
    assert_eq!(html.status(), 200);
    let settings = client
        .get(format!("{}/api/settings", started.page))
        .header("x-beaver-token", &started.token)
        .send()
        .await
        .unwrap();
    assert_eq!(settings.status(), 200);
    let view: serde_json::Value = settings.json().await.unwrap();
    assert_eq!(view["proxy"]["state"], "this_process", "{view}");
    view
}

#[tokio::test]
async fn no_command_runs_the_proxy_and_the_page_on_the_saved_ports() {
    let home = Home::new();
    let (port, ui_port) = (free_port(), free_port());
    home.settings(&format!("{{\"port\": {port}, \"ui_port\": {ui_port}}}"));
    let mut command = home.command();
    command.arg("--no-open");
    let started = start(command);
    let view = check(&started, port, ui_port).await;
    assert_eq!(view["ui"]["override"], serde_json::Value::Null);
}

#[tokio::test]
async fn a_flag_wins_over_a_variable_and_a_variable_over_the_file() {
    let home = Home::new();
    home.settings("{\"port\": 4778, \"ui_port\": 4779}");
    let (port, ui_port) = (free_port(), free_port());
    let mut command = home.command();
    command
        .args(["--no-open", "--ui-port", &ui_port.to_string()])
        .env("BEAVER_PORT", port.to_string())
        .env("BEAVER_UI_PORT", "4780");
    let started = start(command);
    let view = check(&started, port, ui_port).await;
    assert_eq!(view["proxy"]["override"], "environment");
    assert_eq!(view["ui"]["override"], "flag");
    assert_eq!(view["settings"]["port"], 4778);
}

#[test]
fn the_page_port_cannot_be_the_proxy_port() {
    let home = Home::new();
    let port = free_port().to_string();
    let output = home
        .command()
        .args(["--no-open", "--port", &port, "--ui-port", &port])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("same port"), "{error}");
}

#[test]
fn a_port_below_the_limit_is_refused() {
    let home = Home::new();
    for args in [["--port", "80"], ["--ui-port", "0"]] {
        let output = home.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    let output = home
        .command()
        .arg("--no-open")
        .env("BEAVER_PORT", "80")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("BEAVER_PORT"), "{error}");
}

#[test]
fn container_mode_outside_a_container_fails_each_command() {
    // This test needs a machine that is not a container.
    if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
        return;
    }
    let home = Home::new();
    for args in [
        &["--no-open"][..],
        &["serve"],
        &["ui", "--no-open"],
        &["setup", "codex"],
        &["autostart", "off"],
    ] {
        let mut command = home.command();
        command.args(args).env("BEAVER_CONTAINER", "1");
        command.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = Running(command.spawn().unwrap());
        let error = child.0.stderr.take().unwrap();
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || sender.send(std::io::read_to_string(error)));
        // A command that does not stop would listen on the network.
        let error = receiver.recv_timeout(WAIT).unwrap().unwrap();
        assert!(!child.0.wait().unwrap().success(), "{args:?}");
        assert!(error.contains("BEAVER_CONTAINER"), "{args:?}: {error}");
    }
    assert!(!home.0.join(".codex").exists());
}

#[test]
fn the_flags_of_no_command_conflict_with_a_command() {
    let home = Home::new();
    for args in [
        ["--no-open", "report"],
        ["--port=5000", "report"],
        ["--ui-port=5001", "report"],
    ] {
        let output = home.command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn setup_uses_the_port_of_the_settings_and_removes_with_a_url() {
    let home = Home::new();
    let config = home.0.join(".codex/config.toml");
    home.settings("{\"port\": 4777}");
    let output = home.command().args(["setup", "codex"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let url = "http://127.0.0.1:4777";
    assert!(
        std::fs::read_to_string(&config)
            .unwrap()
            .contains(&format!("{url}/v1"))
    );
    // The variable replaces the port of the file.
    let output = home
        .command()
        .args(["setup", "codex"])
        .env("BEAVER_PORT", "4888")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("http://127.0.0.1:4888/v1"), "{text}");
    let output = home.command().args(["setup", "codex"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    home.settings("{ broken");
    let output = home
        .command()
        .args(["setup", "codex", "--remove"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let output = home
        .command()
        .args(["setup", "codex", "--remove", "--url", url])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "");
}

#[test]
fn update_does_not_change_a_developer_build() {
    let home = Home::new();
    let mut command = home.command();
    // The test program is in a `target` directory. The address cannot be reached.
    command
        .args(["update", "--check"])
        .env("TVX_DL_BASE", "http://127.0.0.1:9");
    let output = command.output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    let linux_x86_64 = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    let want = if linux_x86_64 {
        "target directory"
    } else {
        "installer"
    };
    assert!(text.contains(want), "{text}");
}
