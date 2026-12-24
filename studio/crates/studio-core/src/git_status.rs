//! Read-only Git status snapshots for the project explorer.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
};

/// The most significant change to a project path, ordered by increasing priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitStatus {
    Untracked,
    Added,
    Renamed,
    Modified,
    Deleted,
    Conflicted,
}

fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// Git porcelain paths are relative to the repository, even from a subdirectory.
pub(crate) fn snapshot(root: &Path) -> HashMap<PathBuf, GitStatus> {
    let Some(mut prefix) = git(root, &["rev-parse", "--show-prefix"]) else {
        return HashMap::new();
    };
    if prefix.last() == Some(&b'\n') {
        prefix.pop();
    }
    let Some(status) = git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--renames",
            "--",
            ".",
        ],
    ) else {
        return HashMap::new();
    };
    parse(&status, &prefix)
}

fn parse(status: &[u8], prefix: &[u8]) -> HashMap<PathBuf, GitStatus> {
    let mut result = HashMap::new();
    let mut records = status.split(|byte| *byte == 0);
    while let Some(record) = records.next() {
        if record.len() < 4 || record[2] != b' ' {
            continue;
        }
        let xy = &record[..2];
        // With -z, a rename or copy has a second record containing the old path.
        if xy.contains(&b'R') || xy.contains(&b'C') {
            records.next();
        }
        let Some(path) = record[3..].strip_prefix(prefix) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let kind = match xy {
            b"??" => GitStatus::Untracked,
            b"DD" | b"AU" | b"UD" | b"UA" | b"DU" | b"AA" | b"UU" => GitStatus::Conflicted,
            _ if xy.contains(&b'D') => GitStatus::Deleted,
            _ if xy.contains(&b'R') => GitStatus::Renamed,
            _ if xy.contains(&b'A') || xy.contains(&b'C') => GitStatus::Added,
            _ if xy.contains(&b'M') || xy.contains(&b'T') => GitStatus::Modified,
            _ => continue,
        };
        let path = path_from_bytes(path);
        // Include the most significant descendant change for each directory.
        for path in path
            .ancestors()
            .take_while(|path| !path.as_os_str().is_empty())
        {
            result
                .entry(path.to_owned())
                .and_modify(|status| *status = kind.max(*status))
                .or_insert(kind);
        }
    }
    result
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_project_snapshot_includes_changes_and_untracked_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let run = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .current_dir(root)
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "commit.gpgsign=false"
                    ])
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        };
        run(&["init", "-q"]);
        std::fs::create_dir(root.join("project")).unwrap();
        std::fs::write(root.join("project/tracked"), "before").unwrap();
        run(&["add", "."]);
        run(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-qm",
            "initial",
        ]);
        std::fs::write(root.join("project/tracked"), "after").unwrap();
        std::fs::write(root.join("project/new file"), "new").unwrap();
        std::fs::write(root.join("outside"), "outside").unwrap();
        let status = snapshot(&root.join("project"));
        assert_eq!(status.len(), 2);
        assert_eq!(status.get(Path::new("tracked")), Some(&GitStatus::Modified));
        assert_eq!(
            status.get(Path::new("new file")),
            Some(&GitStatus::Untracked)
        );
    }

    #[test]
    fn parses_renames_and_conflicts() {
        let status = parse(
            b"R  project/new\0project/old\0UU project/conflict\0?? other\0",
            b"project/",
        );
        assert_eq!(status.len(), 2);
        assert_eq!(status.get(Path::new("new")), Some(&GitStatus::Renamed));
        assert_eq!(
            status.get(Path::new("conflict")),
            Some(&GitStatus::Conflicted)
        );
    }

    #[test]
    fn directories_show_the_highest_priority_change() {
        let status = parse(
            b"?? folder/new\0 M folder/edited\0UU folder/nested/conflict\0",
            b"",
        );
        assert_eq!(
            status.get(Path::new("folder")),
            Some(&GitStatus::Conflicted)
        );
        assert_eq!(
            status.get(Path::new("folder/nested")),
            Some(&GitStatus::Conflicted)
        );
        assert_eq!(
            status.get(Path::new("folder/edited")),
            Some(&GitStatus::Modified)
        );
        assert!(!status.contains_key(Path::new("")));
    }

    #[test]
    fn non_repository_is_empty() {
        let temp = tempfile::tempdir().unwrap();
        assert!(snapshot(temp.path()).is_empty());
    }
}
