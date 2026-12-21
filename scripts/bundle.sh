#!/bin/sh
# Construit target/Kiln.app. `scripts/bundle.sh --release` pour la version optimisée.
#
# Signature : sans réglage, l'application reçoit une signature « ad hoc » (elle se lance sur ce Mac, mais Gatekeeper la
# traite comme non identifiée). Avec `KILN_SIGN_IDENTITY="Developer ID Application: …"`, elle est signée avec ce certificat,
# avec le « hardened runtime » et l'horodatage que la notarisation exige (voir `.github/workflows/release.yml`).
set -eu
cd "$(dirname "$0")/.."
profile=debug
[ "${1:-}" = "--release" ] && profile=release
cargo build -p rsdev-app -p rsdev-cli "$@"
app=target/Kiln.app/Contents
mkdir -p "$app/MacOS" "$app/Resources"
cp assets/Kiln.icns "$app/Resources/Kiln.icns"
cp LICENSE-MIT LICENSE-APACHE assets/polices/OFL-IBMPlex.txt "$app/Resources/"
# Remplacer plutôt qu'écraser : une application ouverte garde son ancien binaire.
rm -f "$app/MacOS/rsdev" "$app/MacOS/rsdev-cli"
cp "target/$profile/rsdev" "target/$profile/rsdev-cli" "$app/MacOS/"
cat > "$app/Info.plist" <<'P'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.skolln.Kiln</string>
  <key>CFBundleName</key><string>Kiln</string>
  <key>CFBundleShortVersionString</key><string>__VERSION__</string>
  <key>CFBundleVersion</key><string>__VERSION__</string>
  <key>CFBundleDisplayName</key><string>Kiln</string>
  <key>CFBundleIconFile</key><string>Kiln</string>
  <key>CFBundleExecutable</key><string>rsdev</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
P
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sed -i '' "s/__VERSION__/$version/g" "$app/Info.plist"
identity="${KILN_SIGN_IDENTITY:--}"
if [ "$identity" = "-" ]; then
  codesign --force --deep --sign - target/Kiln.app
else
  codesign --force --deep --options runtime --timestamp \
    --entitlements assets/Kiln.entitlements --sign "$identity" target/Kiln.app
fi
codesign --verify --deep --strict target/Kiln.app
echo "target/Kiln.app"
