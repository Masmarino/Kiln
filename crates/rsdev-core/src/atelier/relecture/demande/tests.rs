use super::*;

const START: &str = "un\ndeux\ntrois\nquatre\ncinq\nsix\nsept\nhuit\nneuf\ndix\n";

struct Bench {
    dir: PathBuf,
    root: PathBuf,
    copy: Workcopy,
    ready: Ready,
    _dir: tempfile::TempDir,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?} : {error}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn setup(root: &Path) {
    for (key, value) in [
        ("user.name", "Moi"),
        ("user.email", "moi@exemple.fr"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(root, &["config", key, value]);
    }
}

impl Bench {
    /// `prepare` règle le projet avant son premier commit, `after` le change avant le départ de la tâche.
    fn new(prepare: impl Fn(&Path), after: impl Fn(&Path)) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(temp.path()).unwrap();
        let root = dir.join("projet");
        git(&dir, &["init", "-q", "--bare", "-b", "main", "github.git"]);
        git(&dir, &["init", "-q", "-b", "main", "projet"]);
        setup(&root);
        git(&root, &["remote", "add", "origin", "../github.git"]);
        fs::write(root.join("a.txt"), START).unwrap();
        fs::write(root.join("vieux.txt"), "parti\n").unwrap();
        prepare(&root);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "un"]);
        git(&root, &["push", "-q", "origin", "main"]);
        after(&root);
        let copy = Workcopy::create(&root, &dir.join("tache")).unwrap();
        let ready = Ready {
            remote: "origin".into(),
            base: "main".into(),
            ..Ready::default()
        };
        Self {
            dir,
            root,
            copy,
            ready,
            _dir: temp,
        }
    }

    fn plain() -> Self {
        Self::new(|_| {}, |_| {})
    }

    fn agent(&self, path: &str, text: &str) {
        let full = self.copy.dir.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }

    fn changes(&self) -> Vec<Change> {
        self.copy.changes().unwrap()
    }

    fn send(&self, branch: &str) -> Result<Outcome, String> {
        let changes = self.changes();
        let parts: Vec<Part> = changes.iter().map(|c| (c, None)).collect();
        (self.copy).send(&self.root, &parts, &self.ready, branch, "Titre\n\nTexte")
    }

    /// Ce que GitHub a reçu.
    fn hub(&self, args: &[&str]) -> String {
        git(&self.dir.join("github.git"), args)
    }

    /// Quelqu'un d'autre change la branche `main` de GitHub.
    fn other(&self, path: &str, text: &str) {
        let place = self.dir.join("autre");
        if !place.exists() {
            git(&self.dir, &["clone", "-q", "github.git", "autre"]);
            setup(&place);
        }
        fs::write(place.join(path), text).unwrap();
        git(&place, &["add", "."]);
        git(&place, &["commit", "-qm", "autre"]);
        git(&place, &["push", "-q", "origin", "HEAD:main"]);
    }

    /// Les fichiers, l'index et la branche du projet.
    #[allow(clippy::type_complexity)]
    fn state(&self) -> (Vec<(String, Vec<u8>)>, Vec<u8>, String) {
        let files = (git(&self.root, &["ls-files", "-coz"]).split_terminator('\0'))
            .map(|name| (name.to_owned(), fs::read(self.root.join(name)).unwrap()))
            .collect();
        (
            files,
            fs::read(self.root.join(".git/index")).unwrap(),
            fs::read_to_string(self.root.join(".git/HEAD")).unwrap()
                + &git(&self.root, &["rev-parse", "HEAD"]),
        )
    }
}

