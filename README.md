# Kiln

Kiln, by SkollN : un IDE pour Rust, TypeScript et Java, écrit en Rust avec [GPUI](https://www.gpui.rs). Version de travail, pour macOS.

## Lancer

Il faut **Rust 1.100** ou plus récent (`rustup update stable`).

```bash
cargo run --release -p rsdev-app -- /chemin/du/projet
```

Pour une application à double-cliquer : `scripts/bundle.sh --release`, puis `target/Kiln.app`. Le logo (dans `assets/`) reprend le style de SkollN et d'Alume : un K de lumière cyan sur verre bleu nuit.

## Ce qui marche

| Raccourci | Action |
|---|---|
| ⌘O | Ouvrir un dossier : nouvel onglet de projet, nouvelle fenêtre ou à la place |
| ⇧⌘O | Ouvrir dans une nouvelle fenêtre |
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
| ⌘R | Relancer la dernière commande choisie, sinon la première du projet |
| ⌃⌥R | Choisir la commande (Cargo, npm, Go, Maven, Gradle, cibles du Makefile) |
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

Arbre du projet avec état Git, coloration (Rust, TS, JS, Java, Kotlin, HTML, CSS, TOML, YAML, Markdown, SQL, shell, JSON),
et pour Rust : erreurs, complétion, survol, aller à la définition.

### Réglages et menus

- **Réglages (⌘,)** : quatre catégories (Apparence, Éditeur, Qualité du code, Sécurité) et une recherche qui ignore
  les accents et accepte plusieurs mots (« retour ligne », « eslint pause »). Chaque réglage s'applique tout de suite,
  même aux éditeurs déjà ouverts, et s'enregistre pour toutes les fenêtres.
  - *Apparence* : thème sombre « Braise », clair « Papier » ou celui du système (suivi en direct), police du code,
    taille du code et de l'interface, types inférés.
  - *Éditeur* : largeur d'indentation (2, 4, 8) ou tabulations, retour à la ligne automatique, numéros de ligne,
    guides d'indentation, repli du code, espaces visibles, enregistrement automatique.
  - *Qualité du code* : formater et corriger à l'enregistrement, linter du projet, analyse pendant la frappe et sa
    pause (200 ms à 3 s), proposition des outils manquants.
  - *Sécurité* : audit à l'ouverture d'un projet, soulignement des constats dans l'éditeur.
  - « Rétablir par défaut » remet les réglages à leur valeur d'origine sans toucher aux projets ni aux onglets.
  - La liste des réglages est déclarée dans `rsdev-core/src/settings.rs` : en ajouter un l'affiche, le rend
    cherchable et l'enregistre.
- **Menus** : Kiln, Fichier, Édition, Affichage, Naviguer, Code, Git, Sécurité, Exécuter. Les actions rares (rebase,
  stash, étiquettes, bisect, arbres de travail…) sont dans des sous-menus ; les raccourcis s'affichent à côté.

### Git, requêtes HTTP

- Journal Git : graphe de toutes les branches, étiquettes, « Cherry-pick », « Branche ici… » et « Annuler ce commit » (un conflit est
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
  Oracle (`oracle://utilisateur:mot-de-passe@hôte:1521/service`) : mêmes grille, écriture et garde-fous, essayé sur un
  serveur jetable (`RSDEV_TEST_ORACLE`, image `gvenzl/oracle-free`). Il demande l'Instant Client d'Oracle, que Kiln cherche
  dans `~/Library/Application Support/RSDev/instantclient` (téléchargé depuis oracle.com, licence Oracle ; pas embarqué).
  Les lectures tournent dans `SET TRANSACTION READ ONLY` ; une table créée à l'instant est relue après une pause
  (ORA-01466). Une instruction de définition (`CREATE`, `DROP`…) valide d'elle-même et ne s'annule pas.
  MongoDB (`mongodb://` ou `mongodb+srv://`, dans un `.env` ou collé) : lecture seule. Les collections se parcourent comme
  des tables ; la zone de requête comprend `db.collection.find({filtre JSON}).limit(n)` ou le seul nom d'une collection.
  Les colonnes sont les clés de premier niveau des documents (`_id` d'abord) et une valeur imbriquée s'affiche en JSON.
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
 : `--force-with-lease` seulement, après confirmation.
- **Docker** (bouton dans la barre de gauche) : conteneurs du poste, démarrer, arrêter, redémarrer, suivre le journal.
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

Pour un projet Cargo, avec le `lldb-dap` de Xcode (le mode développeur de macOS doit être activé).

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
rien installer : points d'arrêt (avec condition), pile d'appels, variables dépliables, expressions, pas à pas. Les fichiers
TypeScript tournent par le retrait des types de Node (24 ou plus) : les lignes restent celles du fichier, mais les
`import` doivent porter l'extension `.ts`, et un enum ou un décorateur ne passe pas.

| Raccourci | Fonction |
|---|---|
| ⌘F8 | Poser ou retirer un point d'arrêt (ligne soulignée) |
| ⇧⌘F8 | Donner une condition au point d'arrêt |
| ⇧⌘D | Compiler et déboguer |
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

## Pipeline GitHub

Les workflows sont dans `.github/` ; chaque action y est épinglée sur un commit précis, que Dependabot tient à jour.

| Workflow | Quand | Ce qu'il fait |
|---|---|---|
| `CI` | push sur `main`, demandes de fusion | `cargo fmt --check`, clippy avec `-D warnings`, `cargo test --workspace` (macOS : GPUI ne se construit pas ailleurs) |
| `Sécurité` | idem, et chaque lundi | `cargo audit` (RustSec) ; `kiln-audit --online --history` sur Kiln lui-même : code, secrets dans le code et l'historique Git, Dockerfile, workflows, licences, failles OSV. Rapport dans le résumé du job, SARIF en artefact, échec à partir de « haute » |
| `CodeQL` | push, demandes de fusion, chaque mardi | Rust et GitHub Actions. Ignoré sur un dépôt privé (il demande GitHub Advanced Security), actif dès que le dépôt est public |
| `Revue des dépendances` | demandes de fusion | Refuse une faille haute ou une licence GPL/AGPL ajoutée. Même condition que CodeQL |
| `Publication` | tag `v*` | Construit `Kiln.app`, l'archive avec son SHA-256 et la joint à une publication GitHub (non signée) |

Dependabot (`dependabot.yml`) ouvre chaque lundi au plus une demande par groupe pour Cargo (GPUI et ses composants ensemble,
le reste en mises à jour mineures et correctifs) et pour GitHub Actions. La ligne de base de `kiln-audit` pour Kiln est
`.kiln/security-ignore.json` : des exemples d'identifiants dans la documentation et les tests, des clés AWS d'exemple et le
`eval` voulu de l'adaptateur de débogage Python.

Les minutes macOS d'un dépôt privé comptent dix fois : l'exécution est annulée quand une plus récente la remplace, et
`CI` ignore les changements qui ne touchent que de la documentation.

## Langages

L'intelligence du code (complétion, diagnostics, navigation, refactorings) vient d'un serveur de langage, lancé
s'il est installé. `RSDEV_<NOM>` (par exemple `RSDEV_CLANGD`) désigne un autre programme.

| Langages | Serveur | Installation |
|---|---|---|
| Rust (dossier avec `Cargo.toml`) | rust-analyzer | `rustup component add rust-analyzer` |
| TypeScript, JavaScript | typescript-language-server | `npm install -g typescript-language-server typescript` |
| Java | jdtls | `brew install jdtls` |
| Go | gopls | `go install golang.org/x/tools/gopls@latest` |
| Python | pyright | `npm install -g pyright` |
| C, C++ | clangd | fourni par les outils Xcode |
| Swift | sourcekit-lsp | fourni par les outils Xcode |

Essayés pour de vrai : rust-analyzer et clangd.

## rust-analyzer

Cherché dans cet ordre : `RSDEV_RUST_ANALYZER`, le `PATH`, l'extension VS Code. Sinon : `rustup component add rust-analyzer`.
Comme dans tout IDE, il exécute les scripts de build et les macros du projet ouvert : n'ouvrez que du code de confiance.

## Ce qui manque

- Angular : les modèles `.html` d'un projet avec `angular.json` ont leur serveur (`@angular/language-server`, erreurs
  de liaison, composants et pipes inconnus, définition d'une propriété vers le composant, complétion essayés). Les
  modèles en ligne des `.ts` passent par le serveur TypeScript, avec `@angular/language-service` en greffon (erreurs
  et complétion essayées ; définition vers le composant aussi). TypeScript (erreurs, définition, renommage) et Java (erreurs, indices, complétion) ont été essayés sur de
  petits projets ; les corrections rapides (⌥↩) l'ont été en TypeScript et en Java. Java a aussi été essayé sur un vrai projet Maven
  (`pom.xml`) : erreurs, indices, correction rapide appliquée. `jdtls` écrit alors `.project`, `.classpath`, `.settings/` et
  `target/` dans le projet : à ignorer dans Git. TypeScript demande `typescript@5` : la
  version 7 n'a plus le `tsserver` que `typescript-language-server` utilise.
- Débogueur : TypeScript compilé avec des cartes de source ; Python, Java et Node à plusieurs fils ; conditions de points
  d'arrêt en Java ; Go et Delve ne sont essayés que sur un programme simple.
- Git : « Restaurer ce fichier depuis un commit… » (⇧⌘A) ramène le fichier ouvert tel qu'il était dans un commit qui l'a
  touché, sans toucher au reste ; essayé à l'écran. Étiquette,
  branches, bisect, reflog, rebase interactif (« Appliquer »), « Revenir ici » (garder tout, tout effacer avec sa
  confirmation) et « Ouvrir dans l'éditeur » (conflits) ont été essayés à l'écran.
- MongoDB sans écriture, agrégation ni tri ; SQL Server avec TLS (hors du poste) n'a pas été essayé ; Oracle seulement
  sur macOS ARM avec l'Instant Client installé à la main.
- Terminal : la composition par touche morte (^ puis e) passe désormais par le système de saisie, mais n'a pu être
  essayée qu'à la main : les gestes simulés ne traversent pas la saisie du système.
- Windows et Linux. Le noyau `rsdev-core` compile pour `x86_64-pc-windows-gnu` (processus, droits de fichiers, arrêt d'une
  tâche par `taskkill /T`, socket Unix de PostgreSQL gardés par `cfg`), vérifié avec `cargo check` en retirant le TLS de
  `ureq`, dont la dépendance en C (`aws-lc-sys`) demande une chaîne d'outils pour la cible. Rien n'a tourné sur Windows :
  l'application (GPUI), les chemins en dur (`/bin/sh`, `HOME`, `osascript`, `lldb-dap`) et l'empaquetage restent à faire,
  et Linux demande OpenSSL pour SQL Server. Switchboard avait des versions pour les deux : avec son
  installeur Windows et ses publications signées, c'est ce que Kiln ne remplace pas encore.

## Code

- `crates/rsdev-core` : fichiers, recherche, Git, tâches, terminal, client LSP. Sans interface, testé seul.
- `crates/rsdev-app` : l'interface GPUI (`gpui-kit`).
- `crates/rsdev-services` et `crates/rsdev-cli` : repris de Switchboard, sous GPL-3.0 (le reste est annoncé sous
  MIT ou Apache-2.0 ; l'application, qui les lie, est donc de fait sous GPL-3.0).

```bash
cargo test --workspace && cargo clippy --workspace --all-targets
```

`RSDEV_DEMO` (versions de développement) rejoue des gestes au démarrage. Avec `--features capture`, la commande `shot`
enregistre une image de la fenêtre, même écran verrouillé. La liste des commandes est dans `crates/rsdev-app/src/demo.rs`.

```bash
RSDEV_DEMO="wait:2;key:cmd-p;wait:1;shot:/tmp/palette.png" cargo run -p rsdev-app --features capture -- .
```
