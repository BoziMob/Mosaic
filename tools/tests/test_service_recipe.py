"""Service validation, recipe rendering, and native installation checks"""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import textwrap

import pytest

from tools.app_layer import render_service_files
from tools.app_manifest import Crate, Manifest, ManifestError, load_manifest, load_manifests


@pytest.fixture
def bundle(tmp_path: Path) -> Path:
    bundle = tmp_path / "bundle"
    (bundle / "app").mkdir(parents=True)
    (bundle / "app/CMakeLists.txt").touch()
    (bundle / "service").mkdir()
    (bundle / "LICENSE").write_bytes(b"Test license\r\n")
    (bundle / "worker.service").write_bytes(
        b"[Service]\r\nExecStart=/usr/bin/worker\r\n[Install]\r\nWantedBy=multi-user.target\r\n"
    )
    (bundle / "mosaic-app.json").write_text(json.dumps({
        "schema_version": 1, "id": "example", "name": "Example", "version": "1.2.3",
        "enabled": True, "include_in_prod": False, "license": "MIT", "license_file": "LICENSE",
        "app": {"ui_toolkit": "widgets", "source_dir": "app", "executable": "example"},
        "services": [{"id": "worker", "source_dir": "service", "unit": "worker.service", "start": "boot"}],
    }))
    return bundle


def update(bundle: Path, **fields: object) -> None:
    path = bundle / "mosaic-app.json"
    data = json.loads(path.read_text())
    data.update(fields)
    path.write_text(json.dumps(data))


def load(bundle: Path) -> Manifest:
    return load_manifest(bundle / "mosaic-app.json")


def render(bundle: Path) -> str:
    manifest = load(bundle)
    return render_service_files(manifest, manifest.services[0])[0][1]


def cargo(bundle: Path, packages: list[dict] | None = None) -> None:
    (bundle / "service/Cargo.toml").write_text('[package]\nname = "worker"\nversion = "1.0.0"\nedition = "2021"\n')
    if packages is None:
        packages = [{"name": "worker", "version": "1.0.0"}]
    content = "version = 3\n"
    for package in packages:
        content += "\n[[package]]\n"
        content += "".join(f"{key} = {json.dumps(value)}\n" for key, value in package.items())
    (bundle / "service/Cargo.lock").write_text(content)


def registry(name: str = "libc", version: str = "0.2.1", **fields: object) -> dict:
    return {"name": name, "version": version,
            "source": "registry+https://github.com/rust-lang/crates.io-index",
            "checksum": "a" * 64, **fields}


@pytest.mark.parametrize("kind", ["cmake", "cargo"])
def test_detection_and_derived_fields(bundle: Path, kind: str) -> None:
    if kind == "cmake":
        (bundle / "service/CMakeLists.txt").touch()
    else:
        cargo(bundle)
    service = load(bundle).services[0]
    assert service.build_system == kind
    assert service.qt is False
    assert service.notifications is False
    assert service.crates == ()
    assert "build_system" not in service.model_dump()
    assert "crates" not in service.model_dump()
    for field in ("build_system", "crates"):
        data = json.loads((bundle / "mosaic-app.json").read_text())
        data["services"][0][field] = kind if field == "build_system" else []
        update(bundle, services=data["services"])
        with pytest.raises(ManifestError, match=field):
            load(bundle)
        data["services"][0].pop(field)
        update(bundle, services=data["services"])


@pytest.mark.parametrize("case", ["both", "neither", "nested", "missing-lock", "lock-directory"])
def test_invalid_detection_even_when_disabled(bundle: Path, case: str) -> None:
    if case in ("both", "missing-lock", "lock-directory"):
        cargo(bundle)
    if case == "both":
        (bundle / "service/CMakeLists.txt").touch()
    if case in ("missing-lock", "lock-directory"):
        (bundle / "service/Cargo.lock").unlink()
    if case == "lock-directory":
        (bundle / "service/Cargo.lock").mkdir()
    if case == "nested":
        (bundle / "service/nested").mkdir()
        (bundle / "service/nested/CMakeLists.txt").touch()
    update(bundle, enabled=False)
    with pytest.raises(ManifestError, match=r"services\[0\].*source_dir"):
        load_manifests(bundle.parent)


