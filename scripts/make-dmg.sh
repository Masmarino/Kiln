#!/bin/sh
# L'image disque d'installation, depuis target/Kiln.app : l'application à gauche, le dossier Applications à droite.
# → target/Kiln-v<version>-macos-arm64.dmg
# KILN_DMG_PLAIN=1 : sans la mise en page de la fenêtre (elle passe par le Finder, et donc par une session ouverte).
set -eu
cd "$(dirname "$0")/.."
[ -d target/Kiln.app ] || { echo "target/Kiln.app manque : scripts/bundle.sh --release d'abord" >&2; exit 1; }
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
dmg="target/Kiln-v$version-macos-arm64.dmg"
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
ditto target/Kiln.app "$work/Kiln.app"
rm -f "$dmg"
if [ -z "${KILN_DMG_PLAIN:-}" ] && command -v create-dmg >/dev/null 2>&1 && create-dmg \
  --volname Kiln --volicon assets/Kiln.icns --background assets/dmg-fond.png \
  --window-size 660 428 --icon-size 112 --icon Kiln.app 170 215 --hide-extension Kiln.app \
  --app-drop-link 490 215 --no-internet-enable "$dmg" "$work" >/dev/null; then
  :
else
  rm -f "$dmg"
  ln -s /Applications "$work/Applications"
  hdiutil create -quiet -volname Kiln -srcfolder "$work" -format UDZO "$dmg"
fi
identity="${KILN_SIGN_IDENTITY:-}"
[ -z "$identity" ] || codesign --force --timestamp --sign "$identity" "$dmg"
echo "$dmg"
