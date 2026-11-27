#!/bin/sh
set -eu

if [ "$(uname -s)" != Darwin ]; then
    echo 'bundle-app.sh requires macOS.' >&2
    exit 1
fi

root=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root/app"
cargo build --locked --release --target-dir "$root/app/target"

mkdir -p "$root/dist"
stage=$(mktemp -d "$root/dist/.bundle.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app='Train of Thought.app'
contents="$stage/$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 target/release/train-o-thought "$contents/MacOS/train-o-thought"
install -m 644 "$root/design/Info.plist" "$contents/Info.plist"
install -m 644 "$root/design/AppIcon.icns" "$contents/Resources/AppIcon.icns"
# Seal the bundle for local use; this is not a distribution signature.
codesign --force --sign - "$stage/$app"

rm -rf "$root/dist/$app"
mv "$stage/$app" "$root/dist/$app"
printf '%s\n' "$root/dist/$app"
