//! The files: `providers.json` in the config directory, and `master.key` in the data directory.
//! The model lists are in the data directory too. Each function does blocking I/O.

use std::ffi::OsString;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use super::change::{self, Change};
use super::crypto::{self, MasterKey};
use super::{ProviderError, ProviderFile};
use crate::settings::replace_file;

#[cfg(test)]
mod tests;

/// The variable that replaces the master key file: 64 hexadecimal characters.
pub const MASTER_KEY_VAR: &str = "BEAVER_MASTER_KEY";
const FILE_NAME: &str = "providers.json";
const KEY_FILE_NAME: &str = "master.key";
const MODELS_FILE_NAME: &str = "models.json";
const MAX_FILE_BYTES: usize = 256 * 1024;
const MASTER_BYTES: u64 = 32;

/// Fails if saved keys exist and `master` is missing, or opens none of them.
pub fn check_master(file: &ProviderFile, master: Option<&MasterKey>) -> Result<(), ProviderError> {
    if !file.has_keys() {
        return Ok(());
    }
    let master = master.ok_or(ProviderError::MasterMissing)?;
    let opens = file
        .providers
        .iter()
        .any(|p| p.keys.iter().any(|key| p.readable(key, master)));
    if opens {
        Ok(())
    } else {
        Err(ProviderError::MasterWrong)
    }
}

/// The places of the provider file and of the master key.
pub struct Store {
    file: PathBuf,
    key_file: PathBuf,
    models: PathBuf,
    /// The value of [`MASTER_KEY_VAR`].
    variable: Option<OsString>,
}

impl Store {
    /// A store in these two directories. `variable` is the value of [`MASTER_KEY_VAR`].
    pub fn new(config_dir: &Path, data_dir: &Path, variable: Option<OsString>) -> Self {
        Self {
            file: config_dir.join(FILE_NAME),
            key_file: data_dir.join(KEY_FILE_NAME),
            models: data_dir.join(MODELS_FILE_NAME),
            variable: variable.filter(|value| !value.is_empty()),
        }
    }

    /// A store with the master key variable of this process.
    pub fn from_env(config_dir: &Path, data_dir: &Path) -> Self {
        Self::new(config_dir, data_dir, std::env::var_os(MASTER_KEY_VAR))
    }

    /// The location of the provider file.
    pub fn path(&self) -> &Path {
        &self.file
    }

    /// The location of the model lists.
    pub fn models_path(&self) -> PathBuf {
        self.models.clone()
    }

    /// Reads and checks the provider file. `None` if there is no file.
    pub fn read(&self) -> Result<Option<ProviderFile>, ProviderError> {
        let bytes = match read_limited(&self.file, MAX_FILE_BYTES as u64) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(ProviderError::Read(e)),
        };
        if bytes.len() > MAX_FILE_BYTES {
            return Err(ProviderError::TooLarge);
        }
        ProviderFile::parse(&bytes).map(Some)
    }

    /// The master key: from the variable, else from the file. `None` if there is no file.
    pub fn master(&self) -> Result<Option<MasterKey>, ProviderError> {
        if let Some(value) = &self.variable {
            let key = value.to_str().and_then(MasterKey::from_hex);
            return key.map(Some).ok_or(ProviderError::MasterVariable);
        }
        let bytes = match read_limited(&self.key_file, MASTER_BYTES) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(ProviderError::MasterIo(e)),
        };
        MasterKey::from_bytes(&bytes)
            .map(Some)
            .ok_or(ProviderError::MasterFile)
    }

    /// Makes one change and writes the file. With a master key problem, only a removal works.
    pub fn change(&self, change: Change) -> Result<(), ProviderError> {
        let mut file = self.read()?.unwrap_or_default();
        if !change.is_removal() {
            self.check(&file)?;
        }
        let master = if change.needs_master() {
            Some(match self.master()? {
                Some(master) => master,
                None => self.create_master()?,
            })
        } else {
            None
        };
        change::apply(&mut file, change, master.as_ref())?;
        self.write(&file)
    }

    /// Makes a new Beaver key, which replaces the old one. Saves only its hash.
    pub fn new_beaver_key(&self) -> Result<String, ProviderError> {
        let mut file = self.read()?.unwrap_or_default();
        self.check(&file)?;
        let (key, hash) = crypto::new_beaver_key()?;
        file.beaver_key_sha256 = Some(hash);
        self.write(&file)?;
        Ok(key)
    }

    fn check(&self, file: &ProviderFile) -> Result<(), ProviderError> {
        check_master(file, self.master()?.as_ref())
    }

    /// Writes a new master key file. It never replaces a file.
    fn create_master(&self) -> Result<MasterKey, ProviderError> {
        let master = MasterKey::generate()?;
        if let Some(dir) = self.key_file.parent() {
            private_dir_builder()
                .create(dir)
                .map_err(ProviderError::MasterIo)?;
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options
            .open(&self.key_file)
            .map_err(ProviderError::MasterIo)?;
        let written = file
            .write_all(master.bytes())
            .and_then(|()| file.sync_all());
        if let Err(e) = written {
            std::fs::remove_file(&self.key_file).ok();
            return Err(ProviderError::MasterIo(e));
        }
        Ok(master)
    }

    fn write(&self, file: &ProviderFile) -> Result<(), ProviderError> {
        let mut text = serde_json::to_string_pretty(file)
            .map_err(|e| ProviderError::Write(io::Error::other(e)))?;
        text.push('\n');
        if text.len() > MAX_FILE_BYTES {
            return Err(ProviderError::TooLarge);
        }
        if let Some(dir) = self.file.parent() {
            private_dir_builder()
                .create(dir)
                .map_err(ProviderError::Write)?;
            restrict(dir);
        }
        replace_file(&self.file, text.as_bytes()).map_err(ProviderError::Write)
    }
}

/// At the most `limit` bytes, and one more to show a file that is too large.
fn read_limited(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Makes missing directories that only the user can open (Unix).
fn private_dir_builder() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
}

/// Sets mode `0700` on a directory that exists. A directory of a different owner, such as a
/// volume of a container, keeps its mode: the file mode still protects the file.
fn restrict(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::Permissions::from_mode(0o700);
        if let Err(error) = std::fs::set_permissions(dir, mode) {
            tracing::debug!(%error, "cannot change the mode of the config directory");
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}
