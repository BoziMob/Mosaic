use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;
use serde_json::{Map, Value};

use crate::{
    Application, BuildSystem, Manifest, Profile, Service, ServiceRef, Start, UiToolkit, cargo_lock,
};

type Validation<T> = Result<T, String>;

pub(crate) const ID_PATTERN: &str = "[a-z0-9][a-z0-9-]*";
pub(crate) const VERSION_PATTERN: &str = "[0-9][A-Za-z0-9.+~]*";
pub(crate) const EXECUTABLE_PATTERN: &str = "[A-Za-z0-9][A-Za-z0-9._+-]*";
pub(crate) const DEPENDENCY_PATTERN: &str = "[a-z0-9][a-z0-9.+-]*";
pub(crate) const UNIT_PATTERN: &str = "[A-Za-z0-9_.@:+-]+";
pub(crate) const SCHEMA_VERSION: u64 = 1;

fn anchored(pattern: &str) -> Regex {
    Regex::new(&format!(r"\A{pattern}\z")).unwrap()
}

static ID: LazyLock<Regex> = LazyLock::new(|| anchored(ID_PATTERN));
static VERSION: LazyLock<Regex> = LazyLock::new(|| anchored(VERSION_PATTERN));
static EXECUTABLE: LazyLock<Regex> = LazyLock::new(|| anchored(EXECUTABLE_PATTERN));
static DEPENDENCY: LazyLock<Regex> = LazyLock::new(|| anchored(DEPENDENCY_PATTERN));
static UNIT: LazyLock<Regex> = LazyLock::new(|| anchored(UNIT_PATTERN));
static UNIT_IDENTITY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*(User|DynamicUser)[ \t]*=").unwrap());

pub(crate) fn manifest(path: &Path, data: &Value) -> Validation<Manifest> {
    let bundle = path.parent().expect("canonical manifest file has a parent");
    let mut object = Object::new(data, "manifest".into())?;
    let schema_version = object.required("schema_version", |value| {
        value
            .as_u64()
            .filter(|&version| version == 1 || version == 2)
            .ok_or("expected schema version 1 or 2".into())
    })?;
    let id = object.required("id", |value| pattern(value, &ID, "invalid identifier"))?;
    let name = object.required("name", text_owned)?;
    let version = object.required("version", |value| {
        pattern(value, &VERSION, "invalid version")
    })?;
    let enabled = object.required("enabled", boolean)?;
    let include_in_prod = object.required("include_in_prod", boolean)?;
    let license = object.required("license", text_owned)?;
    let license_file = object.required("license_file", |value| {
        bundle_path(bundle, value, Path::is_file, "file")
    })?;
    let (app, draft, service_refs) = if schema_version == 1 {
        (
            Some(application(bundle, object.take_required("app")?)?),
            false,
            Vec::new(),
        )
    } else {
        let app = object
            .optional("app", |value| {
                if value.is_null() {
                    Ok(None)
                } else {
                    application(bundle, value).map(Some)
                }
            })?
            .flatten();
        let draft = object.optional("draft", boolean)?.unwrap_or(false);
        let refs = object
            .optional("service_refs", |value| {
                list(value, |entry| {
                    let mut reference = Object::new(entry, "service reference".into())?;
                    let bundle =
                        reference.required("bundle", |v| pattern(v, &ID, "invalid identifier"))?;
                    let service =
                        reference.required("service", |v| pattern(v, &ID, "invalid identifier"))?;
                    reference.finish()?;
                    Ok(ServiceRef { bundle, service })
                })
            })?
            .unwrap_or_default();
        let unique: BTreeSet<_> = refs.iter().collect();
        if unique.len() != refs.len() {
            return Err("manifest.service_refs: duplicate reference".into());
        }
        (app, draft, refs)
    };
    let services = object
        .optional("services", array)?
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(index, value)| service(bundle, value, index, schema_version))
        .collect::<Validation<Vec<_>>>()?;
    let profiles = object.optional("profiles", profiles)?.unwrap_or_default();
    object.finish()?;
    if schema_version == 2 {
        let empty = app.is_none() && services.is_empty();
        if draft != empty || (draft && !service_refs.is_empty()) {
            return Err("manifest.draft: only empty bundles must be marked as drafts".into());
        }
    }

    let mut ids = BTreeSet::new();
    let mut units = BTreeSet::new();
    for (index, service) in services.iter().enumerate() {
        if !ids.insert(service.id()) {
            return Err(format!(
                "manifest.services[{index}].id: duplicate service ID"
            ));
        }
        for unit in service.unit() {
            if !units.insert(unit_name(unit)) {
                return Err(format!(
                    "manifest.services[{index}].unit: duplicate unit filename"
                ));
            }
        }
    }
    Ok(Manifest {
        raw: data.clone(),
        manifest_path: path.to_owned(),
        schema_version,
        id,
        name,
        version,
        enabled,
        include_in_prod,
        license,
        license_file,
        app,
        draft,
        service_refs,
        services,
        profiles,
    })
}

