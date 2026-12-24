use super::UserStore;
use crate::build::{BuildRecord, BuildSettings, BuildStatus};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};
use std::{
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

impl UserStore {
    pub(crate) fn build_settings(&self) -> Result<BuildSettings> {
        let value: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM preferences WHERE key = 'build_settings'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }

    pub(crate) fn save_build_settings(&self, settings: &BuildSettings) -> Result<()> {
        self.0.execute(
            "INSERT INTO preferences VALUES ('build_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [serde_json::to_string(settings)?],
        )?;
        Ok(())
    }

    pub(crate) fn log_path(&self, id: i64) -> Result<PathBuf> {
        ensure!(id > 0, "invalid build ID");
        let directory = self
            .1
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("build-logs");
        fs::create_dir_all(&directory)?;
        Ok(directory.join(format!("{id}.log")))
    }

    pub(crate) fn read_log(&self, id: i64) -> Result<String> {
        fs::read_to_string(self.log_path(id)?).context("Reading retained build log")
    }

    pub(crate) fn begin_build(&self, project: &Path, record: &BuildRecord) -> Result<i64> {
        self.0.execute(
            "INSERT INTO builds(project, record) VALUES (?1, ?2)",
            params![
                project.as_os_str().as_bytes(),
                serde_json::to_string(record)?
            ],
        )?;
        Ok(self.0.last_insert_rowid())
    }

    /// Transfer ownership of only the outputs published by this successful build.
    pub(crate) fn finish_build(&self, project: &Path, record: &BuildRecord) -> Result<()> {
        let transaction = self.0.unchecked_transaction()?;
        let rows = {
            let mut query = transaction
                .prepare("SELECT id, record FROM builds WHERE project = ?1 AND id != ?2")?;
            query
                .query_map(params![project.as_os_str().as_bytes(), record.id], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if record.status == BuildStatus::Success && !record.artifacts.is_empty() {
            for (id, json) in rows {
                let mut old: BuildRecord = serde_json::from_str(&json)?;
                let before = old.artifacts.len();
                old.artifacts
                    .retain(|path| !record.artifacts.contains(path));
                if before != old.artifacts.len() {
                    transaction.execute(
                        "UPDATE builds SET record = ?1 WHERE id = ?2",
                        params![serde_json::to_string(&old)?, id],
                    )?;
                }
            }
        }
        transaction.execute(
            "UPDATE builds SET record = ?1 WHERE id = ?2",
            params![serde_json::to_string(record)?, record.id],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// A project lock is held when reopening, so unfinished jobs from a previous
    /// process cannot still be owned by this Studio session.
    pub(crate) fn recover_build_history(&self, project: &Path) -> Result<Vec<BuildRecord>> {
        for mut record in self.build_history(project)? {
            if record.status == BuildStatus::Running {
                record.status = BuildStatus::Failed;
                self.finish_build(project, &record)?;
            }
        }
        self.build_history(project)
    }

    pub(crate) fn build_history(&self, project: &Path) -> Result<Vec<BuildRecord>> {
        let mut query = self
            .0
            .prepare("SELECT id, record FROM builds WHERE project = ?1 ORDER BY id DESC")?;
        let rows = query.query_map([project.as_os_str().as_bytes()], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (id, json) = row?;
            let mut record: BuildRecord = serde_json::from_str(&json)?;
            record.id = id;
            Ok(record)
        })
        .collect()
    }

    pub(crate) fn prune_logs(&self, limit: usize) -> Result<()> {
        let mut query = self
            .0
            .prepare("SELECT id, record FROM builds ORDER BY id DESC")?;
        let rows = query.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut completed = 0;
        for row in rows {
            let (id, json) = row?;
            let record: BuildRecord = serde_json::from_str(&json)?;
            if record.status == BuildStatus::Running {
                continue;
            }
            completed += 1;
            if completed > limit {
                match fs::remove_file(self.log_path(id)?) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
        Ok(())
    }
}
