//! Source buffers, literal project search, highlighting, and checked file saves.

mod highlight;
mod search;

pub use highlight::{Token, grammar_notices, highlight};
pub use search::{Replacement, SearchResults, search};

use anyhow::{Result, ensure};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

const MAX_TEXT_BYTES: usize = 1 << 20;
const HISTORY_LIMIT: usize = 64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiskVersion {
    Missing,
    Text(Arc<str>),
}

impl DiskVersion {
    pub fn read(path: &Path) -> Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::Missing),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_TEXT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(
            bytes.len() <= MAX_TEXT_BYTES,
            "File exceeds the 1 MiB source editor limit"
        );
        ensure!(!bytes.contains(&0), "File is not plain text");
        Ok(Self::Text(String::from_utf8(bytes)?.into()))
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Missing => "",
            Self::Text(text) => text,
        }
    }
}

pub struct Document {
    saved: DiskVersion,
    text: String,
    undo: Vec<String>,
    redo: Vec<String>,
}

impl Document {
    pub fn new(saved: DiskVersion) -> Self {
        Self {
            text: saved.text().to_owned(),
            saved,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn saved(&self) -> &DiskVersion {
        &self.saved
    }

    pub fn mark_saved(&mut self, saved: DiskVersion) {
        self.saved = saved;
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved.text()
    }

    pub fn edit(&mut self, edit: impl FnOnce(&mut String)) {
        let before = self.text.clone();
        edit(&mut self.text);
        if self.text != before {
            if self.undo.len() == HISTORY_LIMIT {
                self.undo.remove(0);
            }
            self.undo.push(before);
            self.redo.clear();
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.text, previous));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.text, next));
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved,
    Changed(DiskVersion),
}

/// The path resolver rechecks permissions and path containment before writing and
/// again before committing. Compare the actual bytes, including for an explicit
/// overwrite of a version the user has already seen.
pub fn save(
    resolve: impl Fn() -> Result<PathBuf>,
    expected: &DiskVersion,
    text: &str,
) -> Result<SaveOutcome> {
    ensure!(
        text.len() <= MAX_TEXT_BYTES,
        "Draft exceeds the 1 MiB source editor limit"
    );
    ensure!(!text.as_bytes().contains(&0), "Draft is not plain text");
    let path = resolve()?;
    let current = DiskVersion::read(&path)?;
    if &current != expected {
        return Ok(SaveOutcome::Changed(current));
    }

    let mut staged = tempfile::NamedTempFile::new_in(path.parent().expect("source parent"))?;
    staged.write_all(text.as_bytes())?;
    if matches!(expected, DiskVersion::Text(_)) {
        match fs::metadata(&path) {
            Ok(metadata) => staged.as_file().set_permissions(metadata.permissions())?,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(SaveOutcome::Changed(DiskVersion::Missing));
            }
            Err(error) => return Err(error.into()),
        }
    }
    staged.as_file().sync_all()?;
    ensure!(resolve()? == path, "Source path has moved");
    let current = DiskVersion::read(&path)?;
    if &current != expected {
        return Ok(SaveOutcome::Changed(current));
    }
    if matches!(expected, DiskVersion::Missing) {
        match staged.persist_noclobber(&path) {
            Ok(_) => {}
            Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
                return Ok(SaveOutcome::Changed(DiskVersion::read(&resolve()?)?));
            }
            Err(error) => return Err(error.into()),
        }
    } else {
        staged.persist(&path)?;
    }
    Ok(SaveOutcome::Saved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_after_saving_remains_dirty_and_undo_returns_to_saved_text() {
        let mut document = Document::new(DiskVersion::Text("old".into()));
        document.edit(|text| text.push_str(" and new"));
        let saved = DiskVersion::Text(document.text().into());
        document.edit(|text| text.push('!'));
        document.mark_saved(saved);
        assert!(document.is_dirty());
        document.undo();
        assert!(!document.is_dirty());
        document.redo();
        assert_eq!(document.text(), "old and new!");
        document.undo();
        document.edit(|text| text.push('?'));
        assert!(!document.can_redo());
    }

    #[test]
    fn save_checks_again_after_staging_and_overwrite_only_accepts_observed_version() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config");
        fs::write(&path, "old").unwrap();
        let original = DiskVersion::read(&path).unwrap();
        let checks = std::cell::Cell::new(0);
        let result = save(
            || {
                checks.set(checks.get() + 1);
                if checks.get() == 2 {
                    fs::write(&path, "external").unwrap();
                }
                Ok(path.clone())
            },
            &original,
            "draft",
        )
        .unwrap();
        let SaveOutcome::Changed(observed) = result else {
            panic!("a concurrent change was ignored");
        };
        assert_eq!(observed.text(), "external");
        fs::write(&path, "updated externally").unwrap();
        assert!(matches!(
            save(|| Ok(path.clone()), &observed, "draft").unwrap(),
            SaveOutcome::Changed(_)
        ));
        let latest = DiskVersion::read(&path).unwrap();
        assert_eq!(
            save(|| Ok(path.clone()), &latest, "draft").unwrap(),
            SaveOutcome::Saved
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "draft");
        let saved = DiskVersion::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(
            save(|| Ok(path.clone()), &saved, "new draft").unwrap(),
            SaveOutcome::Changed(DiskVersion::Missing)
        );
        assert!(!path.exists());
        assert_eq!(
            save(|| Ok(path.clone()), &DiskVersion::Missing, "new draft").unwrap(),
            SaveOutcome::Saved
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "new draft");
    }
}
