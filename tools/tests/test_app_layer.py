"""Layer configuration and replacement using isolated filesystem data"""

import itertools
import json
import shutil
from pathlib import Path
import re

import pytest

from tools.app_layer import (
    generate_layers, render_application_files, render_layer_config,
    render_service_files, replace_layer, validate_layer_output,
)
from tools.app_manifest import Manifest, load_manifest


@pytest.fixture
def manifest(tmp_path: Path) -> Manifest:
    source = Path(__file__).resolve().parents[2] / "apps/example-application"
    bundle = tmp_path / "example-application"
    shutil.copytree(source, bundle)
    path = bundle / "mosaic-app.json"
    data = json.loads(path.read_text())
    data["services"] = [{
        "id": "telemetry",
        "source_dir": "services/telemetry",
        "unit": "services/telemetry/systemd/example-application-telemetry.service",
        "start": "boot",
    }]
    path.write_text(json.dumps(data))
    return load_manifest(path)


@pytest.mark.parametrize("toolkit", ["widgets", "quick"])
def test_layer_profile_selection(manifest: Manifest, toolkit: str) -> None:
    manifest.app.ui_toolkit = toolkit
    manifests = [
        manifest.model_copy(update={"id": name, "enabled": enabled, "include_in_prod": prod})
        for name, enabled, prod in [
            ("zulu", True, True), ("alpha", True, True),
            ("tools", True, False), ("debug", True, False),
            ("disabled-prod", False, True), ("disabled-dev", False, False),
        ]
    ]
    config = render_layer_config(manifests)
    assert 'MOSAIC_APPS_COMMON = "mosaic-app-alpha mosaic-app-zulu"' in config
    assert 'MOSAIC_APPS_DEV_ONLY = "mosaic-app-debug mosaic-app-tools"' in config
    assert "disabled" not in config
    assert "mosaic-service-" not in config
    for order in itertools.permutations(manifests):
        assert render_layer_config(list(order)) == config
    assert [item.id for item in manifests] == [
        "zulu", "alpha", "tools", "debug", "disabled-prod", "disabled-dev",
    ]


def test_empty_layer_config(manifest: Manifest) -> None:
    config = render_layer_config([])
    assert 'MOSAIC_APPS_COMMON = ""' in config
    assert 'MOSAIC_APPS_DEV_ONLY = ""' in config
    assert 'BBFILE_PATTERN_IGNORE_EMPTY_mosaic-apps = "1"' in config
    assert render_layer_config([manifest.model_copy(update={"enabled": False})]) == config


def test_layer_registration_discovers_generated_recipes(manifest: Manifest, tmp_path: Path) -> None:
    config = render_layer_config([manifest])
    assert list(tmp_path.iterdir()) == [manifest.manifest_path.parent]
    assert 'BBPATH .= ":${LAYERDIR}"' in config
    assert 'BBFILE_COLLECTIONS += "mosaic-apps"' in config
    assert 'BBFILE_PRIORITY_mosaic-apps = "6"' in config
    assert 'LAYERDEPENDS_mosaic-apps = "core qt6-layer"' in config
    assert 'LAYERSERIES_COMPAT_mosaic-apps = "wrynose"' in config
    files = render_application_files(manifest)
    for service in manifest.services:
        files.extend(render_service_files(manifest, service))
    layer = tmp_path / "meta-mosaic-apps"
    replace_layer(layer, [(Path("conf/layer.conf"), config), *files])
    glob = re.search(r'^BBFILES \+= "(.*)"$', config, re.M)[1]
    assert set(layer.glob(glob.removeprefix("${LAYERDIR}/"))) == {layer / path for path, _ in files}
    pattern = re.search(r'^BBFILE_PATTERN_mosaic-apps := "(.*)"$', config, re.M)[1]
    pattern = pattern.replace("${LAYERDIR}", str(layer))
    assert all(re.match(pattern, str(layer / path)) for path, _ in files)


