//! The rules of a project root and of a file path. Pure: no I/O.

use std::path::{Component, Path};

use super::secrets::SecretKind;

#[cfg(test)]
mod tests;

/// The most files of one task.
pub(super) const MAX_FILES: usize = 20;
/// The largest file of a task.
pub(super) const MAX_FILE_BYTES: usize = 200 * 1024;
/// The largest size of all files of a task.
pub(super) const MAX_TOTAL_BYTES: usize = 600 * 1024;

/// A path with one of these parts is refused. The lists hold lowercase names.
const DIRECTORIES: [&str; 15] = [
    ".git",
    ".ssh",
    ".aws",
    ".gnupg",
    ".claude",
    ".codex",
    ".docker",
    ".kube",
    ".azure",
    ".config",
    "secrets",
    ".secrets",
    ".password-store",
    ".gcloud",
    ".terraform",
];
const NAMES: [&str; 16] = [
    ".env",
    ".envrc",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".htpasswd",
    ".pgpass",
    ".my.cnf",
    ".vault-token",
    "kubeconfig",
    ".bash_history",
    ".zsh_history",
    "auth.json",
    "providers.json",
    "master.key",
];
const NAME_STARTS: [&str; 10] = [
    ".env.",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "credentials",
    "secrets",
    "service-account",
    "service_account",
    "application_default_credentials",
    "terraform.tfstate",
];
const NAME_ENDS: [&str; 12] = [
    ".env",
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".jks",
    ".keystore",
    ".kdbx",
    ".ovpn",
    ".asc",
    ".gpg",
    ".tfvars",
];

/// Why Beaver refuses a file. No message holds file content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileRule {
    /// A key file, a credential file, or a file of an agent.
    #[error("Beaver does not send a key, credential, or agent file")]
    Name,
    /// The path cannot show as one line of text.
    #[error("the path has a control character, or is not UTF-8")]
    Odd,
    /// No file, or no access.
    #[error("the file does not exist, or Beaver cannot read it")]
    Missing,
    /// The real location is not in the project.
    #[error("the file is outside the project")]
    Outside,
    /// A directory, a pipe, or a device.
    #[error("it is not a regular file")]
    NotFile,
    /// One file is too large.
    #[error("the file is larger than 200 KiB")]
    Large,
    /// The files together are too large.
    #[error("the files are larger than 600 KiB in total")]
    Total,
    /// The content is not text.
    #[error("the file is not UTF-8 text")]
    Binary,
    /// The content holds a secret.
    #[error("the file holds {0}")]
    Secret(SecretKind),
}

/// Checks each part of a path by name. The case of a letter does not count.
pub(super) fn path_rule(path: &Path) -> Result<(), FileRule> {
    let mut last = String::new();
    for component in path.components() {
        let Component::Normal(part) = component else {
            continue;
        };
        let part = part.to_str().ok_or(FileRule::Odd)?;
        if part.chars().any(char::is_control) {
            return Err(FileRule::Odd);
        }
        last = part.to_lowercase();
        if DIRECTORIES.contains(&last.as_str()) {
            return Err(FileRule::Name);
        }
    }
    let name = last.as_str();
    let refused = NAMES.contains(&name)
        || NAME_STARTS.iter().any(|start| name.starts_with(start))
        || NAME_ENDS.iter().any(|end| name.ends_with(end));
    if refused {
        return Err(FileRule::Name);
    }
    Ok(())
}

/// True if `root` can be a project: an absolute directory below a file system root, which does
/// not hold the home directory. Both paths are canonical.
pub(super) fn root_rule(root: &Path, home: &Path) -> bool {
    root.is_absolute() && root.parent().is_some() && !home.starts_with(root)
}
