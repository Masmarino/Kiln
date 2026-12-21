#!/bin/sh
# Sous Linux : construit Kiln en version optimisée puis écrit un .deb et un .rpm dans le dossier donné
# (par défaut target/linux). Depuis le Mac, passer par scripts/build-linux.sh.
set -eu
cd "$(dirname "$0")/.."
out=$(mkdir -p "${1:-target/linux}" && cd "${1:-target/linux}" && pwd)
target=${CARGO_TARGET_DIR:-target}
cargo build --release --locked -p rsdev-app -p rsdev-cli
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $(uname -m) in
  x86_64) arch=amd64 rpm_arch=x86_64 ;;
  aarch64 | arm64) arch=arm64 rpm_arch=aarch64 ;;
  *) echo "architecture non prévue : $(uname -m)" >&2; exit 1 ;;
esac
# Les bibliothèques que le binaire charge, dont Vulkan et Wayland, ouvertes à l'exécution.
depends="libc6, libgcc-s1, libfontconfig1, libfreetype6, libssl3, libvulkan1, libwayland-client0, libx11-6, libx11-xcb1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libzstd1"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# L'arbre installé, commun aux deux paquets.
root=$work/root
mkdir -p "$root/usr/lib/kiln" "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/icons/hicolor/scalable/apps"
install -m 755 "$target/release/rsdev" "$target/release/rsdev-cli" "$root/usr/lib/kiln/"
ln -s ../lib/kiln/rsdev "$root/usr/bin/kiln"
sed 's|__EXEC__|/usr/lib/kiln/rsdev|' packaging/linux/kiln.desktop > "$root/usr/share/applications/com.skolln.Kiln.desktop"
# Les licences de Kiln et de la police du code.
cp LICENSE-MIT LICENSE-APACHE assets/polices/OFL-IBMPlex.txt "$root/usr/lib/kiln/"
cp assets/kiln-icone.svg "$root/usr/share/icons/hicolor/scalable/apps/com.skolln.Kiln.svg"

deb=$work/deb
cp -a "$root" "$deb"
mkdir "$deb/DEBIAN"
echo deb > "$deb/usr/lib/kiln/PAQUET"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: kiln
Version: $version
Architecture: $arch
Maintainer: SkollN <noreply@skolln.invalid>
Depends: $depends
Recommends: mesa-vulkan-drivers, git, sqlite3
Section: devel
Priority: optional
Description: Kiln, l'IDE de SkollN
 Éditeur, terminal, débogueur, Git, tests et services dans une seule application.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "$out/kiln_${version}_$arch.deb" >/dev/null

# Le .rpm : les bibliothèques liées sont relevées par rpmbuild ; celles que GPUI ouvre à l'exécution sont nommées.
echo rpm > "$root/usr/lib/kiln/PAQUET"
mkdir -p "$work/rpm/SPECS"
cat > "$work/rpm/SPECS/kiln.spec" <<SPEC
Name: kiln
Version: $version
Release: 1
Summary: Kiln, l'IDE de SkollN
License: (MIT OR Apache-2.0) AND OFL-1.1
Requires: vulkan-loader, libwayland-client, libxkbcommon, libxkbcommon-x11, libX11-xcb, fontconfig, freetype
Recommends: mesa-vulkan-drivers, git, sqlite
%description
Editeur, terminal, debogueur, Git, tests et services dans une seule application.
%install
cp -a "$root"/. %{buildroot}/
%files
/usr/lib/kiln
/usr/bin/kiln
/usr/share/applications/com.skolln.Kiln.desktop
/usr/share/icons/hicolor/scalable/apps/com.skolln.Kiln.svg
SPEC
rpmbuild -bb --quiet --define "_topdir $work/rpm" --define "_build_id_links none" --define "__strip /bin/true" \
  --define "__os_install_post %{nil}" --define "debug_package %{nil}" --target "$rpm_arch" "$work/rpm/SPECS/kiln.spec"
cp "$work/rpm/RPMS/$rpm_arch/kiln-$version-1.$rpm_arch.rpm" "$out/"

for file in "kiln_${version}_$arch.deb" "kiln-$version-1.$rpm_arch.rpm"; do
  (cd "$out" && sha256sum "$file" > "$file.sha256")
  echo "$out/$file"
done