@pytest.mark.parametrize("filename", ["CMakeLists.txt", "Cargo.toml", "Cargo.lock"])
def test_build_files_cannot_escape_bundle(bundle: Path, filename: str) -> None:
    if filename != "CMakeLists.txt":
        cargo(bundle)
        (bundle / "service" / filename).unlink()
    outside = bundle.parent / filename
    outside.write_text("outside")
    (bundle / "service" / filename).symlink_to(outside)
    with pytest.raises(ManifestError, match="stay inside the application bundle"):
        load(bundle)


def test_qt_cmake_service_recipe(bundle: Path) -> None:
    (bundle / "service/CMakeLists.txt").touch()
    data = json.loads((bundle / "mosaic-app.json").read_text())
    data["services"][0].update(qt=True, build_dependencies=["qtbase"])
    update(bundle, services=data["services"])

    recipe = render(bundle)
    assert 'inherit qt6-cmake pkgconfig systemd' in recipe
    assert 'DEPENDS += "qtbase"' in recipe


def test_qt_requires_cmake(bundle: Path) -> None:
    cargo(bundle)
    data = json.loads((bundle / "mosaic-app.json").read_text())
    data["services"][0]["qt"] = True
    update(bundle, services=data["services"], enabled=False)
    with pytest.raises(ManifestError, match="qt: requires a CMake service"):
        load(bundle)


def test_example_telemetry_uses_qt_cross_compilation() -> None:
    path = Path(__file__).resolve().parents[2] / "apps/example-application/mosaic-app.json"
    manifest = load_manifest(path)
    service = next(service for service in manifest.services if service.id == "telemetry")
    recipe = render_service_files(manifest, service)[0][1]
    assert 'inherit qt6-cmake pkgconfig systemd useradd' in recipe
    assert 'DEPENDS += "qtbase"' in recipe
    assert service.notifications


def test_application_still_requires_cmake(bundle: Path) -> None:
    cargo(bundle)
    (bundle / "app/CMakeLists.txt").unlink()
    (bundle / "app/Cargo.toml").touch()
    with pytest.raises(ManifestError, match=r"app.source_dir.*missing CMakeLists"):
        load(bundle)


@pytest.mark.parametrize("content", ["not TOML {", "version = 3", "package = []", "package = [1]", "[package]\nname = 'x'", "[[package]]\nname = 'x'"])
def test_malformed_lock(bundle: Path, content: str) -> None:
    cargo(bundle)
    (bundle / "service/Cargo.lock").write_text(content)
    with pytest.raises(ManifestError, match=r"services\[0\].*source_dir"):
        load(bundle)


@pytest.mark.parametrize("fields", [
    {"name": "bad/name"}, {"name": "${PN}"}, {"name": 1},
    {"version": "1.0.0;name=evil"}, {"version": "1.0.0\n"}, {"version": 1},
    {"checksum": "z" * 64}, {"checksum": "a" * 63}, {"checksum": 1},
    {"source": "git+https://example.com/repo#abc"},
    {"source": "registry+https://example.com/index"}, {"source": 1},
])
def test_invalid_registry_records(bundle: Path, fields: dict) -> None:
    cargo(bundle, [registry(**fields)])
    with pytest.raises(ManifestError, match="Cargo.lock.*package"):
        load(bundle)


def test_missing_checksum_and_conflicting_duplicates(bundle: Path) -> None:
    package = registry()
    del package["checksum"]
    cargo(bundle, [package])
    with pytest.raises(ManifestError, match="checksum"):
        load(bundle)
    cargo(bundle, [registry(), registry(checksum="b" * 64)])
    with pytest.raises(ManifestError, match="conflicting duplicate"):
        load(bundle)


