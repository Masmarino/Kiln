#!/bin/bash
# Sur le runner de sortie de Kiln, avant chaque travail (ACTIONS_RUNNER_HOOK_JOB_STARTED dans le .env du runner), comme
# celui de SkollN : seule une publication lancée à la main sur main passe (release.yml). Ce fichier est HORS du dépôt :
# une branche peut réécrire ses workflows et demander n'importe quelles étiquettes, elle ne peut pas réécrire ce qui est
# sur la machine.
ref=${GITHUB_REF:-}
evenement=${GITHUB_EVENT_NAME:-}
workflow=${GITHUB_WORKFLOW_REF:-}
case $workflow in
  "$GITHUB_REPOSITORY"/.github/workflows/release.yml@refs/heads/main)
    [[ $evenement == workflow_dispatch ]] && permis=1 || permis=0 ;;
  *) permis=0 ;;
esac
if [[ $ref != refs/heads/main || $permis != 1 ]]; then
  echo "::error::Runner de sortie : travail refusé ($workflow, $evenement, $ref). Seul release.yml lancé à la main sur main tourne ici."
  exit 1
fi
