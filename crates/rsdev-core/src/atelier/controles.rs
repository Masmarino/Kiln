//! Les contrôles d'une tâche finie, avant qu'on la relise : ce que l'audit trouve de nouveau, les dépendances ajoutées et
//! leurs failles connues, et les tests du projet.
//!
//! L'audit compare deux instantanés (la référence et la copie), sortis du suivi : il lit ce qui sera montré. Les tests sont du
//! code que l'agent a pu écrire : ils tournent dans le même enclos que lui, et ce qu'ils laissent derrière eux est effacé.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures::{
    StreamExt as _,
    channel::{mpsc, oneshot},
    future::{BoxFuture, Either, select},
};
use serde::{Deserialize, Serialize};

use super::{Request, Workcopy, passerelle::Gateway, relecture::Kind};
use crate::{
    security::{
        self,
        deps::{self, Dependency, Ecosystem},
        ignore, osv,
    },
    task::{self, Output, Task},
    testing,
};

/// Au-delà, une commande est coupée : la relecture ne doit pas attendre un test bloqué.
const PATIENCE: Duration = Duration::from_secs(20 * 60);
/// Les dernières lignes gardées d'une commande.
const LINES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Passed,
    /// Son code de sortie, s'il y en a un.
    Failed(Option<i32>),
    /// Ce programme n'est pas installé.
    Missing(String),
    TimedOut,
    Stopped,
    /// La commande n'a pas pu démarrer.
    Blocked(String),
}

/// Une commande lancée sur la copie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub command: String,
    pub outcome: Outcome,
    pub seconds: u64,
    pub output: Vec<String>,
}

/// Un constat de l'audit absent au départ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub severity: String,
    pub title: String,
    pub advice: String,
    pub path: String,
    /// À partir de 1 ; 0 quand le constat vise le fichier entier.
    pub line: usize,
}

/// Une dépendance ajoutée, ou dont la version a changé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
    /// La version d'avant, si elle a seulement changé.
    pub before: Option<String>,
    /// Déclarée par le projet, et non tirée par une autre.
    pub direct: bool,
    /// Ses failles connues : gravité, nom et résumé.
    pub flaws: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checks {
    pub runs: Vec<Run>,
    pub alerts: Vec<Alert>,
    pub added: Vec<Added>,
    /// Pourquoi les failles n'ont pas pu être cherchées, ou l'audit fait.
    pub error: Option<String>,
}

impl Checks {
    /// Quelque chose mérite d'être regardé avant de reprendre.
    pub fn worrying(&self) -> bool {
        !self.alerts.is_empty()
            || self.added.iter().any(|d| !d.flaws.is_empty())
            || (self.runs.iter()).any(|r| !matches!(r.outcome, Outcome::Passed | Outcome::Stopped))
    }

