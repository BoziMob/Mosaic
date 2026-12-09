"""Application recipe rendering and staged CMake/metadata installation"""

import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import textwrap
from types import SimpleNamespace

import pytest

from tools.app_layer import render_application_files, render_service_files
from tools.app_manifest import Manifest, load_manifest


@pytest.fixture
def manifest(tmp_path: Path) -> Manifest:
    bundle = tmp_path / "bundle"
    source = bundle / "src/gui"
    source.mkdir(parents=True)
    (source / "CMakeLists.txt").write_text(textwrap.dedent('''\
        cmake_minimum_required(VERSION 3.16)
        project(example LANGUAGES CXX)
        include(GNUInstallDirs)
        add_executable(internal_target main.cpp)
        target_compile_definitions(internal_target PRIVATE MOSAIC_APP_ID="${MOSAIC_APP_ID}")
        set_target_properties(internal_target PROPERTIES OUTPUT_NAME "${MOSAIC_APP_EXECUTABLE}")
        install(TARGETS internal_target RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
        install(FILES resource.txt DESTINATION "${CMAKE_INSTALL_DATADIR}/mosaic/apps/example")
        '''), encoding="utf-8")
    (source / "main.cpp").write_text(
        '#include <cstdio>\nint main() { std::puts(MOSAIC_APP_ID); }\n', encoding="utf-8")
    (source / "resource.txt").write_text("Application resource\n", encoding="utf-8")
    (bundle / "LICENSE").write_text("Synthetic test license\n", encoding="utf-8")
    path = bundle / "mosaic-app.json"
    path.write_text(json.dumps({
        "schema_version": 1, "id": "example", "name": "Example æøå",
        "version": "1.2.3", "enabled": True, "include_in_prod": False,
        "license": "MIT", "license_file": "LICENSE",
        "app": {"ui_toolkit": "quick", "source_dir": "src/gui", "executable": "visible-app"},
    }), encoding="utf-8")
    return load_manifest(path)


def install_metadata(recipe: str, stage: Path, bindir: str = "/usr/bin",
                     datadir: str = "/usr/share") -> Path:
    function = re.search(r"python mosaic_install_app_metadata\(\) \{\n(.*?)\n\}", recipe, re.S)
    assert function is not None
    body = textwrap.dedent(function[1])
    # No launch data may reach BitBake's expansion mechanism
    assert "${" not in body

    def fatal(message: str) -> None:
        raise RuntimeError(message)

    values = {"D": str(stage), "bindir": bindir, "datadir": datadir}
    exec(compile(body, "generated recipe postfunc", "exec"), {
        "d": SimpleNamespace(getVar=values.__getitem__),
        "bb": SimpleNamespace(fatal=fatal),
    })
    return stage / datadir.lstrip("/") / "mosaic/apps/example/info.json"


