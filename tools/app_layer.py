"""Orchestrate application recipes and generated layer output"""

import hashlib
import json
from pathlib import Path
import re
import shutil
import tempfile

if __package__:
    from .app_manifest import Manifest, Service
else:
    from app_manifest import Manifest, Service


def _recipe_path(manifest: Manifest, field: str, path: Path, *, unit: bool = False) -> str:
    pattern = r"[A-Za-z0-9_./@:+-]+" if unit else r"[A-Za-z0-9_./+-]+"
    if not re.fullmatch(pattern, path.as_posix()):
        raise ValueError(
            f"{manifest.manifest_path}: {field}: cannot serialize path in BitBake "
            "(use ASCII letters, digits, underscores, dots, slashes, + or -)"
        )
    return path.as_posix()


def _recipe_license(manifest: Manifest) -> str:
    if any(char in manifest.license for char in '\\"$'):
        raise ValueError(
            f"{manifest.manifest_path}: license: cannot serialize quotes, backslashes "
            "or dollar signs in a BitBake literal"
        )
    return hashlib.md5(manifest.license_file.read_bytes()).hexdigest()


def render_application_files(manifest: Manifest) -> list[tuple[Path, str]]:
    """Render one application recipe from validated bundle paths without writing files"""
    bundle = manifest.manifest_path.parent
    source = manifest.app.source_dir.relative_to(bundle)
    license_file = manifest.license_file.relative_to(bundle)
    for field, path in (("bundle", bundle), ("app.source_dir", source),
                        ("license_file", license_file)):
        _recipe_path(manifest, field, path)
    checksum = _recipe_license(manifest)

    package = f"mosaic-app-{manifest.id}"
    unpacked = "${UNPACKDIR}/" + bundle.name
    quick = manifest.app.ui_toolkit == "quick"
    build_dependencies = sorted({
        "qtbase",
        *(["qtdeclarative", "qtdeclarative-native"] if quick else []),
        *manifest.app.build_dependencies,
    })
    runtime_dependencies = sorted({
        "qtbase-plugins",
        *(["qtdeclarative-qmlplugins"] if quick else []),
        *manifest.app.runtime_dependencies,
        *(f"mosaic-service-{manifest.id}-{service.id}" for service in manifest.services),
    })
    metadata = {
        "id": manifest.id,
        "name": {"en": manifest.name},
        "version": manifest.version,
        "applications": [{
            "id": manifest.id,
            "code": manifest.app.executable,
            "runtime": "native",
            "runtimeParameters": {"arguments": manifest.app.arguments},
            "supportsApplicationInterface": False,
        }],
    }
    # Escape dollars before embedding JSON so BitBake cannot expand launch data
    serialized = json.dumps(metadata, ensure_ascii=True).replace("$", r"\u0024")
    recipe = f'''SUMMARY = "Mosaic application {manifest.id}"
LICENSE = "{manifest.license}"
LIC_FILES_CHKSUM = "file://{unpacked}/{license_file.as_posix()};md5={checksum}"

FILESEXTRAPATHS:prepend := "{bundle.parent.as_posix()}:"
SRC_URI = "file://{bundle.name};unpack=0"
S = "{unpacked}/{source.as_posix()}"

inherit qt6-cmake

DEPENDS += "{' '.join(build_dependencies)}"
RDEPENDS:${{PN}} += "{' '.join(runtime_dependencies)}"
EXTRA_OECMAKE += "-DMOSAIC_APP_EXECUTABLE={manifest.app.executable}"

python mosaic_install_app_metadata() {{
    import json
    import os

    metadata = json.loads({serialized!r})
    application = metadata["applications"][0]
    application["code"] = os.path.join(d.getVar("bindir"), application["code"])
    executable = d.getVar("D") + application["code"]
    if not os.path.isfile(executable) or not os.access(executable, os.X_OK):
        bb.fatal("Expected executable at %s: set the CMake target OUTPUT_NAME "
                "from MOSAIC_APP_EXECUTABLE and install it into CMAKE_INSTALL_BINDIR"
                % executable)

    directory = d.getVar("D") + d.getVar("datadir") + "/mosaic/apps/" + metadata["id"]
    os.makedirs(directory, exist_ok=True)
    with open(os.path.join(directory, "info.yaml"), "w", encoding="utf-8") as stream:
        stream.write("%YAML 1.2\\n---\\nformatVersion: 1\\nformatType: am-package\\n---\\n")
        json.dump(metadata, stream, ensure_ascii=True, indent=2)
        stream.write("\\n")
}}

do_install[postfuncs] += "mosaic_install_app_metadata"
FILES:${{PN}} += "${{datadir}}/mosaic/apps/{manifest.id}"
'''
    return [(Path(f"recipes-apps/{package}/{package}_{manifest.version}.bb"), recipe)]


