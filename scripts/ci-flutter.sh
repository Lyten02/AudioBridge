#!/usr/bin/env bash
# CI: puts the pinned Flutter SDK into ~/.cache/audiobridge-flutter/<version> (kept between runs: the runner's
# own disk, or actions/cache on hosted ones) and exports FLUTTER_ROOT and PATH to the next steps.
set -euo pipefail

version=3.50.4
sha256=42e2c5ae1fb14b1653570b17d5f7b30d11cc3fb412d03e695ef8150bb8abf468
url="https://storage.googleapis.com/flutter_infra_release/releases/stable/linux/flutter_linux_3.50.4-stable.tar.xz"
root="$HOME/.cache/audiobridge-flutter/$version"

if [ ! -x "$root/bin/flutter" ]; then
    mkdir -p "$(dirname "$root")"
    work="$(mktemp -d "$root.XXXXXX")"
    trap 'rm -rf "$work"' EXIT
    curl -fsSL --retry 3 -o "$work/sdk.tar.xz" "$url"
    echo "$sha256  $work/sdk.tar.xz" | sha256sum -c -
    tar -C "$work" -xJf "$work/sdk.tar.xz"
    # a half-unpacked SDK never gets the final name
    rm -rf "$root"
    mv "$work/flutter" "$root"
fi
echo "FLUTTER_ROOT=$root" >> "$GITHUB_ENV"
echo "$root/bin" >> "$GITHUB_PATH"
"$root/bin/flutter" --version