#[test]
fn a_task_becomes_a_branch_and_the_project_does_not_move() {
    let b = Bench::new(
        |_| {},
        |root| {
            // Du travail en cours, dans le fichier que l'agent change aussi.
            fs::write(root.join("a.txt"), START.replace("neuf", "EN COURS")).unwrap();
            fs::write(root.join("à moi.txt"), "x").unwrap();
            git(root, &["switch", "-qc", "ma-branche"]);
        },
    );
    b.agent(
        "a.txt",
        &START.replace("neuf", "EN COURS").replace("deux", "DEUX"),
    );
    b.agent("dossier é/nou veau.txt", "neuf\n");
    fs::remove_file(b.copy.dir.join("vieux.txt")).unwrap();
    let before = b.state();
    assert_eq!(b.send("kiln/essai"), Ok(Outcome::Sent));
    assert_eq!(b.state(), before);
    assert_eq!(
        b.hub(&["show", "kiln/essai:a.txt"]),
        START.replace("deux", "DEUX")
    );
    assert_eq!(
        b.hub(&["show", "kiln/essai:dossier é/nou veau.txt"]),
        "neuf\n"
    );
    let files = b.hub(&[
        "diff",
        "--name-status",
        "main",
        "kiln/essai",
        "--",
        "vieux.txt",
        "à moi.txt",
    ]);
    assert_eq!(files.trim(), "D\tvieux.txt");
    let log = b.hub(&["log", "-1", "--format=%an|%B", "kiln/essai"]);
    assert_eq!(log.trim(), "Moi|Titre\n\nTexte");
    assert!(
        b.changes().is_empty(),
        "ce qui est parti n'est plus à relire"
    );
    // Il ne manque que ce que l'agent avait et que la branche visée n'a pas.
    let missing = missing(&Aside::new(&b.root), "refs/remotes/origin/main").unwrap();
    assert_eq!(missing, ["a.txt", "à moi.txt"]);
}

#[test]
fn only_the_chosen_blocks_leave_and_the_rest_follows() {
    let mut b = Bench::plain();
    b.agent(
        "a.txt",
        &START.replace("deux", "DEUX").replace("neuf", "NEUF"),
    );
    let changes = b.changes();
    let sent = (b.copy).send(
        &b.root,
        &[(&changes[0], Some(&[1]))],
        &b.ready,
        "kiln/essai",
        "Un",
    );
    assert_eq!(sent, Ok(Outcome::Sent));
    assert_eq!(
        b.hub(&["show", "kiln/essai:a.txt"]),
        START.replace("neuf", "NEUF")
    );
    assert_eq!(b.changes()[0].blocks.len(), 1);
    // La suite s'ajoute à la même pull request, même si l'agent est repassé sur ce qui est parti.
    b.agent(
        "a.txt",
        &START.replace("deux", "DEUX").replace("neuf", "Neuf"),
    );
    b.ready.open = Some(Pull {
        branch: "kiln/essai".into(),
        ..Pull::default()
    });
    assert_eq!(b.send("kiln/essai"), Ok(Outcome::Sent));
    assert_eq!(
        b.hub(&["show", "kiln/essai:a.txt"]),
        START.replace("deux", "DEUX").replace("neuf", "Neuf")
    );
    assert_eq!(
        b.hub(&["rev-list", "--count", "main..kiln/essai"]).trim(),
        "2"
    );
    // La branche a disparu : on ne la refait pas en douce.
    b.hub(&["branch", "-D", "kiln/essai"]);
    b.agent("a.txt", START);
    assert!(b.send("kiln/essai").unwrap_err().contains("n'est plus"));
}

#[test]
fn a_base_that_moved_is_merged_or_refused() {
    let b = Bench::plain();
    b.agent("a.txt", &START.replace("deux", "DEUX"));
    b.other("a.txt", &START.replace("deux", "AUTRE"));
    assert_eq!(
        b.send("kiln/essai"),
        Ok(Outcome::Clash(vec!["a.txt".into()]))
    );
    assert_eq!(
        b.hub(&["branch", "--list", "kiln/*"]),
        "",
        "rien n'est parti"
    );
    assert_eq!(b.changes().len(), 1, "tout reste à relire");
    b.other("a.txt", &START.replace("dix", "DIX"));
    assert_eq!(b.send("kiln/essai"), Ok(Outcome::Sent));
    assert_eq!(
        b.hub(&["show", "kiln/essai:a.txt"]),
        START.replace("deux", "DEUX").replace("dix", "DIX")
    );
}

#[test]
fn a_folder_never_erases_a_file_of_the_base() {
    let b = Bench::plain();
    b.agent("lieu/a.txt", "x\n");
    b.other("lieu", "un fichier\n");
    assert_eq!(
        b.send("kiln/essai"),
        Ok(Outcome::Clash(vec!["lieu/a.txt".into()]))
    );
    // L'agent, lui, peut remplacer un fichier par un dossier.
    let b = Bench::plain();
    fs::remove_file(b.copy.dir.join("vieux.txt")).unwrap();
    b.agent("vieux.txt/a.txt", "x\n");
    assert_eq!(b.send("kiln/essai"), Ok(Outcome::Sent));
    assert_eq!(b.hub(&["show", "kiln/essai:vieux.txt/a.txt"]), "x\n");
}

