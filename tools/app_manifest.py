"""Read and validate application bundles without generating files"""

import json
import re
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
SourceDirectory = Annotated[DirectoryPath, BeforeValidator(_bundle_path), AfterValidator(_cmake_directory)]
UnitFile = Annotated[BundleFile, AfterValidator(_unit_file)]


class ManifestModel(BaseModel):
    model_config: ClassVar[ConfigDict] = ConfigDict(strict=True, extra="forbid")


class Component(ManifestModel):
    source_dir: SourceDirectory
    build_dependencies: list[Dependency] = Field(default_factory=list)
    runtime_dependencies: list[Dependency] = Field(default_factory=list)


class Application(Component):
    executable: Annotated[Text, Field(pattern=r"^[A-Za-z0-9][A-Za-z0-9._+-]*$")]
    arguments: list[Argument] = Field(default_factory=list)


class Service(Component):
    id: Identifier
    unit: Annotated[list[UnitFile], Field(min_length=1)]
    start: Literal["boot"]

    @field_validator("unit", mode="before")
    @classmethod
    def unit_list(cls, value: object) -> object:
        return [value] if isinstance(value, str) else value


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
        raw = cast(object, json.loads(path.read_text(encoding="utf-8"),
                                      object_pairs_hook=_unique_keys, parse_constant=_invalid_constant))
        return Manifest.model_validate(raw, context=path)
    except ValidationError as error:
        detail = error.errors(include_url=False, include_input=False, include_context=False)[0]
        field = "manifest" + "".join(
            f"[{part}]" if isinstance(part, int) else f".{part}" for part in detail["loc"]
        )
        raise ManifestError(f"{path}: {field}: {detail['msg']}") from error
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
