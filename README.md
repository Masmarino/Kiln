# Kiln

Un IDE écrit en Rust avec [GPUI](https://www.gpui.rs), by SkollN. macOS (Apple Silicon), Linux et Windows.

Rust, TypeScript et JavaScript (Angular, React, Vue, Svelte, NestJS), Java, Kotlin, Go, Python, C, C++ et Swift. Git,
débogueur, bases de données, services, Docker, Kubernetes, GitHub et audit de sécurité dans la même fenêtre. Léger : environ
100 Mo seul, et des limites de mémoire et de processeur réglables pour chaque serveur de langage.

**L'atelier** confie une tâche à Claude Code ou à Codex dans une copie du projet, enfermée ; vous relisez ses changements bloc par bloc,
et seul ce que vous reprenez arrive dans votre code. Sous Windows, il demande Windows 11 24H2 ou plus récent, à jour.

**Le débogueur** s'arrête dans votre source : une application web dans Chrome, un serveur NestJS, un test Vitest, Jest ou
Mocha, et aussi Rust, Python, Java et Go.

Vous venez de VS Code ? Kiln reprend vos réglages, raccourcis et extraits, et lit les tâches et les configurations de
lancement de vos projets.

| Système | État |
| --- | --- |
| macOS | utilisé au quotidien |
| Windows 10 et 11 | installé et lancé sur Windows 11, pas encore utilisé au quotidien |
| Linux (`.deb`, `.rpm`) | `.deb` essayé sur Debian 12 ; `.rpm` jamais installé |

## Installer

Téléchargez le fichier de votre système sur la [page des versions](https://github.com/Masmarino/Kiln/releases).

- **macOS** : ouvrez `Kiln-v…-macos-arm64.dmg` et glissez Kiln dans Applications.
- **Windows** : lancez `Kiln-…-windows-x64-installation.exe` (le `.msi` sert à la mise à jour de l'application). Non signé :
  SmartScreen avertira.
- **Debian, Ubuntu** : `sudo apt install ./kiln_…_amd64.deb`. **Fedora** : `sudo dnf install ./kiln-…-1.x86_64.rpm`.

Au premier lancement, Kiln cherche les outils dont il a besoin (Rust, Node, Java, Go…) et propose d'installer ceux qui
manquent. Rien ne s'installe sans votre clic. Kiln se met ensuite à jour d'un clic, avec des mises à jour signées.

## Développer

Rust 1.100 ou plus.

```bash
cargo run -p rsdev-app
cargo test --workspace && cargo clippy --workspace --all-targets
```

`crates/rsdev-core` porte la logique (testée sans interface), `crates/rsdev-app` l'interface GPUI. Les paquets se
construisent avec `scripts/` ; la publication d'une version se lance avec `gh workflow run release.yml`.

## Aller plus loin

Tout le détail (raccourcis, fonctions, débogueur, sécurité, pipelines, ce qui reste à faire) est dans
[docs/reference.md](docs/reference.md). Signaler une faille : [SECURITY.md](SECURITY.md).

## Licence

MIT ou Apache-2.0, au choix ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
