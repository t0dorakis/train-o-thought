#!/bin/sh
set -eu

if [ "$(uname -s):$(uname -m)" != Darwin:arm64 ]; then
    echo 'bundle-app.sh requires Apple-silicon macOS.' >&2
    exit 1
fi

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(awk -F '"' '/^version = / {print $2; exit}' "$root/app/Cargo.toml")
export MACOSX_DEPLOYMENT_TARGET=14.0
# Cargo's encoded flags preserve spaces in source/cache folder paths.
sep=$(printf '\037')
cargo_home=${CARGO_HOME:-$HOME/.cargo}
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$root=/tot${sep}--remap-path-prefix=$cargo_home=/cargo${sep}--remap-path-prefix=$HOME=/home/build"
for crate in app engine-rs; do
    (cd "$root/$crate" && cargo build --locked --release --target-dir target)
done

mkdir -p "$root/dist"
stage=$(mktemp -d "$root/dist/.bundle.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app='Train of Thought.app'
contents="$stage/$app/Contents"
resources="$contents/Resources"
mkdir -p "$contents/MacOS" "$resources/engine"
install -m 755 "$root/app/target/release/train-o-thought" "$contents/MacOS/train-o-thought"
install -m 755 "$root/engine-rs/target/release/tot-engine" "$resources/tot-engine"
install -m 644 "$root/engine/"*.py "$root/engine/pyproject.toml" "$root/engine/uv.lock" "$resources/engine/"
install -m 755 "$root/engine/fast_worker" "$resources/engine/fast_worker"
install -m 644 "$root/design/Info.plist" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c "Add :CFBundleShortVersionString string $version" \
    -c "Add :CFBundleVersion string $version" "$contents/Info.plist"
install -m 644 "$root/design/AppIcon.icns" "$resources/AppIcon.icns"
install -m 644 "$root/design/fonts/OFL.txt" "$resources/Geist-OFL.txt"

uv_version=0.11.21
uv_asset=uv-aarch64-apple-darwin.tar.gz
uv_sha=1f921d491ba5ffeea774eb04d6681ecee379101341cbb1500394993b541bf3f4
archive="$root/dist/uv-$uv_version-aarch64-apple-darwin.tar.gz"
if [ ! -f "$archive" ]; then
    curl -fsSL "https://github.com/astral-sh/uv/releases/download/$uv_version/$uv_asset" -o "$stage/$uv_asset"
    mv "$stage/$uv_asset" "$archive"
fi
printf '%s  %s\n' "$uv_sha" "$archive" | shasum -a 256 -c - >&2
tar -xzf "$archive" -C "$stage" uv-aarch64-apple-darwin/uv
install -m 755 "$stage/uv-aarch64-apple-darwin/uv" "$resources/uv"
install -m 644 "$root/design/uv-LICENSE-MIT" "$resources/uv-LICENSE-MIT"

# Apple silicon requires ad-hoc code signatures; no Developer ID or notarization.
for binary in "$resources/uv" "$resources/tot-engine" "$stage/$app"; do
    codesign --force --sign - "$binary"
done
codesign --verify --deep --strict "$stage/$app"

rm -rf "$root/dist/$app"
mv "$stage/$app" "$root/dist/$app"
printf '%s\n' "$root/dist/$app"
