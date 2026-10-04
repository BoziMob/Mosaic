"""Read and validate application bundles without generating files"""

import json
import re
from pathlib import Path
from typing import NoReturn, TypedDict, cast


class Component(TypedDict):
    source_dir: Path
    build_dependencies: list[str]
    runtime_dependencies: list[str]


class Application(Component):
    executable: str
    arguments: list[str]


class Service(Component):
    id: str
    unit: list[Path]
    start: str


class Profile(TypedDict):
    settings: dict[str, object]


class Manifest(TypedDict):
    schema_version: int
    id: str
    name: str
    version: str
    enabled: bool
    include_in_prod: bool
    license: str
    license_file: Path
    app: Application
    services: list[Service]
    profiles: dict[str, Profile]
    manifest_path: Path


class ManifestError(ValueError):
    """A manifest could not be read or contains an invalid field"""


def _unique_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def _invalid_constant(value: str) -> NoReturn:
    raise ValueError(f"invalid JSON value {value}")


def load_manifest(path: Path) -> Manifest:
    """Return normalized data with absolute Paths and the manifest_path attached"""
    path = Path(path)

    def fail(field: str, message: str) -> NoReturn:
        raise ManifestError(f"{path}: {field}: {message}")

    def require(condition: bool, field: str, message: str) -> None:
        if not condition:
            fail(field, message)

    def object_fields(value: object, field: str) -> dict[str, object]:
        if not isinstance(value, dict):
            fail(field, "expected an object")
        # JSON object keys are always strings
        return cast(dict[str, object], value)

    def fields(value: object, field: str, required: set[str], optional: set[str]) -> dict[str, object]:
        result = object_fields(value, field)
        for key in sorted(required - result.keys()):
            fail(f"{field}.{key}", "required field is missing")
        for key in sorted(result.keys() - required - optional):
            fail(f"{field}.{key}", "unknown field")
        return result

    def text(value: object, field: str, pattern: str = "") -> str:
        if not isinstance(value, str) or not value.strip():
            fail(field, "expected a nonempty string")
        require(all(ord(char) >= 32 and ord(char) != 127 for char in value),
                field, "control characters are not allowed")
        if pattern:
            require(re.fullmatch(pattern, value) is not None, field,
                    f"must match {pattern}")
        return value

    def boolean(value: object, field: str) -> bool:
        if not isinstance(value, bool):
            fail(field, "expected a boolean")
        return value

    def array(value: object, field: str) -> list[object]:
        if not isinstance(value, list):
            fail(field, "expected a list")
        return cast(list[object], value)

    def strings(value: object, field: str) -> list[str]:
        result: list[str] = []
        for index, item in enumerate(array(value, field)):
            if not isinstance(item, str) or "\0" in item:
                fail(f"{field}[{index}]", "expected a string without NUL characters")
            result.append(item)
        return result

    def bundle_path(value: object, field: str, directory: bool = False) -> Path:
        relative = Path(text(value, field))
        require(not relative.is_absolute(), field, "expected a bundle-relative path")
        try:
            resolved = (path.parent / relative).resolve()
            exists = resolved.is_dir() if directory else resolved.is_file()
        except (OSError, RuntimeError, UnicodeError) as error:
            raise ManifestError(f"{path}: {field}: {error}") from error
        require(resolved.is_relative_to(path.parent), field,
                "path must stay inside the application bundle")
        require(exists, field, "directory does not exist" if directory else "file does not exist")
        return resolved

    def component(value: dict[str, object], field: str) -> Component:
        source_dir = bundle_path(value["source_dir"], f"{field}.source_dir", True)
        require((source_dir / "CMakeLists.txt").is_file(),
                f"{field}.source_dir", "missing CMakeLists.txt")
        dependencies: dict[str, list[str]] = {}
        for key in ("build_dependencies", "runtime_dependencies"):
            dependencies[key] = strings(value.get(key, []), f"{field}.{key}")
            for index, dependency in enumerate(dependencies[key]):
                _ = text(dependency, f"{field}.{key}[{index}]", r"[a-z0-9][a-z0-9.+-]*")
        return {
            "source_dir": source_dir,
            "build_dependencies": dependencies["build_dependencies"],
            "runtime_dependencies": dependencies["runtime_dependencies"],
        }

    try:
        path = path.resolve()
        raw = cast(object, json.loads(path.read_text(encoding="utf-8"),
                                      object_pairs_hook=_unique_keys, parse_constant=_invalid_constant))
    except (OSError, RuntimeError, UnicodeError, ValueError) as error:
        raise ManifestError(f"{path}: {error}") from error

    data = fields(raw, "manifest",
                  {"schema_version", "id", "name", "version", "enabled", "include_in_prod",
                   "license", "license_file", "app"}, {"services", "profiles"})
    require(isinstance(data["schema_version"], int) and data["schema_version"] == 1,
            "schema_version", "expected integer 1")
    app_id = text(data["id"], "id", r"[a-z0-9][a-z0-9-]*")
    name = text(data["name"], "name")
    version = text(data["version"], "version", r"[0-9][A-Za-z0-9.+~]*")
    license_name = text(data["license"], "license")
    enabled = boolean(data["enabled"], "enabled")
    include_in_prod = boolean(data["include_in_prod"], "include_in_prod")
    license_file = bundle_path(data["license_file"], "license_file")

    app_data = fields(data["app"], "app", {"source_dir", "executable"},
                      {"arguments", "build_dependencies", "runtime_dependencies"})
    app: Application = {
        **component(app_data, "app"),
        "executable": text(app_data["executable"], "app.executable", r"[A-Za-z0-9][A-Za-z0-9._+-]*"),
        "arguments": strings(app_data.get("arguments", []), "app.arguments"),
    }

    services: list[Service] = []
    service_ids: set[str] = set()
    unit_names: set[str] = set()
    for index, value in enumerate(array(data.get("services", []), "services")):
        field = f"services[{index}]"
        service_data = fields(value, field, {"id", "source_dir", "unit", "start"},
                              {"build_dependencies", "runtime_dependencies"})
        service_id = text(service_data["id"], f"{field}.id", r"[a-z0-9][a-z0-9-]*")
        require(service_id not in service_ids, f"{field}.id", "duplicate service ID")
        service_ids.add(service_id)
        require(service_data["start"] == "boot", f"{field}.start", "expected 'boot'")
        service: Service = {
            **component(service_data, field),
            "id": service_id,
            "start": "boot",
            "unit": [],
        }
        raw_units = service_data["unit"]
        units = strings([raw_units] if isinstance(raw_units, str) else raw_units, f"{field}.unit")
        require(bool(units), f"{field}.unit", "at least one unit file is required")
        for unit_index, unit in enumerate(units):
            unit_field = f"{field}.unit[{unit_index}]"
            unit_path = bundle_path(unit, unit_field)
            _ = text(unit_path.name, unit_field, r"[A-Za-z0-9_.@:+-]+")
            require(unit_path.name not in unit_names, unit_field, "duplicate unit filename")
            unit_names.add(unit_path.name)
            service["unit"].append(unit_path)
        services.append(service)

    profiles: dict[str, Profile] = {}
    profile_data = fields(data.get("profiles", {}), "profiles", set(), {"dev", "prod"})
    for profile_name, value in profile_data.items():
        profile = fields(value, f"profiles.{profile_name}", {"settings"}, set())
        profiles[profile_name] = {
            "settings": object_fields(profile["settings"], f"profiles.{profile_name}.settings"),
        }

    return {
        "schema_version": 1,
        "id": app_id,
        "name": name,
        "version": version,
        "enabled": enabled,
        "include_in_prod": include_in_prod,
        "license": license_name,
        "license_file": license_file,
        "app": app,
        "services": services,
        "profiles": profiles,
        "manifest_path": path,
    }


def load_manifests(apps_dir: Path) -> list[Manifest]:
    """Load all bundles in directory order, including disabled bundles"""
    try:
        apps_dir = Path(apps_dir).resolve()
    except (OSError, RuntimeError, UnicodeError) as error:
        raise ManifestError(f"{apps_dir}: apps_dir: {error}") from error
    if not apps_dir.is_dir():
        raise ManifestError(f"{apps_dir}: apps_dir: directory does not exist")

    manifests: list[Manifest] = []
    app_ids: dict[str, Path] = {}
    unit_names: dict[str, Path] = {}
    for path in sorted(apps_dir.glob("*/mosaic-app.json")):
        manifest = load_manifest(path)
        app_id = manifest["id"]
        if app_id in app_ids:
            raise ManifestError(f"{path}: id: {app_id!r} is already declared in {app_ids[app_id]}")
        app_ids[app_id] = path
        for index, service in enumerate(manifest["services"]):
            for unit in service["unit"]:
                if unit.name in unit_names:
                    raise ManifestError(
                        f"{path}: services[{index}].unit: {unit.name!r} "
                        + f"is already declared in {unit_names[unit.name]}"
                    )
                unit_names[unit.name] = path
        manifests.append(manifest)
    return manifests
