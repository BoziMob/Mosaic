#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

if [ "$#" -ne 2 ]; then
    fail "Usage: $0 <prebuilt-binary-directory> <output-directory>"
fi
binaries=$(cd -- "$1" && pwd -P)
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
revision=$(git -C "$root" rev-parse HEAD)
version=$(git -C "$root" show "$revision:Cargo.toml" |
    sed -n '/^[[]workspace[.]package[]]$/,/^[[]/s/^version = "\([^"]*\)"$/\1/p')
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "Invalid release version: $version"

for binary in mosaic mosaic-studio; do
    [ -x "$binaries/$binary" ] || fail "Missing executable: $binaries/$binary"
    reported=$("$binaries/$binary" --version)
    expected="mosaic-studio $version"
    if [ "$binary" = mosaic ]; then
        expected="mosaic-cli $version"
    fi
    [ "$reported" = "$expected" ] || fail "Expected $expected, got: $reported"
done

case "$(uname -s)" in
    Linux) platform=linux ;;
    Darwin) platform=macos ;;
    *) fail "Packaging requires Linux or macOS." ;;
esac

# Submodule status uses the index. Require it to match the archive revision.
git -C "$root" diff --cached --quiet "$revision" || fail "Commit staged changes before packaging."
submodules=$(git -C "$root" submodule status --recursive)
if grep -qE '^[-+U]' <<< "$submodules"; then
    fail "Initialize pinned submodules with git submodule update --init --recursive."
fi

name="mosaic-studio-$version-$platform-$(uname -m)"
mkdir -p -- "$2"
output=$(cd -- "$2" && pwd -P)
staging=$(mktemp -d "$output/.mosaic-package.XXXXXXXX")
trap 'rm -rf -- "$staging"' EXIT
if [ "$platform" = macos ]; then
    contents="$staging/image/Mosaic Studio.app/Contents"
    framework="$contents/Resources"
    executables="$contents/MacOS"
else
    framework="$staging/$name"
    executables="$framework/bin"
fi
mkdir -p -- "$framework" "$executables"

git -C "$root" archive "$revision" | tar -xf - -C "$framework"
export MOSAIC_PACKAGE_FRAMEWORK="$framework"
git -C "$root" submodule foreach --quiet --recursive '
    set -e
    archive=$(mktemp "$MOSAIC_PACKAGE_FRAMEWORK/.submodule-archive.XXXXXXXX")
    trap "rm -f -- \"\$archive\"" EXIT
    git archive --output="$archive" --format=tar "$sha1"
    tar -xf "$archive" -C "$MOSAIC_PACKAGE_FRAMEWORK/$displaypath"
'
unset MOSAIC_PACKAGE_FRAMEWORK

if [ ! -f "$framework/yocto/sources/openembedded-core/oe-init-build-env" ] ||
   [ ! -f "$framework/yocto/sources/bitbake/bin/bitbake" ]; then
    fail "The archive is missing the pinned BitBake or OpenEmbedded Core sources."
fi

grep -Fxq "    image: \${MOSAIC_BUILDER_IMAGE:-ghcr.io/bozimob/mosaic-builder:$version}" \
    "$framework/compose.project.yml" || fail "Builder image tag does not match release $version."

printf '%s\n' "$version" > "$framework/MOSAIC_RELEASE"
install -m 755 "$binaries/mosaic" "$binaries/mosaic-studio" "$executables/"
mkdir -p "$framework/schemas"
for schema in project variant manifest manifest-v2; do
    "$executables/mosaic" schema "$schema" > "$framework/schemas/$schema.schema.json"
done

logo="$framework/docs/mosaic-logo.jpg"
if [ "$platform" = macos ]; then
    sed "s/RELEASE_VERSION/$version/g" "$framework/studio/packaging/Info.plist" > "$contents/Info.plist"
    sips -s format icns -z 512 512 "$logo" --out "$framework/MosaicStudio.icns" >/dev/null
    ln -s /Applications "$staging/image/Applications"
    artifact="$name.dmg"
    hdiutil create -srcfolder "$staging/image" -volname "Mosaic Studio $version" -format UDZO "$staging/$artifact"
else
    mkdir -p "$framework/share/applications" "$framework/share/icons/hicolor/256x256/apps"
    install -m 644 "$framework/studio/packaging/mosaic-studio.desktop" "$framework/share/applications/"
    install -m 644 "$framework/studio/packaging/mosaic-studio.png" "$framework/share/icons/hicolor/256x256/apps/"
    artifact="$name.tar.gz"
    tar -czf "$staging/$artifact" -C "$staging" "$name"
fi
mv -f -- "$staging/$artifact" "$output/$artifact"
printf '%s\n' "$output/$artifact"
