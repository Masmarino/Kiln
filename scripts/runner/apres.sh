#!/bin/bash
# Sur le runner de sortie, après chaque travail (ACTIONS_RUNNER_HOOK_JOB_COMPLETED) : rien ne reste d'un travail au suivant.
# Copié hors du dépôt, comme garde-avant.sh.
if [[ -d ${GITHUB_WORKSPACE:-}/.git ]]; then
  git -C "$GITHUB_WORKSPACE" clean -ffdxq
fi
[[ -n ${RUNNER_TEMP:-} ]] && find "$RUNNER_TEMP" -mindepth 1 -delete 2> /dev/null
exit 0
