#!/bin/sh
# Prépare une version sur ce Mac : application, image disque d'installation, archive de mise à jour et manifeste signé.
#   scripts/release.sh             construit et signe, dans target/
#   scripts/release.sh --dmg       seulement l'image disque d'installation (sans la clé des mises à jour)
#   scripts/release.sh --draft     puis crée un brouillon de publication GitHub v<version>
#   scripts/release.sh --publish   puis publie la version v<version> sur GitHub
#
# KILN_SIGN_IDENTITY   « Developer ID Application: … » ; par défaut, celui du trousseau s'il n'y en a qu'un (sans
#                      certificat : signature « ad hoc », Gatekeeper avertira)
# KILN_NOTARY_PROFILE  profil de `xcrun notarytool store-credentials` : l'application et l'image sont notarisées
# KILN_NOTARY_KEY_FILE, KILN_NOTARY_KEY_ID, KILN_NOTARY_ISSUER
#                      à la place du profil : une clé d'API d'App Store Connect
# KILN_UPDATE_KEY_FILE la clé des mises à jour dans un fichier plutôt que dans le trousseau
# La clé se crée une fois : cargo run -p rsdev-core --bin kiln-release -- generate
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ -z "${KILN_SIGN_IDENTITY:-}" ]; then
  found=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | sort -u)
  [ "$(printf '%s\n' "$found" | grep -c .)" != 1 ] || export KILN_SIGN_IDENTITY="$found"
fi
if [ "${1:-}" != "--dmg" ] && [ ! -s crates/rsdev-core/assets/update-key.pub ]; then
  echo "Pas de clé de mise à jour (voir l'en-tête de ce script) : les applications ne pourraient pas vérifier la version." >&2
  exit 1
fi
notary=
[ -z "${KILN_NOTARY_PROFILE:-}${KILN_NOTARY_KEY_FILE:-}" ] || notary=1
notarize() {
  [ -n "$notary" ] || return 0
  if [ -n "${KILN_NOTARY_KEY_FILE:-}" ]; then
    set -- "$1" --key "$KILN_NOTARY_KEY_FILE" --key-id "$KILN_NOTARY_KEY_ID" --issuer "$KILN_NOTARY_ISSUER"
  else
    set -- "$1" --keychain-profile "$KILN_NOTARY_PROFILE"
  fi
  # « submit --wait » peut réussir sur un refus : seul l'état fait foi.
  reply=$(xcrun notarytool submit "$@" --wait --timeout 1h --output-format json) || true
  state=$(printf '%s' "$reply" | plutil -extract status raw -o - - 2>/dev/null) || state=
  [ "$state" != Accepted ] || return 0
  echo "Notarisation refusée (${state:-sans réponse}) : $reply" >&2
  if request=$(printf '%s' "$reply" | plutil -extract id raw -o - - 2>/dev/null); then
    shift
    xcrun notarytool log "$request" "$@" >&2 || true
  fi
  exit 1
}
sh scripts/bundle.sh --release --locked
zip="target/Kiln-v$version-macos-arm64.zip"
if [ -n "$notary" ]; then
  rm -f "$zip"
  ditto -c -k --keepParent target/Kiln.app "$zip"
  notarize "$zip"
  xcrun stapler staple target/Kiln.app
  # Ce que Gatekeeper dira chez les autres.
  spctl --assess --type execute -vv target/Kiln.app
fi
dmg=$(sh scripts/make-dmg.sh | tail -1)
if [ -n "$notary" ]; then
  notarize "$dmg"
  xcrun stapler staple "$dmg"
fi
if [ "${1:-}" = "--dmg" ]; then
  rm -f "$zip"
  echo "Prêt : $dmg"
  exit 0
fi
rm -f "$zip"
ditto -c -k --keepParent target/Kiln.app "$zip"
(cd target && shasum -a 256 "${zip#target/}" > "${zip#target/}.sha256")
cargo run --release --locked -q -p rsdev-core --bin kiln-release -- sign "$zip" "$version" target/kiln-manifest.json
mode=${1:-}
set -- "$dmg" "$zip" "$zip.sha256" target/kiln-manifest.json
# Les paquets des autres systèmes, s'ils sont là : ceux de Linux viennent de scripts/build-linux.sh, l'installeur
# Windows se copie depuis le PC dans target/windows. Chacun reçoit son empreinte et son manifeste, signé ici.
for file in target/linux/kiln_"$version"_amd64.deb target/linux/kiln-"$version"-1.x86_64.rpm \
  target/windows/Kiln-"$version"-windows-x64.msi; do
  [ -f "$file" ] || continue
  case $file in
    *.deb) kind=deb-amd64 ;;
    *.rpm) kind=rpm-x86_64 ;;
    *) kind=windows-x64 ;;
  esac
  (cd "$(dirname "$file")" && shasum -a 256 "$(basename "$file")" > "$(basename "$file").sha256")
  manifest=target/kiln-manifest-$kind.json
  cargo run --release --locked -q -p rsdev-core --bin kiln-release -- sign "$file" "$version" "$manifest"
  set -- "$@" "$file" "$file.sha256" "$manifest"
done
# L'installeur Windows porte le .msi : pour une installation à la main, sans manifeste de mise à jour.
installer=target/windows/Kiln-"$version"-windows-x64-installation.exe
if [ -f "$installer" ]; then
  (cd target/windows && shasum -a 256 "$(basename "$installer")" > "$(basename "$installer").sha256")
  set -- "$@" "$installer" "$installer.sha256"
fi
echo "Prêt : $*"
case $mode in
  --publish) draft= ;;
  --draft) draft=--draft ;;
  *) exit 0 ;;
esac
# Dans la pipeline, l'étiquette désigne le commit construit.
gh release create "v$version" "$@" $draft ${GITHUB_SHA:+--target "$GITHUB_SHA"} --title "Kiln v$version" --generate-notes
