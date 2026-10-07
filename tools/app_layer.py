"""Orchestrate application recipes and generated layer output"""

from pathlib import Path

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
