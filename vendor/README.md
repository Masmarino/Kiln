# Relais

Des paquets que Kiln n'emploie pas lui-même, mais que GPUI ou `oracle` demandent, ne sont plus maintenus. Chacun est remplacé
ici, par `[patch.crates-io]` dans `Cargo.toml`, par son successeur sous l'ancien nom.

| Dossier | Ce que c'est | Demandé par | À retirer quand |
|---|---|---|---|
| `chrono` | coquille, compilée sous Windows seulement : ne lit aucune date | `serde_with` (option non activée), par `agent-client-protocol` ; `mxc-sdk` (deux usages que Kiln n'emploie pas) | aucun des deux ne la cite plus |
| `paste` | relais vers `pastey` | `oracle`, `gpui-component` | aucun des deux ne le demande |
| `ttf-parser` | relais vers `skrifa` (deux questions seulement) | `gpui`, `gpui_renderer_wgpu` | GPUI passe à `skrifa` |
| `fontdb` | relais de la 0.23 vers la 0.24, même interface | `cosmic-text` | `cosmic-text` demande la 0.24 |
| `zbus`, `zvariant`, `zbus_names` | relais vers `zbus` 6 | `atspi`, `accesskit_unix` | ils demandent `zbus` 6 |
| `atspi-common`, `atspi-proxies` | copies de la 0.13.0, adaptées | `atspi` | une version publiée demande `zbus` 6 |
| `accesskit_atspi_common` | copie de la 0.19.1, `Cargo.toml` seul changé | `accesskit_unix` | idem |
| `accesskit_unix` | copie de la 0.22.1, adaptée | `gpui_platform_linux` | idem |
| `gpui_platform_linux` | copie de la 0.3.0, adaptée à `ashpd` 0.14 | `gpui_platform` | GPUI demande `ashpd` 0.14 |

Les copies gardent leur licence d'origine. Ce que `zbus` 6 a changé, et donc ce qui y est adapté :

- `destination`, `path`, `interface`, `sender` et `Builder::address` ne rendent plus d'erreur : elle vient de `build`.
- `deserialize_unchecked` s'appelle `deserialize_ignore_signature`.
- `ObjectServer::at` rend `None` quand l'interface **a été posée**, et l'interface refusée sinon (avant : `true` et `false`).
- une connexion avance seule : plus d'`executor().tick()`.
- les erreurs de `zvariant` et `zbus_names` sont celles de `zbus` : une seule conversion.

Tout ce qui touche à `zbus` ne concerne que Linux : lecteurs d'écran, choix d'un fichier, économie d'énergie.

L'installeur Windows (`packaging/windows/installation`) reprend `fontdb`, `paste` et `ttf-parser`, et remplace la partie Linux
de GPUI, jamais compilée, par une coquille (`sans-linux`).

Après une mise à jour de GPUI : `cargo audit`, puis une compilation sous Linux. `cargo` avertit quand un relais ne sert plus
(« patch … was not used »).
