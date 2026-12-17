#!/bin/sh
# Mesure ce que Kiln prend en mémoire et en processeur, avec ses serveurs de langage : `scripts/mesurer.sh [projet] [fichier[,fichier…]]`.
# Ouvre le projet (par défaut ce dépôt) dans une fenêtre jetable, avec un état à part (RSDEV_STATE), ouvre un fichier pour
# réveiller le serveur de langage, puis relève toutes les secondes la mémoire résidente (le processus et ses enfants) et le
# processeur. RSDEV_EFFORT=normal|balanced|eco impose l'effort des serveurs de langage. Le programme est celui de KILN_BIN (par défaut target/release/rsdev). macOS et Linux.
# Rien ne reste : le seul processus lancé ici est arrêté à la fin, par son numéro.
set -eu
cd "$(dirname "$0")/.."
bin=${KILN_BIN:-${CARGO_TARGET_DIR:-target}/release/rsdev}
project=${1:-$PWD}
file=${2:-crates/rsdev-core/src/update.rs}
duree=${KILN_MESURE_SECONDES:-90}
[ -x "$bin" ] || { echo "Programme introuvable : $bin (cargo build --release -p rsdev-app)" >&2; exit 1; }
etat=$(mktemp -d)
# Plusieurs fichiers, séparés par des virgules, pour réveiller plusieurs serveurs.
gestes=
for f in $(echo "$file" | tr ',' ' '); do gestes="${gestes}open:$project/$f;wait:3;"; done
RSDEV_STATE="$etat" RSDEV_DEMO="${gestes}wait:$duree" "$bin" "$project" > "$etat/sortie.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -rf "$etat"' EXIT INT TERM
# Le processus et tous ses descendants.
arbre() {
  ps -axo pid=,ppid= | awk -v racine="$1" '
    { fils[$2] = fils[$2] " " $1 }
    function descendre(p,  n, liste, i) { print p; n = split(fils[p], liste, " "); for (i = 1; i <= n; i++) descendre(liste[i]) }
    END { descendre(racine) }'
}
echo "seconde  memoire_Mo  cpu_%  processus"
pic=0 pic_cpu=0 t=0 calme=0 calme_a=
while kill -0 "$pid" 2>/dev/null && [ "$t" -lt "$duree" ]; do
  sleep 1; t=$((t + 1))
  liste=$(arbre "$pid" | tr '\n' ',' | sed 's/,$//')
  ligne=$(ps -o rss=,%cpu= -p "$liste" 2>/dev/null | awk '{ m += $1; c += $2; n++ } END { printf "%d %.1f %d", m / 1024, c, n }')
  set -- $ligne
  [ "${1:-0}" -gt "$pic" ] && pic=$1
  cpu_entier=${2%.*}; [ "${cpu_entier:-0}" -gt "$pic_cpu" ] && pic_cpu=$cpu_entier
  if [ $((t % 5)) -eq 0 ] || [ "$t" -le 3 ]; then printf '%7d  %10s  %5s  %s\n' "$t" "${1:-0}" "${2:-0}" "${3:-0}"; fi
  dernier_m=${1:-0}; dernier_c=${2:-0}
  # Le calme : cinq secondes de suite sous 10 % d'un cœur, après le démarrage.
  if [ "$t" -gt 8 ] && [ "${cpu_entier:-0}" -lt 10 ]; then calme=$((calme + 1)); else calme=0; fi
  if [ -z "$calme_a" ] && [ "$calme" -ge 5 ]; then calme_a=$((t - 4)); fi
done
echo "---"
echo "calme (sous 10 % d'un cœur) à partir de : ${calme_a:-jamais} s"
echo "pic de mémoire : $pic Mo ; pic de processeur : $pic_cpu % ; à la fin : $dernier_m Mo, $dernier_c % (somme des cœurs)"