def test_crates_are_sorted_deduplicated_and_local_packages_are_omitted(bundle: Path) -> None:
    packages = [registry("zeta"), registry("libc", "0.2.2+build.1"), registry(),
                registry(checksum="A" * 64), {"name": "worker", "version": "1.0.0"},
                {"name": "local-helper", "version": "0.1.0"}]
    cargo(bundle, packages)
    service = load(bundle).services[0]
    assert service.crates == (Crate("libc", "0.2.1", "a" * 64),
                              Crate("libc", "0.2.2+build.1", "a" * 64), Crate("zeta", "0.2.1", "a" * 64))
    recipe = render(bundle)
    assert 'inherit cargo pkgconfig systemd' in recipe
    for crate in service.crates:
        assert recipe.count(f"crate://crates.io/{crate.name}/{crate.version}") == 1
        assert f'SRC_URI[{crate.name}-{crate.version}.sha256sum] = "{crate.checksum}"' in recipe
    assert "crate://crates.io/worker" not in recipe
    assert "local-helper" not in recipe
    assert "CARGO_BUILD_FLAGS" not in recipe
    assert "CARGO_DISABLE_BITBAKE_VENDORING" not in recipe
    assert not re.search(r"^do_(configure|compile|install)\(\)", recipe, re.M)
    cargo(bundle, list(reversed(packages)))
    assert render(bundle) == recipe


def stage_units(recipe: str, bundle: Path, stage: Path, unpack_dir: Path | None = None) -> None:
    body = re.search(r"do_install:append\(\) \{\n(.*?)\n\}", recipe, re.S)[1]
    for variable, value in {"UNPACKDIR": str(unpack_dir or bundle.parent), "D": str(stage),
                            "systemd_system_unitdir": "/usr/lib/systemd/system"}.items():
        body = body.replace("${" + variable + "}", value)
    subprocess.run(["sh", "-eu", "-c", body], check=True, capture_output=True, text=True)


@pytest.mark.skipif(shutil.which("cargo") is None, reason="Cargo is not installed")
def test_rust_notification_client_is_available_after_unpack(
    bundle: Path, tmp_path: Path, monkeypatch: pytest.MonkeyPatch,
) -> None:
    cargo(bundle, [
        {"name": "worker", "version": "1.0.0", "dependencies": ["mosaic-notifications"]},
        {"name": "mosaic-notifications", "version": "0.1.0"},
    ])
    with (bundle / "service/Cargo.toml").open("a") as manifest:
        manifest.write('[dependencies]\nmosaic-notifications = { path = "../../../shell/rust/mosaic-notifications" }\n')
    (bundle / "service/src").mkdir()
    (bundle / "service/src/main.rs").write_text(
        'fn main() { println!("{}", mosaic_notifications::identity()); }\n')
    data = json.loads((bundle / "mosaic-app.json").read_text())
    data["services"][0]["notifications"] = True
    update(bundle, services=data["services"])

    clients = tmp_path / "clients"
    library = clients / "mosaic-notifications"
    (library / "src").mkdir(parents=True)
    (library / "Cargo.toml").write_text(
        '[package]\nname = "mosaic-notifications"\nversion = "0.1.0"\nedition = "2021"\n')
    (library / "src/lib.rs").write_text('pub fn identity() -> &\'static str { "shared client" }\n')
    monkeypatch.setattr("tools.app_layer.RUST_CLIENTS_DIR", clients)
    recipe = render(bundle)
    assert 'inherit cargo pkgconfig systemd useradd' in recipe

    unpack = tmp_path / "unpacked"
    search = re.search(r'^FILESEXTRAPATHS:prepend := "(.*)"$', recipe, re.M)[1].strip(":").split(":")
    uris = re.search(r'^SRC_URI = "(.*)"$', recipe, re.M)[1].split()
    for uri in uris:
        name, *parameters = uri.removeprefix("file://").split(";")
        options = dict(parameter.split("=", 1) for parameter in parameters)
        source = next(Path(path) / name for path in search if (Path(path) / name).is_dir())
        shutil.copytree(source, unpack / options.get("subdir", "") / name)
    source = Path(re.search(r'^S = "(.*)"$', recipe, re.M)[1].replace("${UNPACKDIR}", str(unpack)))
    target = tmp_path / "target"
    subprocess.run(["cargo", "build", "--frozen", "--offline", "--manifest-path",
                    str(source / "Cargo.toml"), "--target-dir", str(target)],
                   env={**os.environ, "CARGO_HOME": str(tmp_path / "cargo-home")},
                   check=True, capture_output=True, text=True)
    result = subprocess.run([str(target / "debug/worker")], check=True, capture_output=True, text=True)
    assert result.stdout.strip() == "shared client"
    stage = tmp_path / "stage"
    stage_units(recipe, bundle, stage, unpack)
    assert (stage / "usr/lib/systemd/system/worker.service").read_bytes() == (bundle / "worker.service").read_bytes()
    assert (stage / "usr/lib/systemd/system/worker.service.d/mosaic-notifications.conf").is_file()


