use std::{collections::BTreeMap, fs, path::Path, sync::LazyLock};

use regex::Regex;
use toml::Value;

use crate::Crate;

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A[A-Za-z0-9][A-Za-z0-9_-]*\z").unwrap());
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?(?:\+[A-Za-z0-9.-]+)?\z").unwrap()
});
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

pub(crate) fn load(path: &Path) -> Result<Vec<Crate>, String> {
    let contents = fs::read_to_string(path).map_err(|error| format!("Cargo.lock: {error}"))?;
    let lock =
        toml::from_str::<toml::Table>(&contents).map_err(|error| format!("Cargo.lock: {error}"))?;
    let packages = lock
        .get("package")
        .and_then(Value::as_array)
        .filter(|packages| !packages.is_empty())
        .ok_or("Cargo.lock: expected a nonempty package array")?;
    let mut crates = BTreeMap::new();
    for (index, package) in packages.iter().enumerate() {
        let field = format!("Cargo.lock: package[{index}]");
        let package = package
            .as_table()
            .ok_or_else(|| format!("{field}: expected a package table"))?;
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| NAME.is_match(name))
            .ok_or_else(|| format!("{field}.name: invalid crate name for recipe serialization"))?;
        let version = package
            .get("version")
            .and_then(Value::as_str)
            .filter(|version| VERSION.is_match(version))
            .ok_or_else(|| {
                format!("{field}.version: invalid crate version for recipe serialization")
            })?;
        let checksum = package.get("checksum");
        let Some(source) = package.get("source") else {
            if checksum.is_some() {
                return Err(format!(
                    "{field}.checksum: local packages must not have a registry checksum"
                ));
            }
            continue;
        };
        if source.as_str() != Some(CRATES_IO) {
            return Err(format!(
                "{field}.source: only crates.io registry dependencies are supported"
            ));
        }
        let checksum = checksum
            .and_then(Value::as_str)
            .filter(|text| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or_else(|| format!("{field}.checksum: expected a SHA-256 checksum"))?
            .to_ascii_lowercase();
        if let Some(previous) = crates.insert((name, version), checksum.clone())
            && previous != checksum
        {
            return Err(format!("{field}: conflicting duplicate package"));
        }
    }
    Ok(crates
        .into_iter()
        .map(|((name, version), checksum)| Crate {
            name: name.to_owned(),
            version: version.to_owned(),
            checksum,
        })
        .collect())
}
