"""Read and validate application bundles without generating files"""

import json
import re
import tomllib
from dataclasses import dataclass
from pathlib import Path
from typing import Annotated, ClassVar, Literal, NoReturn, Self, cast

from pydantic import (
    AfterValidator, BaseModel, BeforeValidator, ConfigDict, DirectoryPath, Field,
    FilePath, PrivateAttr, ValidationError, ValidationInfo, field_validator,
    model_validator,
)


class ManifestError(ValueError):
    """A manifest could not be read or contains an invalid field"""


def _text(value: str) -> str:
    if not value.strip():
        raise ValueError("expected a nonempty string")

    if any(ord(char) < 32 or ord(char) == 127 for char in value):
        raise ValueError("control characters are not allowed")

    return value


def _bundle_path(value: object, info: ValidationInfo) -> Path:
    if not isinstance(value, str):
        raise ValueError("expected a bundle-relative path string")

    relative = Path(_text(value))

    if relative.is_absolute():
        raise ValueError("expected a bundle-relative path")

    manifest_path = cast(Path, info.context)

    try:
        resolved = (manifest_path.parent / relative).resolve()
    except (OSError, RuntimeError, UnicodeError) as error:
        raise ValueError(str(error)) from error

    if not resolved.is_relative_to(manifest_path.parent):
        raise ValueError("path must stay inside the application bundle")

    return resolved


def _cmake_directory(value: Path) -> Path:
    if not (value / "CMakeLists.txt").is_file():
        raise ValueError("missing CMakeLists.txt")

    return value


def _unit_file(value: Path) -> Path:
    if not re.fullmatch(r"[A-Za-z0-9_.@:+-]+", value.name):
        raise ValueError("invalid unit filename")

    return value


Text = Annotated[str, AfterValidator(_text)]
Identifier = Annotated[Text, Field(pattern=r"^[a-z0-9][a-z0-9-]*$")]
Dependency = Annotated[Text, Field(pattern=r"^[a-z0-9][a-z0-9.+-]*$")]
Argument = Annotated[str, Field(pattern=r"^[^\x00]*$")]
BundleFile = Annotated[FilePath, BeforeValidator(_bundle_path)]
SourceDirectory = Annotated[DirectoryPath, BeforeValidator(_bundle_path)]
UnitFile = Annotated[BundleFile, AfterValidator(_unit_file)]


class ManifestModel(BaseModel):
    model_config: ClassVar[ConfigDict] = ConfigDict(strict=True, extra="forbid")


class Component(ManifestModel):
    source_dir: SourceDirectory
    build_dependencies: list[Dependency] = Field(default_factory=list)
    runtime_dependencies: list[Dependency] = Field(default_factory=list)


class Application(Component):
    ui_toolkit: Literal["widgets", "quick"]
    source_dir: Annotated[SourceDirectory, AfterValidator(_cmake_directory)]
    executable: Annotated[Text, Field(pattern=r"^[A-Za-z0-9][A-Za-z0-9._+-]*$")]
    arguments: list[Argument] = Field(default_factory=list)


@dataclass(frozen=True, order=True)
class Crate:
    name: str
    version: str
    checksum: str


def _cargo_crates(lockfile: Path) -> tuple[Crate, ...]:
    with lockfile.open("rb") as stream:
        lock = tomllib.load(stream)

    packages = lock.get("package")

    if not isinstance(packages, list) or not packages:
        raise ValueError("Cargo.lock: expected a nonempty package array")

    checksums_by_package: dict[tuple[str, str, str | None], str | None] = {}
    crates: set[Crate] = set()

    for index, package in enumerate(packages):
        field = f"Cargo.lock: package[{index}]"

        if not isinstance(package, dict):
            raise ValueError(f"{field}: expected a package table")

        name, version = package.get("name"), package.get("version")

        if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]*", name):
            raise ValueError(f"{field}.name: invalid crate name for recipe serialization")
        if not isinstance(version, str) or not re.fullmatch(
            r"[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?(?:\+[A-Za-z0-9.-]+)?", version
        ):
            raise ValueError(f"{field}.version: invalid crate version for recipe serialization")

        source = package.get("source")

        if "source" in package and source != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError(f"{field}.source: only crates.io registry dependencies are supported")

        checksum = package.get("checksum")

        if source is not None:
            if not isinstance(checksum, str) or not re.fullmatch(r"[0-9a-fA-F]{64}", checksum):
                raise ValueError(f"{field}.checksum: expected a SHA-256 checksum")
            checksum = checksum.lower()
            crates.add(Crate(name, version, checksum))
        elif "checksum" in package:
            raise ValueError(f"{field}.checksum: local packages must not have a registry checksum")

        package_key = (name, version, source)

        if (
            package_key in checksums_by_package
            and checksums_by_package[package_key] != checksum
        ):
            raise ValueError(f"{field}: conflicting duplicate package")

        checksums_by_package[package_key] = checksum

    return tuple(sorted(crates))