#[test]
fn branches_in_use_and_bad_names_are_refused() {
    let b = Bench::plain();
    b.agent("a.txt", "x\n");
    // `prise` est en retard sur `main` : un envoi simple l'aurait avancée.
    b.hub(&["branch", "prise", "main"]);
    let before = b.hub(&["rev-parse", "prise"]);
    assert!(b.send("prise").unwrap_err().contains("existe déjà"));
    assert!(b.send("main").unwrap_err().contains("existe déjà"));
    assert_eq!(b.hub(&["rev-parse", "prise"]), before);
    for name in ["", "-f", "a b", "a..b", "x:main", "+x"] {
        // « +x » est un nom permis, mais ne doit rien forcer.
        let sent = b.send(name);
        assert!(sent.is_err() || name == "+x", "{name} : {sent:?}");
    }
    assert_eq!(
        branch_name("Corriger l'état « vide » : œuvre"),
        "kiln/corriger-l-etat-vide-oeuvre"
    );
    let long = branch_name("Compter les quantités dans le total du panier");
    assert_eq!(long, "kiln/compter-les-quantites-dans-le-total-du");
    assert_eq!(branch_name(&"x".repeat(60)).len(), 45);
    assert_eq!(branch_name("日本"), "kiln/tache");
}

#[test]
fn line_endings_and_filters_are_those_of_git() {
    let crlf = START.replace('\n', "\r\n");
    let b = Bench::new(
        |root| {
            // Un fichier que Git garde en CRLF, et un filtre à la façon de LFS.
            fs::write(root.join("w.txt"), "un\r\ndeux\r\n").unwrap();
            git(root, &["add", "w.txt"]);
            fs::create_dir(root.join("sous")).unwrap();
            fs::write(root.join("sous/.gitattributes"), "*.bin filter=x\n").unwrap();
            crate::trust::approve_git(root, true);
            git(root, &["config", "filter.x.clean", "tr a-z A-Z"]);
            git(root, &["config", "filter.x.smudge", "tr A-Z a-z"]);
            fs::write(root.join("sous/g.bin"), "abc\n").unwrap();
        },
        |root| {
            git(root, &["config", "core.autocrlf", "true"]);
            fs::write(root.join("a.txt"), START.replace('\n', "\r\n")).unwrap();
        },
    );
    b.agent("a.txt", &crlf.replace("deux", "DEUX"));
    b.agent("w.txt", "un\r\nDEUX\r\n");
    b.agent("neuf.txt", "x\r\n");
    b.agent("sous/g.bin", "abcd\n");
    let sent = b.send("kiln/essai");
    crate::trust::approve_git(&b.root, false);
    assert_eq!(sent, Ok(Outcome::Sent));
    let stat = b.hub(&["diff", "--numstat", "main", "kiln/essai"]);
    assert_eq!(
        stat.lines().collect::<Vec<_>>(),
        [
            "1\t1\ta.txt",
            "1\t0\tneuf.txt",
            "1\t1\tsous/g.bin",
            "1\t1\tw.txt"
        ]
    );
    assert_eq!(b.hub(&["show", "kiln/essai:sous/g.bin"]), "ABCD\n");
    assert_eq!(b.hub(&["show", "kiln/essai:neuf.txt"]), "x\n");
}