fn application(bundle: &Path, data: &Value) -> Validation<Application> {
    let mut object = Object::new(data, "manifest.app".into())?;
    let source_dir = object.required("source_dir", |value| {
        let path = bundle_path(bundle, value, Path::is_dir, "directory")?;
        check_build_file(bundle, &path.join("CMakeLists.txt"))?;
        Ok(path)
    })?;
    let build_dependencies = dependencies(&mut object, "build_dependencies")?;
    let runtime_dependencies = dependencies(&mut object, "runtime_dependencies")?;
    let ui_toolkit = object.required("ui_toolkit", |value| match value.as_str() {
        Some("widgets") => Ok(UiToolkit::Widgets),
        Some("quick") => Ok(UiToolkit::Quick),
        _ => Err("expected widgets or quick".into()),
    })?;
    let executable = object.required("executable", |value| {
        pattern(value, &EXECUTABLE, "invalid executable")
    })?;
    let arguments = object
        .optional("arguments", |value| {
            list(value, |argument| {
                let argument = string(argument)?;
                if argument.contains('\0') {
                    return Err("NUL characters are not allowed".into());
                }
                Ok(argument.to_owned())
            })
        })?
        .unwrap_or_default();
    object.finish()?;
    Ok(Application {
        source_dir,
        ui_toolkit,
        executable,
        arguments,
        build_dependencies,
        runtime_dependencies,
    })
}

fn service(bundle: &Path, data: &Value, index: usize, version: u64) -> Validation<Service> {
    let field = format!("manifest.services[{index}]");
    let mut object = Object::new(data, field.clone())?;
    let source_dir = object.required("source_dir", |value| {
        bundle_path(bundle, value, Path::is_dir, "directory")
    })?;
    let build_dependencies = dependencies(&mut object, "build_dependencies")?;
    let runtime_dependencies = dependencies(&mut object, "runtime_dependencies")?;
    let id = object.required("id", |value| pattern(value, &ID, "invalid identifier"))?;
    let unit = object.required("unit", |value| {
        let entries = if value.is_string() {
            std::slice::from_ref(value)
        } else {
            array(value)?
        };
        if entries.is_empty() {
            return Err("expected at least one unit filename".into());
        }
        map_entries(entries, |entry| {
            let path = bundle_path(bundle, entry, Path::is_file, "file")?;
            if !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| UNIT.is_match(name))
            {
                return Err("invalid unit filename".into());
            }
            Ok(path)
        })
    })?;
    let start = object.required("start", |value| match value.as_str() {
        Some("boot") => Ok(Start::Boot),
        _ => Err("expected boot".into()),
    })?;
    let qt = object.optional("qt", boolean)?.unwrap_or_default();
    let notifications = object
        .optional("notifications", boolean)?
        .unwrap_or_default();
    let declared_system = if version == 2 {
        object.optional("build_system", |value| match value.as_str() {
            Some("cmake") => Ok(BuildSystem::Cmake),
            Some("cargo") => Ok(BuildSystem::Cargo),
            Some("python") => Ok(BuildSystem::Python),
            _ => Err("expected cmake, cargo or python".into()),
        })?
    } else {
        None
    };
    object.finish()?;

    let (build_system, crates) = build_system(bundle, &source_dir, qt, version)
        .map_err(|error| format!("{field}.source_dir: {error}"))?;
    if declared_system.is_some_and(|system| system != build_system) {
        return Err(format!("{field}.build_system: does not match source files"));
    }
    if notifications {
        check_notification_units(&unit).map_err(|error| format!("{field}.{error}"))?;
    }
    Ok(Service {
        source_dir,
        build_dependencies,
        runtime_dependencies,
        id,
        unit,
        start,
        qt,
        notifications,
        build_system,
        crates,
    })
}

