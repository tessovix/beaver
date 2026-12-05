use std::path::PathBuf;

use super::*;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("beaver-settings-{}", uuid::Uuid::new_v4())))
    }

    fn file(&self) -> PathBuf {
        settings_path(&self.0)
    }

    fn write(&self, text: &str) {
        std::fs::create_dir_all(&self.0).unwrap();
        std::fs::write(self.file(), text).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn local(url: &str, model: &str) -> Settings {
    Settings {
        local: Some(LocalSettings {
            url: url.to_owned(),
            model: model.to_owned(),
        }),
        ..Settings::default()
    }
}

fn ports(port: u16, ui_port: u16) -> Settings {
    Settings {
        port,
        ui_port,
        ..Settings::default()
    }
}

#[test]
fn a_missing_file_gives_the_defaults() {
    let dir = TempDir::new();
    assert_eq!(Settings::read(&dir.file()).unwrap(), None);
    let settings = Settings::load(&dir.file()).unwrap();
    assert_eq!((settings.port, settings.ui_port), (4000, 4001));
    assert_eq!(settings.local, None);
    assert_eq!(settings.local_backend().unwrap(), None);
    assert!(!dir.0.exists(), "a read must not create files");
}

#[test]
fn save_then_load_gives_the_same_settings() {
    let dir = TempDir::new();
    let mut settings = local("http://127.0.0.1:8081", "m");
    (settings.port, settings.ui_port) = (4100, 4200);
    settings.save(&dir.file()).unwrap();
    assert_eq!(Settings::load(&dir.file()).unwrap(), settings);
    let backend = settings.local_backend().unwrap().unwrap();
    assert_eq!(backend.model(), "m");
    // A second save replaces the file and leaves no temporary file.
    Settings::default().save(&dir.file()).unwrap();
    assert_eq!(Settings::load(&dir.file()).unwrap(), Settings::default());
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn the_file_is_private() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = TempDir::new();
    dir.write("{}");
    std::fs::set_permissions(dir.file(), std::fs::Permissions::from_mode(0o644)).unwrap();
    Settings::default().save(&dir.file()).unwrap();
    let mode = std::fs::metadata(dir.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn an_invalid_file_is_an_error_without_file_content() {
    let dir = TempDir::new();
    for text in [
        "",
        "{ SECRET",
        "[]",
        "{}",
        r#"{"port": 4000, "SECRET": 1}"#,
        r#"{"port": "SECRET"}"#,
        r#"{"port": 70000}"#,
        r#"{"port": 1023}"#,
        r#"{"port": 4000, "ui_port": 1023}"#,
        r#"{"port": 4000, "ui_port": 4000}"#,
        r#"{"port": 4001}"#,
        r#"{"port": 4000, "ui_port": null}"#,
        r#"{"port": 4000, "local": {"url": "http://h"}}"#,
        r#"{"port": 4000, "local": {"url": "http://h", "model": "m", "SECRET": 1}}"#,
        r#"{"port": 4000, "local": {"url": "SECRET", "model": "m"}}"#,
    ] {
        dir.write(text);
        let error = Settings::load(&dir.file()).unwrap_err().to_string();
        assert!(!error.contains("SECRET"), "{text}: {error}");
    }
}

#[test]
fn a_very_large_file_is_an_error() {
    let dir = TempDir::new();
    dir.write(&format!("{{\"port\": 4000}}{}", " ".repeat(70_000)));
    assert!(matches!(
        Settings::load(&dir.file()),
        Err(SettingsError::TooLarge)
    ));
}

#[test]
fn local_may_be_absent_or_null() {
    let dir = TempDir::new();
    for text in [r#"{"port": 5000}"#, r#"{"port": 5000, "local": null}"#] {
        dir.write(text);
        let settings = Settings::load(&dir.file()).unwrap();
        assert_eq!(settings, ports(5000, 4001));
    }
}

#[test]
fn the_port_and_the_text_lengths_have_limits() {
    for (port, good) in [(1023, false), (1024, true), (65535, true), (0, false)] {
        assert_eq!(ports(port, 5000).validate().is_ok(), good, "{port}");
        assert_eq!(ports(5000, port).validate().is_ok(), good, "{port}");
    }
    let url = |n: usize| format!("http://{}", "a".repeat(n - "http://".len()));
    assert!(local(&url(2048), "m").validate().is_ok());
    assert!(local(&url(2049), "m").validate().is_err());
    assert!(local("http://h", &"m".repeat(200)).validate().is_ok());
    assert!(local("http://h", &"m".repeat(201)).validate().is_err());
    assert!(local("h", "m").validate().is_err());
    assert!(local("http://h", " ").validate().is_err());
}

#[test]
fn the_two_ports_must_be_different() {
    let error = ports(5000, 5000).validate().unwrap_err();
    assert!(matches!(error, SettingsError::SamePort), "{error}");
    assert!(ports(4001, 4000).validate().is_ok());
}

#[test]
fn invalid_settings_are_not_saved() {
    let dir = TempDir::new();
    assert!(ports(80, 4001).save(&dir.file()).is_err());
    assert!(!dir.file().exists());
}

fn money(model: Option<&str>, fee: Option<f64>) -> Settings {
    Settings {
        money: MoneySettings {
            reference_model: model.map(str::to_owned),
            monthly_fee_usd: fee,
        },
        ..Settings::default()
    }
}

#[test]
fn the_money_values_have_limits() {
    assert!(money(Some("sonnet-5"), Some(20.0)).validate().is_ok());
    assert!(money(None, None).validate().is_ok());
    assert!(money(Some("gpt-5"), Some(0.0)).validate().is_ok());
    assert!(money(None, Some(MAX_MONTHLY_FEE_USD)).validate().is_ok());
    let bad_model = money(Some("not-a-row"), None).validate().unwrap_err();
    assert!(matches!(bad_model, SettingsError::ReferenceModel));
    // The name must be a row of the table, not a text that contains one.
    assert!(money(Some("claude-sonnet-5"), None).validate().is_err());
    for fee in [-0.01, f64::NAN, f64::INFINITY, MAX_MONTHLY_FEE_USD + 1.0] {
        let error = money(None, Some(fee)).validate().unwrap_err();
        assert!(matches!(error, SettingsError::MonthlyFee), "{fee}");
    }
}

#[test]
fn money_may_be_absent_in_an_old_file() {
    let dir = TempDir::new();
    dir.write(r#"{"port": 5000}"#);
    assert_eq!(
        Settings::load(&dir.file()).unwrap().money,
        MoneySettings::default()
    );
    dir.write(r#"{"port": 5000, "money": {"reference_model": "opus", "monthly_fee_usd": 5}}"#);
    let money = Settings::load(&dir.file()).unwrap().money;
    assert_eq!(money.monthly_fee_usd, Some(5.0));
    dir.write(r#"{"port": 5000, "money": {"extra": 1}}"#);
    assert!(Settings::load(&dir.file()).is_err());
}

#[test]
fn the_automatic_update_is_on_unless_the_file_says_off() {
    let dir = TempDir::new();
    assert!(Settings::default().update.auto);
    dir.write(r#"{"port": 5000}"#);
    assert!(Settings::load(&dir.file()).unwrap().update.auto);
    dir.write(r#"{"port": 5000, "update": {}}"#);
    assert!(Settings::load(&dir.file()).unwrap().update.auto);
    dir.write(r#"{"port": 5000, "update": {"auto": false}}"#);
    assert!(!Settings::load(&dir.file()).unwrap().update.auto);
    dir.write(r#"{"port": 5000, "update": {"extra": 1}}"#);
    assert!(Settings::load(&dir.file()).is_err());
}

#[test]
fn the_telemetry_part_is_on_by_default_and_rejects_unknown_keys() {
    let dir = TempDir::new();
    assert!(Settings::default().telemetry.enabled);
    assert!(!Settings::default().telemetry.notice_shown);
    dir.write(r#"{"port": 5000}"#);
    assert!(Settings::load(&dir.file()).unwrap().telemetry.enabled);
    dir.write(r#"{"port": 5000, "telemetry": {"enabled": false}}"#);
    let loaded = Settings::load(&dir.file()).unwrap();
    assert!(!loaded.telemetry.enabled && !loaded.telemetry.notice_shown);
    dir.write(r#"{"port": 5000, "telemetry": {"install_id": "x"}}"#);
    assert!(matches!(
        Settings::read(&dir.file()),
        Err(SettingsError::Parse { .. })
    ));
    dir.write(r#"{"port": 5000, "telemetry": {"enabled": "yes"}}"#);
    assert!(Settings::read(&dir.file()).is_err());
}

#[test]
fn the_telemetry_part_survives_a_save() {
    let dir = TempDir::new();
    let mut settings = Settings::default();
    settings.telemetry.enabled = false;
    settings.telemetry.notice_shown = true;
    settings.save(&dir.file()).unwrap();
    assert_eq!(Settings::load(&dir.file()).unwrap(), settings);
}
