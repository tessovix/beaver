use std::path::Path;

use super::{FileRule, path_rule, root_rule};

#[test]
fn a_credential_directory_is_refused_in_each_place_and_case() {
    for directory in [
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
    ] {
        for name in [directory.to_owned(), directory.to_uppercase()] {
            for path in [
                format!("{name}/notes.txt"),
                format!("a/{name}/b/notes.txt"),
                format!("/p/{name}/notes.txt"),
                format!("a/{name}"),
            ] {
                let result = path_rule(Path::new(&path));
                assert_eq!(result, Err(FileRule::Name), "{path}");
            }
        }
    }
}

#[test]
fn a_key_file_name_is_refused_in_each_case() {
    for name in [
        ".env",
        ".env.local",
        "prod.env",
        "server.pem",
        "tls.key",
        "a.p12",
        "a.pfx",
        "a.jks",
        "debug.keystore",
        "id_rsa",
        "id_rsa.pub",
        "id_ed25519",
        "id_ecdsa_sk",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        "credentials",
        "credentials.toml",
        "secrets.yaml",
        "auth.json",
        "providers.json",
        "master.key",
        "terraform.tfstate",
        "terraform.tfstate.backup",
        "prod.tfvars",
        ".envrc",
        ".htpasswd",
        ".pgpass",
        ".my.cnf",
        ".vault-token",
        "kubeconfig",
        ".bash_history",
        ".zsh_history",
        "service-account.json",
        "service_account_key.json",
        "application_default_credentials.json",
        "passwords.kdbx",
        "office.ovpn",
        "release.asc",
        "backup.gpg",
    ] {
        for name in [name.to_owned(), name.to_uppercase()] {
            let path = format!("src/{name}");
            assert_eq!(path_rule(Path::new(&path)), Err(FileRule::Name), "{name}");
        }
    }
}

#[test]
fn a_normal_file_is_accepted() {
    for path in [
        "src/main.rs",
        "README.md",
        "env.rs",
        "environment.ts",
        "src/keys.rs",
        "src/secret_test.rs",
        "my.credentials.md",
        ".github/workflows/ci.yml",
        ".gitignore",
        "oauth.json",
        "src/token.rs",
        "docs/environment.md",
        "src/service.rs",
        "src/account.rs",
        "terraform/main.tf",
        "../a.txt",
    ] {
        assert_eq!(path_rule(Path::new(path)), Ok(()), "{path}");
    }
}

#[test]
fn a_control_character_in_a_path_is_refused() {
    for path in ["a\nb.txt", "a\u{1b}/b.txt", "a\u{0}"] {
        assert_eq!(path_rule(Path::new(path)), Err(FileRule::Odd), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_refused() {
    use std::os::unix::ffi::OsStrExt as _;
    let path = std::ffi::OsStr::from_bytes(b"a\xff.txt");
    assert_eq!(path_rule(Path::new(path)), Err(FileRule::Odd));
}

fn root_cases(home: &str, refused: &[&str], accepted: &[&str]) {
    let home = Path::new(home);
    for bad in refused {
        assert!(!root_rule(Path::new(bad), home), "{bad:?}");
    }
    for good in accepted {
        assert!(root_rule(Path::new(good), home), "{good}");
    }
}

#[cfg(unix)]
#[test]
fn the_root_is_not_a_file_system_root_the_home_or_its_parent() {
    root_cases(
        "/home/someone",
        &["/", "/home", "/home/someone", "relative", ""],
        &["/home/someone/project", "/srv/project", "/home/other"],
    );
}

#[cfg(windows)]
#[test]
fn the_root_is_not_a_drive_root_the_home_or_its_parent() {
    root_cases(
        r"C:\Users\someone",
        &[
            r"C:\",
            r"C:\Users",
            r"C:\Users\someone",
            "relative",
            r"\Users",
            "",
        ],
        &[
            r"C:\Users\someone\project",
            r"D:\project",
            r"C:\Users\other",
        ],
    );
}