def read_metadata(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


@pytest.mark.parametrize("toolkit", ["widgets", "quick"])
def test_recipe_and_no_writes(manifest: Manifest, toolkit: str) -> None:
    manifest.app.ui_toolkit = toolkit
    bundle = manifest.manifest_path.parent
    before = {path: path.read_bytes() for path in bundle.rglob("*") if path.is_file()}
    files = render_application_files(manifest)
    assert files == render_application_files(manifest)
    assert len(files) == 1
    path, recipe = files[0]
    assert path == Path("recipes-apps/mosaic-app-example/mosaic-app-example_1.2.3.bb")
    checksum = hashlib.md5(before[manifest.license_file]).hexdigest()
    assert f'LIC_FILES_CHKSUM = "file://${{UNPACKDIR}}/bundle/LICENSE;md5={checksum}"' in recipe
    assert 'LICENSE = "MIT"' in recipe
    assert f'FILESEXTRAPATHS:prepend := "{bundle.parent}:"' in recipe
    assert 'SRC_URI = "file://bundle;unpack=0"' in recipe
    assert 'S = "${UNPACKDIR}/bundle/src/gui"' in recipe
    assert 'inherit qt6-cmake' in recipe
    build = "qtbase qtdeclarative qtdeclarative-native" if toolkit == "quick" else "qtbase"
    runtime = "qtbase-plugins qtdeclarative-qmlplugins" if toolkit == "quick" else "qtbase-plugins"
    assert f'DEPENDS += "{build}"' in recipe
    assert f'RDEPENDS:${{PN}} += "{runtime}"' in recipe
    assert "qtwayland-plugins" not in recipe
    assert ('EXTRA_OECMAKE += "-DMOSAIC_APP_EXECUTABLE=visible-app -DMOSAIC_APP_ID=example"'
            in recipe)
    assert 'do_install[postfuncs] += "mosaic_install_app_metadata"' in recipe
    assert 'FILES:${PN} += "${datadir}/mosaic/apps/example"' in recipe
    assert not re.search(r"^do_(configure|compile|install).*\(\)", recipe, re.M)
    assert before == {path: path.read_bytes() for path in bundle.rglob("*") if path.is_file()}
    assert list(bundle.parent.iterdir()) == [bundle]


@pytest.mark.parametrize("toolkit", ["widgets", "quick"])
def test_dependencies_and_selection_boundary(manifest: Manifest, toolkit: str) -> None:
    path = manifest.manifest_path
    data = json.loads(path.read_text())
    data["app"]["ui_toolkit"] = toolkit
    data["app"]["build_dependencies"] = ["zlib", "qtbase", "qtdeclarative", "qtdeclarative-native", "zlib"]
    data["app"]["runtime_dependencies"] = ["zlib", "qtbase-plugins", "qtdeclarative-qmlplugins", "qtwayland-plugins", "zlib"]
    data["services"] = []
    for service_id in ("telemetry", "alarm"):
        unit = path.parent / f"{service_id}.service"
        unit.write_text("[Service]\nExecStart=/bin/true\n", encoding="utf-8")
        data["services"].append({
            "id": service_id, "source_dir": "src/gui", "unit": unit.name,
            "start": "boot", "build_dependencies": ["service-build-only"],
            "runtime_dependencies": ["service-runtime-only"],
        })
    data["app"]["runtime_dependencies"].append("mosaic-service-example-alarm")
    path.write_text(json.dumps(data), encoding="utf-8")
    validated = load_manifest(path)
    for service in validated.services:
        service_recipe = render_service_files(validated, service)[0][1]
        assert 'DEPENDS += "service-build-only"' in service_recipe
        assert 'RDEPENDS:${PN} += "service-runtime-only"' in service_recipe
        assert "qtbase" not in service_recipe
        assert "qtdeclarative" not in service_recipe
        assert "qtwayland" not in service_recipe
    files = render_application_files(validated)
    recipe = files[0][1]
    assert 'DEPENDS += "qtbase qtdeclarative qtdeclarative-native zlib"' in recipe
    assert 'RDEPENDS:${PN} += "mosaic-service-example-alarm mosaic-service-example-telemetry qtbase-plugins qtdeclarative-qmlplugins qtwayland-plugins zlib"' in recipe
    assert "service-build-only" not in recipe
    assert "service-runtime-only" not in recipe
    data.update(enabled=False, include_in_prod=True, profiles={"prod": {"settings": {"opaque": 1}}})
    data["services"].reverse()
    data["app"]["build_dependencies"].reverse()
    path.write_text(json.dumps(data), encoding="utf-8")
    assert render_application_files(load_manifest(path)) == files


@pytest.mark.parametrize("arguments", [[], [
    "", " two words ", "æøå 日本語 😀", "'quoted' \"text\"", "\\path\\",
    "${bindir}", "${@bb.fatal('must not expand')}", "$(touch nope)",
    "line\nnext\r\t\x01\x85\u2028", r"\u0024{literal}", "---\n}\npython injected() {",
]])
def test_metadata_round_trip(manifest: Manifest, tmp_path: Path, arguments: list[str]) -> None:
    path = manifest.manifest_path
    data = json.loads(path.read_text())
    data["name"] = '  Æøå "Display" \\ ${PN} ${@bb.fatal("no")}  '
    data["app"]["arguments"] = arguments
    path.write_text(json.dumps(data), encoding="utf-8")
    manifest = load_manifest(path)
    recipe = render_application_files(manifest)[0][1]
    stage = tmp_path / "image"
    executable = stage / "opt/bin/visible-app"
    executable.parent.mkdir(parents=True)
    executable.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
    executable.chmod(0o755)
    metadata_path = install_metadata(recipe, stage, "/opt/bin", "/opt/share")
    assert sorted(path.name for path in metadata_path.parent.iterdir()) == ["info.json"]
    assert read_metadata(metadata_path) == {
        "id": "example", "name": {"en": data["name"]}, "version": "1.2.3",
        "applications": [{
            "id": "example", "code": "/opt/bin/visible-app", "runtime": "native",
            "runtimeParameters": {"arguments": arguments},
            "supportsApplicationInterface": False,
        }],
    }
    original = metadata_path.read_bytes()
    install_metadata(recipe, stage, "/opt/bin", "/opt/share")
    assert metadata_path.read_bytes() == original
    assert not executable.is_symlink()


@pytest.mark.parametrize("kind", ["missing", "not-executable", "directory", "wrong-name"])
def test_install_requires_executable(manifest: Manifest, tmp_path: Path, kind: str) -> None:
    stage = tmp_path / "image"
    executable = stage / "usr/bin/visible-app"
    executable.parent.mkdir(parents=True)
    if kind == "not-executable":
        executable.touch(mode=0o644)
    elif kind == "directory":
        executable.mkdir()
    elif kind == "wrong-name":
        executable.with_name("internal_target").touch(mode=0o755)
    recipe = render_application_files(manifest)[0][1]
    with pytest.raises(RuntimeError, match="OUTPUT_NAME.*MOSAIC_APP_EXECUTABLE.*CMAKE_INSTALL_BINDIR"):
        install_metadata(recipe, stage)
    assert not (stage / "usr/share/mosaic").exists()


@pytest.mark.parametrize("field", ["bundle", "app.source_dir", "license_file"])
@pytest.mark.parametrize("unsafe", ["space here", '"quote', "${PN}", "back\\slash", ";parameter"])
def test_unsafe_recipe_literals(manifest: Manifest, field: str, unsafe: str) -> None:
    path = manifest.manifest_path
    data = json.loads(path.read_text())
    if field == "bundle":
        renamed = path.parent.with_name(unsafe)
        path.parent.rename(renamed)
        path = renamed / path.name
    elif field == "app.source_dir":
        manifest.app.source_dir.rename(path.parent / unsafe)
        data["app"]["source_dir"] = unsafe
    elif field == "license_file":
        manifest.license_file.rename(path.parent / unsafe)
        data["license_file"] = unsafe
    path.write_text(json.dumps(data), encoding="utf-8")
    validated = load_manifest(path)
    with pytest.raises(ValueError, match=re.escape(field) + ": cannot serialize"):
        render_application_files(validated)


@pytest.mark.parametrize("license", ['MIT "quoted"', "${LICENSE}", "MIT\\"])
def test_unsafe_license(manifest: Manifest, license: str) -> None:
    path = manifest.manifest_path
    data = json.loads(path.read_text())
    data["license"] = license
    path.write_text(json.dumps(data), encoding="utf-8")
    with pytest.raises(ValueError, match="license: cannot serialize"):
        render_application_files(load_manifest(path))


def test_bundle_root_source_and_nested_license(manifest: Manifest) -> None:
    path = manifest.manifest_path
    data = json.loads(path.read_text())
    (manifest.app.source_dir / "CMakeLists.txt").rename(path.parent / "CMakeLists.txt")
    licenses = path.parent / "licenses"
    licenses.mkdir()
    manifest.license_file.rename(licenses / "COPYING")
    (licenses / "COPYING").write_bytes(b"Different license contents\r\n")
    data.update(license_file="licenses/COPYING", license="MIT & BSD-3-Clause")
    data["app"]["source_dir"] = "."
    path.write_text(json.dumps(data), encoding="utf-8")
    recipe = render_application_files(load_manifest(path))[0][1]
    checksum = hashlib.md5(b"Different license contents\r\n").hexdigest()
    assert 'S = "${UNPACKDIR}/bundle/."' in recipe
    assert f'file://${{UNPACKDIR}}/bundle/licenses/COPYING;md5={checksum}' in recipe
    assert 'LICENSE = "MIT & BSD-3-Clause"' in recipe


@pytest.mark.skipif(shutil.which("cmake") is None, reason="CMake is not installed")
def test_native_cmake_install(manifest: Manifest, tmp_path: Path) -> None:
    build = tmp_path / "cmake-build"
    stage = tmp_path / "image"
    recipe = render_application_files(manifest)[0][1]
    cmake_options = shlex.split(re.search(r'^EXTRA_OECMAKE \+= "(.*)"$', recipe, re.M)[1])
    subprocess.run([
        "cmake", "-S", str(manifest.app.source_dir), "-B", str(build),
        "-DCMAKE_INSTALL_PREFIX=/usr", "-DCMAKE_INSTALL_BINDIR=bin",
        "-DCMAKE_INSTALL_DATADIR=share", *cmake_options,
    ], check=True, capture_output=True, text=True)
    subprocess.run(["cmake", "--build", str(build)], check=True, capture_output=True, text=True)
    subprocess.run(["cmake", "--install", str(build)], env={**os.environ, "DESTDIR": str(stage)},
                   check=True, capture_output=True, text=True)
    executable = stage / "usr/bin/visible-app"
    assert executable.is_file() and os.access(executable, os.X_OK)
    assert not (stage / "usr/bin/internal_target").exists()
    assert (stage / "usr/share/mosaic/apps/example/resource.txt").read_text() == "Application resource\n"
    metadata = read_metadata(install_metadata(recipe, stage))
    assert metadata["applications"][0]["code"] == "/usr/bin/visible-app"
    result = subprocess.run([str(executable)], check=True, capture_output=True, text=True)
    assert result.stdout.strip() == metadata["id"]
