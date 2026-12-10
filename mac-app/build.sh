#!/bin/bash
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
architecture="${MX_CONTROL_ARCH:-$(uname -m)}"
cli="${1:-$root/target/release/mx-control}"
app="${2:-$root/dist/MX Control.app}"

if [[ ! -x "$cli" ]] || ! lipo "$cli" -verify_arch "$architecture"; then
    echo "Compila mx-control per questa architettura e passa il percorso del binario a build.sh." >&2
    exit 1
fi

mkdir -p "$root/dist"
staging="$(mktemp -d "$root/dist/.mx-control.XXXXXX")"
trap 'rm -rf "$staging"' EXIT

source_app="$staging/MX Control.app"
mkdir -p "$source_app/Contents/MacOS" "$source_app/Contents/Resources"
install -m 644 "$root/mac-app/Info.plist" "$source_app/Contents/Info.plist"
install -m 644 "$root/assets/AppIcon.icns" "$source_app/Contents/Resources/AppIcon.icns"
install -m 755 "$cli" "$source_app/Contents/MacOS/mx-control-cli"

swiftc -O -target "$architecture-apple-macosx12.0" \
    "$root/mac-app/Controls.swift" "$root/mac-app/Chords.swift" "$root/mac-app/Spaces.swift" "$root/mac-app/Displays.swift" "$root/mac-app/Flow.swift" "$root/mac-app/LoginItem.swift" "$root/mac-app/MXControl.swift" \
    -o "$source_app/Contents/MacOS/MXControl"

codesign --force --sign - "$source_app/Contents/MacOS/mx-control-cli"
codesign --force --sign - "$source_app"
codesign --verify --deep --strict "$source_app"
ditto "$source_app" "$app"
codesign --verify --deep --strict "$app"
printf 'App pronta in %s\n' "$app"
