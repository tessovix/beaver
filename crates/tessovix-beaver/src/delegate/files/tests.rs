#![allow(clippy::unwrap_used, reason = "test code")]

use std::path::{Path, PathBuf};

use super::{load, project_root};
use crate::delegate::DelegateError;
use crate::delegate::rules::{FileRule, MAX_FILE_BYTES};
use crate::delegate::secrets::SecretKind;

/// A temporary home with a project in it.
struct Tree(PathBuf);

impl Tree {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("beaver-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("home/project/src")).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn root(&self) -> PathBuf {
        self.0.join("home/project")
    }

    fn write(&self, path: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, data).unwrap();
        path
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn load_one(tree: &Tree, path: &str) -> Result<(), FileRule> {
    match load(&tree.root(), &[path.to_owned()], &[]) {
        Ok(_) => Ok(()),
        Err(DelegateError::File { rule, .. }) => Err(rule),
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_file_has_its_relative_name_for_a_relative_and_an_absolute_path() {
    let tree = Tree::new();
    let path = tree.write("home/project/src/a.rs", b"fn a() {}\n");
    for given in ["src/a.rs", path.to_str().unwrap(), "./src/../src/a.rs"] {
        let files = load(&tree.root(), &[given.to_owned()], &[]).unwrap();
        assert_eq!(files[0].name, "src/a.rs", "{given}");
        assert_eq!(files[0].text, "fn a() {}\n");
    }
}

#[test]
fn a_file_outside_the_project_is_refused() {
    let tree = Tree::new();
    let outside = tree.write("home/outside.txt", b"x");
    for given in ["../outside.txt", outside.to_str().unwrap()] {
        assert_eq!(load_one(&tree, given), Err(FileRule::Outside), "{given}");
    }
    assert_eq!(load_one(&tree, "no-file.txt"), Err(FileRule::Missing));
    for given in ["src", "", "."] {
        assert_eq!(load_one(&tree, given), Err(FileRule::NotFile), "{given:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_project_or_names_a_key_file_is_refused() {
    use std::os::unix::fs::symlink;
    let tree = Tree::new();
    let outside = tree.write("home/outside.txt", b"x");
    tree.write("home/project/.env", b"A=1");
    tree.write("home/project/.ssh/config", b"x");
    tree.write("home/project/plain.txt", b"x");
    let root = tree.root();
    symlink(&outside, root.join("out.txt")).unwrap();
    symlink(tree.0.join("home"), root.join("up")).unwrap();
    symlink(root.join(".env"), root.join("notes.txt")).unwrap();
    symlink(root.join(".ssh"), root.join("tools")).unwrap();
    symlink(root.join("plain.txt"), root.join("a.pem")).unwrap();
    symlink(root.join("plain.txt"), root.join("good.txt")).unwrap();
    assert_eq!(load_one(&tree, "out.txt"), Err(FileRule::Outside));
    assert_eq!(load_one(&tree, "up/outside.txt"), Err(FileRule::Outside));
    for given in ["notes.txt", "tools/config", "a.pem", ".env"] {
        assert_eq!(load_one(&tree, given), Err(FileRule::Name), "{given}");
    }
    assert_eq!(load_one(&tree, "good.txt"), Ok(()));
}

#[test]
fn a_project_inside_a_credential_directory_gives_no_file() {
    let tree = Tree::new();
    tree.write("home/project/.aws/inner/a.txt", b"x");
    let root = tree.root().join(".aws/inner");
    let result = load(&root, &["a.txt".to_owned()], &[]);
    let Err(DelegateError::File { rule, .. }) = result else {
        panic!("accepted");
    };
    assert_eq!(rule, FileRule::Name);
}

#[test]
fn content_and_size_rules_apply() {
    let tree = Tree::new();
    tree.write("home/project/nul.txt", b"a\0b");
    tree.write("home/project/latin.txt", b"a\xffb");
    tree.write("home/project/full.txt", &vec![b'a'; MAX_FILE_BYTES]);
    tree.write("home/project/large.txt", &vec![b'a'; MAX_FILE_BYTES + 1]);
    let secret = format!("token = ghp_{}", "x".repeat(20));
    tree.write("home/project/token.txt", secret.as_bytes());
    assert_eq!(load_one(&tree, "nul.txt"), Err(FileRule::Binary));
    assert_eq!(load_one(&tree, "latin.txt"), Err(FileRule::Binary));
    assert_eq!(load_one(&tree, "full.txt"), Ok(()));
    assert_eq!(load_one(&tree, "large.txt"), Err(FileRule::Large));
    let rule = FileRule::Secret(SecretKind::Token);
    assert_eq!(load_one(&tree, "token.txt"), Err(rule));
    // 600 KiB passes, and one byte more does not.
    let three = vec!["full.txt".to_owned(); 3];
    assert_eq!(load(&tree.root(), &three, &[]).unwrap().len(), 3);
    tree.write("home/project/one.txt", b"a");
    let mut over = three;
    over.push("one.txt".to_owned());
    let Err(DelegateError::File { rule, .. }) = load(&tree.root(), &over, &[]) else {
        panic!("accepted");
    };
    assert_eq!(rule, FileRule::Total);
}

#[test]
fn one_bad_file_refuses_all_and_the_message_has_the_path_only() {
    let tree = Tree::new();
    tree.write("home/project/a.txt", b"first content");
    let key = "invented-saved-value".to_owned();
    tree.write("home/project/b.txt", format!("second {key}").as_bytes());
    let paths = ["a.txt".to_owned(), "b.txt".to_owned()];
    let error = load(&tree.root(), &paths, std::slice::from_ref(&key))
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("b.txt"), "{error}");
    assert!(
        !error.contains(&key) && !error.contains("second"),
        "{error}"
    );
}

#[test]
fn the_project_root_comes_from_the_variable_and_then_the_current_directory() {
    let tree = Tree::new();
    let home = tree.0.join("home");
    let root = tree.root();
    let source = root.join("src");
    let of =
        |given: Option<&Path>, current: Option<&Path>| project_root(given, current, Some(&home));
    assert_eq!(of(Some(&root), Some(&source)).unwrap(), root);
    assert_eq!(of(None, Some(&source)).unwrap(), source);
    // A variable that is not correct gives no fallback.
    assert!(of(Some(&root.join("none")), Some(&source)).is_err());
    for bad in [Path::new("/"), home.as_path(), tree.0.as_path()] {
        assert!(of(Some(bad), None).is_err(), "{}", bad.display());
    }
    assert!(of(None, None).is_err());
    assert!(project_root(Some(&root), None, None).is_err());
}
