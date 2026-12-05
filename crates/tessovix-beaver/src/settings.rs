//! The settings file of Beaver: `settings.json` in the config directory.

use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::nudge::NudgeSettings;
use crate::ports::MIN_PORT;
use crate::price::Prices;
use crate::saver::SaverSettings;
use crate::serve::{LocalBackend, LocalBackendError};
use crate::telemetry::TelemetrySettings;

#[cfg(test)]
mod tests;

const FILE_NAME: &str = "settings.json";
const DEFAULT_PORT: u16 = 4000;
const DEFAULT_UI_PORT: u16 = 4001;
const MAX_URL_CHARS: usize = 2048;
const MAX_MODEL_CHARS: usize = 200;
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// The upper bound of the monthly fee in USD.
pub const MAX_MONTHLY_FEE_USD: f64 = 100_000.0;

/// All settings of Beaver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Port of the proxy on `127.0.0.1`.
    pub port: u16,
    /// Port of the web page.
    #[serde(default = "default_ui_port")]
    pub ui_port: u16,
    /// The local model of the user, if there is one.
    pub local: Option<LocalSettings>,
    /// The values of the Money view.
    #[serde(default)]
    pub money: MoneySettings,
    /// The update of Beaver.
    #[serde(default)]
    pub update: UpdateSettings,
    /// The usage report.
    #[serde(default)]
    pub telemetry: TelemetrySettings,
    /// The context notice of the Claude Code hook.
    #[serde(default)]
    pub nudge: NudgeSettings,
    /// The savers of the Claude Code hook.
    #[serde(default)]
    pub saver: SaverSettings,
}

/// How Beaver updates itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateSettings {
    /// True: Beaver checks for a newer release once each day, and installs it.
    #[serde(default = "default_auto_update")]
    pub auto: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto: default_auto_update(),
        }
    }
}

fn default_auto_update() -> bool {
    true
}

/// What the user gives to the Money view.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoneySettings {
    /// A row of the price table. Free and local models get its price.
    pub reference_model: Option<String>,
    /// The monthly fee of the subscription of the user, in USD.
    pub monthly_fee_usd: Option<f64>,
}

/// The engine of the user and the model name that goes to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalSettings {
    /// Address of the engine, without `/v1`.
    pub url: String,
    /// The model name that goes to the engine.
    pub model: String,
}

/// Why the settings cannot be read or written. No message holds file content.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    /// The file exists, and Beaver cannot read it.
    #[error("cannot read the settings file")]
    Read(#[source] io::Error),
    /// Beaver cannot write the file.
    #[error("cannot write the settings file")]
    Write(#[source] io::Error),
    /// The file is much larger than a settings file.
    #[error("the settings file is too large")]
    TooLarge,
    /// The file is not the correct JSON.
    #[error("the settings file is not valid: see line {line}, column {column}")]
    Parse {
        /// Line of the problem.
        line: usize,
        /// Column of the problem.
        column: usize,
    },
    /// A port is below the limit.
    #[error("each port must be from 1024 to 65535")]
    Port,
    /// The proxy and the web page have one port.
    #[error("the proxy port and the web page port must be different")]
    SamePort,
    /// A text of the local model is too long.
    #[error(
        "the local engine address (maximum 2048 characters) or model name (maximum 200) is too long"
    )]
    Length,
    /// The reference model is not a row of the price table.
    #[error("the reference model must be a row of the price table")]
    ReferenceModel,
    /// The monthly fee is not a number from 0 to the limit.
    #[error("the monthly fee must be a number from 0 to 100000")]
    MonthlyFee,
    /// The local model setting is not valid.
    #[error(transparent)]
    Local(#[from] LocalBackendError),
}

fn default_ui_port() -> u16 {
    DEFAULT_UI_PORT
}

/// Location of the settings file inside the config directory `dir`.
pub fn settings_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            ui_port: DEFAULT_UI_PORT,
            local: None,
            money: MoneySettings::default(),
            update: UpdateSettings::default(),
            telemetry: TelemetrySettings::default(),
            nudge: NudgeSettings::default(),
            saver: SaverSettings::default(),
        }
    }
}

impl Settings {
    /// Reads and checks the file at `path`. `None` if there is no file.
    pub fn read(path: &Path) -> Result<Option<Self>, SettingsError> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SettingsError::Read(e)),
        };
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(SettingsError::Read)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(SettingsError::TooLarge);
        }
        let settings: Self = serde_json::from_slice(&bytes).map_err(|e| SettingsError::Parse {
            line: e.line(),
            column: e.column(),
        })?;
        settings.validate()?;
        Ok(Some(settings))
    }

    /// The settings of the file at `path`, or the defaults if there is no file.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        Ok(Self::read(path)?.unwrap_or_default())
    }

    /// Checks the limits of each value.
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.port < MIN_PORT || self.ui_port < MIN_PORT {
            return Err(SettingsError::Port);
        }
        if self.port == self.ui_port {
            return Err(SettingsError::SamePort);
        }
        self.money.validate()?;
        self.local_backend().map(|_| ())
    }

    /// The checked local backend, if the settings have a local model.
    pub fn local_backend(&self) -> Result<Option<LocalBackend>, SettingsError> {
        let Some(local) = &self.local else {
            return Ok(None);
        };
        if local.url.chars().count() > MAX_URL_CHARS
            || local.model.chars().count() > MAX_MODEL_CHARS
        {
            return Err(SettingsError::Length);
        }
        Ok(Some(LocalBackend::new(&local.url, &local.model)?))
    }

    /// Checks the settings, then replaces the file at `path` through a temporary file.
    /// Only the user can read the new file (Unix).
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        self.validate()?;
        let mut text = serde_json::to_string_pretty(self)
            .map_err(|e| SettingsError::Write(io::Error::other(e)))?;
        text.push('\n');
        replace_file(path, text.as_bytes()).map_err(SettingsError::Write)
    }
}

impl MoneySettings {
    /// Checks the limits: the model is a row of the price table, and the fee is a finite number
    /// from 0 to [`MAX_MONTHLY_FEE_USD`].
    pub fn validate(&self) -> Result<(), SettingsError> {
        if let Some(model) = &self.reference_model
            && !Prices::default().names().any(|name| name == model)
        {
            return Err(SettingsError::ReferenceModel);
        }
        match self.monthly_fee_usd {
            Some(fee) if !(0.0..=MAX_MONTHLY_FEE_USD).contains(&fee) => {
                Err(SettingsError::MonthlyFee)
            }
            _ => Ok(()),
        }
    }
}

/// Replaces the file at `path` through a temporary file. Only the user can read the new file
/// (Unix). Makes the directory if necessary.
pub(crate) fn replace_file(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp-{}", uuid::Uuid::new_v4().simple()));
    let tmp = PathBuf::from(tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let written = options
        .open(&tmp)
        .and_then(|mut file| {
            file.write_all(data)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    written
}
