//! Per-user Studio settings and recent projects.

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

/// A logical key and its modifiers, stored independently of the UI toolkit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub mac_cmd: bool,
    #[serde(default)]
    pub command: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Preferences {
    pub theme: Theme,
    pub advanced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentProject {
    pub path: PathBuf,
    pub name: String,
    pub available: bool,
}

const MAX_RECENTS: i64 = 30;

pub struct UserStore(Connection, PathBuf);

mod builds;

impl UserStore {
    pub fn open_default() -> Result<Self> {
        let home = || absolute_env("HOME").context("HOME must specify an absolute directory");
        let data = if cfg!(target_os = "macos") {
            home()?.join("Library/Application Support")
        } else {
            match absolute_env("XDG_DATA_HOME") {
                Some(path) => path,
                None => home()?.join(".local/share"),
            }
        };
        Self::open(&data.join("mosaic-studio/studio.sqlite3"))
    }

    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("create Studio data directory {}", parent.display()))?;
        }
        let mut connection = Connection::open(path)
            .with_context(|| format!("open Studio database {}", path.display()))?;
        connection.busy_timeout(std::time::Duration::from_secs(2))?;
        let migration = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i32 = migration.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            version <= 3,
            "Studio database version {version} is unsupported"
        );
        if version == 0 {
            migration.execute_batch(
                "CREATE TABLE preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 CREATE TABLE recents (
                    id INTEGER PRIMARY KEY,
                    path BLOB NOT NULL UNIQUE,
                    name TEXT NOT NULL
                 );
                 PRAGMA user_version = 1;",
            )?;
        }
        if version < 2 {
            migration.execute_batch(
                "CREATE TABLE builds (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    project BLOB NOT NULL,
                    record TEXT NOT NULL
                 );
                 CREATE INDEX builds_project ON builds(project, id);
                 PRAGMA user_version = 2;",
            )?;
        }
        if version < 3 {
            migration.execute_batch(
                "ALTER TABLE builds ADD COLUMN remote_log TEXT;
                 CREATE TABLE build_locations (project BLOB PRIMARY KEY, host TEXT NOT NULL);
                 PRAGMA user_version = 3;",
            )?;
        }
        migration.commit()?;
        Ok(Self(connection, path.to_owned()))
    }

    pub fn preferences(&self) -> Result<Preferences> {
        let theme: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM preferences WHERE key = 'theme'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let advanced: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM preferences WHERE key = 'advanced'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(Preferences {
            advanced: advanced.as_deref() == Some("true"),
            theme: match theme.as_deref() {
                Some("light") => Theme::Light,
                Some("dark") => Theme::Dark,
                _ => Theme::System,
            },
        })
    }

    pub fn save_preferences(&self, preferences: &Preferences) -> Result<()> {
        let theme = match preferences.theme {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::System => "system",
        };
        self.0.execute(
            "INSERT INTO preferences VALUES ('theme', ?1), ('advanced', ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![theme, preferences.advanced.to_string()],
        )?;
        Ok(())
    }

    pub fn reset_preferences(&self) -> Result<()> {
        self.0.execute("DELETE FROM preferences", [])?;
        Ok(())
    }

    /// Load user overrides. Missing entries use the built-in shortcuts.
    pub fn shortcut_overrides(&self) -> Result<BTreeMap<String, Vec<Shortcut>>> {
        read_shortcut_overrides(&self.0)
    }

    /// Save only if another Studio instance has not changed the overrides.
    /// Returns the current overrides when the expected value is stale.
    pub fn save_shortcut_overrides(
        &mut self,
        expected: &BTreeMap<String, Vec<Shortcut>>,
        overrides: &BTreeMap<String, Vec<Shortcut>>,
    ) -> Result<Option<BTreeMap<String, Vec<Shortcut>>>> {
        let value = serde_json::to_string(overrides)?;
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = read_shortcut_overrides(&transaction)?;
        if &current != expected {
            return Ok(Some(current));
        }
        transaction.execute(
            "INSERT INTO preferences VALUES ('shortcut_overrides', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [value],
        )?;
        transaction.commit()?;
        Ok(None)
    }

    pub fn recents(&self) -> Result<Vec<RecentProject>> {
        let mut statement = self
            .0
            .prepare("SELECT path, name FROM recents ORDER BY id DESC")?;
        Ok(statement
            .query_map([], |row| {
                let path: Vec<u8> = row.get(0)?;
                let path = PathBuf::from(OsStr::from_bytes(&path));
                Ok(RecentProject {
                    available: path.is_file(),
                    path,
                    name: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Update recent history after a project successfully opens.
    /// Replace a relocated entry in the same transaction.
    pub fn record_open(&self, recent: &RecentProject, relocated_from: Option<&Path>) -> Result<()> {
        ensure!(
            recent.path.is_absolute(),
            "recent project path must be absolute"
        );
        let transaction = self.0.unchecked_transaction()?;
        if let Some(old) = relocated_from {
            transaction.execute(
                "DELETE FROM recents WHERE path = ?1",
                [old.as_os_str().as_bytes()],
            )?;
        }
        transaction.execute(
            "INSERT OR REPLACE INTO recents (path, name) VALUES (?1, ?2)",
            params![recent.path.as_os_str().as_bytes(), recent.name],
        )?;
        transaction.execute(
            "DELETE FROM recents WHERE id IN (
                SELECT id FROM recents ORDER BY id DESC LIMIT -1 OFFSET ?1
             )",
            [MAX_RECENTS],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Remove only the recent entry matching this path.
    pub fn remove_recent(&self, path: &Path) -> Result<()> {
        self.0.execute(
            "DELETE FROM recents WHERE path = ?1",
            [path.as_os_str().as_bytes()],
        )?;
        Ok(())
    }

    pub fn clear_recents(&self) -> Result<()> {
        self.0.execute("DELETE FROM recents", [])?;
        Ok(())
    }
}

fn read_shortcut_overrides(connection: &Connection) -> Result<BTreeMap<String, Vec<Shortcut>>> {
    let value: Option<String> = connection
        .query_row(
            "SELECT value FROM preferences WHERE key = 'shortcut_overrides'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match value {
        Some(value) => serde_json::from_str(&value).context("read shortcut overrides"),
        None => Ok(BTreeMap::new()),
    }
}

fn absolute_env(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

impl UserStore {
    /// Load the saved non-secret device connection, if configured.
    pub fn device_config(&self) -> Result<Option<crate::device::DeviceConfig>> {
        let value: Option<String> = self
            .0
            .query_row(
                "SELECT value FROM preferences WHERE key = 'device_config'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        value
            .map(|value| serde_json::from_str(&value).context("Read device settings"))
            .transpose()
    }

    /// Store connection metadata only. SSH key material is never copied.
    pub fn save_device_config(&self, config: &crate::device::DeviceConfig) -> Result<()> {
        self.0.execute(
            "INSERT INTO preferences VALUES ('device_config', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [serde_json::to_string(config)?],
        )?;
        Ok(())
    }
}