def test_notification_opt_in_installs_service_account_dropin(bundle: Path, tmp_path: Path) -> None:
    (bundle / "service/CMakeLists.txt").touch()
    (bundle / "worker.timer").write_text("[Timer]\nOnBootSec=1min\n")
    data = json.loads((bundle / "mosaic-app.json").read_text())
    data["services"][0].update(unit=["worker.timer", "worker.service"], notifications=True)
    update(bundle, services=data["services"])

    recipe = render(bundle)
    assert 'inherit cmake pkgconfig systemd useradd' in recipe
    assert 'USERADD_DEPENDS = "shell"' in recipe
    assert 'RDEPENDS:${PN} += "shell"' in recipe
    assert '--user-group --groups mosaic-notifications' in recipe
    account = re.search(r' (mosaic-notify-[0-9a-f]{16})"$', recipe, re.MULTILINE)[1]
    packaged_files = recipe.split('FILES:${PN} += "', maxsplit=1)[1].split('"', maxsplit=1)[0]
    assert "${systemd_system_unitdir}/worker.service.d/mosaic-notifications.conf" in packaged_files.split()

    stage = tmp_path / "stage"
    stage_units(recipe, bundle, stage)
    units = stage / "usr/lib/systemd/system"
    assert (units / "worker.service").read_bytes() == (bundle / "worker.service").read_bytes()
    dropin = units / "worker.service.d/mosaic-notifications.conf"
    assert dropin.read_text() == f"[Service]\nUser={account}\n"
    assert dropin.stat().st_mode & 0o777 == 0o644
    assert not (units / "worker.timer.d").exists()


@pytest.mark.parametrize(("unit", "directive", "message"), [
    ("worker.timer", "", r"requires at least one \.service unit"),
    ("worker.service", "User=root", "leave User= unset"),
    ("worker.service", "DynamicUser=yes", "leave DynamicUser= unset"),
])
def test_notification_opt_in_rejects_incompatible_units(
    bundle: Path, unit: str, directive: str, message: str
) -> None:
    (bundle / "service/CMakeLists.txt").touch()
    (bundle / unit).write_text(f"[Service]\n{directive}\n")
    data = json.loads((bundle / "mosaic-app.json").read_text())
    data["services"][0].update(unit=unit, notifications=True)
    update(bundle, services=data["services"])

    with pytest.raises(ManifestError, match=message):
        load(bundle)


