#!/bin/sh
# Ajoute sur ce Mac un runner GitHub Actions pour ce dépôt, avec l'étiquette « skolln ». Sur un compte personnel, un
# runner ne sert qu'un dépôt : les programmes du runner existant sont recopiés, sa configuration non.
#   scripts/installer-runner.sh            installe et démarre le service
#   scripts/installer-runner.sh --retirer  l'arrête, le désinscrit et l'efface
# Demande `gh` connecté avec un compte administrateur du dépôt.
# Configuré comme le runner de sortie de SkollN : dans la session de la personne (le trousseau signe l'application), et
# gardé par scripts/runner/garde-avant.sh, qui ne laisse passer que la publication lancée à la main sur main. Les deux
# scripts sont copiés HORS du dépôt, dans ~/.kiln/runner : une branche ne peut pas les réécrire.
set -eu
repo=$(gh repo view --json nameWithOwner -q .nameWithOwner)
source_dir="${KILN_RUNNER_SOURCE:-$HOME/actions-runner-skolln}"
hooks="$HOME/.kiln/runner"
repository=$(cd "$(dirname "$0")/.." && pwd)
dir="$HOME/actions-runner-kiln"
token() { gh api -X POST "repos/$repo/actions/runners/$1-token" -q .token; }

if [ "${1:-}" = "--retirer" ]; then
  cd "$dir"
  ./svc.sh stop || true
  ./svc.sh uninstall || true
  ./config.sh remove --token "$(token remove)"
  cd "$HOME" && rm -rf "${dir:?}" "${hooks:?}"
  exit 0
fi

[ -x "$source_dir/config.sh" ] || { echo "Pas de runner à recopier dans $source_dir" >&2; exit 1; }
[ ! -e "$dir" ] || { echo "$dir existe déjà (--retirer d'abord)" >&2; exit 1; }
mkdir -p "$dir" "$hooks"
install -m 755 "$repository/scripts/runner/garde-avant.sh" "$repository/scripts/runner/apres.sh" "$hooks/"
for name in config.sh env.sh run.sh safe_sleep.sh run-helper.sh.template run-helper.cmd.template; do
  cp "$source_dir/$name" "$dir/"
done
# « bin » et « externals » sont des liens vers la version en cours : on en copie le contenu.
ditto "$source_dir/bin/" "$dir/bin"
ditto "$source_dir/externals/" "$dir/externals"
cd "$dir"
./config.sh --unattended --url "https://github.com/$repo" --token "$(token registration)" \
  --name mac-skolln-kiln --labels skolln
{
  echo "ACTIONS_RUNNER_HOOK_JOB_STARTED=$hooks/garde-avant.sh"
  echo "ACTIONS_RUNNER_HOOK_JOB_COMPLETED=$hooks/apres.sh"
} >> .env
./svc.sh install
# GitHub met le service dans une session de sécurité à part, sans le trousseau : la signature échouerait
# (errSecInternalComponent).
plutil -remove SessionCreate "$(cat .service)" 2>/dev/null || true
./svc.sh start
./svc.sh status
