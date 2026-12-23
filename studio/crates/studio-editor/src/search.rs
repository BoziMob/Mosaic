use crate::{DiskVersion, MAX_TEXT_BYTES};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Arc};
use studio_core::ProjectFiles;

const DISPLAYED_ROWS: usize = 1000;

pub struct SearchMatch {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
    pub preview: String,
}

pub struct SearchResults {
    query: String,
    pub matches: usize,
    pub rows: Vec<SearchMatch>,
    files: Vec<(PathBuf, Arc<str>, Option<DiskVersion>)>,
}

pub struct Replacement {
    pub path: PathBuf,
    pub original: Option<DiskVersion>,
    pub before: Arc<str>,
    pub text: String,
}

impl SearchResults {
    pub fn editable_files(&self) -> usize {
        self.files.len()
    }

    pub fn replacements(&self, replacement: &str) -> Result<Vec<Replacement>> {
        if self.query == replacement {
            return Ok(Vec::new());
        }
        ensure!(
            !replacement.as_bytes().contains(&0),
            "Replacement is not plain text"
        );
        self.files
            .iter()
            .map(|(path, text, original)| {
                let matches = text.matches(&self.query).count();
                let remaining = text.len() - matches * self.query.len();
                let updated_size =
                    remaining.saturating_add(matches.saturating_mul(replacement.len()));
                ensure!(
                    updated_size <= MAX_TEXT_BYTES,
                    "Replacement would make {} exceed the 1 MiB source editor limit",
                    path.display()
                );
                Ok(Replacement {
                    path: path.clone(),
                    original: original.clone(),
                    before: text.clone(),
                    text: text.replace(&self.query, replacement),
                })
            })
            .collect()
    }

    fn scan(
        &mut self,
        path: PathBuf,
        text: Arc<str>,
        original: Option<DiskVersion>,
        editable: bool,
    ) {
        let start = self.matches;
        for (line, text) in text.lines().enumerate() {
            for (offset, _) in text.match_indices(&self.query) {
                self.matches += 1;
                if self.rows.len() < DISPLAYED_ROWS {
                    self.rows.push(SearchMatch {
                        path: path.clone(),
                        line: line + 1,
                        column: text[..offset].chars().count(),
                        preview: text.trim().chars().take(140).collect(),
                    });
                }
            }
        }
        if editable && self.matches > start {
            self.files.push((path, text, original));
        }
    }
}

pub fn search(
    policy: &ProjectFiles,
    query: String,
    mut drafts: BTreeMap<PathBuf, Arc<str>>,
) -> Result<SearchResults> {
    let mut result = SearchResults {
        query,
        matches: 0,
        rows: Vec::new(),
        files: Vec::new(),
    };
    if result.query.is_empty() {
        return Ok(result);
    }
    let mut paths = vec![PathBuf::new()];
    while let Some(relative) = paths.pop() {
        for entry in fs::read_dir(policy.root().join(&relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            if policy.is_internal(&path) {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                paths.push(path);
            } else if kind.is_file() {
                let editable = policy.edit_path(&path).is_ok();
                if let Some(text) = drafts.remove(&path) {
                    result.scan(path, text, None, editable);
                } else if let Ok(absolute) = policy.read_path(&path)
                    && let Ok(DiskVersion::Text(text)) = DiskVersion::read(&absolute)
                {
                    result.scan(path, text.clone(), Some(DiskVersion::Text(text)), editable);
                }
            }
        }
    }
    for (path, text) in drafts {
        let editable = policy.edit_path(&path).is_ok();
        result.scan(path, text, None, editable);
    }
    result
        .rows
        .sort_by(|a, b| (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column)));
    result.files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_cannot_expand_a_draft_past_the_editor_limit() {
        let text: Arc<str> = "a".repeat(MAX_TEXT_BYTES / 2).into();
        let results = SearchResults {
            query: "a".into(),
            matches: text.len(),
            rows: Vec::new(),
            files: vec![(PathBuf::from("source.txt"), text, None)],
        };
        assert!(results.replacements("aaa").is_err());
        assert_eq!(results.replacements("").unwrap()[0].text, "");
    }
}