    /// Une ligne pour la relecture.
    pub fn summary(&self) -> String {
        let many = |count: usize, one: &str, more: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {more}")),
        };
        let tests = match self.runs.iter().find(|r| r.outcome != Outcome::Passed) {
            _ if self.runs.is_empty() => "pas de test trouvé",
            None => "tests réussis",
            Some(run) => match run.outcome {
                Outcome::Failed(_) => "tests en échec",
                Outcome::Stopped => "tests arrêtés",
                Outcome::TimedOut => "tests trop longs",
                _ => "tests non lancés",
            },
        };
        let flaws = self.added.iter().map(|d| d.flaws.len()).sum();
        [
            Some(tests.to_owned()),
            many(
                self.alerts.len(),
                "alerte de sécurité",
                "alertes de sécurité",
            ),
            many(
                self.added.len(),
                "dépendance ajoutée ou changée",
                "dépendances ajoutées ou changées",
            ),
            many(flaws, "faille connue", "failles connues"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// Ce que les contrôles envoient à l'interface.
pub enum Signal {
    /// Ce qu'ils font en ce moment.
    Step(String),
    /// Les tests veulent joindre une adresse inconnue. Lâcher `reply` sans répondre vaut un refus.
    Asked {
        request: Request,
        reply: oneshot::Sender<bool>,
    },
    Done(Box<Checks>),
}

/// Des contrôles en cours. Lâcher `stop` arrête les tests ; ce qui est déjà trouvé est rendu.
pub struct Checking {
    pub signals: mpsc::UnboundedReceiver<Signal>,
    pub stop: oneshot::Sender<()>,
}

/// Lance les contrôles sur un fil à part. `hosts` : les adresses permises aux tests, en plus des dépôts de paquets.
pub fn start(copy: Workcopy, hosts: Vec<String>) -> Checking {
    let (send, signals) = mpsc::unbounded();
    let (stop, stopped) = oneshot::channel();
    std::thread::spawn(move || {
        let tell = |step: String| {
            send.unbounded_send(Signal::Step(step)).ok();
        };
        let mut checks = Checks::default();
        let asking = send.clone();
        let ask = move |host| -> BoxFuture<'static, bool> {
            let (reply, answer) = oneshot::channel();
            let request = Request::network(host);
            asking.unbounded_send(Signal::Asked { request, reply }).ok();
            Box::pin(async move { answer.await.unwrap_or(false) })
        };
        let net = || Net::open(&hosts, ask);
        if let Err(error) = check(&copy, &mut checks, stopped, &tell, net) {
            checks.error.get_or_insert(error);
        }
        send.unbounded_send(Signal::Done(Box::new(checks))).ok();
    });
    Checking { signals, stop }
}

fn check(
    copy: &Workcopy,
    checks: &mut Checks,
    stopped: oneshot::Receiver<()>,
    tell: &impl Fn(String),
    net: impl FnOnce() -> Result<Net, String>,
) -> Result<(), String> {
    tell("Audit de sécurité".into());
    let snapshot = copy.snapshot()?;
    let (before, after) = (copy.export("HEAD")?, copy.export(&snapshot)?);
    checks.alerts = alerts(before.path(), after.path());
    checks.added = added(
        &deps::scan(before.path()),
        deps::scan(after.path()),
        |new| {
            tell("Failles connues des dépendances ajoutées".into());
            osv::scan(new)
                .map_err(|error| checks.error = Some(error))
                .unwrap_or_default()
        },
    );
    let commands = commands(after.path(), |path| copy.ignores(path));
    if commands.is_empty() {
        return Ok(());
    }
    let net = net()?;
    let ran = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(run_all(copy, &net, commands, stopped, tell));
    checks.runs = ran;
    // Des tests écrivent (instantanés, rapports, verrous) : la relecture ne montre que le travail de l'agent.
    for change in copy.changes_from(&snapshot)? {
        if change.kind != Kind::Unsupported {
            copy.refuse(&[(&change, None)])?;
        }
    }
    Ok(())
}

/// Les constats de `after` qui n'étaient pas dans `before`. Une liste d'exceptions ne compte pas : l'agent a pu l'écrire.
fn alerts(before: &Path, after: &Path) -> Vec<Alert> {
    let mut known: HashMap<String, usize> = HashMap::new();
    for finding in security::audit(before) {
        *known.entry(ignore::finding_key(&finding)).or_default() += 1;
    }
    security::audit(after)
        .into_iter()
        .filter(
            |finding| match known.get_mut(&ignore::finding_key(finding)) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            },
        )
        .map(|finding| Alert {
            severity: finding.severity.label().to_owned(),
            title: finding.title,
            advice: finding.advice,
            path: crate::platform::slashed(&finding.path),
            line: finding.line,
        })
        .collect()
}

/// Les dépendances nouvelles, celles du projet d'abord, avec leurs failles. Seules les nouvelles sont demandées à OSV.dev.
fn added(
    before: &[Dependency],
    after: Vec<Dependency>,
    flaws: impl FnOnce(&[Dependency]) -> Vec<osv::Vulnerability>,
) -> Vec<Added> {
    let mut known: BTreeMap<(Ecosystem, &str), BTreeSet<&str>> = BTreeMap::new();
    for dep in before {
        let versions = known.entry((dep.ecosystem, &dep.name)).or_default();
        versions.insert(&dep.version);
    }
    let mut seen = BTreeSet::new();
    let new: Vec<Dependency> = after
        .into_iter()
        .filter(|d| {
            let there = known.get(&(d.ecosystem, d.name.as_str()));
            !there.is_some_and(|v| v.contains(d.version.as_str()))
                && seen.insert((d.ecosystem, d.name.clone(), d.version.clone()))
        })
        .collect();
    if new.is_empty() {
        return Vec::new();
    }
    let flaws = flaws(&new);
    let mut added: Vec<Added> = new
        .into_iter()
        .map(|d| Added {
            ecosystem: d.ecosystem.label().to_owned(),
            before: known
                .get(&(d.ecosystem, d.name.as_str()))
                .map(|v| v.iter().copied().collect::<Vec<_>>().join(", ")),
            flaws: (flaws.iter())
                .filter(|f| {
                    let of = &f.dependency;
                    (of.ecosystem, &of.name, &of.version) == (d.ecosystem, &d.name, &d.version)
                })
                .map(|f| format!("{} : {}, {}", f.severity.label(), f.name(), f.summary))
                .collect(),
            direct: d.direct,
            name: d.name,
            version: d.version,
        })
        .collect();
    added.sort_by_key(|d| (d.flaws.is_empty(), !d.direct));
    added
}

fn command(program: &str, args: &[&str]) -> Task {
    Task {
        label: format!("{program} {}", args.join(" ")),
        program: program.to_owned(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        dir: None,
    }
}

/// Les commandes de test que la racine du projet permet, et l'installation des paquets s'il le faut.
fn commands(root: &Path, ignores: impl Fn(&str) -> bool) -> Vec<Task> {
    let has = |name: &str| root.join(name).is_file();
    let named = |test: &dyn Fn(&str) -> bool| {
        security::walk(root).any(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(test))
    };
    let mut found = Vec::new();
    if has("Cargo.toml") {
        found.push(testing::command(&[]));
    }
    let manifest = fs::read_to_string(root.join("package.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    // `npm init` écrit un script qui échoue toujours.
    let script = (manifest.as_ref())
        .and_then(|m| m["scripts"]["test"].as_str())
        .is_some_and(|s| !s.contains("no test specified"));
    let node = named(&|n| {
        [".test.js", ".test.mjs", ".test.cjs"]
            .iter()
            .any(|end| n.ends_with(end))
    });
    if script || (manifest.is_some() && node) {
        // Les paquets ne sont pas dans la copie. Sans verrou, leurs versions seraient choisies au hasard du jour ; et s'ils
        // n'étaient pas ignorés par Git, ils noieraient la relecture. L'agent les a peut-être déjà installés.
        if !task::node_dependencies(root).is_empty() && ignores("node_modules/x") {
            let install = [
                (
                    "package-lock.json",
                    "npm",
                    &["ci", "--ignore-scripts", "--no-audit", "--no-fund"][..],
                ),
                (
                    "pnpm-lock.yaml",
                    "pnpm",
                    &["install", "--frozen-lockfile", "--ignore-scripts"],
                ),
                (
                    "yarn.lock",
                    "yarn",
                    &["install", "--frozen-lockfile", "--ignore-scripts"],
                ),
            ];
            let install = install.into_iter().find(|(lock, _, _)| has(lock));
            found.extend(install.map(|(_, program, args)| command(program, args)));
        }
        found.push(if script {
            command("npm", &["run", "test"])
        } else {
            command("node", &["--test"])
        });
    }
    if has("go.mod") {
        found.push(command("go", &["test", "./..."]));
    }
    if has("pom.xml") {
        found.push(command("mvn", &["-q", "test"]));
    }
    if has("gradlew") {
        found.push(command("./gradlew", &["test"]));
    } else if has("build.gradle") || has("build.gradle.kts") {
        found.push(command("gradle", &["test"]));
    }
    if named(&|n| n.ends_with(".py") && (n.starts_with("test_") || n.ends_with("_test.py"))) {
        found.push(command("python3", &["-m", "pytest", "-q"]));
    }
    found
}

/// Lance la commande et l'arrête, avec tout son groupe, si Kiln (`$1`) disparaît sans avoir pu le faire. D'abord poliment,
/// puis de force : un signal reçu pendant un démarrage peut se perdre.
#[cfg(not(windows))]
const LEASH: &str = r#"kiln=$1; shift
(while kill -0 "$kiln" 2>/dev/null; do sleep 1; done
 trap '' TERM; kill -TERM 0; sleep 1; kill -KILL 0) >/dev/null 2>&1 &
guard=$!
"$@"
code=$?
kill "$guard" 2>/dev/null
exit "$code""#;

/// `launch` (un programme et ses arguments), tenu par le processus `keeper`.
#[cfg(not(windows))]
fn leashed(label: &str, keeper: u32, launch: Vec<String>) -> Task {
    let mut args = vec!["-c".to_owned(), LEASH.to_owned(), "kiln".to_owned()];
    args.push(keeper.to_string());
    args.extend(launch);
    Task {
        label: label.to_owned(),
        program: "/bin/sh".into(),
        args,
        dir: None,
    }
}

fn installs(task: &Task) -> bool {
    task.args.iter().any(|a| a == "--ignore-scripts")
}

/// Le réseau des tests : une même passerelle pour toutes les commandes, qui ne redemande donc pas une adresse.
struct Net {
    gateway: Gateway,
    refused: Arc<Mutex<Vec<String>>>,
}

impl Net {
    fn open(
        hosts: &[String],
        ask: impl Fn(String) -> BoxFuture<'static, bool> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let refused = Arc::new(Mutex::new(Vec::new()));
        let (denied, seen) = (refused.clone(), refused.clone());
        let gateway = Gateway::open(
            hosts,
            move |host| {
                let (answer, denied) = (ask(host.clone()), denied.clone());
                Box::pin(async move {
                    let allowed = answer.await;
                    if !allowed {
                        denied.lock().unwrap().push(host);
                    }
                    allowed
                })
            },
            move |host| seen.lock().unwrap().push(host),
        )?;
        Ok(Self { gateway, refused })
    }
}

async fn run_all(
    copy: &Workcopy,
    net: &Net,
    commands: Vec<Task>,
    mut stopped: oneshot::Receiver<()>,
    tell: &impl Fn(String),
) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for task in commands {
        if installs(&task) && copy.dir.join("node_modules").is_dir() {
            continue;
        }
        tell(task.label.clone());
        let started = Instant::now();
        let (outcome, output) = run(copy, net, &task, &mut stopped, PATIENCE).await;
        let stop = outcome == Outcome::Stopped || (installs(&task) && outcome != Outcome::Passed);
        // Une installation réussie ne dit rien d'utile.
        if stop || !installs(&task) {
            runs.push(Run {
                command: task.label,
                outcome,
                seconds: started.elapsed().as_secs(),
                output,
            });
        }
        if stop {
            break;
        }
    }
    runs
}

/// Le programme à lancer pour `name`, s'il est installé.
#[cfg(not(windows))]
fn program(name: &str, _: &Path) -> Option<std::path::PathBuf> {
    (name.contains('/') || super::outils::on_path(name).is_some()).then(|| name.into())
}

/// Windows ne cherche que des `.exe`, et `gradlew` y est un `.bat`.
#[cfg(windows)]
fn program(name: &str, dir: &Path) -> Option<std::path::PathBuf> {
    match name {
        "./gradlew" => Some(dir.join("gradlew.bat")).filter(|p| p.is_file()),
        "python3" => super::outils::on_path(crate::platform::PYTHON),
        _ => super::outils::on_path(name),
    }
}

/// Lance `task` dans l'enclos de la copie, sans rien de l'agent : ni son programme, ni son jeton.
async fn run(
    copy: &Workcopy,
    net: &Net,
    task: &Task,
    stopped: &mut oneshot::Receiver<()>,
    patience: Duration,
) -> (Outcome, Vec<String>) {
    let name = task.program.as_str();
    let Some(program) = program(name, &copy.dir) else {
        return (Outcome::Missing(name.to_owned()), Vec::new());
    };
    // Les outils de test qui surveillent les fichiers sans fin s'en abstiennent quand `CI` est là.
    let env = BTreeMap::from([("CI".to_owned(), "1".to_owned())]);
    let mut enclosure = copy.enclosure(Vec::new());
    enclosure.door = Some(net.gateway.door());
    let launch = match enclosure.launch(&program, &task.args, &env) {
        Ok(launch) => launch,
        Err(why) => return (Outcome::Blocked(why), Vec::new()),
    };
    // Rien de secret dans cet environnement : il peut passer par les arguments.
    let (first, rest) = launch.inline();
    let first = first.to_string_lossy().into_owned();
    #[cfg(not(windows))]
    let enclosed = leashed(
        &task.label,
        std::process::id(),
        [vec![first], rest].concat(),
    );
    // Sous Windows, le relais de l'enclos veille déjà sur Kiln.
    #[cfg(windows)]
    let enclosed = Task {
        label: task.label.clone(),
        program: first,
        args: rest,
        dir: None,
    };
    let (running, mut lines) = match task::run(&enclosed, &copy.dir) {
        Ok(started) => started,
        Err(error) => return (Outcome::Blocked(error.to_string()), Vec::new()),
    };
    let mut output = std::collections::VecDeque::new();
    let limit = tokio::time::sleep(patience);
    futures::pin_mut!(limit);
    let outcome = loop {
        let halt = select(&mut *stopped, &mut limit);
        match select(lines.next(), halt).await {
            Either::Left((Some(Output::Line(line)), _)) => {
                if output.len() == LINES {
                    output.pop_front();
                }
                // Une ligne sans fin (un fichier minifié) ne remplit pas la fiche de la tâche.
                output.push_back(line.chars().take(400).collect::<String>());
            }
            Either::Left((Some(Output::Exit(Some(0))), _)) => break Outcome::Passed,
            Either::Left((Some(Output::Exit(code)), _)) => break Outcome::Failed(code),
            Either::Left((None, _)) => break Outcome::Failed(None),
            Either::Right((Either::Left(_), _)) => break Outcome::Stopped,
            Either::Right((Either::Right(_), _)) => break Outcome::TimedOut,
        }
    };
    if matches!(outcome, Outcome::Stopped | Outcome::TimedOut) {
        running.stop();
        // Qu'elle ait fini d'écrire avant qu'on remette la copie en ordre.
        let end = async { while lines.next().await.is_some() {} };
        tokio::time::timeout(Duration::from_secs(5), end).await.ok();
    }
    let mut output: Vec<String> = output.into();
    // Un échec dont la sortie du programme ne donnerait pas la cause.
    let refused = net.refused.lock().unwrap().clone();
    if outcome != Outcome::Passed && !refused.is_empty() {
        output.push(format!("Adresses refusées : {}", refused.join(", ")));
    }
    if output.iter().any(|l| l.contains("No module named pytest")) {
        return (Outcome::Missing("pytest".into()), output);
    }
    (outcome, output)
}

#[cfg(test)]
mod tests {
    use super::super::sh;
    use super::*;
    use std::path::PathBuf;

    struct Bench {
        _dir: tempfile::TempDir,
        copy: Workcopy,
    }

    fn bench(files: &[(&str, &str)]) -> Bench {
        // Dans le dossier personnel, comme le vrai : l'enclos de Linux a son propre /tmp.
        let dir = tempfile::Builder::new()
            .prefix(".kiln-controles-")
            .tempdir_in(crate::platform::home().unwrap())
            .unwrap();
        let root: PathBuf = crate::platform::canonical(dir.path())
            .unwrap()
            .join("projet");
        fs::create_dir(&root).unwrap();
        for (name, text) in files {
            fs::write(root.join(name), text).unwrap();
        }
        sh(&root, &["init", "-q"]);
        sh(&root, &["add", "."]);
        sh(&root, &["commit", "-qm", "un"]);
        let copy = Workcopy::create(&root, &dir.path().join("tache")).unwrap();
        Bench { _dir: dir, copy }
    }

    fn labels(files: &[(&str, &str)], ignored: bool) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            fs::write(dir.path().join(name), text).unwrap();
        }
        (commands(dir.path(), |_| ignored).into_iter())
            .map(|t| t.label)
            .collect()
    }

    #[test]
    fn the_project_says_how_it_is_tested() {
        let vitest = r#"{"scripts":{"test":"vitest"},"devDependencies":{"vitest":"3"}}"#;
        let install = "npm ci --ignore-scripts --no-audit --no-fund";
        let locked = [("package.json", vitest), ("package-lock.json", "{}")];
        assert_eq!(labels(&locked, true), [install, "npm run test"]);
        assert_eq!(
            labels(&locked, false),
            ["npm run test"],
            "les paquets noieraient la relecture"
        );
        let empty = r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#;
        assert!(labels(&[("package.json", empty)], true).is_empty());
        assert_eq!(
            labels(&[("package.json", empty), ("a.test.js", "")], true),
            ["node --test"]
        );
        assert_eq!(
            labels(
                &[("Cargo.toml", ""), ("go.mod", ""), ("test_a.py", "")],
                true
            ),
            [
                "cargo test --no-fail-fast",
                "go test ./...",
                "python3 -m pytest -q"
            ]
        );
        assert!(labels(&[("lisezmoi.md", "")], true).is_empty());
    }

    #[test]
    fn only_what_the_agent_added_is_reported() {
        let old = "const a = eval(x);\n";
        let b = bench(&[
            ("a.js", old),
            ("requirements.txt", "flask==1.0\nrequests==2.0\n"),
        ]);
        fs::write(
            b.copy.dir.join("a.js"),
            format!("// un\n{old}const b = eval(y);\n"),
        )
        .unwrap();
        let requirements = "flask==1.1\nrequests==2.0\nneuve==3.0\n";
        fs::write(b.copy.dir.join("requirements.txt"), requirements).unwrap();
        let (before, after) = (
            b.copy.export("HEAD").unwrap(),
            b.copy.export(&b.copy.snapshot().unwrap()).unwrap(),
        );
        let found = alerts(before.path(), after.path());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].path.as_str(), found[0].line), ("a.js", 3));

        let new = added(
            &deps::scan(before.path()),
            deps::scan(after.path()),
            |asked| {
                assert_eq!(asked.len(), 2, "seules les nouvelles sont envoyées");
                Vec::new()
            },
        );
        let shown: Vec<_> = (new.iter())
            .map(|d| (d.name.as_str(), d.version.as_str(), d.before.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [("flask", "1.1", Some("1.0")), ("neuve", "3.0", None)]
        );
    }

    #[test]
    fn a_summary_says_what_matters() {
        let mut checks = Checks::default();
        assert_eq!(checks.summary(), "pas de test trouvé");
        checks.runs.push(Run {
            command: "npm test".into(),
            outcome: Outcome::Passed,
            seconds: 1,
            output: Vec::new(),
        });
        assert!(!checks.worrying());
        checks.runs[0].outcome = Outcome::Failed(Some(1));
        checks.added.push(Added {
            ecosystem: "npm".into(),
            name: "x".into(),
            version: "1".into(),
            before: None,
            direct: true,
            flaws: vec!["Haute".into(), "Basse".into()],
        });
        assert!(checks.worrying());
        assert_eq!(
            checks.summary(),
            "tests en échec, 1 dépendance ajoutée ou changée, 2 failles connues"
        );
    }

    #[test]
    fn a_folder_pattern_counts_before_the_folder_exists() {
        let b = bench(&[(".gitignore", "node_modules/\n")]);
        assert!(b.copy.ignores("node_modules/x") && !b.copy.ignores("src/x"));
    }

    #[cfg(unix)]
    #[test]
    fn a_command_dies_with_kiln_and_keeps_its_exit_code() {
        let line = |text: &str| ["/bin/sh", "-c", text].map(str::to_owned).to_vec();
        let end = |task: &Task| {
            let (_running, lines) = task::run(task, Path::new("/")).unwrap();
            futures::executor::block_on(lines.collect::<Vec<_>>())
        };
        let me = std::process::id();
        assert_eq!(
            end(&leashed("", me, line("exit 7"))),
            [Output::Exit(Some(7))]
        );
        // Un « Kiln » déjà mort.
        let mut dead = std::process::Command::new("true").spawn().unwrap();
        dead.wait().unwrap();
        let started = Instant::now();
        assert_eq!(
            end(&leashed("", dead.id(), line("sleep 30"))),
            [Output::Exit(None)]
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn tests_run_enclosed_and_leave_nothing_behind() {
        let b = bench(&[("a.txt", "un\n")]);
        fs::write(b.copy.dir.join("a.txt"), "agent\n").unwrap();
        let snapshot = b.copy.snapshot().unwrap();
        let outside = b.copy.dir.join("../../projet/a.txt");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let net = Net::open(&[], |_| Box::pin(std::future::ready(false))).unwrap();
        let (_keep, mut stopped) = oneshot::channel();
        let mut go = |script: &str, patience: u64| {
            let task = command("sh", &["-c", script]);
            let patience = Duration::from_millis(patience);
            runtime.block_on(run(&b.copy, &net, &task, &mut stopped, patience))
        };
        let script = format!(
            "echo $CI; echo sali > a.txt; echo x > rapport.xml; cat {}",
            outside.display()
        );
        let (outcome, output) = go(&script, 20_000);
        assert!(
            matches!(outcome, Outcome::Failed(Some(_))),
            "{outcome:?} {output:?}"
        );
        assert_eq!(output[0], "1");
        assert!(
            !output.contains(&"un".to_owned()),
            "le projet n'est pas lisible"
        );
        let left = b.copy.changes_from(&snapshot).unwrap();
        assert_eq!(left.len(), 2);
        for change in &left {
            b.copy.refuse(&[(change, None)]).unwrap();
        }
        assert_eq!(
            fs::read_to_string(b.copy.dir.join("a.txt")).unwrap(),
            "agent\n"
        );
        assert!(!b.copy.dir.join("rapport.xml").exists());

        let started = Instant::now();
        assert_eq!(go("sleep 30", 300).0, Outcome::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(8));
        let absent = command("programme-absent", &[]);
        let (_keep, mut stopped) = oneshot::channel();
        let (outcome, _) = runtime.block_on(run(&b.copy, &net, &absent, &mut stopped, PATIENCE));
        assert_eq!(outcome, Outcome::Missing("programme-absent".into()));
    }
}
