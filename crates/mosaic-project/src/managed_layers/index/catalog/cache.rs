use super::Catalog;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{BufWriter, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const VERSION: u32 = 1;
const MAX_AGE: u64 = 24 * 60 * 60;
const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
struct Entry<T> {
    version: u32,
    saved_at: u64,
    catalog: T,
}

fn cache_directory() -> Option<PathBuf> {
    let absolute_env = |name| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let base = if cfg!(target_os = "macos") {
        absolute_env("HOME")?.join("Library/Caches")
    } else if cfg!(windows) {
        absolute_env("LOCALAPPDATA")?
    } else {
        absolute_env("XDG_CACHE_HOME")
            .or_else(|| absolute_env("HOME").map(|home| home.join(".cache")))?
    };
    Some(base.join("mosaic/layer-index"))
}

fn read(path: &Path, release: &str, now: u64) -> Option<Catalog> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let entry: Entry<Catalog> = serde_json::from_slice(&bytes).ok()?;
    if entry.version != VERSION
        || entry.catalog.release != release
        || now.checked_sub(entry.saved_at)? >= MAX_AGE
    {
        return None;
    }
    Some(entry.catalog)
}

fn write(path: &Path, catalog: &Catalog, now: u64) -> Result<()> {
    let directory = path.parent().expect("cache file has a parent");
    fs::create_dir_all(directory)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    {
        let mut writer = BufWriter::new(&mut file);
        serde_json::to_writer(
            &mut writer,
            &Entry {
                version: VERSION,
                saved_at: now,
                catalog,
            },
        )?;
        writer.flush()?;
    }
    ensure!(
        file.as_file().metadata()?.len() <= MAX_BYTES,
        "catalog exceeds cache size limit"
    );
    file.flush()?;
    file.persist(path)?;
    Ok(())
}

pub(super) fn load(
    release: &str,
    refresh: bool,
    cancel: &dyn Fn() -> bool,
    fetch: impl FnOnce() -> Result<Catalog>,
) -> Result<Catalog> {
    let directory = cache_directory();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|time| time.as_secs());
    load_with(directory.as_deref(), now, release, refresh, cancel, fetch)
}

fn load_with(
    directory: Option<&Path>,
    now: Option<u64>,
    release: &str,
    refresh: bool,
    cancel: &dyn Fn() -> bool,
    fetch: impl FnOnce() -> Result<Catalog>,
) -> Result<Catalog> {
    ensure!(!cancel(), "Layer Index request cancelled");
    let path = directory.map(|directory| directory.join(format!("{release}.json")));
    if !refresh
        && let (Some(path), Some(now)) = (&path, now)
        && let Some(catalog) = read(path, release, now)
    {
        ensure!(!cancel(), "Layer Index request cancelled");
        return Ok(catalog);
    }
    let catalog = fetch()?;
    ensure!(!cancel(), "Layer Index request cancelled");
    ensure!(catalog.release == release, "unexpected Layer Index release");
    if let (Some(path), Some(now)) = (&path, now) {
        let _ = write(path, &catalog, now);
    }
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;
    use std::cell::Cell;

    fn catalog(release: &str) -> Catalog {
        serde_json::from_value(serde_json::json!({
            "release": release,
            "items": [{"id": 1, "name": "meta-test", "summary": "summary", "description": "full description", "vcs_url": "https://example.org/layer"}],
            "branches": [],
            "dependencies": []
        })).unwrap()
    }

    #[test]
    fn caches_per_release_until_expiry_and_forces_refresh() {
        let directory = tempfile::tempdir().unwrap();
        let calls = Cell::new(0);
        let load = |release, now, refresh| {
            load_with(
                Some(directory.path()),
                Some(now),
                release,
                refresh,
                &|| false,
                || {
                    calls.set(calls.get() + 1);
                    Ok(catalog(release))
                },
            )
            .unwrap()
        };
        assert_eq!(
            load("one", 100, false).description("meta-test"),
            Some("full description")
        );
        load("one", 101, false);
        assert_eq!(calls.get(), 1);
        load("two", 101, false);
        load("one", 102, true);
        assert_eq!(calls.get(), 3);
        load("one", 102 + MAX_AGE, false);
        assert_eq!(calls.get(), 4);
        load("one", 1, false);
        assert_eq!(calls.get(), 5);
    }

    #[test]
    fn invalid_cache_is_replaced_and_failed_refresh_preserves_previous_entry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("one.json");
        fs::write(&path, b"invalid json").unwrap();
        let loaded = load_with(
            Some(directory.path()),
            Some(100),
            "one",
            false,
            &|| false,
            || Ok(catalog("one")),
        )
        .unwrap();
        assert_eq!(loaded.description("meta-test"), Some("full description"));
        let before = fs::read(&path).unwrap();
        assert!(
            load_with(
                Some(directory.path()),
                Some(101),
                "one",
                true,
                &|| false,
                || bail!("offline")
            )
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::write(
            &path,
            serde_json::to_vec(&Entry {
                version: VERSION,
                saved_at: 100,
                catalog: catalog("two"),
            })
            .unwrap(),
        )
        .unwrap();
        assert!(read(&path, "one", 101).is_none());
        fs::write(
            &path,
            serde_json::to_vec(&Entry {
                version: VERSION + 1,
                saved_at: 100,
                catalog: catalog("one"),
            })
            .unwrap(),
        )
        .unwrap();
        assert!(read(&path, "one", 101).is_none());
    }

    #[test]
    fn cancellation_never_fetches_or_persists_and_cache_failure_is_optional() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            load_with(
                Some(directory.path()),
                Some(100),
                "one",
                false,
                &|| true,
                || panic!("cancelled fetch")
            )
            .is_err()
        );
        let cancelled = Cell::new(false);
        assert!(
            load_with(
                Some(directory.path()),
                Some(100),
                "one",
                false,
                &|| cancelled.get(),
                || {
                    cancelled.set(true);
                    Ok(catalog("one"))
                }
            )
            .is_err()
        );
        assert!(!directory.path().join("one.json").exists());
        let unavailable = directory.path().join("file");
        fs::write(&unavailable, b"not a directory").unwrap();
        assert!(
            load_with(
                Some(&unavailable),
                Some(100),
                "one",
                false,
                &|| false,
                || Ok(catalog("one"))
            )
            .is_ok()
        );
    }
}
