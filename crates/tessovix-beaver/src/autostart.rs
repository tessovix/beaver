//! `beaver autostart`: run `beaver serve` at login (Windows Run key or systemd user unit).

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "Beaver";
const WINDOWLESS_EXE: &str = "beaverw.exe";
const UNIT_NAME: &str = "beaver.service";

/// Registry value for the Run key: the quoted path of `beaverw.exe` in `exe_dir`, then `serve`.
pub fn run_value(exe_dir: &Path) -> String {
    format!("\"{}\" serve", exe_dir.join(WINDOWLESS_EXE).display())
}

/// Arguments of `reg.exe` that add the Run entry.
pub fn reg_add_args(value: &str) -> Vec<String> {
    [
        "add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", value, "/f",
    ]
    .map(String::from)
    .to_vec()
}

/// Arguments of `reg.exe` that delete the Run entry.
pub fn reg_delete_args() -> Vec<String> {
    ["delete", RUN_KEY, "/v", RUN_NAME, "/f"]
        .map(String::from)
        .to_vec()
}

/// Arguments of `taskkill.exe` that stop every `beaverw.exe` of this user.
pub fn taskkill_args() -> Vec<String> {
    ["/IM", WINDOWLESS_EXE, "/F"].map(String::from).to_vec()
}

fn quote_systemd(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

/// Text of the systemd user unit that runs `<exe> serve`.
pub fn systemd_unit(exe: &Path) -> String {
    format!(
        "[Unit]\nDescription=Beaver agent proxy\n\n[Service]\nExecStart={} serve\n\
         Restart=on-failure\n\n[Install]\nWantedBy=default.target\n",
        quote_systemd(&exe.to_string_lossy())
    )
}

/// Path of the unit file: `$XDG_CONFIG_HOME/systemd/user/beaver.service` or under `~/.config`.
pub fn unit_path(env: &dyn Fn(&str) -> Option<String>) -> Result<PathBuf> {
    let base = env("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| anyhow!("cannot find config dir: set XDG_CONFIG_HOME or HOME"))?;
    Ok(base.join("systemd/user").join(UNIT_NAME))
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Turns autostart on or off and returns a message for the user.
pub fn set(on: bool) -> Result<String> {
    if cfg!(windows) {
        set_windows(on)
    } else {
        set_systemd(on)
    }
}

fn run_cmd(program: &str, args: &[String]) -> Result<std::process::Output> {
    Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("cannot run {program}"))
}

fn check(out: &std::process::Output, what: &str) -> Result<()> {
    if out.status.success() {
        return Ok(());
    }
    bail!(
        "{what} failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    )
}

fn set_windows(on: bool) -> Result<String> {
    if !on {
        // A missing entry is fine: ignore the exit status.
        run_cmd("reg.exe", &reg_delete_args())?;
        // Stop the running background proxy. No process is fine: ignore the exit status.
        run_cmd("taskkill.exe", &taskkill_args())?;
        return Ok("Autostart is off. The background proxy is stopped.".to_owned());
    }
    let (dir, bin) = windowless_exe()?;
    let out = run_cmd("reg.exe", &reg_add_args(&run_value(&dir)))?;
    check(&out, "reg.exe add")?;
    spawn_detached(&bin)?;
    Ok("Autostart is on. Beaver now runs in the background.".to_owned())
}

/// The directory of this program and the path of `beaverw.exe` in it, which must exist.
fn windowless_exe() -> Result<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().context("cannot find the path of beaver.exe")?;
    let dir = exe
        .parent()
        .ok_or_else(|| anyhow!("beaver.exe has no parent dir"))?;
    let bin = dir.join(WINDOWLESS_EXE);
    if !bin.is_file() {
        bail!("{} not found next to beaver.exe", bin.display());
    }
    Ok((dir.to_path_buf(), bin))
}

#[cfg(windows)]
fn spawn_detached(bin: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    Command::new(bin)
        .arg("serve")
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .with_context(|| format!("cannot start {}", bin.display()))?;
    Ok(())
}

#[cfg(not(windows))]
fn spawn_detached(_bin: &Path) -> Result<()> {
    bail!("detached start is only for Windows")
}

fn systemctl(args: &[&str]) -> Result<()> {
    let args: Vec<String> = ["--user"]
        .iter()
        .chain(args)
        .map(|s| (*s).to_owned())
        .collect();
    let out = run_cmd("systemctl", &args)?;
    check(&out, &format!("systemctl {}", args.join(" ")))
}

fn set_systemd(on: bool) -> Result<String> {
    let path = unit_path(&env_var)?;
    if !on {
        systemctl(&["disable", "--now", UNIT_NAME])?;
        remove_unit(&path)?;
        return Ok("Autostart is off.".to_owned());
    }
    write_unit(&path)?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", UNIT_NAME])?;
    Ok(format!("Autostart is on. Unit file: {}", path.display()))
}

/// Writes the unit file that runs this program.
fn write_unit(path: &Path) -> Result<()> {
    let exe = std::env::current_exe().context("cannot find the path of beaver")?;
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("unit path has no parent"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    std::fs::write(path, systemd_unit(&exe))
        .with_context(|| format!("cannot write {}", path.display()))
}

fn remove_unit(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("cannot delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

mod login;

pub use login::{LoginStart, SystemLogin, is_enabled, register};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_value_quotes_path_with_spaces() {
        let v = run_value(Path::new("/Users/A B/bin"));
        assert!(v.starts_with("\"/Users/A B/bin"));
        assert!(v.ends_with("beaverw.exe\" serve"));
    }

    #[test]
    fn reg_args_are_complete() {
        let a = reg_add_args("v");
        assert_eq!(a[..2], ["add".to_owned(), RUN_KEY.to_owned()]);
        assert!(a.windows(2).any(|w| w == ["/d", "v"]));
        assert_eq!(a.last().unwrap(), "/f");
        assert_eq!(reg_delete_args().last().unwrap(), "/f");
    }

    #[test]
    fn unit_has_quoted_exe_and_restart() {
        let u = systemd_unit(Path::new("/opt/my dir/beaver"));
        assert!(u.contains("ExecStart=\"/opt/my dir/beaver\" serve\n"));
        assert!(u.contains("Restart=on-failure"));
        assert!(u.contains("WantedBy=default.target"));
        assert!(systemd_unit(Path::new("/a%b")).contains("\"/a%%b\""));
    }

    #[test]
    fn unit_path_uses_xdg_then_home() {
        let xdg = |k: &str| (k == "XDG_CONFIG_HOME").then(|| "/x".to_owned());
        assert_eq!(
            unit_path(&xdg).unwrap(),
            PathBuf::from("/x/systemd/user/beaver.service")
        );
        let home = |k: &str| (k == "HOME").then(|| "/h".to_owned());
        assert_eq!(
            unit_path(&home).unwrap(),
            PathBuf::from("/h/.config/systemd/user/beaver.service")
        );
        assert!(unit_path(&|_| None).is_err());
    }
}