class Service(Component):
    id: Identifier
    unit: Annotated[list[UnitFile], Field(min_length=1)]
    start: Literal["boot"]
    qt: bool = False
    notifications: bool = False
    _build_system: Literal["cmake", "cargo"] = PrivateAttr()
    _crates: tuple[Crate, ...] = PrivateAttr(default=())

    @property
    def build_system(self) -> Literal["cmake", "cargo"]:
        return self._build_system

    @property
    def crates(self) -> tuple[Crate, ...]:
        return self._crates

    @model_validator(mode="after")
    def detect_build_system(self, info: ValidationInfo) -> Self:
        bundle = cast(Path, info.context).parent
        cmake = self.source_dir / "CMakeLists.txt"
        cargo = self.source_dir / "Cargo.toml"

        try:
            if cmake.is_file() == cargo.is_file():
                raise ValueError("require exactly one of CMakeLists.txt or Cargo.toml")

            self._build_system = "cmake" if cmake.is_file() else "cargo"

            if self.qt and self.build_system != "cmake":
                raise ValueError("qt: requires a CMake service")

            required_build_files = (
                [cmake] if self.build_system == "cmake" else [cargo, self.source_dir / "Cargo.lock"]
            )

            for path in required_build_files:
                if not path.resolve().is_relative_to(bundle):
                    raise ValueError(f"{path.name}: path must stay inside the application bundle")
                if not path.is_file():
                    raise ValueError(f"missing {path.name}")

            if self.build_system == "cargo":
                self._crates = _cargo_crates(self.source_dir / "Cargo.lock")
        except (OSError, RuntimeError, UnicodeError, ValueError) as error:
            raise ValueError(f"source_dir: {error}") from error

        return self

    @field_validator("unit", mode="before")
    @classmethod
    def unit_list(cls, value: object) -> object:
        return [value] if isinstance(value, str) else value

    @model_validator(mode="after")
    def check_notification_units(self) -> Self:
        if not self.notifications:
            return self

        units = [unit for unit in self.unit if unit.suffix == ".service"]
        if not units:
            raise ValueError("notifications: requires at least one .service unit")

        for unit in units:
            try:
                contents = unit.read_text(encoding="utf-8")
            except (OSError, UnicodeError) as error:
                raise ValueError(f"unit: cannot read {unit.name}: {error}") from error
            identity = re.search(r"^[ \t]*(User|DynamicUser)[ \t]*=", contents, re.MULTILINE)
            if identity:
                raise ValueError(f"notifications: leave {identity[1]}= unset in {unit.name}")
        return self


class Profile(ManifestModel):
    settings: dict[str, object]


class Manifest(ManifestModel):
    schema_version: Annotated[int, Field(ge=1, le=1)]
    id: Identifier
    name: Text
    version: Annotated[Text, Field(pattern=r"^[0-9][A-Za-z0-9.+~]*$")]
    enabled: bool
    include_in_prod: bool
    license: Text
    license_file: BundleFile
    app: Application
    services: list[Service] = Field(default_factory=list)
    profiles: dict[Literal["dev", "prod"], Profile] = Field(default_factory=dict)
    _manifest_path: Path = PrivateAttr()

    @property
    def manifest_path(self) -> Path:
        return self._manifest_path

    @model_validator(mode="after")
    def check_services(self, info: ValidationInfo) -> Self:
        self._manifest_path = cast(Path, info.context)
        service_ids: set[str] = set()
        unit_names: set[str] = set()

        for index, service in enumerate(self.services):
            if service.id in service_ids:
                raise ValueError(f"services[{index}].id: duplicate service ID")

            service_ids.add(service.id)

            for unit in service.unit:
                if unit.name in unit_names:
                    raise ValueError(f"services[{index}].unit: duplicate unit filename")

                unit_names.add(unit.name)

        return self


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
    """Return a validated model with absolute paths and its manifest location"""
    try:
        path = path.resolve()
        manifest_data = cast(object, json.loads(
            path.read_text(encoding="utf-8"),
            object_pairs_hook=_unique_keys,
            parse_constant=_invalid_constant,
        ))

        return Manifest.model_validate(manifest_data, context=path)
    except ValidationError as error:
        first_error = error.errors(include_url=False, include_input=False, include_context=False)[0]
        field = "manifest" + "".join(
            f"[{part}]" if isinstance(part, int) else f".{part}" for part in first_error["loc"]
        )
        raise ManifestError(f"{path}: {field}: {first_error['msg']}") from error
    except (OSError, RuntimeError, UnicodeError, ValueError) as error:
        raise ManifestError(f"{path}: {error}") from error


def load_manifests(apps_dir: Path) -> list[Manifest]:
    """Load all bundles in directory order, including disabled bundles"""
    try:
        apps_dir = apps_dir.resolve()
    except (OSError, RuntimeError, UnicodeError) as error:
        raise ManifestError(f"{apps_dir}: apps_dir: {error}") from error

    if not apps_dir.is_dir():
        raise ManifestError(f"{apps_dir}: apps_dir: directory does not exist")

    manifests: list[Manifest] = []
    app_ids: dict[str, Path] = {}
    unit_names: dict[str, Path] = {}

    for path in sorted(apps_dir.glob("*/mosaic-app.json")):
        manifest = load_manifest(path)

        if manifest.id in app_ids:
            raise ManifestError(f"{path}: id: {manifest.id!r} is already declared in {app_ids[manifest.id]}")

        app_ids[manifest.id] = path

        for index, service in enumerate(manifest.services):
            for unit in service.unit:
                if unit.name in unit_names:
                    raise ManifestError(
                        f"{path}: services[{index}].unit: {unit.name!r} "
                        + f"is already declared in {unit_names[unit.name]}"
                    )

                unit_names[unit.name] = path

        manifests.append(manifest)

    return manifests
