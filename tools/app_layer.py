from pathlib import Path
from app_manifest import Manifest

def generate_layers(manifests: list[Manifest], output: Path) -> None:
    """Generate bitbake recipes based on application manifests"""
