# Kiln

IDE en Rust + GPUI (`gpui-kit` 1.0, qui demande Rust ≥ 1.100). Lire `README.md` (court) puis `docs/reference.md` pour le périmètre.

- La logique va dans `rsdev-core` (testable sans interface) ; `rsdev-app` ne fait qu'afficher et relier.
- Vérifier : `cargo test --workspace && cargo clippy --workspace --all-targets`.
- Tests d'interface : ne pas faire `use super::*` (la macro `test` de GPUI masque `#[test]`).
- Ne pas mêler avec Gabarit : il utilise `gpui-pre`, Kiln le `gpui` de `gpui-kit`. Seule exception,
  `packaging/windows/installation` (l'installeur Windows, repris de SkollN), qui a son propre espace Cargo : il se
  vérifie à part (`cargo test` dans ce dossier).
- Colonnes : l'éditeur compte en caractères, d'où l'encodage UTF-32 demandé au serveur de langage.
- Vérifier un geste dans l'application : `RSDEV_DEMO` et `--features capture` (voir `demo.rs`). `screencapture` ne rend rien
  d'exploitable quand l'écran est verrouillé.
- Commentaires et messages en français (`rsdev-services` et `rsdev-cli`, repris de Switchboard, gardent leur anglais).
- Captures avec un faux programme dans le `PATH` (`docker`…) : définir `TERM`, sinon l'application reprend le `PATH` du
  shell et lance le vrai.
- Services : essais et captures avec `RSDEV_CONFIG_DIR` sur un dossier jetable, jamais la vraie liste.
- Nom : l'application s'appelle Kiln (by SkollN) ; les crates, le binaire `rsdev`, `RSDEV_*` et le dossier
  `~/Library/Application Support/RSDev` gardent l'ancien nom pour ne pas casser les données ni les variables.
- Logo dans `assets/` : `kiln-icone.svg` → `Kiln.icns` (`iconutil`), `kiln-barre-menus-36.alpha` pour la barre des menus.
