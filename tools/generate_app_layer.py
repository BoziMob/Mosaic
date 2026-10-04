"""Generate a Yocto application layer from user application manifests"""

import argparse
from pathlib import Path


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
    _ = parser.parse_args()

    # TODO: Read and validate manifests with app_manifest before writing output
    # TODO: Generate the layer from the validated data with app_layer
    parser.exit(1, "error: application layer generation is not implemented yet\n")


if __name__ == "__main__":
    main()