fn build_system(
    bundle: &Path,
    source: &Path,
    qt: bool,
    version: u64,
) -> Validation<(BuildSystem, Vec<crate::Crate>)> {
    let cmake = source.join("CMakeLists.txt");
    let cargo = source.join("Cargo.toml");
    let lock = source.join("Cargo.lock");
    let python = source.join("pyproject.toml");
    if version == 2 && python.is_file() {
        if cmake.is_file() || cargo.is_file() || qt {
            return Err("Python services cannot use CMake, Cargo or Qt".into());
        }
        check_build_file(bundle, &python)?;
        return Ok((BuildSystem::Python, Vec::new()));
    }
    match (cmake.is_file(), cargo.is_file()) {
        (true, false) => {
            check_build_file(bundle, &cmake)?;
            Ok((BuildSystem::Cmake, Vec::new()))
        }
        (false, true) => {
            if qt {
                return Err("qt: requires a CMake service".into());
            }
            check_build_file(bundle, &cargo)?;
            check_build_file(bundle, &lock)?;
            cargo_lock::load(&lock).map(|crates| (BuildSystem::Cargo, crates))
        }
        _ => Err("require exactly one of CMakeLists.txt or Cargo.toml".into()),
    }
}

fn check_build_file(bundle: &Path, path: &Path) -> Validation<()> {
    let filename = path
        .file_name()
        .expect("build file has a name")
        .to_string_lossy();
    let resolved = match fs::canonicalize(path) {
        Ok(resolved) => resolved,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("missing {filename}"));
        }
        Err(error) => return Err(format!("{filename}: {error}")),
    };
    if !resolved.starts_with(bundle) {
        return Err(format!(
            "{filename}: path must stay inside the application bundle"
        ));
    }
    if !resolved.is_file() {
        return Err(format!("missing {filename}"));
    }
    Ok(())
}

fn check_notification_units(units: &[PathBuf]) -> Validation<()> {
    let mut units = units
        .iter()
        .filter(|unit| unit.extension().is_some_and(|ext| ext == "service"))
        .peekable();
    if units.peek().is_none() {
        return Err("notifications: requires at least one .service unit".into());
    }
    for unit in units {
        let name = unit_name(unit);
        let contents = fs::read_to_string(unit)
            .map_err(|error| format!("unit: cannot read {name}: {error}"))?;
        // Python's text reader treats all three line-ending forms as newlines.
        let contents = contents.replace('\r', "\n");
        if let Some(identity) = UNIT_IDENTITY.captures(&contents) {
            return Err(format!(
                "notifications: leave {}= unset in {name}",
                &identity[1]
            ));
        }
    }
    Ok(())
}

pub(crate) fn unit_name(unit: &Path) -> &str {
    unit.file_name()
        .and_then(|name| name.to_str())
        .expect("validated unit filename")
}

fn profiles(value: &Value) -> Validation<BTreeMap<String, Profile>> {
    let profiles = value.as_object().ok_or("expected an object")?;
    profiles
        .iter()
        .map(|(key, value)| {
            let field = format!(".{key}");
            if key != "dev" && key != "prod" {
                return Err(format!("{field}: expected dev or prod"));
            }
            let mut object = Object::new(value, field)?;
            let settings = object.required("settings", |value| {
                value
                    .as_object()
                    .cloned()
                    .ok_or("expected an object".into())
            })?;
            object.finish()?;
            Ok((key.clone(), Profile { settings }))
        })
        .collect()
}

