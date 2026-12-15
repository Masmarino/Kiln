#!/bin/sh
# Construit target/Kiln.app. `scripts/bundle.sh --release` pour la version optimisée.
set -eu
cd "$(dirname "$0")/.."
profile=debug
[ "${1:-}" = "--release" ] && profile=release
cargo build -p rsdev-app -p rsdev-cli "$@"
app=target/Kiln.app/Contents
mkdir -p "$app/MacOS" "$app/Resources"
cp assets/Kiln.icns "$app/Resources/Kiln.icns"
# Remplacer plutôt qu'écraser : une application ouverte garde son ancien binaire.
rm -f "$app/MacOS/rsdev" "$app/MacOS/rsdev-cli"
cp "target/$profile/rsdev" "target/$profile/rsdev-cli" "$app/MacOS/"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.skolln.Kiln</string>
  <key>CFBundleName</key><string>Kiln</string>
  <key>CFBundleDisplayName</key><string>Kiln</string>
  <key>CFBundleIconFile</key><string>Kiln</string>
  <key>CFBundleExecutable</key><string>rsdev</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
echo "target/Kiln.app"
