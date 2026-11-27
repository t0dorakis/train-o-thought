#!/bin/sh
# Regenerate the checked-in macOS icon from icon.svg (ImageMagick + macOS iconutil).
set -eu
cd -- "$(dirname -- "$0")"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
iconset="$work/AppIcon.iconset"
mkdir "$iconset"

# Render the SVG once at 1024 px, then filter down to the smaller sizes.
magick -background none icon.svg -strip "PNG32:$iconset/icon_512x512@2x.png"
for points in 16 32 128 256 512; do
    name="icon_${points}x${points}"
    magick "$iconset/icon_512x512@2x.png" -resize "${points}x${points}" -strip "PNG32:$iconset/$name.png"
    if [ "$points" -lt 512 ]; then
        pixels=$((2 * points))
        magick "$iconset/icon_512x512@2x.png" -resize "${pixels}x${pixels}" -strip "PNG32:$iconset/$name@2x.png"
    fi
done
iconutil -c icns -o AppIcon.icns "$iconset"
