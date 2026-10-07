"""Orchestrate application recipes and generated layer output"""

from pathlib import Path
import shutil
import tempfile

if __package__:
    from .app_manifest import Manifest
else:
    from app_manifest import Manifest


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
    validate_layer_output(files, output, manifests)
    replace_layer(output, files)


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
