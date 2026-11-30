//! Data and config directories, profile path and install salt.

use std::io;
use std::path::{Path, PathBuf};

const SALT_FILE: &str = "salt";

/// Data dir: `%LOCALAPPDATA%\beaver` on Windows; else `$XDG_DATA_HOME/beaver` or
/// `~/.local/share/beaver`. `None` if no base variable is set.
pub fn data_dir() -> Option<PathBuf> {
    data_dir_with(cfg!(windows), &non_empty_env)
}

/// Config dir: `%APPDATA%\beaver` on Windows; else `$XDG_CONFIG_HOME/beaver` or
/// `~/.config/beaver`. `None` if no base variable is set.
pub fn config_dir() -> Option<PathBuf> {
    config_dir_with(cfg!(windows), &non_empty_env)
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn config_dir_with(windows: bool, env: Env) -> Option<PathBuf> {
    let base = if windows {
        PathBuf::from(env("APPDATA")?)
    } else {
        env("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".config")))?
    };
    Some(base.join("beaver"))
}

fn data_dir_with(windows: bool, env: Env) -> Option<PathBuf> {
    let base = if windows {
        PathBuf::from(env("LOCALAPPDATA")?)
    } else {
        env("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env("HOME").map(|h| PathBuf::from(h).join(".local/share")))?
    };
    Some(base.join("beaver"))
}

fn non_empty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Default location of the profile JSONL inside `dir`.
pub fn default_profile_path(dir: &Path) -> PathBuf {
    dir.join("profile.jsonl")
}

/// Reads the install salt from `dir/salt`, creating `dir` and the file (random uuid) if missing.
pub fn load_or_create_salt(dir: &Path) -> io::Result<String> {
    let path = dir.join(SALT_FILE);
    if let Ok(s) = std::fs::read_to_string(&path) {
        let s = s.trim();
        if !s.is_empty() {
            return Ok(s.to_owned());
        }
    }
    std::fs::create_dir_all(dir)?;
    let salt = uuid::Uuid::new_v4().to_string();
    std::fs::write(&path, &salt)?;
    Ok(salt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of(vars: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    #[test]
    fn windows_data_dir_uses_localappdata() {
        let env = env_of(&[
            ("LOCALAPPDATA", r"C:\Users\a\AppData\Local"),
            ("HOME", "/home/a"),
        ]);
        let want = PathBuf::from(r"C:\Users\a\AppData\Local").join("beaver");
        assert_eq!(data_dir_with(true, &env), Some(want));
    }

    #[test]
    fn windows_without_localappdata_gives_none_even_with_home() {
        let env = env_of(&[("HOME", "/home/a")]);
        assert_eq!(data_dir_with(true, &env), None);
    }

    #[test]
    fn unix_data_dir_prefers_xdg_then_home() {
        let xdg = env_of(&[("XDG_DATA_HOME", "/x/d"), ("HOME", "/h")]);
        assert_eq!(
            data_dir_with(false, &xdg),
            Some(PathBuf::from("/x/d/beaver"))
        );
        let home = env_of(&[("HOME", "/h")]);
        assert_eq!(
            data_dir_with(false, &home),
            Some(PathBuf::from("/h/.local/share/beaver"))
        );
    }

    #[test]
    fn windows_config_dir_uses_appdata_only() {
        let env = env_of(&[("APPDATA", r"C:\Users\a\AppData\Roaming"), ("HOME", "/h")]);
        let want = PathBuf::from(r"C:\Users\a\AppData\Roaming").join("beaver");
        assert_eq!(config_dir_with(true, &env), Some(want));
        let home = env_of(&[("HOME", "/h")]);
        assert_eq!(config_dir_with(true, &home), None);
    }

    #[test]
    fn unix_config_dir_prefers_xdg_then_home() {
        let xdg = env_of(&[("XDG_CONFIG_HOME", "/x/c"), ("HOME", "/h")]);
        assert_eq!(
            config_dir_with(false, &xdg),
            Some(PathBuf::from("/x/c/beaver"))
        );
        let home = env_of(&[("HOME", "/h")]);
        assert_eq!(
            config_dir_with(false, &home),
            Some(PathBuf::from("/h/.config/beaver"))
        );
        assert_eq!(config_dir_with(false, &env_of(&[])), None);
    }

    #[test]
    fn salt_is_created_once_and_stable() {
        let dir = std::env::temp_dir().join(format!("beaver-salt-{}", uuid::Uuid::new_v4()));
        let a = load_or_create_salt(&dir).unwrap();
        let b = load_or_create_salt(&dir).unwrap();
        assert_eq!(a, b);
        assert!(!a.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
