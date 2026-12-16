#!/bin/bash
# Le runner des paquets Linux de Kiln, dans l'Ubuntu de WSL du PC Windows, à côté de celui de SkollN (`pc-wsl`) dont il
# recopie les programmes : un runner ne sert qu'un dépôt. À lancer en root dans WSL, depuis ce dossier :
#   wsl.exe -d Ubuntu-24.04 -u root -- bash installer-wsl.sh <utilisateur> <fichier du jeton>
# Le jeton d'inscription (gh api -X POST repos/Masmarino/kiln/actions/runners/registration-token, une heure) est lu dans
# un fichier, effacé ensuite. Podman, sans root ni démon, est déjà là pour SkollN. La garde (garde-avant.sh, apres.sh)
# est copiée hors du dépôt, dans ~/.kiln/runner.
set -euo pipefail
QUI=${1:?utilisateur}
JETON_FICHIER=${2:?fichier du jeton d\'inscription}
ICI=$(cd "$(dirname "$0")" && pwd)
MAISON=$(getent passwd "$QUI" | cut -d: -f6)
SOURCE=$MAISON/actions-runner-skolln-linux
DOSSIER=$MAISON/actions-runner-kiln-linux
[[ $(id -u) == 0 ]] || { echo "En root (wsl.exe -u root)." >&2; exit 1; }
[[ -d /run/systemd/system ]] || { echo "systemd n'est pas actif dans WSL." >&2; exit 1; }
[[ -x $SOURCE/config.sh ]] || { echo "Pas de runner à recopier dans $SOURCE." >&2; exit 1; }
command -v podman > /dev/null || { echo "Podman manque." >&2; exit 1; }
[[ ! -e $DOSSIER ]] || { echo "$DOSSIER existe déjà." >&2; exit 1; }

install -d -o "$QUI" -g "$QUI" "$MAISON/.kiln" "$MAISON/.kiln/runner" "$DOSSIER"
install -m 755 -o "$QUI" -g "$QUI" "$ICI/garde-avant.sh" "$ICI/apres.sh" "$MAISON/.kiln/runner/"
for nom in config.sh env.sh run.sh safe_sleep.sh run-helper.sh.template run-helper.cmd.template; do
  [[ ! -e $SOURCE/$nom ]] || cp "$SOURCE/$nom" "$DOSSIER/"
done
cp -a "$SOURCE/bin/." "$DOSSIER/bin"
cp -a "$SOURCE/externals/." "$DOSSIER/externals"
chown -R "$QUI:$QUI" "$DOSSIER"

JETON=$(tr -d '\r\n' < "$JETON_FICHIER")
rm -f "$JETON_FICHIER"
sudo -u "$QUI" -H bash -c "cd '$DOSSIER' && ./config.sh --unattended --url https://github.com/Masmarino/kiln --token '$JETON' \
  --name pc-wsl-kiln --labels kiln-linux --work _work --disableupdate"
cat > "$DOSSIER/.env" << FIN
LANG=C.UTF-8
ACTIONS_RUNNER_HOOK_JOB_STARTED=$MAISON/.kiln/runner/garde-avant.sh
ACTIONS_RUNNER_HOOK_JOB_COMPLETED=$MAISON/.kiln/runner/apres.sh
FIN
chown "$QUI:$QUI" "$DOSSIER/.env"
cd "$DOSSIER"
./svc.sh install "$QUI"
./svc.sh start
./svc.sh status | grep -E "Active:" || true
