"""Manifest parsing, normalization, and validation checks"""

import copy
import json
import re
import shutil
from pathlib import Path
from typing import cast

import pytest

from tools.app_manifest import ManifestError, load_manifest, load_manifests


@pytest.fixture
def manifest_path(tmp_path: Path) -> Path:
    example = Path(__file__).resolve().parents[2] / "apps/example-application"
    bundle = tmp_path.resolve() / "apps/first"
    _ = shutil.copytree(example, bundle)
    return bundle / "mosaic-app.json"


@pytest.fixture
def data(manifest_path: Path) -> dict[str, object]:
    data = cast(dict[str, object], json.loads(manifest_path.read_text(encoding="utf-8")))
    return data


def get_value(value: object, keys: tuple[str | int, ...]) -> object:
    for key in keys:
        if isinstance(key, str):
            value = cast(dict[str, object], value)[key]
        else:
            value = cast(list[object], value)[key]
    return value


def set_value(data: dict[str, object], keys: tuple[str | int, ...], value: object) -> None:
    target = get_value(data, keys[:-1])
    key = keys[-1]
    if isinstance(key, str):
        cast(dict[str, object], target)[key] = value
    else:
        cast(list[object], target)[key] = value


def write_manifest(path: Path, data: dict[str, object]) -> None:
    _ = path.write_text(json.dumps(data), encoding="utf-8")


def test_load_example(manifest_path: Path, data: dict[str, object]) -> None:
    original = manifest_path.read_text()
    manifest = load_manifest(manifest_path)
    assert manifest.id == "example-application"
    assert manifest.app.source_dir == manifest_path.parent / "app"
    assert len(manifest.services) == 1
    service = manifest.services[0]
    assert service.id == "telemetry"
    assert service.build_system == "cmake"
    assert service.qt is True
    assert service.build_dependencies == ["qtbase"]
    expected_unit = manifest_path.parent / (
        "services/telemetry/systemd/example-application-telemetry.service"
    )
    assert service.unit == [expected_unit]
    assert manifest.app.ui_toolkit == "widgets"
    assert manifest.app.build_dependencies == []
    assert manifest.manifest_path == manifest_path
    assert {name: {"settings": profile.settings} for name, profile in manifest.profiles.items()} == data["profiles"]
    assert manifest_path.read_text() == original


def test_dependencies_arguments_and_units(manifest_path: Path, data: dict[str, object]) -> None:
    set_value(data, ("app", "build_dependencies"), ["qtdeclarative-native", "qtbase"])
    set_value(data, ("app", "runtime_dependencies"), ["qtbase-plugins"])
    set_value(data, ("app", "arguments"), ["--label", "two words", ""])
    set_value(data, ("services", 0, "runtime_dependencies"), ["bash"])
    timer = manifest_path.parent / "telemetry.timer"
    _ = timer.write_text("[Timer]\nOnBootSec=10\n", encoding="utf-8")
    set_value(data, ("services", 0, "unit"), [get_value(data, ("services", 0, "unit")), timer.name])
    write_manifest(manifest_path, data)

    manifest = load_manifest(manifest_path)
    assert len(manifest.services[0].unit) == 2
    assert manifest.services[0].unit[1] == timer
    assert manifest.services[0].runtime_dependencies == ["bash"]
    assert manifest.app.build_dependencies == ["qtdeclarative-native", "qtbase"]
    assert manifest.app.runtime_dependencies == ["qtbase-plugins"]
    assert manifest.app.arguments == ["--label", "two words", ""]


@pytest.mark.parametrize(("keys", "value", "field"), [
    (("schema_version",), True, "schema_version"),
    (("schema_version",), 1.0, "schema_version"),
    (("schema_version",), "1", "schema_version"),
    (("schema_version",), 2, "schema_version"),
    (("enabled",), 1, "enabled"),
    (("enabled",), "true", "enabled"),
    (("id",), "../app", "id"),
    (("version",), "0.1/escape", "version"),
    (("license_file",), "missing", "license_file"),
    (("license_file",), "../outside", "license_file"),
    (("app",), [], "app"),
    (("app", "source_dir"), "missing", "app.source_dir"),
    (("app", "source_dir"), "app/resources", "app.source_dir"),
    (("app", "ui_toolkit"), "qml", "app.ui_toolkit"),
    (("app", "ui_toolkit"), "", "app.ui_toolkit"),
    (("app", "ui_toolkit"), None, "app.ui_toolkit"),
    (("app", "ui_toolkit"), True, "app.ui_toolkit"),
    (("app", "executable"), "app --flag", "app.executable"),
    (("app", "arguments"), "--flag", "app.arguments"),
    (("app", "arguments"), [False], "app.arguments[0]"),
    (("app", "arguments"), ["bad\0argument"], "app.arguments[0]"),
    (("app", "unknown"), True, "app.unknown"),
    (("app", "build_dependencies"), ["${INJECT}"], "app.build_dependencies[0]"),
    (("app", "runtime_dependencies"), "bash", "app.runtime_dependencies"),
    (("services",), {}, "services"),
    (("services", 0, "start"), "app", "services[0].start"),
    (("services", 0, "qt"), "true", "services[0].qt"),
    (("services", 0, "qt"), 1, "services[0].qt"),
    (("services", 0, "unit"), [], "services[0].unit"),
    (("services", 0, "unit"), "missing.service", "services[0].unit[0]"),
    (("profiles", "dev", "settings"), [], "profiles.dev.settings"),
    (("profiles", "unknown"), {}, "profiles.unknown"),
    (("manifest_path",), "supplied", "manifest.manifest_path"),
    (("unknown",), True, "manifest.unknown"),
])
def test_invalid_field(
    manifest_path: Path, data: dict[str, object],
    keys: tuple[str | int, ...], value: object, field: str,
) -> None:
    set_value(data, keys, value)
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=re.escape(field)) as error:
        _ = load_manifest(manifest_path)
    assert str(manifest_path) in str(error.value)


