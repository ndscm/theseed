#!/usr/bin/env bash
set -euxo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

if command -v magick >/dev/null 2>&1; then
  magick_convert=magick
else
  magick_convert=convert
fi

"${magick_convert}" \
  -background none \
  -density 1536 kurisu-logo.svg \
  -trim +repage \
  -resize 256x256 \
  -gravity center \
  -extent 256x256 \
  -density 0 \
  -define icon:auto-resize=256,128,64,48,32,16 \
  ../public/favicon.ico
