# Kiln : référence complète

Kiln, by SkollN : un IDE écrit en Rust avec [GPUI](https://www.gpui.rs), pour macOS (Apple Silicon), Linux et Windows. Rust,
TypeScript et JavaScript (Angular, React, Vue, Svelte, NestJS), Java, Kotlin, Go, Python, C, C++ et Swift ; Git,
débogueur, bases de données, services, Docker, Kubernetes, GitHub et audit de sécurité dans la même fenêtre.

Version 0.3.1, publiée ; le développement continue. Voir « Ce qui reste à faire ».

| Système | État |
| --- | --- |
| macOS | utilisé au quotidien, testé à chaque publication |
| Linux (`.deb`, `.rpm`, x64) | installée et lancée sur Debian 12, dans un écran virtuel ; `.rpm` jamais installé ; jamais utilisée sur un vrai poste |
| Windows 10 et 11 | tests passés, installée et lancée sur un PC Windows 11, outils installés par son assistant ; pas encore utilisée au quotidien |

- [Installer](#installer) · [Mises à jour](#mises-à-jour) · [Langages](#langages)
- [Ce qui marche](#ce-qui-marche) · [Ce qui reste à faire](#ce-qui-reste-à-faire)
- [Développer](#développer) · [Publier une version](#publier-une-version)

## Installer

### macOS

Les fichiers sont sur la [page des versions](https://github.com/Masmarino/kiln/releases) du dépôt. Depuis les sources : `scripts/release.sh --dmg` (signée et, avec `KILN_NOTARY_PROFILE=skolln`,
notarisée par Apple), ou `scripts/bundle.sh --release` puis `scripts/make-dmg.sh` sans certificat.

1. Ouvrez `Kiln-v…-macos-arm64.dmg` et glissez Kiln dans Applications. L'application est autonome : elle n'a besoin
   d'aucune bibliothèque en dehors de macOS.
2. Au premier lancement, Kiln cherche **tous les programmes qu'il utilise** et propose d'installer ceux qui manquent,
   déjà cochés, dans un terminal où chaque commande se voit. Rien ne s'installe sans un clic. La fenêtre revient
   d'elle-même quand une nouvelle version demande un outil de plus, et reste accessible par « Outils des langages… »
   (menu Kiln ou ⇧⌘A).

| Pour | Installé par l'assistant |
| --- | --- |
| C, C++, Swift, Git, débogage natif | Outils en ligne de commande d'Apple |
| Rust | rustup, cargo, rust-analyzer, clippy, rustfmt, cargo-llvm-cov et `llvm-tools-preview` |
| TypeScript, JavaScript, Angular, React | Node, serveurs TypeScript et Angular, Prettier, ESLint, Biome |
| Gestionnaires de paquets | pnpm, Yarn, Bun |
| Vue, Svelte | Serveurs Vue (2.2.10) et Svelte |
| Python | Pyright, Ruff, Black, pytest, coverage |
| Java, Kotlin | JDK Temurin, jdtls, serveur Kotlin, Maven, Gradle |
| Go | Go, gopls, Delve |
| Services, panneaux et bases | .NET, `gh`, Docker Desktop, `kubectl`, Instant Client d'Oracle |

Homebrew est installé d'abord s'il manque. Restent à votre main, parce que personne ne peut les faire à votre place :
saisir votre mot de passe, accepter la licence d'Oracle, ouvrir Docker Desktop une première fois et lancer
`gh auth login`. Les dépendances d'un projet (`npm install`, environnement `.venv`…) s'installent avec le projet ; dans
un projet à `.venv`, les tests et la couverture Python lancés par Kiln utilisent encore le `python3` du système.

### Linux

Des paquets x64, pour Debian et Ubuntu (`.deb`) et pour Fedora et proches (`.rpm`). Ils demandent glibc 2.35 (Debian 12,
Ubuntu 22.04 ou plus récent) et un pilote Vulkan.

```bash
sudo apt install ./kiln_0.3.1_amd64.deb
```

```bash
sudo dnf install ./kiln-0.3.1-1.x86_64.rpm
```

Pour les construire : `scripts/build-linux.sh` depuis le Mac (dans Docker), `scripts/package-linux.sh` sur une machine
Linux ; ils arrivent dans `target/linux/`. Le `.deb` a été essayé sur Debian 12 ; **le `.rpm` n'a été installé sur aucune
distribution**. L'assistant des outils installe avec `apt` et les installeurs officiels (Debian et Ubuntu seulement).
Ce qu'il télécharge lui-même est à une version figée, vérifiée contre l'empreinte publiée par son éditeur avant d'être
lancée ou installée (sauf le serveur Kotlin, qui n'en publie pas, et le client Oracle) ; les paquets npm vont dans
`~/.local`, sans droits d'administrateur. Ces versions se mettent à jour avec Kiln.

### Windows

Téléchargez `Kiln-…-windows-x64-installation.exe` et lancez-le : l'installeur, repris de celui de SkollN, installe Kiln
pour vous seul, sans droits d'administrateur, dans le dossier de votre choix, et sait ensuite le mettre à jour, le réparer,
le déplacer et le désinstaller. C'est le seul installeur à lancer à la main. Le `.msi` qu'il porte est aussi publié
seul, mais pour la mise à jour de l'application (qui l'installe sans fenêtre) et les déploiements en entreprise, comme
chez SkollN ; ses fenêtres sont celles du `.msi` de SkollN, sans écran aux couleurs de Kiln.
Ni l'un ni l'autre n'est signé : Windows SmartScreen avertira. L'assistant des outils utilise `winget`.

Ils se construisent sur un PC Windows (les shaders de l'interface ne se compilent que là) avec
`scripts\package-windows.ps1`, par un runner GitHub installé une fois sur ce PC. Il lui faut Rust 1.100, les outils C++ et
le SDK de Microsoft : le script du runner les installe s'ils manquent ; WiX 3.14 est téléchargé à la construction, vérifié
par son empreinte.

```bash
winget install GitHub.cli
```

```bash
gh auth login
```

```bash
gh repo clone Masmarino/kiln
```

```bash
powershell -ExecutionPolicy RemoteSigned -File kiln\scripts\installer-runner.ps1
```

Depuis une autre machine, en SSH, sans rien connecter sur le PC :

```bash
gh api -X POST repos/Masmarino/kiln/actions/runners/registration-token -q .token | ssh <pc> "powershell -ExecutionPolicy RemoteSigned -File kiln\scripts\installer-runner.ps1 -JetonSurEntree"
```

Ensuite, depuis n'importe où : `gh workflow run windows.yml`, puis `gh run download -n kiln-windows`.

L'installeur reprend les couleurs et la forme de Kiln (« Nuit » ou « Jour » selon Windows : châssis éclairé, contenu dans un
îlot) ; s'ils changent dans `themes/rsdev.json`, `teintes` est à suivre dans `src/ecran.rs`.
L'installeur est un petit programme à part (`packaging/windows/installation`, son propre espace Cargo : il prend les
composants de Gabarit, donc un autre GPUI que l'application). Ses écrans se voient sans Windows, et son mécanisme s'essaie
sur un produit « Kiln Essai » qui ne touche pas au vrai :

```bash
cargo run --manifest-path packaging/windows/installation/Cargo.toml --features captures -- --ecran accueil --sombre --capture accueil.png
```

```bash
powershell -ExecutionPolicy RemoteSigned -File scripts\package-windows.ps1 -Essai
```

puis, sous Windows, `target\windows\Kiln-essai-…-installation.exe --essai-sans-fenetre <dossier>`, qui installe, vérifie,
désinstalle et écrit `rapport.txt`.

## Mises à jour

Kiln lit la dernière publication GitHub au lancement, puis toutes les 6 heures (toutes les heures sous Windows). Une version
plus récente se télécharge et se vérifie en arrière-plan, et un bouton vert « Mettre à jour » apparaît en haut à droite.
Un clic ferme Kiln, échange l'application et la relance ; si le fichier n'est pas encore là, le bouton en montre la
progression. Un fichier non enregistré demande un second clic. En cas d'échec, le bouton devient « Réessayer la mise à
jour » et sa bulle dit pourquoi ; si la nouvelle version ne démarre pas, l'ancienne revient. « Chercher une mise à jour… »
cherche tout de suite, et un réglage dans ⇧⌘A coupe la recherche régulière.
Chaque système prend son fichier dans la publication. Sur Mac, l'application est échangée et relancée ; sous Windows, le
`.msi` s'installe par-dessus, dans le même dossier (sans retour arrière) ; sous Linux, le `.deb` ou le `.rpm` est
téléchargé, et le bouton copie la commande qui l'installe (`sudo apt install`, `sudo dnf install`).

Ne sont acceptées que les versions plus récentes, garanties par un manifeste signé (Ed25519) et, quand l'application en
place est signée par Apple, par la même équipe. 

L'échange et le retour arrière du Mac sont joués par les tests sur de faux paquets ; sous Windows, la mise à jour d'un
`.msi` dans un dossier choisi a été essayée, pas l'aide lancée par l'application. Sur Mac, le passage d'une
vraie publication à la suivante (0.2.0 à 0.3.0) a été fait depuis l'application.

## Langages

L'intelligence du code (complétion, diagnostics, navigation, refactorings) vient d'un serveur de langage, lancé s'il est
installé. `RSDEV_<NOM>` (par exemple `RSDEV_CLANGD`) désigne un autre programme.

| Langages | Serveur | Installation à la main | Essai réel |
|---|---|---|---|
| Rust | rust-analyzer | `rustup component add rust-analyzer` | oui |
| TypeScript, JavaScript | typescript-language-server | `npm install -g typescript-language-server typescript@5` | oui |
| Modèles Angular | ngserver | `npm install -g @angular/language-server` | oui |
| Vue | vue-language-server | `npm install -g @vue/language-server@2.2.10 typescript@5` | oui |
| Svelte | svelteserver | `npm install -g svelte-language-server` | oui |
| Java | jdtls | `brew install jdtls` | oui |
| Kotlin | kotlin-language-server | `brew install kotlin-language-server` | oui |
| Go | gopls | `brew install gopls` | oui |
| Python | pyright | `npm install -g pyright` | oui |
| C, C++ | clangd | outils en ligne de commande d'Apple | oui |
| Swift | sourcekit-lsp | outils en ligne de commande d'Apple | non |
| PHP | phpactor | `phpactor.phar` dans `~/.local/bin/phpactor` | oui (petit projet) |
| C# | csharp-ls | `dotnet tool install --global csharp-ls` (avec .NET 8, 9 ou 10, ajouter `--version` 0.16.0, 0.20.0 ou 0.25.0) | oui (petit projet) |

Les essais réels de Rust, Go, Python, Kotlin, Vue et Svelte se rejouent avec `cargo test -p rsdev-core -- --ignored`.

- **Monorepos** : rust-analyzer et le serveur Angular travaillent dans le dossier qui contient `Cargo.toml` ou
  `angular.json`, même en sous-dossier (le plus haut, pour un espace de travail Cargo). Plusieurs projets indépendants
  dans le même dossier ont chacun leur serveur, démarré à l'ouverture d'un de leurs fichiers (et autant de mémoire).
- **Tests, débogueur Rust et couverture** visent le projet du fichier ouvert : son espace de travail Cargo, ou le
  dossier le plus proche qui a `go.mod`, `package.json`, `pyproject.toml`, `pom.xml`… Sans fichier qui le désigne, la
  racine, puis l'unique sous-dossier Cargo ; avec plusieurs, ouvrez un de leurs fichiers. Le débogueur Node, Python,
  Java et Go lance le fichier ouvert dans son projet ; sans lui, il ne cherche un point d'entrée qu'à la racine.
- **Vue** : la version 3 du serveur ne travaille plus seule, et après la 2.2.10 une dépendance vient d'un dépôt git que
  npm 12 refuse. Le projet doit avoir ses dépendances (`npm install`), sinon le gabarit est signalé en erreur à tort.
- **TypeScript** : `typescript@5`, la version 7 n'a plus le `tsserver` attendu. Les modèles en ligne des composants
  Angular passent par le serveur TypeScript avec `@angular/language-service` en greffon.
- **Java** : `jdtls` écrit `.project`, `.classpath`, `.settings/` et `target/` dans le projet, à ignorer dans Git.
- **rust-analyzer** est cherché dans `RSDEV_RUST_ANALYZER`, le `PATH`, `~/.cargo/bin`, l'extension VS Code puis
  Homebrew. Comme dans tout IDE, il exécute les scripts de build et les macros du projet : n'ouvrez que du code de
  confiance.

Les serveurs PHP et C# n'ont été essayés que sur un projet de deux fichiers (erreur signalée, définition dans
l'autre fichier). csharp-ls ne dit rien d'un fichier ouvert pendant qu'il charge le projet : Kiln le lui renvoie à la
fin du chargement. Sous Windows, phpactor n'est pas proposé à l'installation.

## Ce qui marche

### Raccourcis

Les tableaux donnent les touches du Mac. Sous Windows et Linux, ⌘ devient Ctrl (l'application affiche les bonnes), sauf :
Exécuter ⇧F10, terminal de sortie Ctrl+Alt+J, supprimer la ligne Ctrl+Y, renommer toutes les occurrences
Ctrl+Alt+Maj+J, début du bloc Ctrl+Alt+Origine, et déplacer une ligne Alt+Maj+↑/↓. Dans le terminal, les touches Ctrl+lettre
vont au programme ; copier et coller sont Ctrl+Maj+C et Ctrl+Maj+V. Les menus sont dans la barre de titre.

Sous Windows avec un clavier français (AZERTY), Ctrl et les touches marquées 1, 8, 9 et 0 marchent sans Maj, comme Ctrl+: pour
commenter ; Ctrl+6 garde Maj, sa touche portant aussi le « - » de Ctrl+-. Les combinaisons qui ne peuvent pas s'y taper
changent : scinder l'éditeur Ctrl+*, terminal Ctrl+², branches Ctrl+Alt+², projet suivant ou précédent Ctrl+Alt+Page suivante ou
précédente. La disposition est lue au lancement.

| Raccourci | Action |
|---|---|
| ⌘O | Ouvrir un dossier : nouvel onglet de projet, nouvelle fenêtre ou à la place |
| ⇧⌘O | Ouvrir dans une nouvelle fenêtre |
| ⇧⌘F12 | Mode concentration : le code seul |
| ⌥⌘] / ⌥⌘[ | Projet suivant, précédent |
| ⇧⌘A | Chercher une action ou un fichier (sans tenir compte des accents) |
| ⌘E · ⌘L | Fichiers récents · aller à la ligne |
| ⌃` | Terminal (« + » pour un shell de plus) |
| ⇧⌘H | Remplacer dans le projet (casse, mot, expression régulière) |
| ⇧⌘K | Git : envoyer (fetch et pull sont dans le menu Git et ⇧⌘A) |
| ⌘\\ | Scinder l'éditeur |
| ⌥⌘B · ⌃⌥H | Implémentations · qui appelle cette fonction |
| ⌥⌘↩ | Envoyer la requête d'un fichier `.http` |
| ⌘+ · ⌘- | Agrandir, réduire le code |
| F3 · ⌘F3 | Poser un marque-page · les lister |
| ⌘1 · ⌘8 | Panneau Projet · panneau Services |
| ⌃R · ⌃⇧R | Lancer tous les tests · le test sous le curseur |
| ⇧⌘M · ⇧⌘T | Aperçu Markdown · TODO et FIXME |
| ⌘S · ⌘W | Enregistrer · fermer l'onglet |
| ⌥⌘T | Rouvrir le dernier fichier fermé (le clic droit sur un onglet ferme les autres) |
| ⌥↑ · ⌥↓ | Élargir · rétrécir la sélection (serveur de langage) |
| ⌃⌘↑ | Fichier lié : composant, gabarit, style, test (et la classe de test en Java) |
| ⌘/ | Commenter ou décommenter les lignes |
| ⌘D · ⌃⇧K | Dupliquer · supprimer la ligne |
| ⌥⇧⌘↑ · ⌥⇧⌘↓ | Monter · descendre la ligne |
| ⌘, | Réglages (voir ci-dessous) |
| ⌘P | Aller au fichier |
| ⇧⌘F | Chercher dans le projet |
| ⌘R | Relancer la dernière commande choisie, sinon celle du fichier ouvert, sinon la première du projet |
| ⌃⌥R | Choisir la commande (fichier ouvert, son sous-projet, puis la racine : Cargo, npm, Go, Maven, Gradle, Makefile) |
| ⌘J | Panneau de sortie |
| ⌘K ou ⌘0 | Différences, commit et historique |
| ⇧⌘B | Changer ou créer une branche |
| ⌥F7 | Trouver les usages  |
| ⇧F6 | Renommer |
| F2 · ⇧F2 | Problème suivant, précédent |
| ⌘9 | Dépôts Git des projets ouverts (multirepo) |
| ⌥⇧⌘F | Chercher dans tous les projets ouverts |
| ⇧⌘N | Nouveau brouillon |
| ⌥⏎ ou ⌘. | Actions rapides  |
| ⌥⌘L | Reformater  |
| ⌥⌘S | Tout enregistrer |
| ⌘N | Nouveau fichier ou dossier |
| ⌥⇧F6 | Renommer ou déplacer le fichier |
| ⌥⌘← / ⌥⌘→ | Retour, avance |
| ⌥⌘O | Aller au symbole  |
| ⌘F12 | Structure du fichier  |
| ⌘6 | Problèmes du projet  |
| ⌥F12 | Terminal (sélection à la souris, ⌘C pour copier) |

Thèmes sombre et clair ; projets en onglets sous la barre de titre, comme dans WebStorm, rouverts au lancement avec leurs fichiers et points d'arrêt. Un clic droit dans
l'arbre crée, renomme, copie le chemin, montre dans le Finder ou met à la corbeille. La fenêtre Tests (Cargo) montre
les résultats en arbre, la sortie d'un échec et relance un test.

Arbre du projet avec état Git. Coloration : Rust, TypeScript, JavaScript (JSX compris), Vue, Svelte, Java, Kotlin, Go,
Python, C, C++, C#, PHP, Ruby, Swift, Scala, Elixir, Zig, Lua, HTML, CSS, JSON, TOML, YAML, Markdown, SQL, shell,
Dockerfile et Containerfile, Makefile, CMake, Protobuf, GraphQL et diff. `Dockerfile.dev`, `.env.local` ou
`.gitignore` sont reconnus à leur nom. Erreurs, complétion et navigation viennent
des serveurs de langage (voir « Langages »).

**Exécuter** : la commande du fichier ouvert (Node, Python) passe en premier. Dans un monorepo, les commandes du projet
le plus proche du fichier (`cargo run`, `go run`, `gradle build`…) sont proposées et lancées dans son dossier.

### Réglages et menus

- **Réglages (⌘,)** : quatre catégories (Apparence, Éditeur, Qualité du code, Sécurité) et une recherche qui ignore
  les accents et accepte plusieurs mots (« retour ligne », « eslint pause »). Chaque réglage s'applique tout de suite,
  même aux éditeurs déjà ouverts, et s'enregistre pour toutes les fenêtres.
  - *Apparence* : thème sombre « Nuit », clair « Jour » ou celui du système (suivi en direct), police du code,
    taille du code et de l'interface, types inférés.
  - *Éditeur* : largeur d'indentation (2, 4, 8) ou tabulations, retour à la ligne automatique, numéros de ligne,
    guides d'indentation, repli du code, espaces visibles, enregistrement automatique.
  - *Qualité du code* : formater et corriger à l'enregistrement, linter du projet, analyse pendant la frappe et sa
    pause (200 ms à 3 s), proposition des outils manquants.
  - *Sécurité* : audit à l'ouverture d'un projet, soulignement des constats dans l'éditeur.
  - « Rétablir par défaut » remet les réglages à leur valeur d'origine sans toucher aux projets ni aux onglets.
  - La liste des réglages est déclarée dans `rsdev-core/src/settings.rs` : en ajouter un l'affiche, le rend
    cherchable et l'enregistre.
  - Échap referme les réglages ; les panneaux du bas s'ouvrent aussi pendant qu'ils sont affichés.
- **Couleurs** : « Nuit » et « Jour » viennent du logo. Le cyan est réservé à ce qui est actif (onglet, panneau, ligne
  choisie) ; dans le code, les tons chauds marquent les valeurs (chaînes, nombres). Tout est dans
  `crates/rsdev-app/themes/rsdev.json`, avec un contraste d'au moins 4,5 pour les textes.
- **Fenêtre** : chaque zone (projet, éditeur, panneau du bas, commit) est un îlot ; on les redimensionne par l'espace qui
  les sépare. Le chemin du fichier est dans la barre d'état tant qu'aucun message ne l'occupe. À côté de ▶, le nom de la
  commande qui partira : un clic en choisit une autre.
- **Police du code** : IBM Plex Mono, livrée avec Kiln (`assets/polices`, licence OFL), donc la même sur Mac, Windows et
  Linux ; une autre se choisit dans les réglages.
- **Arbre** : le fichier ouvert y est surligné, et la cible de l'en-tête déplie les dossiers jusqu'à lui.
- **Menus** : Kiln, Fichier, Édition, Affichage, Naviguer, Code, Git, Sécurité, Exécuter. Les actions rares (rebase,
  stash, étiquettes, bisect, arbres de travail…) sont dans des sous-menus ; les raccourcis s'affichent à côté.
  Sous Windows et Linux, le bouton ☰ de la barre de titre les déplie ; un clic dans la fenêtre les replie.

### Reprendre de VS Code

« Reprendre de VS Code… » (menu Kiln, Réglages ou « Chercher partout ») lit les réglages personnels de VS Code, VS Code
Insiders, VSCodium, Cursor ou Windsurf, montre ce qui a été trouvé et n'importe que ce qui est coché. VS Code n'est pas modifié.

- **Réglages** : ceux qui ont un équivalent (thème clair ou sombre, police et taille du code, indentation, retour à la ligne,
  numéros, repères, repli, espaces, enregistrement automatique, formatage et corrections à l'enregistrement, ESLint, types
  inférés). Les autres sont nommés sous « Non repris ».
- **Raccourcis** : les 54 d'origine de VS Code, au choix, et ceux que vous avez changés. Ils passent avant ceux de Kiln. Ceux
  dont la commande n'existe pas ici, ou qui dépendent d'une condition, sont nommés. « Revenir aux raccourcis de Kiln » remet
  les siens ; ceux de VS Code disparaissent tout à fait au lancement suivant. Les bulles d'aide, les boutons et les messages
  citent vos raccourcis ; si une commande n'en a plus, ils n'en citent aucun.
- **Extraits** : ajoutés aux vôtres, sans remplacer un préfixe déjà pris.
- **Dans un projet**, rien à importer : `.vscode/tasks.json` et `.vscode/*.code-snippets` sont lus sur place. Une tâche qui en
  appelle d'autres (`dependsOn`), demande une valeur (`${input:…}`) ou vient d'une extension n'est pas proposée.
- Les configurations de `.vscode/launch.json` sont lues sur place aussi (voir [Débogueur](#débogueur)). Les profils ne le sont pas.

### Réglages entre vos machines

« Réglages entre vos machines… » (menu Kiln, Réglages ou « Chercher partout ») fait choisir un dossier que vos machines ont en
commun : iCloud Drive, Dropbox, Syncthing, un partage réseau. Kiln y tient un fichier, `kiln-reglages.json`, et n'envoie rien
lui-même.

- **Ce qui voyage** : l'apparence, l'éditeur, la qualité du code, les raccourcis repris de VS Code et vos extraits. ⌘ devient Ctrl
  d'un Mac à un PC et l'inverse ; une combinaison qui emploie les deux touches reste sur sa machine.
- **Ce qui reste sur chaque machine** : les clés, les projets et ceux que vous avez approuvés, les accords donnés aux agents, les
  adresses permises, les réglages de sécurité et de performances. Le fichier commun ne peut pas les changer.
- **La première fois**, si le dossier contient déjà des réglages, Kiln demande lesquels garder. Les extraits présents d'un seul
  côté sont gardés ; si l'un des vôtres change, l'ancien fichier reste dans `snippets.avant-partage.json`.
- **Ensuite**, l'échange se fait au lancement, au retour dans Kiln et après chaque réglage changé. Seul ce qui a changé voyage. Si
  la même valeur a changé sur deux machines entre-temps, la dernière à échanger l'emporte.
- Une police absente d'une machine n'y change rien, et le choix de l'autre est conservé.
- Dossier introuvable, ou fichier illisible ou encore incomplet : Kiln le dit et ne touche à rien.
- « Ne plus partager » garde les réglages de la machine, et le fichier commun pour les autres.
- Un raccourci retiré sur une autre machine disparaît tout à fait ici au lancement suivant.

### Confiance par projet

Un dépôt qu'on n'a pas écrit peut faire exécuter du code : un linter dans `node_modules/.bin`, un `build.rs`, un greffon,
un réglage de son `.git/config`. Tant que le projet n'est pas approuvé, Kiln n'y lance **ni linter, ni formateur, ni
serveur de langage, ni tâche, ni tests, ni débogueur, ni greffon** ; la coloration, l'édition, la recherche et Git
marchent. Une barre nomme ce qui n'a pas été lancé, avec « Faire confiance » (aussi dans le menu Affichage, et ⇧⌘A).

- L'accord vaut pour ce dossier et pour les greffons qu'il contenait : un `git pull` qui en ajoute ou en modifie un
  redemande.
- Si la configuration **locale** du dépôt désigne des programmes (`core.fsmonitor`, `core.hooksPath`, filtres, pilotes de
  comparaison, des crochets dans `.git/hooks`…), Git aussi attend l'accord.

### Atelier

Confier une tâche à un agent, et continuer à coder. Il travaille dans une copie du projet, sur l'état du moment (travail non
validé compris, fichiers ignorés par Git exclus) ; vos fichiers ne changent pas. L'enclume de la bande de gauche ouvre le
panneau.

- **Agent** : Claude Code ou Codex, au choix en haut du formulaire, et retenu pour le projet. Une tâche garde le sien jusqu'au
  bout. Ils sont pilotés par ACP ; Kiln dit ce qui manque et l'installe depuis npm. Le jeton est rangé à côté de l'état de Kiln,
  lisible par vous seul ; *Changer le jeton* le remplace, s'il expire par exemple.
  - *Claude Code* : le vôtre, 2.1.327 ou plus, et un adaptateur de 80 Mo. Le jeton vient de `claude setup-token`.
  - *Codex* : Kiln installe le sien, avec son adaptateur (400 à 500 Mo) ; celui de votre machine et ses réglages ne servent pas.
    Il faut une clé d'API OpenAI, facturée à l'usage, ou un jeton d'accès de ChatGPT Business ou Enterprise. Un abonnement Plus
    ou Pro ne suffit pas : Codex n'a pas de jeton pour eux.
- **Accords** : il demande avant de lancer une commande ou de modifier un fichier ; la réponse ne vaut qu'une fois. Lire dans
  la copie ne demande rien, sauf à Codex s'il passe par une commande. Une pastille sur l'enclume signale une demande en attente.
  - Refuser une demande arrête Codex, alors que Claude Code continue autrement. Dites-lui ensuite quoi faire dans la suite de la
    tâche.
- **Enclos** : lui et ses commandes n'écrivent que dans la copie et deux dossiers à eux, et ne voient ni votre dossier
  personnel, ni le trousseau, ni Docker, ni les variables secrètes. `sandbox-exec` sur Mac, `bubblewrap` sous Linux (à
  installer), conteneurs de processus sous Windows ; sans lui, l'atelier refuse de démarrer.
- **Sous Windows** : Windows 11 24H2 ou plus récent, avec les mises à jour de l'automne 2026. Rien à installer, et aucun droit
  changé sur vos fichiers. À savoir :
  - Le bash de Git n'y démarre pas (Git 2.56) : l'agent emploie PowerShell, et les crochets et scripts en shell échouent.
  - Les raccourcis du Microsoft Store n'y démarrent pas : un `pwsh` ou un `python` qui en vient n'est pas proposé à l'agent, qui
    emploie le PowerShell de Windows.
  - L'agent peut lire votre registre, donc vos variables d'environnement enregistrées dans Windows : n'y laissez pas de jeton.
- **Codex** a été essayé pour de vrai dans l'enclos des trois systèmes (Linux dans WSL), face à un faux service ; pas encore
  avec un vrai compte.
- **Sous Linux** : essayé avec le vrai Claude Code sur Ubuntu 26.04 dans WSL, face à un faux serveur ; pas encore avec un vrai
  compte, ni sur une autre distribution. Celles qui interdisent les espaces de noms aux programmes ordinaires (AppArmor)
  bloquent `bubblewrap`, et Kiln le dit.
- **Réseau** : l'agent, ses commandes et les tests ne joignent que les dépôts de paquets (npm, Yarn, crates.io, PyPI, Go, Maven,
  Gradle, NuGet), en HTTPS, et l'agent seul son fournisseur. Pour une autre adresse, comme GitHub, le programme attend votre
  réponse : *Autoriser pour cette tâche* (ses suites et ses contrôles compris), *Pour tout le projet* ou *Refuser*. Les adresses
  du projet se retirent sous le formulaire d'une nouvelle tâche.
  - Un programme pressé peut renoncer avant votre réponse ; elle vaudra pour son prochain essai. Au-delà de 20 adresses
    inconnues, Kiln refuse les suivantes sans demander.
  - Refusés sans demander : les serveurs de votre poste, votre réseau local (un dépôt de paquets
    interne à l'entreprise compris), les adresses IP, le HTTP en clair et Git en SSH. Les serveurs que l'agent ouvre lui-même
    marchent.
  - Une adresse permise peut recevoir du code : Kiln voit à qui l'agent parle, pas ce qu'il envoie.
  - Sur Mac, un serveur que vous démarrez **après** l'agent lui répond, sauf aux ports habituels des bases de données (5432,
    3306, 27017…). Démarrez les vôtres avant la tâche.
- Le projet doit être approuvé, et l'envoi de son code accepté une fois par projet et par fournisseur : Anthropic pour Claude
  Code, OpenAI pour Codex.
- **Sans vous** : une tâche continue si vous changez d'onglet, remplacez son projet, fermez son onglet ou une des fenêtres. Rouvrez
  le projet pour la retrouver.
  - Quand elle finit, échoue ou attend un accord, Kiln le dit en bas de la fenêtre, et par une notification du système si vous
    ne regardez pas son projet. Cliquer dessus ouvre la tâche ; un accord ne se donne que dans Kiln.
  - Quitter Kiln, fermer sa dernière fenêtre ou le mettre à jour arrête les tâches : il prévient une fois, et il faut le
    redemander dans les 30 secondes. On les retrouve, arrêtées, au lancement suivant. Éteindre l'ordinateur les arrête aussi.
  - Le système peut demander d'autoriser les notifications de Kiln, la première fois. Sous Windows, une icône épinglée à la
    barre des tâches avant la 0.4.0 est à épingler de nouveau : Kiln s'afficherait à côté d'elle.
- **Contrôles** : une tâche finie est contrôlée avant d'être relue, et on peut les arrêter ou les relancer.
  - *Audit* : les constats de l'audit de sécurité absents au départ, et eux seuls.
  - *Dépendances* : celles qui sont nouvelles ou changent de version, avec leurs failles connues. Leurs noms et versions sont
    envoyés à OSV.dev ; rien n'est envoyé s'il n'y en a pas.
  - *Tests* : `cargo test`, le script `test` de `package.json` (sinon `node --test`), `go test`, Maven, Gradle et pytest, à la
    racine du projet seulement. Ils tournent dans l'enclos, sans le jeton de l'agent, 20 minutes au plus. Les paquets npm
    manquants y sont installés d'après le verrou, sans leurs scripts. Ce que les tests écrivent est effacé.
  - *Cassé ou pas* : si une commande de test échoue, Kiln la relance sur le code de départ de la tâche et classe chaque échec :
    **cassé** par la tâche (tests ajoutés compris), **échouait déjà**, **instable** (il ne donne pas toujours le même résultat
    sur le même code) ou **ne tournait pas** (le départ ne compilait pas). *Faire corriger* le dit à l'agent.
    - Avant d'accuser la tâche, Kiln rejoue les tests des deux côtés, de une à quatre fois selon leur durée. Un test qui échoue
      très rarement peut encore lui échapper.
    - Les résultats s'affichent sans attendre la comparaison. *Relire* et *Faire corriger* l'arrêtent, et gardent ce qu'elle a
      déjà trouvé. Ceux du code de départ sont gardés avec la tâche : les contrôles suivants ne le relancent pas.
    - Il lit la sortie de `cargo test`, `node --test`, Vitest, Jest, Mocha, AVA, Tape, Go, Maven, Gradle et pytest, et les
      erreurs de compilation de Rust, TypeScript, Java et Kotlin. Pour un autre outil, il compare les lignes d'erreur. Si la
      commande échoue des deux côtés sans rien écrire, il dit qu'il ne sait pas.
    - Si la tâche a changé la liste des paquets npm, ceux du départ sont réinstallés, d'après le verrou.
- **Relire** : les fichiers changés, bloc par bloc. *Reprendre* écrit dans le projet, sans commit ni index ; *Refuser* retire
  le changement de la copie. Un seul bloc, un fichier ou tout ; « Annuler le dernier geste » revient en arrière tant que la
  relecture est ouverte et que les fichiers n'ont pas changé depuis. Les versions passent aussi dans l'historique local.
- **Créer une pull request** depuis la relecture : on coche les blocs à envoyer, on corrige le titre, le texte et le nom de la
  branche, et Kiln crée la branche, le commit à votre nom et la pull request, avec la CLI `gh`. Rien ne part sans ce clic, et
  l'agent n'a jamais accès à GitHub.
  - Vos fichiers, votre index et votre branche en cours ne bougent pas. Le commit part de la branche principale telle qu'elle
    est sur GitHub : votre travail en cours n'y entre pas, même dans un fichier que l'agent a changé. Kiln liste les fichiers
    qui diffèrent, au cas où la tâche en dépend.
  - Si la branche principale a changé au même endroit, rien n'est envoyé. Une branche qui existe déjà n'est jamais écrasée.
  - Ce qui est envoyé n'est plus à relire. La suite de la tâche s'ajoute à la même pull request tant qu'elle est ouverte.
    N'envoyez pas un bloc que vous avez déjà repris dans votre dossier : au prochain `git pull`, Git le verrait des deux côtés.
  - Les crochets de commit du projet (`pre-commit`…) ne sont pas lancés, et Kiln le dit ; `pre-push` l'est. Le commit est signé
    si `commit.gpgSign` est réglé.
  - Pas encore possible depuis une copie de dépôt (« fork »).
- **Partir d'une issue** : dans le panneau GitHub, *Confier à l'agent* remplit le formulaire avec le texte de l'issue. Rien ne
  part avant *Confier la tâche* : vous le relisez et le corrigez d'abord. La pull request reprend le titre de l'issue et la
  ferme (`Closes`).
  - N'importe qui peut écrire une issue. Kiln dit si l'auteur est membre du dépôt, retire ce que GitHub n'affiche pas
    (commentaires HTML, caractères invisibles) et ne reprend que les commentaires de l'auteur et des membres.
  - Les images ne sont pas transmises, seulement leur adresse. Au-delà de 20 000 caractères, le texte est coupé.
- **Renvoyer à l'agent** : *Commenter* un bloc, puis *Renvoyer à l'agent*, qui reprend dans la même copie en se souvenant de
  son travail. On peut aussi lui demander une suite depuis la tâche, ou *Faire corriger* un test qui échoue. Une remarque pas
  encore envoyée est gardée avec la tâche. Une tâche arrêtée, ou coupée par la fermeture de Kiln, se relance de même.
  L'agent ne voit pas ce que vous avez changé dans le projet depuis le départ.
- **Si vous avez continué à coder** : vos changements et ceux de l'agent sont fusionnés. Aux mêmes lignes, rien n'est écrit ;
  Kiln peut, sur demande, écrire les deux versions avec des marques de conflit, à trancher dans l'éditeur.
- Les liens symboliques et les sous-modules ne se reprennent pas, ni rien qui sortirait du projet. Un fichier devenu
  exécutable est signalé. Ce que Git ignore dans la copie n'est pas montré, donc pas repris.

### Git, bases de données, requêtes HTTP et autres outils

- Journal Git : graphe de toutes les branches (largeur fixe : les textes restent alignés), glisser-déposer d'une branche sur
  une autre — sur la branche courante, ou sur une autre branche locale où Kiln se place d'abord — pour proposer fusion ou
  rebase, étiquettes, « Cherry-pick », « Branche ici… » et « Annuler ce commit » (un conflit est
  abandonné et l'arbre revient à son état d'avant).
- Git : commit, branches, fetch, pull (avance rapide seulement) et push ; ↑↓ sur la branche ; l'auteur de la
  ligne courante en barre d'état ; « Abandonner » un fichier dans la vue Commit (un fichier nouveau va à la corbeille).
  Git ne demande jamais de mot de passe ici : il faut une clé SSH ou un trousseau déjà configurés.
- Git : fusion d'une branche, « stash », et conflits résolus dans l'éditeur (le nôtre, le leur ou les deux).
- Historique local : chaque enregistrement garde une version du fichier (50 au plus, 1 Mo au plus), à reprendre depuis
  ⇧⌘A. Ces copies, lisibles de vous seul, sont dans `~/Library/Application Support/RSDev/history`.
- Bases SQLite (`.db`, `.sqlite`) : tables et requêtes, en lecture seule par défaut. Le bouton « Lecture seule » active l'écriture
  (INSERT, UPDATE, DELETE, DDL) : les instructions forment une transaction, annulée à la première erreur, et un
  UPDATE ou DELETE sans WHERE est refusé. Même chose pour PostgreSQL (essayé sur un serveur jetable ; le test
  `postgres_writes_when_a_server_is_given` s'y connecte si `RSDEV_TEST_POSTGRES` donne l'adresse). Avec l'écriture activée, un double-clic sur
  une cellule d'une table (qui a une clé primaire) la modifie ; « NULL » saisi donne l'absence de valeur.
  Un clic choisit une ligne ; « Supprimer la ligne » demande une seconde pression pour confirmer. « Ajouter une ligne »
  ouvre un champ par colonne, une colonne laissée vide prenant sa valeur par défaut. Les images s'affichent.
  « CSV » et « JSON » (barre du haut) écrivent le résultat affiché dans un fichier choisi : le CSV suit la RFC 4180
  (virgules, guillemets doublés), `NULL` y devient un champ vide ; le JSON est un tableau d'objets, `NULL` y devient
  `null` et un texte n'est un nombre que s'il se relit à l'identique (`42` oui, `007` non). L'horloge ouvre les vingt
  dernières requêtes tapées, à rejouer d'un clic (elles ne survivent pas à la fermeture de la vue). Le fichier est
  couvert par un test ; la fenêtre de choix du fichier est une fenêtre système, non pilotée par mes essais.
- PostgreSQL, MySQL/MariaDB et SQL Server (⇧⌘A, « Base de données… ») : les adresses `postgres://`, `mysql://`, `mariadb://` et `sqlserver://` des
  fichiers `.env` du projet, ou une adresse collée. MySQL a la même grille, la même écriture et les mêmes garde-fous
  (essayé sur un serveur jetable ; le test `mysql_reads_and_writes_when_a_server_is_given` s'y connecte si
  `RSDEV_TEST_MYSQL` donne l'adresse). Chez MySQL, une instruction de structure (`CREATE`, `DROP`…) valide d'elle-même
  et ne s'annule pas.
  SQL Server (`sqlserver://utilisateur:mot-de-passe@hôte:1433/base`, aussi `mssql://`) : mêmes grille, écriture et
  garde-fous, essayé sur un serveur jetable (`RSDEV_TEST_MSSQL`). Il n'a pas de transaction en lecture seule : une lecture
  tourne dans une transaction toujours annulée (même un `WITH … DELETE` ne garde rien), et seules `SELECT`, `WITH` et
  `VALUES` passent. Sur le poste (`localhost`, `127.0.0.1`) la connexion n'est pas chiffrée ; ailleurs le TLS est exigé,
  ce que je n'ai pas pu essayer. Les chaînes écrites par Kiln sont en `N'…'` (Unicode).
  Oracle (`oracle://utilisateur:mot-de-passe@hôte:1521/service` ; hors du poste, la connexion passe en TLS, `tcps`, que le
  serveur doit proposer, souvent au port 2484) : mêmes grille, écriture et garde-fous, essayé sur un
  serveur jetable (`RSDEV_TEST_ORACLE`, image `gvenzl/oracle-free`). Il demande l'Instant Client d'Oracle, que Kiln cherche
  dans `~/Library/Application Support/RSDev/instantclient` (téléchargé depuis oracle.com, licence Oracle ; pas embarqué).
  Les lectures tournent dans `SET TRANSACTION READ ONLY` ; une table créée à l'instant est relue après une pause
  (ORA-01466). Une instruction de définition (`CREATE`, `DROP`…) valide d'elle-même et ne s'annule pas.
  MongoDB (`mongodb://` ou `mongodb+srv://`, dans un `.env` ou collé) : lecture seule. Les collections se parcourent comme
  des tables ; la zone de requête comprend `db.collection.find({filtre JSON}).limit(n)` ou le seul nom d'une collection.
  Les colonnes sont les clés de premier niveau des documents (`_id` d'abord) et une valeur imbriquée s'affiche en JSON.
  Hors du poste, le TLS est imposé, quoi que dise l'adresse.
  Essayé sur un serveur jetable (`RSDEV_TEST_MONGO=mongodb://…/base`, une collection `gens` de trois documents). Pas
  d'agrégation, de tri ni d'écriture.
  Pour PostgreSQL : Une requête à la fois, `SELECT`, `WITH`, `VALUES`, `TABLE`, `SHOW` ou `EXPLAIN`, dans une transaction en
  lecture seule : une fonction de la base qui agit hors de la transaction reste possible, un compte en lecture seule
  est plus sûr. Hors du poste, le TLS est exigé et le certificat vérifié. Aucun mot de passe n'est enregistré.
- Fichiers `.http` : requêtes séparées par `###`, variables `@nom = valeur` reprises par `{{nom}}`, envoyées par `curl` ; une réponse JSON est réindentée.
- « Enregistrement automatique » (quand la fenêtre perd la main) s'active depuis ⇧⌘A ou les réglages (⌘,).
- **Qualité du code.** Kiln n'a pas son propre formateur : il détecte les outils que le projet configure, et les fait
  travailler sur le texte de l'éditeur (entrée standard, rien n'est écrit avant l'enregistrement, arrêt au bout de
  20 s). Le dossier du projet (`node_modules/.bin`, `.venv`), puis le `PATH`, fournissent l'exécutable.
  - **Formateurs** : Prettier (`.prettierrc*`, `prettier.config.*`, clé `prettier` ou dépendance de `package.json`),
    Biome (`biome.json[c]`), Ruff (`ruff.toml`, `[tool.ruff]`) et Black (`[tool.black]`). La configuration la plus
    proche du fichier s'applique. Sans formateur configuré, rust-analyzer, gopls & co. restent les formateurs.
  - **Linters** : ESLint (`eslint.config.*`, `.eslintrc*`) et Ruff soulignent leurs problèmes dans l'éditeur, les comptent
    dans la barre d'état et le panneau Problèmes, au chargement et à chaque enregistrement.
  - **À l'enregistrement (⌘S)** : d'abord les corrections automatiques (`eslint --fix`, `ruff check --fix`) si
    « Corriger à l'enregistrement » est coché, puis le formatage (« Formater à l'enregistrement », coché par défaut).
    Si la saisie reprend pendant que l'outil travaille, ou si l'outil échoue, le fichier n'est pas touché et le message
    d'erreur de l'outil s'affiche. Un outil configuré mais absent est signalé une fois, avec sa commande d'installation.
  - **À la demande** : ⌥⌘L reformate avec l'outil du projet, sans enregistrer. ⇧⌘A propose « Qualité : corriger le
    fichier », « analyser le fichier », « formater / analyser / corriger tout le projet » (lancés dans le panneau
    Exécution) et les trois réglages (formater, corriger, analyser).
  - **Panneau Qualité** (icône baguette de la barre latérale, ou ⇧⌘A « Panneau Qualité ») : les outils détectés avec
    leur version et leur fichier de configuration, des boutons « Formater / Corriger le projet » (lancés dans le panneau
    Exécution) et « Analyser le projet », qui lance ESLint ou Ruff une fois sur tous les fichiers et liste les problèmes
    (clic : le fichier s'ouvre à la ligne ; « Erreurs seulement » filtre).
  - **Outils à ajouter.** Quand le projet n'a pas d'outil, le panneau le propose, et la barre d'état le signale à
    l'ouverture. Chaque carte dit ce qu'elle crée : Prettier (`.prettierrc`, `.prettierignore`), ESLint (avec
    typescript-eslint si `tsconfig.json`), Biome (alternative aux deux, exclue de « Tout ajouter »), Ruff, `.editorconfig`,
    et côté sécurité Dependabot, CodeQL, les secrets dans `.gitignore` et `SECURITY.md` (ces trois-là seulement pour un
    projet versionné). « Ajouter » écrit les fichiers (jamais par-dessus un fichier existant) puis lance l'installation avec
    le gestionnaire du projet (npm, pnpm, yarn, bun ; Ruff dans le `.venv` s'il existe). « Plus tard » écarte la
    proposition dans `.kiln/setup-dismissed.json`.
  - **Performance du lint.** Le texte déjà analysé n'est pas relancé, un seul processus tourne par fichier (si le texte
    change pendant ce temps, une analyse suit), l'analyse attend 0,7 s de pause de frappe, et tout se passe hors du fil de
    l'interface.
  - Limites : ESLint et Ruff ne sont lancés que sur les fichiers qu'ils gèrent ; ESLint 9 ou plus est attendu
    (`--stdin-filename`). Je n'ai essayé Prettier et ESLint que sur un petit projet JavaScript ; Biome, Ruff et Black ne
    sont couverts que par des tests avec de faux outils.
- **Multirepo** : ⌘9 liste les dépôts des projets ouverts (et ceux qu'ils contiennent), avec branche, fichiers
  modifiés et avance ou retard ; « Tout récupérer », « Tout mettre à jour » (avance rapide seulement) et « Tout envoyer ».
- Pendant la saisie d'un appel, la signature s'affiche sous l'éditeur, paramètre courant en évidence (⇧⌘Espace
  pour la redemander).
- Types inférés et noms de paramètres affichés dans le code, quand le serveur de langage les donne.
- Git : la marge marque les lignes ajoutées (vert), modifiées (bleu) et les suppressions (rouge) depuis le dernier
  commit.
- Git : « Modifier le dernier commit » (refusé s'il est déjà envoyé) et « Cloner un dépôt » (⇧⌘A, à côté du projet
  ouvert, sans invite de mot de passe).
- Git : ⌃⌥⇧↓ et ⌃⌥⇧↑ vont à la modification suivante ou précédente, ⌥⌘Z remet les lignes du curseur comme au
  dernier commit (⌘Z les rend).
- Git : « historique du fichier » et « historique de la sélection » (⇧⌘A) : les commits qui les ont touchés, avec
  leurs différences.
- ⌘B va à la définition, ⌃⇧B au type.
- Le fil d'Ariane indique la fonction ou le bloc où se trouve le curseur, quand le serveur de langage le donne.
- Les types inférés se masquent dans les réglages (⌘,).
- **Git, aller plus loin** (⇧⌘A, tapez « Git : ») :
  - *Commit partiel* : dans la vue Commit, les blocs d'un fichier se cochent un à un ; seuls ceux cochés sont validés,
    les autres restent à valider. « Commit et envoyer » valide puis envoie.
  - *Journal* : filtre par message, auteur, hash ou étiquette ; sur le commit choisi, « Reformuler », « Fondre dans le
    précédent », « Supprimer » (réécriture de l'historique, refusée pour un commit déjà envoyé, avec une fusion dans la
    zone ou si elle provoque un conflit : tout est alors abandonné), « Étiquette… », « Branche ici… » et « Revenir
    ici » (reset en gardant tout, en gardant les fichiers, ou en effaçant, ce dernier après confirmation).
  - *Mises de côté* nommées : reprendre, reprendre et retirer, voir les différences, supprimer.
  - *Étiquettes* : poser, supprimer, envoyer (une ou toutes). *Branches* : supprimer (celles non fusionnées sont
    signalées), renommer.
  - *Défaire le dernier commit* (changements gardés, refusé s'il est envoyé) et *reflog* : tout état récent de la
    branche se retrouve, une branche est créée dessus.
  - *Comparer* la branche actuelle, ou un fichier, avec une autre branche.
  - *Bisect* : choisir un commit sain, répondre « bon » ou « mauvais » à chaque étape ; le commit fautif est annoncé.
  - *Distant* : « récupérer une branche distante » (crée la branche locale qui la suit), « commits à envoyer » et
    « commits à recevoir » avec leurs différences.
  - *Arbres de travail* : en ouvrir un (en onglet de projet), en créer un sur une nouvelle branche, en retirer un.
  - Clic droit dans l'arbre : « Ignorer avec Git » ajoute le fichier ou le dossier à `.gitignore`.
  - *Fusion, rebase et conflits* : avant d'agir, un aperçu annonce les commits en jeu et les fichiers qui entreraient
    en conflit (sans rien toucher). Fusion normale, toujours avec commit, en un seul commit (squash) ou en avance rapide
    seulement. Les conflits ne sont plus abandonnés : un écran liste les fichiers, montre chaque bloc des deux côtés
    (nom de la branche ou du commit), se tranche d'un clic (le nôtre, le leur, les deux, les deux inversés) avec le
    résultat sous les yeux, ou réécrit à la main (« Modifier… ») ; les fichiers supprimés d'un côté se gardent ou se suppriment. Un bandeau rappelle
    l'opération en cours (« Rebase sur main — commit 2 sur 5 ») ; Continuer, Passer ce commit ou Abandonner.
    Cherry-pick et annulation de commit passent par le même écran.
  - *Envoi forcé* : `--force-with-lease` seulement, après confirmation.
- **Docker** (bouton dans la barre de gauche) : conteneurs du poste, démarrer, arrêter, redémarrer, suivre le journal.
  Quand le projet a un `compose.yaml` (ou `compose.yml`, `docker-compose.yaml`, `docker-compose.yml`) à sa racine, une
  section « Compose » liste ses services (même ceux d'un profil ou jamais créés, « non créé »), avec leurs ports : un
  service se démarre, s'arrête, se redémarre ou montre son journal ; « Tout démarrer » (`up -d`) et « Tout arrêter »
  (`down`, sans toucher aux volumes) s'exécutent dans le panneau Exécution. Essayé sur une vraie pile jetable ; le test
  `a_real_stack_is_listed_when_docker_is_given` s'y connecte si `RSDEV_TEST_COMPOSE` donne son `compose.yaml`.
- **Kubernetes** (bouton barre de gauche, ou ⇧⌘A « Pods Kubernetes ») : les pods du contexte courant de `kubectl`, ceux
  en difficulté (`CrashLoopBackOff`, `Pending`, `Terminating`…) d'abord, avec prêt, état, redémarrages et âge. Un champ
  limite à un espace de noms (Entrée), le bouton du contexte passe au suivant de la configuration, « Journal » suit le
  journal du pod (tous conteneurs) dans le panneau Exécution, et la corbeille supprime le pod au second clic (son
  contrôleur en recrée un). Lecture seule hors suppression. **Non essayé sur un vrai cluster** (aucun contexte sur le poste
  d'essai) : la lecture est testée sur des sorties JSON de `kubectl` et l'interface a été vue avec un faux `kubectl`.
- **Plusieurs curseurs** : ⌃G ajoute l'occurrence suivante du mot (ou du texte sélectionné) sous le curseur, ⌃⌘G les
  sélectionne toutes ; un mot s'entend en entier (`id` ne trouve pas `valid`). ⌥⌘↑ et ⌥⌘↓ ajoutent un curseur sur la ligne
  au-dessus ou en dessous. Vérifié à l'écran : on remplace ainsi les quatre usages d'une variable d'un coup, et ⌘Z défait.
- **Extraits de code** (⌃J) : tapez le préfixe d'un extrait (`fn`, `test`, `for`, `mod tests`…) puis ⌃J pour le développer, ou
  ⌃J sans préfixe pour choisir dans la liste du langage. Extraits livrés pour Rust, TypeScript/JavaScript, Python, Go, Java,
  HTML, shell et Markdown. Les vôtres sont dans `snippets.json` (à côté de l'état de Kiln) et ceux du projet dans
  `.kiln/snippets.json`, sous la forme `{"rust": [{"prefix": "pf", "description": "…", "body": "…"}], "all": […]}` ; le
  projet l'emporte sur l'utilisateur, qui l'emporte sur le livré. Corps : `$1`, `${1:défaut}`, `$0` (position finale) et
  `\$` ; les arrêts de même numéro sont remplis ensemble (autant de curseurs), et le premier arrêt est sélectionné.
  **Tab** passe à l'arrêt suivant (`$1`, `$2`…, puis `$0`) en suivant ce que vous tapez ; Échap arrête la visite, et le
  dernier arrêt la termine. Vérifié à l'écran sur `for` (`for k in 0..3 {`, curseur dans le corps).
- **Import de CSV** (bouton « Importer », écriture activée) : dans la table affichée. Séparateur `,`, `;` ou tabulation
  reconnu, champs entre guillemets, sauts de ligne dans un champ. Les titres doivent être des colonnes de la table (sans
  tenir compte de la casse) ; une colonne absente du CSV prend sa valeur par défaut, une cellule vide devient `NULL`. Tout
  est écrit d'un seul bloc (annulé si une ligne échoue), 20 000 lignes au plus. Le dialogue de choix du fichier n'a pas pu
  être piloté dans mes captures : l'analyse et l'écriture sont vérifiées par des tests, dont un import réel dans SQLite.
- **Diagramme des relations** (bouton « Diagramme » d'une base) : une boîte par table avec les colonnes qui comptent
  (celles qui en référencent une autre ou qu'on référence), un trait courbe par clé étrangère, les tables de référence au
  fond à droite, un cycle coupé sans boucler, défilement dans les deux sens. Lu avec SQLite, PostgreSQL (essayé sur un
  vrai serveur, clé composée comprise), MySQL, SQL Server et Oracle (les trois derniers : requêtes écrites mais non
  essayées sur serveur) ; MongoDB n'a pas de clés étrangères. Pas de déplacement des boîtes à la souris.
- **Assistant de code** (désactivé tant qu'on ne l'a pas réglé) : « Assistant : expliquer la sélection (ou le fichier) »,
  « poser une question… », « modifier la sélection… » (le modèle rend le code, Kiln le met à la place de la sélection ou du
  fichier, annulable avec ⌘Z) et « proposer un message de commit » (à partir des changements indexés, copié dans le
  presse-papiers). La réponse s'affiche dans le panneau Exécution. « Assistant : régler… » choisit le point d'accès
  (Anthropic `/v1/messages` par défaut avec `claude-sonnet-5-5`, ou n'importe quel `/chat/completions` au format OpenAI, ce
  que parlent aussi les modèles locaux comme Ollama), le modèle et la variable d'environnement de la clé
  (`ANTHROPIC_API_KEY`), ou enregistre la clé dans un fichier lisible par l'utilisateur seul (la saisie est visible à
  l'écran). **Rien ne part sans trois choses** : un point d'accès valide (https, ou http vers la machine locale
  seulement), une clé, et **l'accord explicite de l'utilisateur pour ce point d'accès** (demandé à la première demande,
  retirable). On n'envoie que ce que la demande désigne (sélection, ou fichier coupé à 60 Ko, ou changements indexés) ;
  les fichiers qui ont l'air de contenir des secrets (`.env`, clés privées, `credentials*`, `*.pem`…) ne partent jamais ; la
  clé ne se trouve que dans l'en-tête d'authentification. Vérifié contre un faux fournisseur local (en-têtes, corps, erreurs,
  format OpenAI) par des tests automatiques, et à l'écran (accord, explication, modification annulée par ⌘Z, refus de
  `.env` sans aucune requête, message de commit). **Pas essayé avec un vrai fournisseur** : aucune clé n'a été utilisée.
  Une explication ou une réponse s'affiche **au fil de l'eau** (flux d'événements des deux formats ; un serveur qui
  répond d'un bloc marche aussi) ; une modification n'est appliquée qu'une fois la réponse entière reçue. Vu à l'écran contre
  un faux fournisseur qui envoie quatre morceaux à 1,5 s d'écart. Limites : pas de conversation suivie, pas de complétion
  pendant la frappe.
- **Greffons** : un dossier avec un `kiln-plugin.json` ajoute des commandes, des actions à l'enregistrement, des serveurs
  de langage et des extraits de code, sans toucher à Kiln. Ceux de l'utilisateur sont dans `plugins/` à côté de l'état de
  Kiln (toujours actifs) ; ceux d'un projet dans `.kiln/plugins/`, **actifs seulement dans un projet approuvé** (voir
  « Confiance par projet »). « Greffons : gérer, créer, recharger… » les liste, ouvre leur manifeste, en crée
  un d'exemple et affiche le dossier ; « Greffons : lancer une commande… » propose celles du fichier ouvert, qui sont aussi
  dans « Choisir la commande à lancer » (⌃⌥R). Une commande est un programme et ses arguments, **jamais un shell** : `{file}`,
  `{dir}`, `{name}`, `{ext}` et `{project}` sont remplacés tels quels, donc un nom de fichier étrange ne peut rien injecter ;
  `./outil` et `python3 ./script.py` se cherchent dans le dossier du greffon. Une commande peut demander d'enregistrer avant
  (`save_first`, vrai par défaut) et de relire les fichiers après (`reload`) ; une action `on_save` part en arrière-plan après
  chaque enregistrement d'un fichier de ses `extensions`, et un échec s'affiche dans la barre d'état. Un serveur de langage
  de greffon ne remplace jamais un serveur livré ni l'extension d'un autre. Vérifié à l'écran (gestion, confiance du projet,
  commande qui réécrit le fichier, action à l'enregistrement, création) et par des tests. Pas de code chargé dans Kiln : un
  greffon ne peut ni dessiner dans l'interface ni ajouter d'entrées de menu, seulement piloter des programmes.
- **SSH** : « SSH : ouvrir un terminal sur un hôte… » liste les hôtes de `~/.ssh/config` (ou une adresse
  `utilisateur@machine` saisie) et ouvre un terminal `ssh` dans le panneau. « SSH : ouvrir un dossier distant… » (aussi dans
  le menu Fichier, et depuis l'écran d'accueil sans projet) parcourt les dossiers du serveur, puis **copie le dossier dans un
  miroir local** (`remotes/` à côté de l'état de Kiln) avec `rsync` et l'ouvre comme un projet nommé `hôte : dossier`. Les
  outils (coloration, serveurs de langage, recherche, Qualité, Sécurité) travaillent sur le miroir ; **chaque enregistrement
  renvoie le fichier au serveur** (un instant plus tard, pour laisser passer un formateur). Dans un projet distant : « SSH :
  recevoir les changements du serveur » et « tout envoyer », « terminal sur le serveur, dans ce projet » et « lancer une
  commande sur le serveur » (la sortie va dans le panneau Exécution). Limites : ce n'est pas un serveur de langage ni un
  débogueur distants, mais une synchronisation. `.git`, `node_modules`, `target`, `.venv` et autres dossiers générés ne sont
  pas copiés (le Git du projet se fait dans le terminal distant ; `.kiln/remote.json` du miroir peut ajouter des exclusions).
  Ce fichier n'est lu que dans un miroir fait par Kiln : le même dans un dépôt cloné ne désigne aucun serveur.
  L'authentification passe par les clés et l'agent SSH en arrière-plan ; un mot de passe ne se tape que dans le terminal.
  `RSDEV_SSH_CONFIG` désigne un autre fichier de configuration SSH. Vérifié à l'écran et par un test automatique
  (`RSDEV_TEST_SSH="hôte:/dossier"`) contre un vrai `sshd` jetable sur la boucle locale : parcours, copie, envoi à
  l'enregistrement, commande et terminal distants. Pas essayé : un vrai serveur distant, un mot de passe, `ProxyJump`.
- **Mettre de côté une partie du travail** : dans la vue de commit, « Mettre de côté » prend les fichiers et les blocs cochés
  (le message sert de nom) et laisse le reste du travail en place. C'est une vraie entrée de `git stash` : « Git : reprendre
  une mise de côté » la rend, y compris quand le fichier a d'autres changements entre-temps (Git refuse ce cas, Kiln applique
  alors les différences à la main et s'arrête sans rien modifier si elles se chevauchent). Fichiers modifiés et fichiers
  nouveaux ; un fichier renommé se met de côté en entier.
- **Technologies du projet, module par module** : à l'ouverture, Kiln lit les manifestes (`package.json`, `angular.json`,
  `project.json` de Nx, `pom.xml`, `build.gradle`, `Cargo.toml`, `go.mod`, `pyproject.toml`, `composer.json`, `*.csproj`…)
  de tous les dossiers, en monorepo comme dans un dossier qui réunit plusieurs dépôts : Angular, React, Vue, Svelte, Next,
  Nuxt, NestJS, Spring Boot, Quarkus, Java, Kotlin, Rust, Go, Python (Django, FastAPI, Flask), PHP, C#, Swift. Le nom de la
  technologie s'affiche à côté de chaque module dans l'arbre et dans la barre d'état ; un clic (ou « Projet : technologies
  et modules détectés ») liste les modules et la part de chaque langage. Les sorties de compilation sont ignorées.
- **Nouveau, selon l'endroit** : clic droit dans l'arbre → « Nouveau » propose ce qui a un sens dans ce module (ou
  « Nouveau à partir d'un modèle » dans la palette, pour le dossier du fichier ouvert) :
  - **Angular** : composant, service, directive, pipe, garde, intercepteur, modèle. Les réglages d'`angular.json` ou de
    `nx.json` (style, préfixe, `skipTests`, `flat`…) sont suivis, puis les habitudes des fichiers voisins : suffixes
    `.component`, gabarit et style à part ou en ligne, `OnPush`, `standalone`, fichiers de test ; dans un projet à
    `NgModule`, le composant est ajouté aux `declarations`.
  - **React, Vue, Svelte, NestJS, TypeScript** : composant et hook ou composable avec le nommage, le dossier par composant,
    les modules CSS, les tests, le baril `index.ts`, les guillemets et points-virgules des voisins.
  - **Java, Kotlin, Spring** : classe, interface, record, énumération, test JUnit, contrôleur REST, service, repository,
    entité, dans le bon paquet (`dto.UserDto` crée le sous-paquet), avec `jakarta`/`javax`, Lombok, le préfixe des routes
    et l'injection du repository ou du service du même nom.
  - **Rust** (module, déclaré dans `lib.rs`, `main.rs` ou `mod.rs`), **Go** (fichier et test), **Python** (module, classe).
  - **Avec son test**, écrit pour l'outil du projet et annoncé à la création : Karma/Jasmine, Vitest, Jest (cible `test`
    d'`angular.json` ou de Nx, puis les tests déjà là, les fichiers de configuration et les dépendances), avec les imports
    seulement quand `describe` et `it` ne sont pas globaux. Angular : composant, service, directive, pipe, garde et
    intercepteur (`TestBed`, ou Spectator et Testing Library si les tests voisins les emploient, `whenStable` sans
    `zone.js`), sauf `skipTests`. React, Vue, Svelte : rendu ; NestJS : module de test ; Java et Kotlin : JUnit 4 ou 5 ou
    TestNG, Mockito pour les dépendances ; Python : pytest ou unittest ; Go et Rust. Un projet sans outil de test (hors
    Angular et NestJS, qui en ont un d'origine) n'en reçoit pas d'inventé.
  - **Page Angular** : le composant et sa route chargée à la demande, avant le `**`. **NestJS** : module, contrôleur et
    service sont déclarés dans le module le plus proche.
  - **Créer le test** d'un fichier déjà écrit (clic droit, ou ⇧⌘A) : le banc d'essai fournit ce que la classe demande
    (`provideHttpClient` et sa version de test, `provideRouter`, services remplacés par un objet vide, entrées
    `input.required`, `@Mock` et `@InjectMocks` en Java) et pose un cas en attente par méthode publique ; en Rust les
    tests vont au bas du fichier. Un test déjà là est simplement ouvert.
  - **Modèles du projet** : chaque dossier de `.kiln/templates/` apparaît sous « Nouveau » ; ses fichiers sont recopiés
    avec le nom saisi à la place de `{{kebab}}`, `{{pascal}}`, `{{camel}}` et `{{snake}}`, noms de fichiers compris.
  - `dossier/nom` crée les dossiers ; aucun fichier existant n'est écrasé.
- **Annotation du fichier (blame)**, à la manière d'IntelliJ : « Git : annoter le fichier » ajoute à gauche des numéros de
  ligne une colonne avec la date et l'auteur du dernier commit de chaque ligne, teintée selon l'ancienneté (plus c'est récent,
  plus c'est marqué ; au-delà d'un an, rien ; une ligne pas encore validée reste vide).
  - **Au survol** : après un court instant, une carte s'ouvre sous la ligne (au-dessus en bas de l'écran), sans la masquer ;
    la ligne est surlignée dans la colonne. Elle donne l'auteur et son adresse, le message entier, la date au fuseau de
    l'auteur, et copie le hash d'un clic.
  - **Vers l'historique** : son bouton « Voir dans l'historique » (ou un clic sur la colonne) ouvre l'historique Git sur ce
    commit, sélectionné et amené à l'écran, avec ses différences ; un commit plus ancien que les 500 du journal est montré seul.
  - **Par auteur** : « Git : annotation colorée par auteur ou par ancienneté » bascule entre la teinte d'ancienneté et une
    couleur par auteur (stable d'une exécution à l'autre).
  - « Git : parcourir l'annotation du fichier » liste les blocs de lignes par commit ; en choisir un amène à sa première ligne.
  - **Le blâme suit ce que vous tapez** : sur un onglet modifié, les lignes qui n'ont pas bougé gardent leur auteur et leur
    teinte (le texte enregistré est comparé au texte ouvert), les lignes ajoutées ou réécrites sont « pas encore validées ».
    La barre d'état suit aussi.
  - **Plus juste** : `git blame -w -M` (un changement d'espaces ou une ligne déplacée dans le fichier ne vole pas la ligne à
    son auteur) et, s'il existe à la racine, `.git-blame-ignore-revs` (reformatages en masse écartés).
  - **Le commit de la ligne** : « Git : montrer le commit de la ligne du curseur » ouvre l'historique sur ce commit ;
    « Git : copier le hash du commit de la ligne » le met dans le presse-papiers.
  Vérifié à l'écran (colonne, défilement, infobulle, saut jusqu'au 81ᵉ commit de l'historique) et par des tests sur de vrais
  dépôts. La colonne n'apparaît pas dans le second volet d'un éditeur partagé.
- **Couverture de code** (⇧⌘A « Couverture de code : mesurer », ou menu Exécuter) : Kiln lance les tests du projet avec
  l'outil de couverture de son langage, hors du fil de l'interface, puis teinte les fichiers ouverts : vert pour les lignes
  que les tests exécutent, rouge pour les autres. La barre d'état donne le pourcentage global. « effacer » retire la teinte.
  Rust passe par `cargo llvm-cov` (à installer : `rustup component add llvm-tools-preview && cargo install cargo-llvm-cov`),
  Go par `go test -coverprofile`, JavaScript et TypeScript par Vitest, Jest ou `node --test` (Node 22 ou plus), Python par
  `coverage.py` (`pytest` ou `unittest`). Des tests qui échouent laissent quand même la couverture ; un outil absent donne sa
  commande d'installation. Vérifié à l'écran avec Go (4 lignes sur 7, la fonction jamais appelée en rouge) et `node --test`
  ; Rust, Vitest, Jest et Python ne sont couverts que par des tests de la commande générée.
- **Fichiers JSON, YAML et TOML** : les erreurs de syntaxe sont soulignées à leur ligne (JSON accepte commentaires et virgules
  finales dans `tsconfig.json`, `jsconfig.json`, `.vscode/*.json`, `.eslintrc*`, `*.jsonc`), et un **schéma JSON** signale
  les écarts de type et les clés manquantes, en avertissement, sur la clé concernée. Le schéma vient du `$schema` du fichier
  (JSON), d'un commentaire `# yaml-language-server: $schema=…` (YAML) ou `#:schema …` (TOML), ou de `.kiln/schemas.json`
  (`{"config/*.json": "schemas/config.json"}`, `*` sans franchir un dossier, `**` en franchissant). Un schéma est un
  fichier ou une adresse `https://`, lue une fois puis gardée sept jours à côté de l'état de Kiln : seule l'adresse du
  schéma part sur le réseau, jamais le contenu du fichier. Hors d'un projet approuvé, seul le catalogue SchemaStore est
interrogé. Les méta-schémas `json-schema.org` sont ignorés. Suit le
  réglage « Analyser avec le linter du projet » et se met à jour après une pause de frappe. Vérifié à l'écran avec un
  schéma local (JSON, YAML) et une erreur TOML ; la lecture par `https://` n'a pas été essayée.
- **Un seul test** (⌃⇧R, ou ⇧⌘A « Lancer le test sous le curseur ») : Rust dans le panneau Tests, et dans le panneau
  Exécution avec l'outil du projet : Python (`pytest` si le projet l'utilise, sinon `unittest`), Go (`go test -run`),
  JavaScript et TypeScript (Vitest, Jest, `react-scripts`, Mocha d'après `package.json`, `ng test` dans un projet Angular qui emploie
  Vitest, sinon `node --test`), Java (Maven
  `-Dtest=Classe#méthode` ou Gradle `--tests`). Le test est celui qui contient le curseur, ou le plus proche au-dessus ;
  un test répété (`it.each`) ne se lance pas seul.
  Essayé à l'écran avec `node --test` (un test sur deux lancé) et avec de vrais `unittest`, `go test` et `ng test` ; pytest, Vitest seul,
  Jest, Mocha, Maven et Gradle ne sont vérifiés que par des tests de la commande générée.
- **GitHub** (bouton dans la barre de gauche, ou ⇧⌘A « Pull requests et issues GitHub ») : les pull requests et les
  issues ouvertes du dépôt, lues avec la CLI `gh` (installée et connectée par `gh auth login`). Pour chaque pull
  request : titre, branche, auteur, avis des relecteurs, et l'état de la CI en pastille (réussies, en échec, en cours).
  On peut basculer sur sa branche, l'ouvrir sur GitHub, la fusionner (commit de fusion, branche supprimée ; un second
  clic confirme) et en créer une depuis la branche courante, avec un titre ou celui des commits, en brouillon si on
  veut. Rien n'est envoyé sans clic ; essayé à l'écran avec un faux `gh`, la création et la fusion n'ont pas été
  essayées sur un vrai dépôt.
- **Relire une pull request** (*Relire*, dans le panneau GitHub) : ses fichiers, ses lignes et ses discussions, sans changer de
  branche. Rien n'est écrit dans vos fichiers et rien de son code ne se lance ; ses commits sont seulement téléchargés dans le
  dépôt, sans branche.
  - Un clic sur une ligne la commente. *Répondre* continue une discussion. Tout attend dans *Mon avis*, gardé sur cette machine
    même si Kiln se ferme, et part en une fois : commenter, approuver ou demander des changements. En cas d'échec, rien n'est
    publié.
  - Si la pull request a changé depuis la lecture, l'envoi est refusé : on n'approuve pas un code qu'on n'a pas vu. Après
    *Actualiser*, les commentaires suivent leur ligne ; ceux dont la ligne a disparu rejoignent le texte de l'avis.
  - Les caractères invisibles, ou qui changent l'ordre de lecture du code, sont écrits par leur numéro et signalés.
  - GitHub ne permet pas d'approuver sa propre pull request. Kiln montre au plus 100 discussions et le dit. Le texte s'affiche
    sans mise en forme ni images. Marquer une discussion comme réglée se fait sur GitHub.
- **Faire corriger une pull request** (onglet *Corriger* d'une pull request ouverte) : on coche les contrôles en échec, les
  discussions ouvertes et les commentaires à confier à l'agent. *Préparer la tâche* remplit le formulaire de l'atelier ; rien ne
  part avant *Confier la tâche*.
  - L'agent part du code de la pull request, dans une copie. La branche en cours et vos fichiers ne changent pas. Les fichiers
    gérés par Git LFS y restent des renvois et les sous-modules y sont vides.
  - Le journal d'un contrôle GitHub Actions est réduit à l'étape en échec, aux lignes qui entourent les erreurs et à la fin. Un
    contrôle d'un autre service n'apporte que ce qu'il affiche sur GitHub.
  - Ce qu'écrit une personne extérieure au dépôt n'est jamais coché d'avance, et le formulaire la nomme. La demande dit à
    l'agent que ces textes décrivent un problème et ne lui donnent pas d'ordres.
  - Après relecture, *Ajouter à la pull request* envoie les blocs cochés en un commit, à votre nom et sans rien écraser. Ces
    changements ne se reprennent pas dans le projet, qui est sur une autre branche.
  - Kiln n'ajoute rien à une pull request fermée, venue d'une copie du dépôt (*fork*), ou qui part de la branche principale.
- Les refactorings du serveur de langage qui créent ou renomment des fichiers (extraire un module) sont appliqués ;
  rien ne sort du projet et aucun fichier existant n'est écrasé.

### Services

Les serveurs de développement du poste (Cargo, npm, .NET, Maven, Python, Go ou commande libre) : ils reprennent
**Switchboard**, que Kiln remplace. Démarrage et arrêt un par un ou tous ensemble par ordre de démarrage, journal
filtrable et exportable, santé par URL, CPU et mémoire, relance après un crash, notification, icône dans la barre
des menus, import et export. La liste est la même dans tous les projets et toutes les fenêtres.

Au premier usage, la liste de Switchboard est copiée ; son fichier n'est pas modifié. `rsdev-cli` pilote les mêmes
services depuis un terminal ou un agent : voir [docs/cli.md](docs/cli.md). Fermer Kiln arrête les services qu'il a
lancés.

### Débogueur

Pour un projet Cargo (celui du fichier Rust ouvert, même en sous-dossier), avec le `lldb-dap` de Xcode (le mode développeur de macOS doit
être activé).

Pour Java : ⇧⌘D lance le `.java` ouvert s'il a un `main`, sinon `Main.java` ou `App.java`. Kiln compile avec `javac -g` (le
`-sourcepath` couvre la racine, `src` et `src/main/java`), lance la JVM avec l'agent JDWP et un petit adaptateur
(`crates/rsdev-core/assets/java-dap.py`, Python sans dépendance) traduit JDWP en DAP : points d'arrêt, pile, variables
locales et `this`, objets et tableaux dépliables, pas à pas. Limites : un seul fil, pas de condition sur un point d'arrêt,
une expression ne peut être qu'un nom de variable locale, pas de dépendances Maven ou Gradle (il faut des sources).

Pour Go : ⇧⌘D lance le dossier du `.go` ouvert (ou la racine s'il y a un `go.mod` ou un `main.go`) sous Delve (`dlv dap`,
que Kiln trouve dans le `PATH` ou dans Homebrew). Le binaire de débogage va dans le dossier temporaire. La sortie du
programme, que Delve écrit sur la sienne, est reprise dans le panneau.

Pour Python : ⇧⌘D lance le fichier `.py` ouvert, sinon `main.py`, `app.py`, `__main__.py` ou `manage.py` (avec le
`.venv/bin/python3` du projet s'il existe). L'adaptateur (`crates/rsdev-core/assets/py-dap.py`) tient dans la
bibliothèque standard (`bdb`) : rien à installer, mêmes fonctions que pour Node. Un seul fil d'exécution est suivi, et les
points d'arrêt posés pendant que le programme tourne ne comptent qu'à l'arrêt suivant.

JavaScript et TypeScript sous Node : ⌘R lance le fichier ouvert (`.js`, `.mjs`, `.cjs`, `.ts`, `.mts`, `.cts`) avec `node` ;
sinon, les scripts de `package.json` sont proposés. Pour un fichier de test (`.test.`, `.spec.` ou dossier `__tests__`), la
palette « Choisir la commande à lancer… » (⌃⌥R) propose aussi son lanceur : Vitest, Jest ou Mocha d'après `package.json`,
sinon `node --test`. Coloration (JSX compris), erreurs, complétion, définition et renommage viennent de
`typescript-language-server` ; un `jsconfig.json` avec `checkJs` fait vérifier les types dans les fichiers `.js`. Essayé :
exécution, `node --test` et coloration ; Vitest, Jest et Mocha ne sont couverts que par un test de la commande générée.

Pour Node : ⇧⌘D lance le fichier JavaScript ou TypeScript ouvert, sinon le `main` du `package.json`. Kiln embarque un
petit adaptateur (`crates/rsdev-core/assets/node-dap.js`) qui traduit le protocole de l'inspecteur de Node en DAP, sans
rien installer : points d'arrêt (avec condition), pile d'appels, variables dépliables, expressions, pas à pas.

Pour TypeScript, deux cas :
- **Le projet se compile** (TypeScript installé, un `outDir` dans `tsconfig.build.json` ou `tsconfig.json`) : Kiln lance son
  `tsc`, ou `nest build` pour NestJS, puis débogue le JavaScript obtenu en montrant toujours le `.ts`, grâce aux cartes de
  source. Énumérations et décorateurs compris. Le résultat va dans le dossier de sortie du projet, et une erreur de type
  arrête le lancement.
- **Sinon**, Node retire lui-même les types (24 ou plus) : les `import` doivent porter l'extension `.ts`, et un enum ou un
  décorateur ne passe pas.

Dans un projet NestJS, ⇧⌘D lance l'application (`src/main.ts`, ou ce que dit `nest-cli.json`) même depuis un contrôleur ou un
service. `sourceMap` doit y être activé, comme dans un projet neuf ; avec Webpack, il faut aussi
`devtool: 'source-map'` dans son `webpack.config.js`, et Kiln le dit. Limites : une expression emploie les noms du JavaScript
(`users_service_1.UsersService` pour un import) ; dans un paquet voisin d'un monorepo, un point d'arrêt sur du code exécuté
dès le chargement peut être manqué.

Pour une application web (Angular, Vite, ou Webpack par `react-scripts` et `@vue/cli-service`) : depuis un fichier de `src`,
⇧⌘D lance son serveur de développement (le script npm `dev`, `start` ou `serve`), puis l'ouvre dans Chrome, ou à défaut
Chromium, Edge ou Brave (`RSDEV_CHROME` en impose un).
- Points d'arrêt, pile, `this`, variables et pas à pas se lisent dans vos sources, dès le premier chargement, et suivent les
  rechargements. La console et les erreurs de la page arrivent dans le panneau.
- Chrome a un profil à part, un par projet, gardé dans le dossier `chrome` des données de Kiln : il ne voit ni vos sessions ni
  vos extensions. Aucun port de débogage n'est ouvert.
- Arrêter le débogage, ou fermer l'onglet, arrête aussi Chrome et le serveur. Si le port du serveur est déjà pris, Kiln se
  sert de celui qui y répond, et ne l'arrête pas.
- Essayé avec Angular 22, Vite 8 (seul, ou pour React 19, Vue 3 et Svelte 5), `react-scripts` 5 et `@vue/cli-service` 5.
  Limites : un seul onglet, ni « workers » ni pages incrustées d'un autre site ; Next et Nuxt ne sont pas reconnus ; Firefox
  et Safari non plus.

Pour un test Vitest, Jest ou Mocha (`.test.`, `.spec.` ou dossier `__tests__`) : ⇧⌘D, ou « Déboguer le test sous le curseur »
(⇧⌘A), débogue le test qui contient le curseur, ou tout le fichier s'il n'y en a pas au-dessus ou s'il est répété (`it.each`).
- L'outil est celui de `package.json`, avec sa configuration ; dans un projet Angular qui emploie Vitest, `ng test` ; avec
  `react-scripts`, son propre Jest. Les tests de bout en bout de NestJS (`.e2e-spec.ts`) prennent la configuration que leur
  donne le script `test:e2e`.
- Si Vitest fait tourner le test dans un navigateur, Kiln s'arrête dans la page : Chrome, Edge ou Chromium seulement.
- Points d'arrêt, variables et pas à pas dans le test comme dans le code testé, en TypeScript aussi. Le bilan de l'outil
  arrive dans le panneau.
- La couverture est coupée, et les délais aussi, sauf celui qu'un test fixe lui-même : rester à l'arrêt ne fait pas échouer
  le test.
- Le port de débogage est choisi libre à chaque fois, et n'est ouvert qu'à cette machine : plusieurs projets se déboguent en
  même temps.
- Essayé avec Vitest 3 et 5, Angular 22, Jest 30 (`ts-jest` et Babel), `react-scripts` 5, Mocha 12 (JavaScript, et TypeScript
  par `tsx`), et dans Chrome par Playwright. WebdriverIO n'a pas été essayé.

Les configurations de `.vscode/launch.json` sont en tête du menu « Lancer… » (⌃⌥R). Celle que vous choisissez devient ce que
relancent ⌘R et ⇧⌘D ; « Déboguer le fichier ouvert » l'oublie. Comme tout ce qui exécute le projet, elles demandent un projet
approuvé.
- Kiln lance les types `chrome`, `msedge` et `node`, avec leurs arguments, leurs variables d'environnement et leur
  `preLaunchTask` : une tâche de `tasks.json`, `npm: <script>`, `tsc: build - <fichier>` ou `${defaultBuildTask}`.
- Pour une page, il attend que quelque chose réponde à `url`. Si le serveur annonce un autre port, il ouvre celui-là et le dit.
  Si un serveur y répond déjà, il s'en sert sans lancer la tâche.
- Arrêter le débogage arrête aussi la tâche lancée d'abord. Le navigateur est celui que Kiln trouve, avec son profil à part.
- Ce qu'il ne sait pas suivre est refusé, avec la raison : s'attacher à un programme déjà lancé, `envFile`, `postDebugTask`,
  un autre `runtimeExecutable` que Node, une question (`${input:…}`), les autres types. Les groupes (`compounds`) ne sont pas
  proposés.

| Raccourci | Fonction |
|---|---|
| ⌘F8 | Poser ou retirer un point d'arrêt (ligne soulignée) |
| ⇧⌘F8 | Donner une condition au point d'arrêt |
| ⇧⌘D | Compiler et déboguer, ou déboguer le test ouvert ; à l'arrêt, continuer |
| F9 / F8 / F7 / ⇧F8 | Continuer, pas, entrer, sortir |
| ⌘F2 | Arrêter |

Le champ « Suivre une expression » réévalue vos expressions à chaque arrêt.

Les formats de Rust sont chargés : un `Vec` montre ses éléments. Le lldb d'Apple reste limité pour d'autres types
(il l'annonce au lancement). Points d'arrêt et marque-pages suivent les lignes insérées ou retirées au-dessus d'eux, pour les fichiers
ouverts dans Kiln.

### Sécurité

Le bouton « bouclier » de la barre de gauche (ou ⇧⌘A, « Sécurité », ou le menu Exécuter) ouvre le panneau. À
l'ouverture, Kiln lit les dépendances et audite le code **sur le disque, sans réseau**. Les deux recherches qui passent
par Internet ne partent que sur un clic, et leur bouton dit ce qu'il envoie.

- **Dépendances** : Cargo (`Cargo.lock`), npm (`package-lock.json`, sinon `package.json`), Yarn classique (`yarn.lock`),
  Go (`go.mod`), Python (`requirements.txt` épinglé, `poetry.lock`) et Maven (`pom.xml`, versions écrites ou en
  propriété). Directes ou indirectes, de développement ou non ; `node_modules`, `target` et les dossiers générés sont ignorés.
- **Failles** (« Chercher les failles ») : interroge [OSV.dev](https://osv.dev) (GitHub Advisory, RustSec, PyPA, Go…) et
  **envoie le nom, l'écosystème et la version de chaque dépendance, rien d'autre**. Chaque faille montre son CVE, sa
  note CVSS v3 (calculée par Kiln d'après le vecteur) et la plus petite version qui la corrige.
- **Mises à jour** (« Mises à jour ») : demande la dernière version de chaque dépendance **directe** à crates.io, au registre
  npm, à PyPI, au proxy des modules Go et à Maven Central (**seul le nom du paquet est envoyé**). La montée est classée
  majeure, mineure ou correctif (en 0.x, une version mineure compte comme majeure). « Mettre à jour » lance la
  commande (`cargo update -p`, `npm install paquet@version`, `go get`, `pip install`) dans le panneau Exécution ; une
  version majeure de crate et Maven se font à la main.
- **Code et secrets** : clés AWS, Google, Stripe, jetons GitHub et Slack, clés privées, JWT, adresses avec mot de passe, et
  affectations `mot_de_passe = "…"` (valeur ignorée si c'est visiblement un exemple ou si son entropie est faible ; le
  rapport ne répète jamais la valeur). Constructions dangereuses pour JavaScript/TypeScript, Python, Rust, Go, Java/Kotlin
  et shell : `eval`, injection de commande ou SQL, HTML écrit directement, TLS désactivé, hachage MD5/SHA-1, `pickle`,
  `yaml.load`, `unsafe` sans `// SAFETY:`, `curl | sh`… Chaque constat dit la raison (avec le CWE) et le correctif. Un
  `.env` que `.gitignore` ne protège pas est signalé.
- **Docker et CI** : Dockerfile (image `latest`, conteneur en root, secret dans `ENV`/`ARG`, `ADD` distant, `curl | sh`,
  `apt-get` sans `--no-install-recommends`, SSH exposé, pas de `HEALTHCHECK`…), docker-compose (`privileged`, réseau de
  l'hôte, `docker.sock` monté, base de données publiée sur toutes les interfaces, secret écrit, capacités dangereuses) et
  workflows GitHub Actions (`pull_request_target` qui exécute le code de la PR, injection par le titre ou la branche,
  actions non épinglées sur un SHA, droits du jeton non limités).
- **Historique Git** (« Historique Git », en local, rien n'est envoyé) : relit les lignes ajoutées des 1 000 derniers
  commits de toutes les branches avec les règles de secrets, pour retrouver une clé commitée puis supprimée. Chaque
  constat donne le commit, sa date et son message ; le même secret n'apparaît qu'une fois (le commit le plus récent).
  Un secret retrouvé là est à révoquer, car il reste lisible dans tous les clones.
- **Ignorer un constat** (bouton « Ignorer » du volet de détail) : écarte un faux positif ou un risque accepté. La liste est
  `.kiln/security-ignore.json`, à versionner avec le code : un constat se reconnaît à sa règle, son fichier et son extrait
  (pas à sa ligne, il reste ignoré quand le code bouge) ; une faille, à son identifiant et son paquet (pas à sa version).
  Les ignorés ne comptent plus nulle part ni dans le rapport ; « Ignorés (n) » les montre pour les rétablir.
- **SBOM** (« Exporter le SBOM ») : écrit `sbom.cdx.json` à la racine, au format CycloneDX 1.5 (un composant par paquet et
  version, avec son `purl`, sa portée et s'il est direct), à joindre à un audit ou à une livraison.
- **Licences** (onglet « Licences ») : la licence de chaque dépendance, lue sans réseau dans le verrou npm (ou le
  `package.json` installé dans `node_modules`) et dans les sources que Cargo a téléchargées pour les crates. Go, Python et
  Maven ne sont pas lus (« licence non lue »). Chaque expression SPDX est classée : `OR` laisse choisir (la plus permissive
  compte), `AND` cumule (la plus stricte compte), `WITH exception` adoucit. Un **copyleft fort** (GPL, AGPL, SSPL…)
  devient un constat (moyenne, faible pour une dépendance de développement), à écarter avec « Ignorer » si le projet est
  lui-même sous cette licence ; le copyleft faible (LGPL, MPL…) et les licences à vérifier (`UNLICENSED`, texte libre)
  sont seulement indiqués. Ces constats suivent les mêmes chemins que les autres : rapport, SARIF, `kiln-audit`. Sur le
  dépôt de Kiln lui-même, 1 046 licences sur 1 052 dépendances sont lues. Le SBOM les reprend (`licenses`).
- **Licences tierces** (« Sécurité : écrire les licences tierces ») : écrit `THIRD_PARTY_LICENSES.md`, les composants
  livrés (sans les dépendances de développement) regroupés par licence, à joindre à une distribution.
- **Marques dans l'éditeur** : les constats du code, des secrets et de l'infrastructure sont soulignés dans le fichier
  concerné (rouge pour critique et haute, jaune pour moyenne) ; l'analyse se fait à l'ouverture du projet et se
  rafraîchit à chaque enregistrement.
- Toutes les actions du panneau (failles, mises à jour, rapport, SBOM, SARIF, historique Git, licences) sont aussi dans
  ⇧⌘A (taper « Sécurité : »).
- **SARIF** (« SARIF ») : écrit `kiln-security.sarif` (SARIF 2.1.0) à la racine, que GitHub Code Scanning, GitLab et
  VS Code savent lire : un résultat localisé par constat, une règle par identifiant, la note `security-severity` pour le
  classement, et les failles de dépendances pointées vers le fichier qui déclare le paquet.
- **En CI : `kiln-audit`.** Les mêmes règles en ligne de commande, sans interface. `cargo build --release -p rsdev-core
  --bin kiln-audit`, puis `kiln-audit [dossier] [--format texte|markdown|sarif] [--output fichier] [--fail-on
  critical|high|medium|low|none] [--online] [--history]`. Le code de sortie est 0 quand rien n'atteint le seuil (`high`
  par défaut), 1 sinon, 2 pour une erreur d'usage. `--online` cherche les failles sur api.osv.dev (nom, écosystème et
  version, rien d'autre) ; sans lui, aucun accès réseau. La liste `.kiln/security-ignore.json` est respectée.
  Exemple GitHub Actions : `kiln-audit --format sarif --output kiln.sarif --fail-on high`, puis
  `github/codeql-action/upload-sarif`.
  `--baseline` écarte d'un coup ce qui échouerait au seuil choisi en l'écrivant dans `.kiln/security-ignore.json` : à relire
  et à versionner, puis seul un nouveau constat fait échouer la CI. C'est ainsi qu'on adopte l'audit sur un projet existant.
- **« Mettre à jour » garde l'épinglage** : un paquet npm déclaré en version exacte (`"lodash": "4.17.15"`) est mis à jour
  avec `--save-exact`, sans quoi npm écrirait `^4.18.1` et desserrerait la contrainte.
- Les extraits de secrets sont masqués partout (`"AK…"`) : ni le panneau ni le rapport ne répètent la valeur.
- « Copier le rapport » met un rapport Markdown dans le presse-papiers. Une ligne qui contient `nosec` ou `kiln-ignore`
  est ignorée (à écrire en commentaire, avec la justification).
- Limites : c'est une lecture par motifs, pas une analyse de flux : elle signale ce qui mérite un coup d'œil et peut se
  tromper dans les deux sens. Elle ne remplace ni un audit ni un outil comme Semgrep ou Trivy. Les dépendances sans
  version exacte (`requirements.txt` non épinglé, Maven sans version) ne sont pas vérifiées. L'API d'OSV.dev et les
  registres répondent à des essais réels (`RSDEV_TEST_NET=1`) ; sans cette variable, les tests n'ouvrent aucune connexion.

## Ce que Kiln répond aux griefs des IDE

Les reproches qu'on fait aux IDE d'aujourd'hui, un par un, et où en est Kiln. « Fait » veut dire essayé, pas seulement écrit.

| Grief | Réponse de Kiln | État |
|---|---|---|
| **Mémoire et processeur** (Electron, JVM) | Application native Rust et GPUI : **environ 100 Mo** pour Kiln seul avec ce dépôt ouvert (`scripts/mesurer.sh`). Pas de JVM ni de navigateur embarqué. | fait |
| **Indexation qui chauffe la machine** | Le coût vient des serveurs de langage, pas de Kiln : `rust-analyzer` prend à lui seul 3 à 4 Go et 8 à 9 cœurs pendant l'indexation de ce dépôt. Le réglage **Effort des serveurs de langage** (Performances) les lance à priorité réduite et borne les fils de `rust-analyzer` : en « Équilibré » (par défaut), le pic de processeur passe de 860–940 % à 550–650 % sans indexer moins vite (calme au bout de 14 à 17 s dans les deux cas) ; en « Économe », 380 % et 2,3 Go de pic, mais l'indexation dépasse 80 s. Le pic de mémoire d'« Équilibré » ne baisse pas de façon fiable (3,1 à 4,2 Go contre 3,3 à 4,4 Go) : seul « Économe » la réduit. Douze réglages chiffrés (Performances) remplacent un à un ceux de l'effort, **serveur par serveur** : les cœurs de `rust-analyzer`, `jdtls`, `gopls` (`GOMAXPROCS`) et `clangd` (`-j`) ; la mémoire de `tsserver`, d'Angular, de Vue, de Svelte, de Pyright (limite de Node), de `jdtls` et du serveur Kotlin (tas Java), et de `gopls` (`GOMEMLIMIT`, limite souple). À « Auto » (0), l'effort décide ; une valeur fixée vaut aussi en « Plein régime » et au prochain démarrage du serveur. Pas de réglage pour `sourcekit-lsp` (Swift), qui n'en offre pas, ni pour les serveurs ajoutés par un greffon : ils ne reçoivent que la priorité de l'effort. Le démon de compilation de Kotlin a son propre tas, que Kiln ne borne pas. **Ailleurs, les limites sont des plafonds, pas des économies.** Sans réglage, « Équilibré » donne 2 Go à `jdtls` et à Kotlin, 3 Go aux serveurs Node et à `gopls`, avec la moitié des cœurs ; « Économe » 1 Go, 1,5 Go et le quart des cœurs. Seuls `rust-analyzer`, `tsserver`, Angular et `jdtls` ont été mesurés ; `gopls`, `clangd` et Kotlin ont seulement été vérifiés (la limite arrive bien au processus). Sur les trois projets essayés, deux passages chacun, ces limites n'ont pas fait baisser les pics : Java (`jdtls`, 55 fichiers) 0,5 à 1,5 Go et 250 à 465 % de processeur ; Angular (354 fichiers `.ts`) 1,5 à 2,0 Go et 245 à 390 % ; Angular avec Rust (Alume) 1,7 à 2,6 Go et 220 à 380 %. Ces projets n'atteignent pas les plafonds ; ils ne protègent que d'un serveur qui s'emballe sur un très gros projet, et « Économe » peut alors l'arrêter. D'un passage à l'autre, un même cas varie de 2 à 3 fois (Java « Plein régime » : 1,5 Go, puis 0,56 Go) : aucun écart entre efforts ne se lit sur si peu de mesures. En « Économe », le retour au calme est plus lent (11 à 27 s contre 9 à 17 s). `ngserver` seul garde environ 650 Mo. La part Rust du projet mixte a été mesurée hors ligne et sans cache de compilation : elle est plus légère que sur Kiln et ne dit rien d'un gros projet Rust. | partiel |
| **Batterie** | Sur batterie, les serveurs démarrés passent tout seuls en « Économe » (réglage « Économe sur batterie », actif par défaut ; un serveur déjà lancé garde son effort). La barre d'état donne la mémoire et le processeur pris par Kiln et tout ce qu'il a lancé. La détection n'a pas été essayée sur une machine réellement débranchée. | fait (à essayer sur batterie) |
| **IA envahissante** | Désactivée tant qu'on ne l'a pas réglée ; ni texte fantôme, ni fenêtre de discussion, ni notification. Elle s'invoque par une commande, et **rien ne part sans point d'accès valide, clé et accord** pour le projet. Les modèles locaux (Ollama…) passent par le même chemin. | fait (jamais essayé avec un vrai fournisseur) |
| **Confidentialité** | Aucune télémétrie. La seule requête que Kiln fait de lui-même est la recherche d'une mise à jour sur GitHub (désactivable, voir « Mises à jour »). L'audit de sécurité et l'historique Git restent en local ; le code ne quitte la machine que par l'assistant, sur demande. | fait |
| **Extensions, supply chain** | Pas de marketplace : Git, bases de données, Docker, Kubernetes, HTTP, tests, débogueur et audit sont **dans l'application**. Un greffon ne fait que lancer des programmes (jamais un shell, jamais de code dans Kiln) et ceux d'un projet cloné **ne tournent qu'après accord**. | fait |
| **Serveurs de langage inégaux** | Rust, Go, Python, Kotlin, Vue et Svelte essayés pour de vrai ; TypeScript, Angular et Java (`jdtls`, sans fichier de build) ouverts sur de vrais projets pour la mesure, sans que j'aie vérifié leurs complétions ni leurs diagnostics. Un projet qui fixe sa chaîne Rust sans `rust-analyzer` (`rust-toolchain.toml`) n'avait aucun serveur et aucun message : Kiln cherche maintenant le programme dans le dossier du projet. | partiel |
| **Dépendance à un éditeur, licences** | MIT ou Apache-2.0 pour tout le code ; aucun abonnement. Les réglages, raccourcis et extraits de VS Code se reprennent, et ses tâches de projet sont lues. Mais le format des greffons est le nôtre, et ses configurations de lancement ne sont pas lues. | partiel |
| **Interface surchargée** | Panneaux à la demande, barre latérale masquable, et un mode « concentration » (⇧⌘F12) qui ne laisse que le code. | fait |
| **Développement distant** | SSH : terminal, dossier distant en miroir local. Pas de Dev Containers ni de WSL distant. | partiel |
| **Réglages d'une machine à l'autre** | Un fichier dans un dossier que vos machines ont en commun, sans compte ni serveur (voir [Réglages entre vos machines](#réglages-entre-vos-machines)). | fait |

Les mesures se relancent : `scripts/mesurer.sh [projet] [fichier]` (avec `RSDEV_EFFORT=normal|balanced|eco`) ouvre le projet dans une fenêtre jetable à l'état à part et relève mémoire et processeur de Kiln et de ses serveurs. Celles du tableau viennent d'un Mac Apple Silicon et du dépôt de Kiln, un projet lourd ; elles varient d'un passage à l'autre, et personne n'a comparé Kiln à un autre éditeur sur la même machine.

## Licence

Tout le code de Kiln est sous **MIT OU Apache-2.0**, au choix (`LICENSE-MIT`, `LICENSE-APACHE`). `rsdev-services` et
`rsdev-cli`, repris de Switchboard (du même auteur), y ont été passés depuis la GPL-3.0 : leur licence d'origine ne vaut plus
pour ce dépôt.

## Développer

Il faut **Rust 1.100** ou plus récent (`rustup update stable`).

```bash
cargo run --release -p rsdev-app -- /chemin/du/projet
```

Avant de pousser :

```bash
cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

`scripts/bundle.sh --release` construit `target/Kiln.app`. Pour vérifier Windows depuis le Mac, sans le lancer :
`cargo xwin clippy --target x86_64-pc-windows-msvc --workspace --all-targets`. Le logo (dans `assets/`) reprend le style de SkollN et
d'Alume : un K de lumière cyan sur verre bleu nuit.

Avec `--features capture` (jamais dans une version publiée), `RSDEV_DEMO` rejoue des gestes au démarrage et la commande
`shot` enregistre une image de la fenêtre, même écran verrouillé. Les commandes sont dans `crates/rsdev-app/src/demo.rs`.

```bash
RSDEV_DEMO="wait:2;key:cmd-p;wait:1;shot:/tmp/palette.png" cargo run -p rsdev-app --features capture -- .
```

- `crates/rsdev-core` : fichiers, recherche, Git, tâches, terminal, client LSP, installeur et mises à jour. Sans
  interface, testé seul.
- `crates/rsdev-app` : l'interface GPUI (`gpui-kit`).
- `crates/rsdev-services` et `crates/rsdev-cli` : repris de Switchboard, comme le reste sous MIT ou Apache-2.0.

### Pipelines

Comme chez SkollN, rien ne tourne à chaque push : le format, clippy et les tests font partie de `Publication`, lancée à la
main. Elle emploie un **runner auto-hébergé** sur ce Mac (`scripts/installer-runner.sh` l'installe, `--retirer` l'enlève)
et deux sur le PC Windows : un pour les paquets Windows, un dans son Ubuntu de WSL pour les paquets Linux
(`scripts/runner/installer-wsl.sh`), comme SkollN ; rien n'est facturé. Le runner du Mac tourne dans votre session, avec votre trousseau : une
garde copiée hors du dépôt (`scripts/runner/garde-avant.sh`) n'y laisse passer que `release.yml` lancé à la main sur
`main`, et `apres.sh` vide l'espace de travail après chaque travail. macOS refusant le débogage à un service, le test du
débogueur Go y est sauté (`KILN_SANS_DEBOGAGE`) : il se joue dans un terminal.

| Workflow | État | Ce qu'il fait |
|---|---|---|
| `Windows` | à la demande | installeur puis tests, sur votre PC (runner sans fenêtre) (`gh workflow run windows.yml`) |
| `Sécurité` | à chaque push, chaque pull request et chaque semaine | `cargo audit` et `kiln-audit --online --history` sur Kiln, sur les machines de GitHub (gratuit : dépôt public) |
| `CodeQL`, `Revue des dépendances` | à chaque push et pull request | analyse du code (Rust, Actions) et des dépendances ajoutées, sur les machines de GitHub |
| `Publication` | à la demande | format, clippy, tests, puis la version complète : Mac signé et notarisé, Linux, Windows (`gh workflow run release.yml`) |

`gh workflow disable <fichier>` en coupe un. L'audit se lance aussi à la main :
`cargo run --release -p rsdev-core --bin kiln-audit -- --online --history`. Dependabot reste actif ; la ligne de base de
l'audit est `.kiln/security-ignore.json`.

## Publier une version

1. Une seule fois : `cargo run -p rsdev-core --bin kiln-release -- generate`, puis valider
   `crates/rsdev-core/assets/update-key.pub`. La clé privée reste dans le trousseau : **sauvegardez-la**, les
   applications installées ne font confiance qu'à elle.
2. Monter la version dans `Cargo.toml`, pousser.
3. Ce Mac, et le PC Windows allumé, sa session ouverte :

```bash
gh workflow run release.yml -f publication=brouillon
```

La pipeline joue les tests, construit sur le PC le `.msi`, l'installeur Windows et (dans WSL) le `.deb` et le `.rpm`, puis
sur le Mac l'application (Apple Silicon), la signe (certificat Developer ID du trousseau), la fait **notariser par Apple**, signe les manifestes des
mises à jour et crée le brouillon, à relire et publier sur GitHub. `publication=publique` publie directement ;
`rien` (par défaut) construit et notarise sans rien créer, les fichiers restant un jour dans l'exécution.

La notarisation suit celle de SkollN : la clé d'API d'App Store Connect des secrets `ASC_CLE_P8`, `ASC_CLE_ID` et
`ASC_EMETTEUR` s'ils existent, sinon le profil `xcrun notarytool store-credentials` nommé par la variable
`NOTARY_PROFIL` (`skolln` par défaut).

À la main, sans la pipeline : `KILN_NOTARY_PROFILE=skolln scripts/release.sh --publish` (ou `--draft`), après avoir mis
les paquets Linux (`scripts/build-linux.sh`) et ceux de Windows (`target/windows`) en place.

## Ce qui reste à faire

### Avant la prochaine version

- [ ] Sauvegarder la clé privée des mises à jour (dans le trousseau du Mac).
- [ ] Installer depuis l'image sur un Mac vierge : outils d'Apple, Homebrew, rustup, Node et JDK n'ont jamais été
      installés par l'assistant (ils étaient déjà là), l'Instant Client d'Oracle jamais téléchargé.
- [ ] Mettre Kiln à jour par le bouton de la barre de titre sous Windows et sous Linux (essayé sur Mac).
- [ ] Essayer l'atelier sur un Linux installé à même la machine, avec un vrai compte (essayé dans WSL, face à un faux serveur).

### Windows et Linux

- [ ] Windows : s'en servir pour de vrai (terminal, tâches, débogage, services, clavier français). Elle a été lancée et
      ses tests passent, ceux des serveurs Rust, Go, Python, Kotlin, Vue, Svelte, TypeScript et Java compris ; celui
      d'Angular est installé mais pas essayé. La frappe des accents et d'AltGr est à confirmer dans la vraie fenêtre. Le script de l'assistant a installé 17 outils sur 17 (hors client Oracle,
      à la licence à accepter soi-même), lancé depuis SSH et non par le bouton ; Bun refuse de s'installer depuis une
      console administrateur. Git y convertit les fins de ligne par défaut (`core.autocrlf`) :
      les tests la désactivent, et les opérations par lignes avec `autocrlf` actif restent à essayer.
- [ ] Linux : l'essayer sur un vrai poste (X11 et Wayland, carte graphique réelle, clavier français), et installer le
      `.rpm` sur une Fedora.
- [ ] Windows : cliquer à travers l'installeur (ses opérations ont été essayées sans fenêtre : installer, désinstaller).
- [ ] Jouer l'assistant des outils sur une machine vierge : ses commandes `apt` et `winget` n'ont jamais été exécutées.
- [ ] L'assistant des outils hors de Debian et Ubuntu ; Windows et Linux sur ARM.

### Monorepos

- [ ] Essayer dans l'application deux projets Angular indépendants dans le même dossier (essayé avec deux projets Rust).

### Langages

- [ ] Rejouer dans l'application les tests et le débogage de Rust, Go, Python et Kotlin depuis l'installation des outils.
- [ ] Exécuter un fichier Kotlin seul (il faut aujourd'hui un projet Gradle) ; la complétion du serveur Kotlin échoue à
      l'intérieur d'une concaténation.
- [ ] Essayer sourcekit-lsp, et phpactor et csharp-ls sur de vrais projets.
- [ ] Débogueur : plusieurs fils en Python, Java et Node ; conditions de
      points d'arrêt en Java ; Delve n'est essayé que sur un programme simple.

### Jamais essayé en conditions réelles

- [ ] L'assistant de code avec un vrai fournisseur.
- [ ] Une pull request corrigée par un vrai agent : tout le reste du parcours a été essayé sur un vrai dépôt.
- [ ] Kubernetes sur un vrai cluster ; création et fusion de pull requests sur un vrai dépôt.
- [ ] SSH vers un serveur distant (mot de passe, `ProxyJump`) ; SQL Server avec TLS.
- [ ] Diagramme des relations avec MySQL, SQL Server et Oracle ; schémas JSON lus par `https://`.
- [ ] pytest, Vitest hors d'Angular, Mocha, Maven et Gradle (lancer un seul test) ; couverture Vitest et Jest.
- [ ] Biome, Ruff et Black, couverts par de faux outils.

### Contre les griefs des IDE

- [ ] Partager les réglages entre un vrai Mac et un vrai PC, par iCloud Drive, Dropbox ou Syncthing : essayé avec deux machines
  simulées et un dossier local.
- [ ] Essayer les limites des serveurs autres que `rust-analyzer` sur un très gros projet Java ou Angular, où elles pourraient compter.
- [ ] Essayer « Économe sur batterie » sur un portable débranché.
- [ ] Dev Containers et WSL distant.
- [ ] Comparer Kiln à un autre éditeur sur la même machine et le même projet.

### Plus tard

- [ ] Greffons qui ajoutent des panneaux ou des menus (ils ne pilotent que des programmes).
- [ ] MongoDB : écriture, agrégation et tri. Diagramme : déplacer les boîtes à la souris.
- [ ] Assistant : conversation suivie et complétion pendant la frappe.