@pytest.mark.parametrize(("content", "message"), [
    ("{", "line"),
    ("[]", "manifest"),
    ('{"id": 1, "id": 2}', "duplicate JSON key"),
    ('{"value": NaN}', "invalid JSON value"),
])
def test_invalid_json(manifest_path: Path, content: str, message: str) -> None:
    _ = manifest_path.write_text(content, encoding="utf-8")
    with pytest.raises(ManifestError, match=message) as error:
        _ = load_manifest(manifest_path)
    assert str(manifest_path) in str(error.value)


def test_missing_required_field(manifest_path: Path, data: dict[str, object]) -> None:
    del data["name"]
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=r"manifest\.name"):
        _ = load_manifest(manifest_path)


@pytest.mark.parametrize(("same_id", "message"), [
    (True, "duplicate service ID"),
    (False, "duplicate unit filename"),
])
def test_duplicate_services(
    manifest_path: Path, data: dict[str, object], same_id: bool, message: str,
) -> None:
    service = get_value(data, ("services", 0))
    data["services"] = [copy.deepcopy(service), copy.deepcopy(service)]
    if not same_id:
        set_value(data, ("services", 1, "id"), "other")
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=message):
        _ = load_manifest(manifest_path)


@pytest.mark.parametrize("link", ["outside", "loop"])
def test_invalid_source_symlink(manifest_path: Path, data: dict[str, object], link: str) -> None:
    target = str(manifest_path.parent.parent) if link == "outside" else link
    (manifest_path.parent / link).symlink_to(target, target_is_directory=True)
    set_value(data, ("app", "source_dir"), link)
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=r"app\.source_dir"):
        _ = load_manifest(manifest_path)


def test_absolute_source_path(manifest_path: Path, data: dict[str, object]) -> None:
    set_value(data, ("app", "source_dir"), str(manifest_path.parent / "app"))
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match="bundle-relative path"):
        _ = load_manifest(manifest_path)


def test_defaults_and_disabled_selection(manifest_path: Path, data: dict[str, object]) -> None:
    del data["services"]
    del data["profiles"]
    del cast(dict[str, object], data["app"])["arguments"]
    data["enabled"] = False
    write_manifest(manifest_path, data)
    manifest = load_manifest(manifest_path)
    assert manifest.services == []
    assert manifest.profiles == {}
    assert manifest.app.arguments == []
    assert load_manifests(manifest_path.parent.parent)[0].enabled is False


def test_disabled_bundle_is_validated(manifest_path: Path, data: dict[str, object]) -> None:
    data["enabled"] = False
    set_value(data, ("app", "source_dir"), "missing")
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=r"app\.source_dir"):
        _ = load_manifests(manifest_path.parent.parent)


@pytest.mark.parametrize("same_id", [True, False])
def test_duplicates_across_bundles(manifest_path: Path, data: dict[str, object], same_id: bool) -> None:
    apps = manifest_path.parent.parent
    second = apps / "second"
    _ = shutil.copytree(manifest_path.parent, second)
    first_data = copy.deepcopy(data)
    if not same_id:
        data["id"] = "second-app"
    write_manifest(manifest_path, first_data)
    write_manifest(second / "mosaic-app.json", data)
    with pytest.raises(ManifestError, match="already declared") as error:
        _ = load_manifests(apps)
    assert str(second / "mosaic-app.json") in str(error.value)
    assert ("id:" if same_id else "services[0].unit:") in str(error.value)


def test_directory_order(manifest_path: Path, data: dict[str, object]) -> None:
    apps = manifest_path.parent.parent
    second = apps / "00-second"
    _ = shutil.copytree(manifest_path.parent, second)
    data["id"] = "second-app"
    data["services"] = []
    write_manifest(second / "mosaic-app.json", data)
    assert [item.id for item in load_manifests(apps)] == ["second-app", "example-application"]


def test_empty_apps_directory(tmp_path: Path) -> None:
    assert load_manifests(tmp_path) == []


def test_missing_apps_directory(tmp_path: Path) -> None:
    with pytest.raises(ManifestError, match="apps_dir"):
        _ = load_manifests(tmp_path / "missing")


@pytest.mark.parametrize("toolkit", ["widgets", "quick"])
def test_ui_toolkit(manifest_path: Path, data: dict[str, object], toolkit: str) -> None:
    set_value(data, ("app", "ui_toolkit"), toolkit)
    write_manifest(manifest_path, data)
    assert load_manifest(manifest_path).app.ui_toolkit == toolkit


def test_missing_ui_toolkit(manifest_path: Path, data: dict[str, object]) -> None:
    del cast(dict[str, object], data["app"])["ui_toolkit"]
    write_manifest(manifest_path, data)
    with pytest.raises(ManifestError, match=r"manifest\.app\.ui_toolkit.*required"):
        _ = load_manifest(manifest_path)
