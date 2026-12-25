#!/usr/bin/env bash
# Adds Phosphor icons (MIT) to assets/icons: tool/phosphor.sh headphones microphone fill:play …
# Files keep the Phosphor name; the fill weight gets the "-fill" suffix it has upstream.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../assets/icons"
base="https://unpkg.com/@phosphor-icons/core@2.1.1/assets"
for name in "$@"; do
    case "$name" in
        fill:*) file="fill/${name#fill:}-fill.svg" ;;
        *) file="regular/$name.svg" ;;
    esac
    curl -fsSL -o "$(basename "$file")" "$base/$file"
    echo "assets/icons/$(basename "$file")"
done
