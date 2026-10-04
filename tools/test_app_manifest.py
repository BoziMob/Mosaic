"""Run with python3 -B -m tools.test_app_manifest."""

import copy
import json
import shutil
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import cast

from tools.app_manifest import ManifestError, load_manifest, load_manifests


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


def main() -> None:
    example = Path(__file__).resolve().parents[1] / "apps/dummy-application"
    with TemporaryDirectory() as temporary:
        apps = Path(temporary).resolve() / "apps"
        bundle = apps / "first"
        _ = shutil.copytree(example, bundle)
        path = bundle / "mosaic-app.json"
        original = path.read_text()
        base = cast(dict[str, object], json.loads(original))

        def write(data: dict[str, object]) -> None:
            _ = path.write_text(json.dumps(data), encoding="utf-8")

        def rejected(field: str, multiple: bool = False) -> None:
            try:
                _ = load_manifests(apps) if multiple else load_manifest(path)
            except ManifestError as error:
                assert "mosaic-app.json" in str(error), str(error)
                assert field in str(error), str(error)
            else:
                raise AssertionError(f"accepted invalid {field}")

        manifest = load_manifest(path)
        assert manifest.id == "dummy-application"
        assert manifest.app.source_dir == bundle / "app"
        assert manifest.services[0].unit[0].is_absolute()
        assert manifest.app.build_dependencies == []
        assert manifest.manifest_path == path
        assert {name: {"settings": profile.settings} for name, profile in manifest.profiles.items()} == base["profiles"]
        assert path.read_text() == original

        valid = copy.deepcopy(base)
        set_value(valid, ("app", "build_dependencies"), ["qtdeclarative-native", "qtbase"])
        set_value(valid, ("app", "runtime_dependencies"), ["qtbase-plugins"])
        set_value(valid, ("app", "arguments"), ["--label", "two words", ""])
        set_value(valid, ("services", 0, "runtime_dependencies"), ["bash"])
        timer = bundle / "telemetry.timer"
        _ = timer.write_text("[Timer]\nOnBootSec=10\n", encoding="utf-8")
        set_value(valid, ("services", 0, "unit"), [get_value(base, ("services", 0, "unit")), timer.name])
        write(valid)
        manifest = load_manifest(path)
        assert len(manifest.services[0].unit) == 2
        assert manifest.app.build_dependencies == ["qtdeclarative-native", "qtbase"]
        assert manifest.app.arguments == ["--label", "two words", ""]

        cases: list[tuple[tuple[str | int, ...], object, str]] = [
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
            (("app", "source_dir"), "tests", "app.source_dir"),
            (("app", "source_dir"), str(bundle / "app"), "app.source_dir"),
            (("app", "executable"), "app --flag", "app.executable"),
            (("app", "arguments"), "--flag", "app.arguments"),
            (("app", "arguments"), [False], "app.arguments[0]"),
            (("app", "arguments"), ["bad\0argument"], "app.arguments[0]"),
            (("app", "unknown"), True, "app.unknown"),
            (("app", "build_dependencies"), ["${INJECT}"], "app.build_dependencies[0]"),
            (("app", "runtime_dependencies"), "bash", "app.runtime_dependencies"),
            (("services",), {}, "services"),
            (("services", 0, "start"), "app", "services[0].start"),
            (("services", 0, "unit"), [], "services[0].unit"),
            (("services", 0, "unit"), "missing.service", "services[0].unit[0]"),
            (("profiles", "dev", "settings"), [], "profiles.dev.settings"),
            (("profiles", "unknown"), {}, "profiles.unknown"),
            (("manifest_path",), "supplied", "manifest.manifest_path"),
            (("unknown",), True, "manifest.unknown"),
        ]
        for keys, value, field in cases:
            data = copy.deepcopy(base)
            set_value(data, keys, value)
            write(data)
            rejected(field)

        for content, field in [("{", "line"), ("[]", "manifest"),
                               ('{"id": 1, "id": 2}', "duplicate JSON key"),
                               ('{"value": NaN}', "invalid JSON value")]:
            _ = path.write_text(content, encoding="utf-8")
            rejected(field)

        data = copy.deepcopy(base)
        del data["name"]
        write(data)
        rejected("manifest.name")
        data = copy.deepcopy(base)
        service = get_value(base, ("services", 0))
        data["services"] = [copy.deepcopy(service), copy.deepcopy(service)]
        write(data)
        rejected("duplicate service ID")
        set_value(data, ("services", 1, "id"), "other")
        write(data)
        rejected("duplicate unit filename")

        (bundle / "outside").symlink_to(Path(temporary), target_is_directory=True)
        data = copy.deepcopy(base)
        set_value(data, ("app", "source_dir"), "outside")
        write(data)
        rejected("path must stay inside")

        (bundle / "loop").symlink_to("loop")
        set_value(data, ("app", "source_dir"), "loop")
        write(data)
        rejected("app.source_dir")

        minimal = copy.deepcopy(base)
        for key in ("services", "profiles"):
            del minimal[key]
        del cast(dict[str, object], minimal["app"])["arguments"]
        minimal["enabled"] = False
        write(minimal)
        assert load_manifest(path).services == []
        assert load_manifests(apps)[0].enabled is False
        set_value(minimal, ("app", "source_dir"), "missing")
        write(minimal)
        rejected("app.source_dir", multiple=True)

        write(base)
        second = apps / "second"
        _ = shutil.copytree(example, second)
        rejected("already declared", multiple=True)
        second_data = copy.deepcopy(base)
        second_data["id"] = "second-app"
        second_path = second / "mosaic-app.json"
        _ = second_path.write_text(json.dumps(second_data), encoding="utf-8")
        rejected("services[0].unit", multiple=True)
        second_data["services"] = []
        _ = second_path.write_text(json.dumps(second_data), encoding="utf-8")
        assert [item.id for item in load_manifests(apps)] == ["dummy-application", "second-app"]

        empty = Path(temporary) / "empty"
        empty.mkdir()
        assert load_manifests(empty) == []
        try:
            _ = load_manifests(empty / "missing")
        except ManifestError as error:
            assert "apps_dir" in str(error)
        else:
            raise AssertionError("accepted missing apps directory")

    print("Manifest checks passed")


if __name__ == "__main__":
    main()
