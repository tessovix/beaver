//! Opens a URL in the browser of the user.

/// Tries to open `url` in a browser; every failure is ignored.
pub fn open_browser(url: &str) {
    use std::process::{Command, Stdio};
    // A WSL kernel that the user built can have only `WSL2` in its name.
    let wsl = std::fs::read_to_string("/proc/version")
        .map(|v| v.to_lowercase())
        .is_ok_and(|v| v.contains("microsoft") || v.contains("wsl2"));
    // explorer.exe gets the URL as one argument, so cmd.exe never parses `&` in it.
    let attempts: &[&[&str]] = if cfg!(windows) {
        &[&["explorer.exe"]]
    } else if wsl {
        &[&["wslview"], &["cmd.exe", "/c", "start", ""]]
    } else if cfg!(target_os = "macos") {
        &[&["open"]]
    } else {
        &[&["xdg-open"]]
    };
    for argv in attempts {
        let started = Command::new(argv[0])
            .args(&argv[1..])
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = started {
            // Reap in the background so no zombie remains.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return;
        }
    }
}
