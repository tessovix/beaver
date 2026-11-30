//! The start at login alone. These functions never start or stop a running process.

use anyhow::{Context, Result, anyhow, bail};

use super::{
    RUN_KEY, RUN_NAME, UNIT_NAME, check, env_var, reg_add_args, reg_delete_args, remove_unit,
    run_cmd, run_value, systemctl, unit_path, windowless_exe, write_unit,
};

#[cfg(test)]
mod tests;

const NEXT_LOGIN: &str = "It applies at the next login. A process that runs now does not change.";

/// The start at login, as the web page uses it. Tests give a fake.
pub trait LoginStart: Send + Sync {
    /// Registers or removes the start at login, and returns a message for the user.
    fn register(&self, on: bool) -> Result<String>;
    /// True if the start at login is on.
    fn is_enabled(&self) -> Result<bool>;
}

/// The start at login of this machine.
#[derive(Debug)]
pub struct SystemLogin;

impl LoginStart for SystemLogin {
    fn register(&self, on: bool) -> Result<String> {
        register(on)
    }

    fn is_enabled(&self) -> Result<bool> {
        is_enabled()
    }
}

/// Registers or removes the start at login. It does not start or stop a process.
pub fn register(on: bool) -> Result<String> {
    if cfg!(windows) {
        register_windows(on)?;
    } else {
        register_systemd(on)?;
    }
    let state = if on { "on" } else { "off" };
    Ok(format!("Autostart is {state}. {NEXT_LOGIN}"))
}

/// True if the start at login is on. Fails if the system gives no answer.
pub fn is_enabled() -> Result<bool> {
    if cfg!(windows) {
        let out = run_cmd("reg.exe", &reg_query_args())?;
        return Ok(out.status.success());
    }
    if !unit_path(&env_var)?.exists() {
        return Ok(false);
    }
    let args = ["--user", "is-enabled", UNIT_NAME].map(String::from);
    let out = run_cmd("systemctl", &args)?;
    parse_is_enabled(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| anyhow!("systemctl gave no state for {UNIT_NAME}"))
}

fn reg_query_args() -> Vec<String> {
    ["query", RUN_KEY, "/v", RUN_NAME]
        .map(String::from)
        .to_vec()
}

fn parse_is_enabled(stdout: &str) -> Option<bool> {
    match stdout.trim() {
        "" => None,
        state => Some(state.starts_with("enabled")),
    }
}

/// The `systemctl --user` calls, in order. None of them has `--now`.
fn systemd_steps(on: bool) -> [&'static [&'static str]; 2] {
    if on {
        [&["daemon-reload"], &["enable", UNIT_NAME]]
    } else {
        [&["disable", UNIT_NAME], &["daemon-reload"]]
    }
}

fn register_windows(on: bool) -> Result<()> {
    if on {
        let (dir, _) = windowless_exe()?;
        let out = run_cmd("reg.exe", &reg_add_args(&run_value(&dir)))?;
        return check(&out, "reg.exe add");
    }
    let out = run_cmd("reg.exe", &reg_delete_args())?;
    // A missing entry is fine. An entry that stays is a failure.
    if !out.status.success() && is_enabled().context("cannot check the Run entry")? {
        bail!("reg.exe delete failed");
    }
    Ok(())
}

fn register_systemd(on: bool) -> Result<()> {
    let path = unit_path(&env_var)?;
    let [first, second] = systemd_steps(on);
    if on {
        write_unit(&path)?;
        systemctl(first)?;
        return systemctl(second);
    }
    if !path.exists() {
        return Ok(());
    }
    systemctl(first)?;
    remove_unit(&path)?;
    systemctl(second)
}
