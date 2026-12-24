#!/usr/bin/env node
// Lance Codex avec les réglages de l'atelier. Écrit par Kiln : l'adaptateur ne sait pas les passer à son démarrage.
import { mkdirSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

// Sous Windows, il viserait votre dossier personnel, que l'enclos lui ferme, et non celui de la tâche.
process.env.CODEX_HOME = join(homedir(), ".codex");
mkdirSync(process.env.CODEX_HOME, { recursive: true });

const settings = [
  // La clé reste en mémoire : le dossier de la tâche est gardé, et l'agent peut le lire.
  'cli_auth_credentials_store="ephemeral"',
  // Ni les commandes qu'il lance, ni l'instantané du terminal qu'il écrit, ne la voient.
  'shell_environment_policy.exclude=["CODEX_*","OPENAI_*"]',
  // Enfermé, il ne peut ni se mettre à jour, ni chercher des greffons, ni rendre compte d'autre chose que de la tâche.
  "analytics.enabled=false",
  "check_for_update_on_startup=false",
  "features.plugins=false",
];
process.argv.splice(2, 0, ...settings.flatMap((setting) => ["-c", setting]));
await import("./node_modules/@openai/codex/bin/codex.js");