def test_validate_layer_before_replacement(manifest: Manifest, tmp_path: Path) -> None:
    output = tmp_path / "layer"
    generate_layers([manifest], output)
    original = {path.relative_to(output): path.read_text()
                for path in output.rglob("*") if path.is_file()}
    validate_layer_output(output, [manifest])

    disabled = manifest.model_copy(update={"enabled": False})
    validate_layer_output(output, [])
    validate_layer_output(output, [disabled])
    bundle = manifest.manifest_path.parent
    alias = tmp_path / "bundle-alias"
    alias.symlink_to(bundle, target_is_directory=True)
    for destination in (bundle, bundle.parent, bundle / "generated", alias / "generated"):
        with pytest.raises(ValueError, match="must not overlap"):
            validate_layer_output(destination, [disabled])

    first = manifest.model_copy(update={"id": "a-b", "services": [
        manifest.services[0].model_copy(update={"id": "c"}),
    ]})
    second = manifest.model_copy(update={"id": "a", "version": "2.0.0", "services": [
        manifest.services[0].model_copy(update={"id": "b-c"}),
    ]})
    with pytest.raises(ValueError, match="duplicate generated package mosaic-service-a-b-c"):
        generate_layers([first, second], output)
    assert original == {path.relative_to(output): path.read_text()
                        for path in output.rglob("*") if path.is_file()}

    generate_layers([], output)
    assert {path.relative_to(output) for path in output.rglob("*") if path.is_file()} == {
        Path("conf/layer.conf"),
    }


@pytest.fixture
def files() -> list[tuple[Path, str]]:
    return [
        (Path("conf/layer.conf"), '# Generated layer\nBBPATH .= ":${LAYERDIR}"\n'),
        (Path("recipes-apps/example/example.bb"), 'SUMMARY = "Example æøå"\n'),
    ]


def test_replace_layer(tmp_path: Path, files: list[tuple[Path, str]]) -> None:
    output = tmp_path / "generated/meta-apps"
    replace_layer(output, files)
    stale = output / "recipes-apps/removed/removed.bb"
    stale.parent.mkdir()
    _ = stale.write_text("obsolete", encoding="utf-8")
    unrelated = output.parent / "keep.txt"
    _ = unrelated.write_text("keep", encoding="utf-8")

    for _ in range(2):
        replace_layer(output, files)
        assert {path.relative_to(output) for path in output.rglob("*") if path.is_file()} == {
            path for path, _ in files
        }
        for path, content in files:
            assert (output / path).read_bytes() == content.encode("utf-8")
        assert unrelated.read_text() == "keep"
        assert set(output.parent.iterdir()) == {output, unrelated}

    replace_layer(output, [])
    assert output.is_dir()
    assert list(output.iterdir()) == []


@pytest.mark.parametrize("failure", ["write", "install", "restore"])
def test_failure_preserves_previous_layer(
    tmp_path: Path, files: list[tuple[Path, str]],
    monkeypatch: pytest.MonkeyPatch, failure: str,
) -> None:
    output = tmp_path / "meta-apps"
    output.mkdir()
    _ = (output / "previous.bb").write_text("previous", encoding="utf-8")
    original_rename = Path.rename

    def fail_install(source: Path, target: Path) -> Path:
        if target == output and (source.name == "new" or failure == "restore"):
            raise OSError("rename failed")
        return original_rename(source, target)

    if failure == "write":
        files = files + [(Path("bad.txt"), "\ud800")]
        expected = UnicodeError
    else:
        monkeypatch.setattr(Path, "rename", fail_install)
        expected = OSError

    with pytest.raises(expected):
        replace_layer(output, files)

    if failure == "restore":
        backups = list(tmp_path.glob(".meta-apps-*/old/previous.bb"))
        assert len(backups) == 1
        assert backups[0].read_text() == "previous"
    else:
        assert (output / "previous.bb").read_text() == "previous"
        assert set(output.iterdir()) == {output / "previous.bb"}
        assert list(tmp_path.iterdir()) == [output]


@pytest.mark.parametrize("invalid", [Path("../escape"), Path("/escape")])
def test_rejects_paths_outside_layer(tmp_path: Path, invalid: Path) -> None:
    with pytest.raises(ValueError, match="layer-relative path"):
        replace_layer(tmp_path / "meta-apps", [(invalid, "bad")])
    assert list(tmp_path.iterdir()) == []


@pytest.mark.parametrize("kind", ["file", "symlink"])
def test_rejects_non_directory_output(tmp_path: Path, kind: str) -> None:
    output = tmp_path / "meta-apps"
    if kind == "file":
        _ = output.write_text("keep", encoding="utf-8")
    else:
        output.symlink_to(tmp_path, target_is_directory=True)
    with pytest.raises(ValueError, match="generated layer directory"):
        replace_layer(output, [])
    assert output.is_symlink() if kind == "symlink" else output.read_text() == "keep"