@pytest.mark.parametrize("kind", ["cmake", "cargo"])
def test_recipe_units_dependencies_and_no_writes(bundle: Path, tmp_path: Path, kind: str) -> None:
    if kind == "cmake":
        (bundle / "service/CMakeLists.txt").touch()
    else:
        cargo(bundle)
    directory = bundle / "units@bus:1"
    directory.mkdir()
    (directory / "a@bus:1.service").write_bytes(b"[Service]\nExecStart=/usr/bin/worker --label='${literal}'\n")
    data = json.loads((bundle / "mosaic-app.json").read_text())
    service = data["services"][0]
    service.update(unit=["worker.service", "units@bus:1/a@bus:1.service"],
                   build_dependencies=["zlib", "openssl", "zlib"],
                   runtime_dependencies=["bash", "zlib", "bash"])
    update(bundle, services=data["services"])
    before = {p: (p.read_bytes(), p.stat().st_mode) for p in bundle.rglob("*") if p.is_file()}
    manifest = load(bundle)
    files = render_service_files(manifest, manifest.services[0])
    assert len(files) == 1
    path, recipe = files[0]
    assert path == Path("recipes-services/mosaic-service-example-worker/mosaic-service-example-worker_1.2.3.bb")
    assert 'SRC_URI = "file://bundle;unpack=0"' in recipe
    assert f'FILESEXTRAPATHS:prepend := "{bundle.parent}:"' in recipe
    assert 'S = "${UNPACKDIR}/bundle/service"' in recipe
    checksum = hashlib.md5((bundle / "LICENSE").read_bytes()).hexdigest()
    assert f'LIC_FILES_CHKSUM = "file://${{UNPACKDIR}}/bundle/LICENSE;md5={checksum}"' in recipe
    assert 'LICENSE = "MIT"' in recipe
    assert f'inherit {kind} pkgconfig systemd' in recipe
    assert 'DEPENDS += "openssl zlib"' in recipe
    assert 'RDEPENDS:${PN} += "bash zlib"' in recipe
    assert 'SYSTEMD_SERVICE:${PN} = "a@bus:1.service worker.service"' in recipe
    assert 'SYSTEMD_AUTO_ENABLE:${PN} = "enable"' in recipe
    assert 'FILES:${PN} += "${systemd_system_unitdir}/a@bus:1.service ${systemd_system_unitdir}/worker.service"' in recipe
    assert "qt" not in recipe
    assert files == render_service_files(manifest, manifest.services[0])
    assert before == {p: (p.read_bytes(), p.stat().st_mode) for p in bundle.rglob("*") if p.is_file()}
    assert list(tmp_path.iterdir()) == [bundle]
    stage = tmp_path / "stage"
    stage_units(recipe, bundle, stage)
    for unit in manifest.services[0].unit:
        installed = stage / "usr/lib/systemd/system" / unit.name
        assert installed.read_bytes() == unit.read_bytes()
        assert installed.stat().st_mode & 0o777 == 0o644
    service["unit"].reverse()
    service["build_dependencies"].reverse()
    update(bundle, services=data["services"])
    assert render(bundle) == recipe


def test_no_empty_or_automatic_dependencies(bundle: Path) -> None:
    cargo(bundle)
    recipe = render(bundle)
    assert "DEPENDS" not in recipe
    assert "crate://" not in recipe


@pytest.mark.parametrize("field", ["source_dir", "unit", "license_file", "bundle"])
@pytest.mark.parametrize("unsafe", ["space here", '${PN}', 'quote"', 'back\\slash', 'semi;colon'])
def test_serialization_errors(bundle: Path, field: str, unsafe: str) -> None:
    (bundle / "service/CMakeLists.txt").touch()
    data = json.loads((bundle / "mosaic-app.json").read_text())
    if field == "bundle":
        destination = bundle.with_name(unsafe)
        bundle.rename(destination)
        bundle = destination
    elif field == "unit":
        (bundle / unsafe).mkdir()
        (bundle / "worker.service").rename(bundle / unsafe / "worker.service")
        data["services"][0][field] = f"{unsafe}/worker.service"
    elif field == "source_dir":
        (bundle / "service").rename(bundle / unsafe)
        data["services"][0][field] = unsafe
    else:
        (bundle / "LICENSE").rename(bundle / unsafe)
        data[field] = unsafe
    update(bundle, **data)
    with pytest.raises(ValueError, match=field + ": cannot serialize"):
        render(bundle)