def render_service_files(manifest: Manifest, service: Service) -> list[tuple[Path, str]]:
    """Render one CMake or Cargo service recipe without writing files"""
    bundle = manifest.manifest_path.parent
    field = f"services[{service.id}]"
    _recipe_path(manifest, "bundle", bundle)
    source = _recipe_path(manifest, f"{field}.source_dir", service.source_dir.relative_to(bundle))
    license_file = _recipe_path(manifest, "license_file", manifest.license_file.relative_to(bundle))
    checksum = _recipe_license(manifest)
    units = sorted(service.unit, key=lambda unit: unit.name)
    unit_paths = [
        _recipe_path(manifest, f"{field}.unit", unit.relative_to(bundle), unit=True)
        for unit in units
    ]
    package = f"mosaic-service-{manifest.id}-{service.id}"
    unpacked = "${UNPACKDIR}/" + bundle.name
    build_class = "qt6-cmake" if service.qt else service.build_system
    recipe = f'''SUMMARY = "Mosaic service {manifest.id}-{service.id}"
LICENSE = "{manifest.license}"
LIC_FILES_CHKSUM = "file://{unpacked}/{license_file};md5={checksum}"

FILESEXTRAPATHS:prepend := "{bundle.parent.as_posix()}:"
SRC_URI = "file://{bundle.name};unpack=0"
S = "{unpacked}/{source}"

inherit {build_class} pkgconfig systemd
'''
    if service.crates:
        recipe += '\nSRC_URI += "' + " ".join(
            f"crate://crates.io/{crate.name}/{crate.version}" for crate in service.crates
        ) + '"\n'
        for crate in service.crates:
            recipe += f'SRC_URI[{crate.name}-{crate.version}.sha256sum] = "{crate.checksum}"\n'

    for variable, dependencies in (("DEPENDS", service.build_dependencies),
                                    ("RDEPENDS:${PN}", service.runtime_dependencies)):
        if dependencies:
            recipe += f'\n{variable} += "{" ".join(sorted(set(dependencies)))}"\n'

    recipe += '\ndo_install:append() {\n    install -d "${D}${systemd_system_unitdir}"\n'
    for unit, path in zip(units, unit_paths):
        recipe += (f'    install -m 0644 "{unpacked}/{path}" '
                   f'"${{D}}${{systemd_system_unitdir}}/{unit.name}"\n')
    recipe += '}\n\n'
    recipe += f'SYSTEMD_SERVICE:${{PN}} = "{" ".join(unit.name for unit in units)}"\n'
    recipe += 'SYSTEMD_AUTO_ENABLE:${PN} = "enable"\n'
    recipe += 'FILES:${PN} += "' + " ".join(
        "${systemd_system_unitdir}/" + unit.name for unit in units
    ) + '"\n'
    return [(Path(f"recipes-services/{package}/{package}_{manifest.version}.bb"), recipe)]