#[cfg(unix)]
#[test]
fn rights_leave_with_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let b = Bench::plain();
    fs::set_permissions(b.copy.dir.join("a.txt"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(b.send("kiln/essai"), Ok(Outcome::Sent));
    let line = b.hub(&["diff", "--summary", "main", "kiln/essai"]);
    assert_eq!(line.trim(), "mode change 100644 => 100755 a.txt");
}

#[test]
fn commit_hooks_are_named() {
    let b = Bench::plain();
    assert!(hooks(&Aside::new(&b.root)).is_empty());
    fs::create_dir_all(b.root.join("crochets")).unwrap();
    git(&b.root, &["config", "core.hooksPath", "crochets"]);
    fs::write(b.root.join("crochets/pre-commit"), "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert!(hooks(&Aside::new(&b.root)).is_empty(), "pas exécutable");
        let path = b.root.join("crochets/pre-commit");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Un crochet demande l'accord du projet, qu'une tâche a déjà.
    crate::trust::approve_git(&b.root, true);
    assert_eq!(hooks(&Aside::new(&b.root)), ["pre-commit"]);
    crate::trust::approve_git(&b.root, false);
}

#[test]
fn nothing_leaves_twice_and_empty_choices_are_refused() {
    let b = Bench::plain();
    assert!(
        b.send("kiln/essai")
            .unwrap_err()
            .contains("aucun changement")
    );
    b.agent("a.txt", "x\n");
    b.other("a.txt", "x\n");
    assert!(b.send("kiln/essai").unwrap_err().contains("déjà dans"));
}

#[test]
fn a_pull_request_github_refused_can_be_made_later() {
    let b = Bench::plain();
    b.agent("a.txt", "x\n");
    let job = |ready: &Ready, pull: &Pull| Job {
        root: b.root.clone(),
        copy: b.copy.clone(),
        parts: b.changes().into_iter().map(|c| (c, None)).collect(),
        ready: ready.clone(),
        pull: pull.clone(),
    };
    let wanted = Pull {
        branch: "kiln/essai".into(),
        title: "Titre".into(),
        ..Pull::default()
    };
    let half = job(&b.ready, &wanted).publish_with(|_, _| Err("panne".into()));
    assert_eq!(half, Ok(Published::Half(wanted.clone(), "panne".into())));
    // Plus rien à envoyer : il ne reste qu'à la créer.
    let ready = Ready {
        open: Some(wanted.clone()),
        ..b.ready.clone()
    };
    let done = job(&ready, &wanted).publish_with(|_, _| Ok("https://x".into()));
    let made = Pull {
        url: Some("https://x".into()),
        ..wanted.clone()
    };
    assert_eq!(done, Ok(Published::Done(made.clone())));
    assert_eq!(
        b.hub(&["rev-list", "--count", "main..kiln/essai"]).trim(),
        "1"
    );
    // La suite : un commit de plus, sans nouvelle pull request ni changement de titre.
    b.agent("a.txt", "y\n");
    let ready = Ready {
        open: Some(made.clone()),
        ..b.ready.clone()
    };
    let more = Pull {
        title: "Suite".into(),
        ..made.clone()
    };
    let done = job(&ready, &more).publish_with(|_, _| panic!("déjà ouverte"));
    assert_eq!(done, Ok(Published::Done(made)));
    assert_eq!(
        b.hub(&["log", "-1", "--format=%s", "kiln/essai"]).trim(),
        "Suite"
    );
}

#[test]
fn a_correction_starts_from_the_pull_request_and_joins_it() {
    let b = Bench::new(
        |_| {},
        |root| {
            // La branche d'une pull request, puis le projet revient ailleurs, avec du travail en cours.
            git(root, &["switch", "-qc", "remise"]);
            fs::write(root.join("a.txt"), START.replace("deux", "REMISE")).unwrap();
            fs::write(root.join(".gitignore"), "force.log\n").unwrap();
            fs::write(root.join("force.log"), "suivi\n").unwrap();
            git(root, &["add", "-f", "."]);
            git(root, &["commit", "-qm", "remise"]);
            git(root, &["push", "-q", "origin", "remise"]);
            git(root, &["switch", "-q", "main"]);
            git(root, &["branch", "-qD", "remise"]);
            git(root, &["update-ref", "-d", "refs/remotes/origin/remise"]);
            git(root, &["reflog", "expire", "--expire=now", "--all"]);
            git(root, &["gc", "-q", "--prune=now"]);
            fs::write(root.join("a.txt"), "à moi\n").unwrap();
        },
    );
    let commit = b.hub(&["rev-parse", "remise"]).trim().to_owned();
    let before = b.state();
    // Le projet ne l'a plus : il faut aller le chercher.
    let place = b.dir.join("correction");
    assert!(Workcopy::create_at(&b.root, &place, &commit).is_err());
    b.hub(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
    super::super::distante::obtain(&b.root, "moi/projet", &commit).unwrap();
    super::super::distante::obtain(&b.root, "moi/projet", &commit).unwrap();
    assert!(super::super::distante::obtain(&b.root, "moi/projet", "--all").is_err());
    let copy = Workcopy::create_at(&b.root, &place, &commit).unwrap();
    assert_eq!(copy.changes().unwrap(), []);
    let read = |name: &str| fs::read_to_string(copy.dir.join(name)).unwrap();
    assert_eq!(read("a.txt"), START.replace("deux", "REMISE"));

    fs::write(
        copy.dir.join("a.txt"),
        read("a.txt").replace("neuf", "NEUF"),
    )
    .unwrap();
    fs::write(copy.dir.join("force.log"), "changé\n").unwrap();
    let changes = copy.changes().unwrap();
    assert_eq!(changes.len(), 2, "un fichier ignoré mais suivi compte");
    let parts: Vec<Part> = changes.iter().map(|c| (c, None)).collect();
    let ready = Ready {
        open: Some(Pull {
            branch: "remise".into(),
            ..Pull::default()
        }),
        ..b.ready.clone()
    };
    assert_eq!(
        copy.send(&b.root, &parts, &ready, "remise", "Corrections"),
        Ok(Outcome::Sent)
    );
    assert_eq!(b.state(), before, "le projet n'a pas bougé");
    assert_eq!(b.hub(&["rev-parse", "remise~1"]).trim(), commit);
    assert_eq!(
        b.hub(&["show", "remise:a.txt"]),
        START.replace("deux", "REMISE").replace("neuf", "NEUF")
    );
    assert_eq!(copy.changes().unwrap(), []);
}

#[test]
fn a_correction_keeps_the_line_endings_of_the_project() {
    for (setting, ending) in [("true", "\r\n"), ("false", "\n")] {
        let b = Bench::new(
            |_| {},
            |root| {
                git(root, &["push", "-q", "origin", "main:remise"]);
                git(root, &["config", "core.autocrlf", setting]);
            },
        );
        let commit = b.hub(&["rev-parse", "remise"]).trim().to_owned();
        let copy = Workcopy::create_at(&b.root, &b.dir.join("correction"), &commit).unwrap();
        let text = fs::read_to_string(copy.dir.join("a.txt")).unwrap();
        assert_eq!(text, START.replace('\n', ending), "autocrlf={setting}");
        fs::write(copy.dir.join("a.txt"), text.replace("deux", "DEUX")).unwrap();
        let changes = copy.changes().unwrap();
        let parts: Vec<Part> = changes.iter().map(|c| (c, None)).collect();
        let ready = Ready {
            open: Some(Pull {
                branch: "remise".into(),
                ..Pull::default()
            }),
            ..b.ready.clone()
        };
        let sent = copy.send(&b.root, &parts, &ready, "remise", "Corrections");
        assert_eq!(sent, Ok(Outcome::Sent));
        let stat = b.hub(&["diff", "--numstat", "main", "remise"]);
        assert_eq!(stat.trim(), "1\t1\ta.txt", "autocrlf={setting}");
    }
}

#[test]
fn a_shallow_project_still_gives_the_code_of_a_pull_request() {
    let b = Bench::plain();
    git(&b.dir, &["clone", "-q", "github.git", "autre"]);
    setup(&b.dir.join("autre"));
    b.other("a.txt", "deux commits\n");
    let commit = b.hub(&["rev-parse", "main"]).trim().to_owned();
    b.other("a.txt", "trois commits\n");
    b.hub(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let url = format!("file://{}", b.dir.join("github.git").display());
    git(&b.dir, &["clone", "-q", "--depth=1", &url, "court"]);
    let root = b.dir.join("court");
    setup(&root);
    super::super::distante::obtain(&root, "moi/projet", &commit).unwrap();
    let copy = Workcopy::create_at(&root, &b.dir.join("tache2"), &commit).unwrap();
    let text = fs::read_to_string(copy.dir.join("a.txt")).unwrap();
    assert_eq!(text, "deux commits\n");
}

#[test]
fn a_correction_only_joins_an_open_pull_request() {
    let place = crate::github::Place {
        repository: "a/b".into(),
        public: false,
        branch: "main".into(),
        parent: None,
    };
    let pull = Pull {
        repository: "a/b".into(),
        branch: "remise".into(),
        url: Some("https://x".into()),
        ..Pull::default()
    };
    let at = |pull: &Pull, fixing: bool, state: &str| {
        target(Some(pull), fixing, &place, |_| Ok(state.to_owned()))
    };
    assert_eq!(at(&pull, true, "OPEN"), Ok(Some(pull.clone())));
    // Fusionnée, la suite en fait une nouvelle. Fermée, son code n'est nulle part.
    assert_eq!(at(&pull, true, "MERGED"), Ok(None));
    assert!(at(&pull, true, "CLOSED").is_err());
    assert_eq!(at(&pull, false, "CLOSED"), Ok(None));
    let main = Pull {
        branch: "main".into(),
        ..pull.clone()
    };
    assert!(
        at(&main, true, "OPEN").is_err(),
        "jamais la branche principale"
    );
    let elsewhere = Pull {
        repository: "c/d".into(),
        ..pull
    };
    assert!(at(&elsewhere, true, "OPEN").is_err());
    assert_eq!(at(&elsewhere, false, "OPEN"), Ok(None));
}