fn bundle_path(
    bundle: &Path,
    value: &Value,
    kind: fn(&Path) -> bool,
    kind_name: &str,
) -> Validation<PathBuf> {
    let value = value
        .as_str()
        .ok_or("expected a bundle-relative path string")?;
    let relative = Path::new(check_text(value)?);
    if relative.is_absolute() {
        return Err("expected a bundle-relative path".into());
    }
    let path = fs::canonicalize(bundle.join(relative)).map_err(|error| error.to_string())?;
    if !path.starts_with(bundle) {
        return Err("path must stay inside the application bundle".into());
    }
    if !kind(&path) {
        return Err(format!("expected a {kind_name}"));
    }
    Ok(path)
}

fn check_text(value: &str) -> Validation<&str> {
    if value.trim().is_empty() {
        return Err("expected a nonempty string".into());
    }
    if value.bytes().any(|byte| byte.is_ascii_control()) {
        return Err("control characters are not allowed".into());
    }
    Ok(value)
}

fn string(value: &Value) -> Validation<&str> {
    value.as_str().ok_or("expected a string".into())
}

fn text_owned(value: &Value) -> Validation<String> {
    Ok(check_text(string(value)?)?.to_owned())
}

fn pattern(value: &Value, regex: &Regex, error: &str) -> Validation<String> {
    let text = check_text(string(value)?)?;
    if !regex.is_match(text) {
        return Err(error.into());
    }
    Ok(text.to_owned())
}

fn boolean(value: &Value) -> Validation<bool> {
    value.as_bool().ok_or("expected a boolean".into())
}

fn array(value: &Value) -> Validation<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or("expected an array".into())
}

fn list<T>(value: &Value, parse: impl Fn(&Value) -> Validation<T>) -> Validation<Vec<T>> {
    map_entries(array(value)?, parse)
}

fn map_entries<T>(
    entries: &[Value],
    parse: impl Fn(&Value) -> Validation<T>,
) -> Validation<Vec<T>> {
    entries
        .iter()
        .enumerate()
        .map(|(index, value)| parse(value).map_err(|error| format!("[{index}]: {error}")))
        .collect()
}

fn dependencies(object: &mut Object<'_>, key: &str) -> Validation<Vec<String>> {
    Ok(object
        .optional(key, |value| {
            list(value, |entry| {
                pattern(entry, &DEPENDENCY, "invalid dependency")
            })
        })?
        .unwrap_or_default())
}

struct Object<'a> {
    data: &'a Map<String, Value>,
    field: String,
    used: BTreeSet<String>,
}

impl<'a> Object<'a> {
    fn new(value: &'a Value, field: String) -> Validation<Self> {
        let data = value
            .as_object()
            .ok_or_else(|| format!("{field}: expected an object"))?;
        Ok(Self {
            data,
            field,
            used: BTreeSet::new(),
        })
    }

    fn take_required(&mut self, key: &str) -> Validation<&'a Value> {
        self.used.insert(key.to_owned());
        self.data
            .get(key)
            .ok_or_else(|| format!("{}.{key}: field is required", self.field))
    }

    fn required<T>(
        &mut self,
        key: &str,
        parse: impl FnOnce(&'a Value) -> Validation<T>,
    ) -> Validation<T> {
        let value = self.take_required(key)?;
        parse(value).map_err(|error| self.context(key, &error))
    }

    fn optional<T>(
        &mut self,
        key: &str,
        parse: impl FnOnce(&'a Value) -> Validation<T>,
    ) -> Validation<Option<T>> {
        self.used.insert(key.to_owned());
        self.data
            .get(key)
            .map(parse)
            .transpose()
            .map_err(|error| self.context(key, &error))
    }

    fn context(&self, key: &str, error: &str) -> String {
        if error.starts_with(['[', '.']) {
            format!("{}.{key}{error}", self.field)
        } else {
            format!("{}.{key}: {error}", self.field)
        }
    }

    fn finish(self) -> Validation<()> {
        if let Some(key) = self.data.keys().find(|key| !self.used.contains(*key)) {
            return Err(format!("{}.{key}: unknown field", self.field));
        }
        Ok(())
    }
}
