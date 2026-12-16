# Sécurité

## Signaler une faille

Ne l'ouvrez pas en demande publique. Utilisez « Signaler une faille » dans l'onglet *Security* du dépôt GitHub (signalement
privé), en donnant la version, les étapes pour la reproduire et son effet. Une réponse suit sous une semaine.

## Ce que la pipeline vérifie

- `Publication` : format, clippy sans avertissement, tests, avant de construire une version.
- `Sécurité` : failles des dépendances (RustSec et OSV), secrets dans le code et l'historique Git, Dockerfile, workflows,
  licences. Une fois par semaine aussi, pour qu'une faille publiée plus tard fasse échouer la pipeline.
- Dependabot : une demande de fusion par semaine et par groupe pour Cargo et GitHub Actions ; les failles ont les leurs.
- Les actions GitHub sont épinglées sur un commit précis, que Dependabot met à jour.
