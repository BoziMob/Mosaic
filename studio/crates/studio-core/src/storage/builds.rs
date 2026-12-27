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

    fn log_directory(&self) -> PathBuf {
        self.1
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("build-logs")
    }

    pub(crate) fn log_path(&self, id: i64) -> Result<PathBuf> {
        ensure!(id > 0, "invalid build ID");
        let directory = self.log_directory();
        fs::create_dir_all(&directory)?;
        Ok(directory.join(format!("{id}.log")))
    }

    pub(crate) fn read_log(&self, id: i64) -> Result<String> {
        let remote_log: Option<String> =
            self.0
                .query_row("SELECT remote_log FROM builds WHERE id = ?1", [id], |row| {
                    row.get(0)
                })?;
        if let Some(log) = remote_log {
            return Ok(log);
        }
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

    pub(crate) fn build_location(&self, project: &Path) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT host FROM build_locations WHERE project = ?1",
                [project.as_os_str().as_bytes()],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub(crate) fn set_build_location(&self, project: &Path, host: Option<&str>) -> Result<()> {
        let project = project.as_os_str().as_bytes();
        if let Some(host) = host {
            self.0.execute(
                "INSERT INTO build_locations VALUES (?1, ?2)
                 ON CONFLICT(project) DO UPDATE SET host = excluded.host",
                params![project, host],
            )?;
        } else {
            self.0
                .execute("DELETE FROM build_locations WHERE project = ?1", [project])?;
        }
        Ok(())
    }

    // Save the cursor and its corresponding retained text in the same transaction.
    pub(crate) fn checkpoint_remote_build(&self, record: &BuildRecord, log: &str) -> Result<()> {
        self.0.execute(
            "UPDATE builds SET record = ?1, remote_log = ?2 WHERE id = ?3",
            params![serde_json::to_string(record)?, log, record.id],
        )?;
        Ok(())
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
            if record.status == BuildStatus::Running && record.remote.is_none() {
                record.status = BuildStatus::Failed;
                self.finish_build(project, &record)?;
            }
        }
        self.build_history(project)
    }

    pub(crate) fn build_history(&self, project: &Path) -> Result<Vec<BuildRecord>> {
        let logs = self.log_directory();
        let mut query = self
            .0
            .prepare("SELECT id, record, remote_log IS NOT NULL FROM builds WHERE project = ?1 ORDER BY id DESC")?;
        let rows = query.query_map([project.as_os_str().as_bytes()], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })?;
        rows.map(|row| {
            let (id, json, remote_log) = row?;
            let mut record: BuildRecord = serde_json::from_str(&json)?;
            record.id = id;
            record.has_log = remote_log || logs.join(format!("{id}.log")).is_file();
            Ok(record)
        })
        .collect()
    }

    pub(crate) fn clear_build_logs(&self, history: &mut [BuildRecord]) -> Option<String> {
        let mut failure = None;
        for record in history
            .iter_mut()
            .filter(|record| record.status != BuildStatus::Running)
        {
            match self.remove_log(record.id) {
                Ok(()) => record.has_log = false,
                Err(error) if failure.is_none() => failure = Some(format!("{error:#}")),
                Err(_) => {}
            }
        }
        failure
    }

    fn remove_log(&self, id: i64) -> Result<()> {
        self.0
            .execute("UPDATE builds SET remote_log = NULL WHERE id = ?1", [id])?;
        let path = self.log_directory().join(format!("{id}.log"));
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| format!("Removing build log {id}")),
        }
    }

    pub(crate) fn prune_logs(&self, limit: usize) -> Result<()> {
        let mut query = self
            .0
            .prepare("SELECT id, record FROM builds ORDER BY id DESC")?;
        let rows = query.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut completed = 0;
        let mut expired = Vec::new();
        for row in rows {
            let (id, json) = row?;
            let record: BuildRecord = serde_json::from_str(&json)?;
            if record.status == BuildStatus::Running {
                continue;
            }
            completed += 1;
            if completed > limit {
                expired.push(id);
            }
        }
        drop(query);
        for id in expired {
            self.remove_log(id)?;
        }
        Ok(())
    }
}