@pytest.mark.skipif(shutil.which("cmake") is None, reason="CMake is not installed")
def test_native_cmake_install(bundle: Path, tmp_path: Path) -> None:
    (bundle / "service/CMakeLists.txt").write_text(textwrap.dedent('''\
        cmake_minimum_required(VERSION 3.16)
        project(worker LANGUAGES C)
        include(GNUInstallDirs)
        add_executable(worker main.c)
        install(TARGETS worker RUNTIME DESTINATION "${CMAKE_INSTALL_BINDIR}")
        '''))
    (bundle / "service/main.c").write_text("int main(void) { return 0; }\n")
    build, stage = tmp_path / "build", tmp_path / "stage"
    subprocess.run(["cmake", "-S", str(bundle / "service"), "-B", str(build),
                    "-DCMAKE_INSTALL_PREFIX=/usr", "-DCMAKE_INSTALL_BINDIR=bin"],
                   check=True, capture_output=True, text=True)
    subprocess.run(["cmake", "--build", str(build)], check=True, capture_output=True, text=True)
    subprocess.run(["cmake", "--install", str(build)], env={**os.environ, "DESTDIR": str(stage)},
                   check=True, capture_output=True, text=True)
    stage_units(render(bundle), bundle, stage)
    subprocess.run([str(stage / "usr/bin/worker")], check=True)


@pytest.mark.skipif(shutil.which("cargo") is None, reason="Cargo is not installed")
@pytest.mark.parametrize("workspace", [False, True])
def test_offline_cargo_with_bundled_path_dependency(bundle: Path, tmp_path: Path, workspace: bool) -> None:
    cargo(bundle, [{"name": "worker", "version": "1.0.0"}, {"name": "helper", "version": "1.0.0"}])
    source = bundle / "service"
    if workspace:
        (source / "Cargo.toml").write_text('[workspace]\nmembers = ["worker", "helper"]\nresolver = "2"\n')
        source = source / "worker"
        source.mkdir()
    (source / "Cargo.toml").write_text('[package]\nname = "worker"\nversion = "1.0.0"\nedition = "2021"\n'
                                       '[dependencies]\nhelper = { path = "../helper" }\n')
    (source / "src").mkdir()
    (source / "src/main.rs").write_text('fn main() { println!("{}", helper::message()); }\n')
    helper = source.parent / "helper"
    (helper / "src").mkdir(parents=True)
    (helper / "Cargo.toml").write_text('[package]\nname = "helper"\nversion = "1.0.0"\nedition = "2021"\n')
    (helper / "src/lib.rs").write_text('pub fn message() -> &\'static str { "bundled helper" }\n')
    environment = {**os.environ, "CARGO_HOME": str(tmp_path / "cargo-home")}
    subprocess.run(["cargo", "generate-lockfile", "--offline", "--manifest-path",
                    str(bundle / "service/Cargo.toml")], env=environment,
                   check=True, capture_output=True, text=True)
    original = (bundle / "service/Cargo.lock").read_bytes()
    target = tmp_path / "target"
    subprocess.run(["cargo", "build", "--frozen", "--offline", "--release", "--manifest-path",
                    str(bundle / "service/Cargo.toml"), "--target-dir", str(target)],
                   env=environment,
                   check=True, capture_output=True, text=True)
    assert (bundle / "service/Cargo.lock").read_bytes() == original
    assert load(bundle).services[0].crates == ()
    stage = tmp_path / "stage"
    cargo_class = (Path(__file__).resolve().parents[2]
                   / "yocto/sources/openembedded-core/meta/classes-recipe/cargo.bbclass").read_text()
    install = re.search(r"cargo_do_install \(\) \{\n(.*?)\n\}", cargo_class, re.S)[1]
    for variable, value in {"B": str(tmp_path), "D": str(stage), "CARGO_TARGET_SUBDIR": "release",
                            "bindir": "/usr/bin", "rustlibdir": "/usr/lib/rust",
                            "CARGO_INSTALL_LIBRARIES": ""}.items():
        install = install.replace("${" + variable + "}", value)
    subprocess.run(["sh", "-eu", "-c", "die() { echo \"$@\" >&2; exit 1; }\n"
                    + "cargo_install() {\n" + install + "\n}\ncargo_install"],
                   check=True, capture_output=True, text=True)
    executable = stage / "usr/bin/worker"
    assert executable.stat().st_mode & 0o777 == 0o755
    result = subprocess.run([str(executable)], check=True, capture_output=True, text=True)
    assert result.stdout == "bundled helper\n"
    stage_units(render(bundle), bundle, stage)