def render_layer_config(manifests: list[Manifest]) -> str:
    """Render layer registration and profile package lists without writing files"""
    enabled = sorted(
        (manifest for manifest in manifests if manifest.enabled),
        key=lambda manifest: manifest.id,
    )

    common = " ".join(f"mosaic-app-{manifest.id}"
        for manifest in enabled if manifest.include_in_prod)
    dev_only = " ".join(f"mosaic-app-{manifest.id}"
        for manifest in enabled if not manifest.include_in_prod)

    return f'''BBPATH .= ":${{LAYERDIR}}"

BBFILES += "${{LAYERDIR}}/recipes-*/*/*.bb"

BBFILE_COLLECTIONS += "mosaic-apps"
BBFILE_PATTERN_mosaic-apps := "^${{LAYERDIR}}/"
BBFILE_PRIORITY_mosaic-apps = "6"
BBFILE_PATTERN_IGNORE_EMPTY_mosaic-apps = "1"

LAYERDEPENDS_mosaic-apps = "core qt6-layer"
LAYERSERIES_COMPAT_mosaic-apps = "wrynose"

MOSAIC_APPS_COMMON = "{common}"
MOSAIC_APPS_DEV_ONLY = "{dev_only}"
'''


def generate_layers(manifests: list[Manifest], output: Path) -> None:
    """Build the generated layer from validated manifests, rendering everything before writes"""
    enabled = sorted(
        (manifest for manifest in manifests if manifest.enabled),
        key=lambda manifest: manifest.id,
    )
    files: list[tuple[Path, str]] = []

    for manifest in enabled:
        files.extend(render_application_files(manifest))
        for service in sorted(manifest.services, key=lambda service: service.id):
            files.extend(render_service_files(manifest, service))

    files.append((Path("conf/layer.conf"), render_layer_config(enabled)))
    validate_layer_output(output, manifests)
    replace_layer(output, files)


def validate_layer_output(output: Path, manifests: list[Manifest]) -> None:
    """Prevent package collisions and output overlapping source bundles"""
    destination = output.resolve()
    packages: set[str] = set()

    for manifest in manifests:
        bundle = manifest.manifest_path.parent.resolve()
        if destination.is_relative_to(bundle) or bundle.is_relative_to(destination):
            raise ValueError(f"{output}: \
                generated layer must not overlap application bundle {bundle}")
        if not manifest.enabled:
            continue

        components = [f"mosaic-app-{manifest.id}"]
        components.extend(f"mosaic-service-{manifest.id}-{service.id}"
                          for service in manifest.services)
        for package in components:
            if package in packages:
                raise ValueError(f"{manifest.manifest_path}: duplicate generated package {package}")
            packages.add(package)


def replace_layer(output: Path, files: list[tuple[Path, str]]) -> None:
    """Replace a validated generated-only destination with UTF-8 files

    Stage beside the destination, then swap directories and remove stale output
    Restore the previous layer if installation fails, retaining its backup if
    restoration also fails
    """
    if output.is_symlink() or (output.exists() and not output.is_dir()):
        raise ValueError(f"{output}: expected a generated layer directory")

    output.parent.mkdir(parents=True, exist_ok=True)
    workspace = Path(tempfile.mkdtemp(prefix=f".{output.name}-", dir=output.parent))
    staged = workspace / "new"
    backup = workspace / "old"
    installed = False

    try:
        staged.mkdir()
        for relative, text in files:
            if relative.is_absolute() or ".." in relative.parts:
                raise ValueError(f"{relative}: expected layer-relative path")

            destination = staged / relative
            destination.parent.mkdir(parents=True, exist_ok=True)

            with destination.open("x", encoding="utf-8", newline="\n") as stream:
                _ = stream.write(text)

        if output.exists():
            _ = output.rename(backup)
        try:
            _ = staged.rename(output)
        except OSError:
            if backup.exists():
                _ = backup.rename(output)
            raise
        installed = True
    finally:
        if installed or not backup.exists():
            shutil.rmtree(workspace)
