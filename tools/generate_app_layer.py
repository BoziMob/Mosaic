"""Generate a Yocto application layer from user application manifests"""

import argparse
from pathlib import Path

if __package__:
    from . import app_layer
    from .app_manifest import load_manifests
else:
    import app_layer
    from app_manifest import load_manifests


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)

    _ = parser.add_argument(
        "--apps-dir",
        type=Path,
        required=True,
        help="Directory containing application bundles",
    )
    _ = parser.add_argument(
        "--output",
        type=Path,
        required=True,
        help="Destination for the generated BitBake layer",
    )

    args = parser.parse_args()

    try:
        manifests = load_manifests(args.apps_dir)
        app_layer.generate_layers(manifests, args.output)
    except (ValueError, OSError) as error:
        parser.exit(1, f"error: {error}\n")


if __name__ == "__main__":
    main()
