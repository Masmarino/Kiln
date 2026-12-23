//! Les contrôles d'une tâche finie, avant qu'on la relise : ce que l'audit trouve de nouveau, les dépendances ajoutées et
//! leurs failles connues, et les tests du projet.
//!
//! L'audit compare deux instantanés (la référence et la copie), sortis du suivi : il lit ce qui sera montré. Les tests sont du
//! code que l'agent a pu écrire : ils tournent dans le même enclos que lui, et ce qu'ils laissent derrière eux est effacé.
//! Une commande qui échoue est relancée sur le code de départ, pour savoir ce que la tâche a cassé.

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

use super::{
    Request, Workcopy, depart,
    echecs::{Blame, Constat, Failures},
    passerelle::Gateway,
    relecture::Kind,
};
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
pub(super) const PATIENCE: Duration = Duration::from_secs(20 * 60);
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
    /// À qui son échec est dû.
    #[serde(default)]
    pub blame: Option<Blame>,
}

impl Run {
    /// Échoue, mais seulement pour des tests qui échouaient déjà.
    pub fn innocent(&self) -> bool {
        self.blame.as_ref().is_some_and(Blame::innocent)
    }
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
            || (self.runs.iter())
                .any(|r| !matches!(r.outcome, Outcome::Passed | Outcome::Stopped) && !r.innocent())
    }

    /// Une ligne pour la relecture.
    pub fn summary(&self) -> String {
        let many = |count: usize, one: &str, more: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {more}")),
        };
        let blames = || self.runs.iter().filter_map(|r| r.blame.as_ref());
        let accused = || {
            blames()
                .filter_map(Blame::tests)
                .filter(|t| !t.broken.is_empty())
        };
        let count = accused().map(|t| t.broken.len()).sum();
        let broken = if accused().all(|t| t.named()) {
            many(
                count,
                "test cassé par la tâche",
                "tests cassés par la tâche",
            )
        } else {
            many(count, "échec dû à la tâche", "échecs dus à la tâche")
        };
        let mut bad = self.runs.iter().filter(|r| r.outcome != Outcome::Passed);
        let worst = bad.clone().find(|r| !r.innocent()).or_else(|| bad.next());
        let tests = match worst {
            _ if self.runs.is_empty() => "pas de test trouvé",
            None => "tests réussis",
            Some(run) => match run.outcome {
                Outcome::Failed(_) => match &run.blame {
                    Some(Blame::Broken) => "tests cassés par la tâche",
                    Some(Blame::Tests(t)) if run.innocent() && !t.already.is_empty() => {
                        "tests en échec, comme au départ"
                    }
                    Some(_) if run.innocent() => "tests instables",
                    _ => "tests en échec",
                },
                Outcome::Stopped => "tests arrêtés",
                Outcome::TimedOut => "tests trop longs",
                _ => "tests non lancés",
            },
        };
        let flaws = self.added.iter().map(|d| d.flaws.len()).sum();
        [
            broken.or(Some(tests.to_owned())),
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
    /// Ce qui est déjà trouvé. La comparaison avec le code de départ continue, et peut être arrêtée sans rien perdre.
    Found(Box<Checks>),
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
        let show = |checks: &Checks| {
            send.unbounded_send(Signal::Found(Box::new(checks.clone())))
                .ok();
        };
        if let Err(error) = check(&copy, &mut checks, stopped, &tell, &show, net) {
            checks.error.get_or_insert(error);
        }
        send.unbounded_send(Signal::Done(Box::new(checks))).ok();
    });
    Checking { signals, stop }
}

fn check(
    copy: &Workcopy,
    checks: &mut Checks,
    mut stopped: oneshot::Receiver<()>,
    tell: &impl Fn(String),
    show: &impl Fn(&Checks),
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
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let (runs, found) = run_all(copy, &net, commands, &mut stopped, tell).await;
            checks.runs = runs;
            let compared = depart::Comparison {
                copy,
                snapshot: &snapshot,
                net: &net,
                stopped: &mut stopped,
                since: None,
            };
            compared.blame(checks, found, tell, show).await
        })?;
    restore(copy, &snapshot)
}

/// Des tests écrivent (instantanés, rapports, verrous) : la relecture ne montre que le travail de l'agent.
pub(super) fn restore(copy: &Workcopy, snapshot: &str) -> Result<(), String> {
    for change in copy.changes_from(snapshot)? {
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
pub(super) fn commands(root: &Path, ignores: impl Fn(&str) -> bool) -> Vec<Task> {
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

pub(super) fn installs(task: &Task) -> bool {
    task.args.iter().any(|a| a == "--ignore-scripts")
}

/// Le réseau des tests : une même passerelle pour toutes les commandes, qui ne redemande donc pas une adresse.
pub(super) struct Net {
    gateway: Gateway,
    pub(super) refused: Arc<Mutex<Vec<String>>>,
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
    stopped: &mut oneshot::Receiver<()>,
    tell: &impl Fn(String),
) -> (Vec<Run>, Vec<Constat>) {
    let (mut runs, mut failures) = (Vec::new(), Vec::new());
    for task in commands {
        if installs(&task) && copy.dir.join("node_modules").is_dir() {
            continue;
        }
        tell(task.label.clone());
        let started = Instant::now();
        let (outcome, output, failed) = run(copy, net, &task, stopped, PATIENCE).await;
        let stop = outcome == Outcome::Stopped || (installs(&task) && outcome != Outcome::Passed);
        // Une installation réussie ne dit rien d'utile.
        if stop || !installs(&task) {
            runs.push(Run {
                command: task.label,
                outcome,
                seconds: started.elapsed().as_secs(),
                output,
                blame: None,
            });
            failures.push(failed);
        }
        if stop {
            break;
        }
    }
    (runs, failures)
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
pub(super) async fn run(
    copy: &Workcopy,
    net: &Net,
    task: &Task,
    stopped: &mut oneshot::Receiver<()>,
    patience: Duration,
) -> (Outcome, Vec<String>, Constat) {
    let name = task.program.as_str();
    let mut failures = Failures::of(name, &copy.dir);
    let Some(program) = program(name, &copy.dir) else {
        return (
            Outcome::Missing(name.to_owned()),
            Vec::new(),
            Constat::default(),
        );
    };
    // Les outils de test qui surveillent les fichiers sans fin s'en abstiennent quand `CI` est là.
    let env = BTreeMap::from([("CI".to_owned(), "1".to_owned())]);
    let mut enclosure = copy.enclosure(Vec::new());
    enclosure.door = Some(net.gateway.door());
    let launch = match enclosure.launch(&program, &task.args, &env) {
        Ok(launch) => launch,
        Err(why) => return (Outcome::Blocked(why), Vec::new(), Constat::default()),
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
        Err(error) => {
            return (
                Outcome::Blocked(error.to_string()),
                Vec::new(),
                Constat::default(),
            );
        }
    };
    let mut output = std::collections::VecDeque::new();
    let limit = tokio::time::sleep(patience);
    futures::pin_mut!(limit);
    let outcome = loop {
        let halt = select(&mut *stopped, &mut limit);
        match select(lines.next(), halt).await {
            Either::Left((Some(Output::Line(line)), _)) => {
                failures.feed(&line);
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
        return (
            Outcome::Missing("pytest".into()),
            output,
            Constat::default(),
        );
    }
    let found = failures.end(outcome == Outcome::Passed);
    (outcome, output, found)
}

#[cfg(test)]
mod tests {
    use super::super::{echecs::Tests, sh};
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
            #[cfg(unix)]
            if text.starts_with("#!") {
                use std::os::unix::fs::PermissionsExt as _;
                fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o755)).unwrap();
            }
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
            blame: None,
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
        checks.added.clear();
        let mut say = |blame| {
            checks.runs[0].blame = Some(blame);
            (checks.summary(), checks.worrying())
        };
        let a = || vec!["a".to_owned()];
        let tests = |broken, already, unstable| {
            Blame::Tests(Tests {
                broken,
                already,
                unstable,
                ..Tests::default()
            })
        };
        let none = Vec::new;
        for (blame, said, worrying) in [
            (Blame::Broken, "tests cassés par la tâche", true),
            (tests(a(), a(), a()), "1 test cassé par la tâche", true),
            (
                tests(none(), a(), a()),
                "tests en échec, comme au départ",
                false,
            ),
            (tests(none(), none(), a()), "tests instables", false),
            (Blame::Unstable, "tests instables", false),
            (Blame::Unclear("x".into()), "tests en échec", true),
            (
                tests(vec!["compilation : a".into()], none(), none()),
                "1 échec dû à la tâche",
                true,
            ),
        ] {
            assert_eq!(say(blame), (said.to_owned(), worrying));
        }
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
        let (outcome, output, _) = go(&script, 20_000);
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
        let (outcome, ..) = runtime.block_on(run(&b.copy, &net, &absent, &mut stopped, PATIENCE));
        assert_eq!(outcome, Outcome::Missing("programme-absent".into()));
    }

    /// Un projet dont « a » échoue déjà : la tâche casse « b » et ajoute « c », qui échoue aussi. Un faux Gradle : aucun outil à
    /// installer. Windows a le sien, dans `enclos_windows.rs`.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn what_the_task_broke_is_told_from_what_already_failed() {
        let gradle = "#!/bin/sh\ncode=0; while read name good; do [ $good = oui ] || { echo \"T > $name FAILED\"; code=1; }; done < essais.txt\n[ -e target/cache ] && [ -e ../depart ] && echo 'T > emprunt FAILED'; exit $code\n";
        let b = bench(&[
            ("gradlew", gradle),
            (".gitignore", "target/\n"),
            ("essais.txt", "a non\nb oui\n"),
        ]);
        let tests = b.copy.dir.join("essais.txt");
        fs::create_dir(b.copy.dir.join("target")).unwrap();
        fs::write(b.copy.dir.join("target/cache"), "").unwrap();
        let go = || {
            let (_keep, stopped) = oneshot::channel();
            let mut checks = Checks::default();
            let net = || Net::open(&[], |_| Box::pin(std::future::ready(false)));
            check(&b.copy, &mut checks, stopped, &|_| (), &|_| (), net).unwrap();
            assert_eq!(checks.runs.len(), 1, "{checks:?}");
            checks
        };
        let checks = go();
        assert!(
            checks.runs[0].innocent() && !checks.worrying(),
            "{checks:?}"
        );

        let after = "a non\nb non\nc non\n";
        fs::write(&tests, after).unwrap();
        let blame = go().runs[0].blame.clone().unwrap();
        let found = blame.tests().unwrap();
        assert_eq!(found.broken, ["T > b", "T > c"], "{blame:?}");
        assert_eq!(found.already, ["T > a"]);
        // La copie est rendue telle quelle.
        assert_eq!(fs::read_to_string(&tests).unwrap(), after);
        assert!(b.copy.dir.join("target/cache").is_file());
        assert!(!b.copy.dir.join("../depart").exists());

        // Même après une reprise : le départ reste celui de la tâche.
        let change = b.copy.changes().unwrap().remove(0);
        let root = b.copy.dir.join("../../projet");
        b.copy.take(&root, &[(&change, None)], false).unwrap();
        assert_eq!(go().runs[0].blame, Some(blame));
    }

    /// Cargo confond deux copies d'un même projet qui partagent leur `target` : il relancerait les tests de l'autre.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn cargo_never_mixes_the_two_codes() {
        if super::super::outils::on_path("cargo").is_none() {
            return;
        }
        let code = |b: u8| {
            format!(
                "#[test]\nfn a() {{ assert_eq!(1, 2); }}\n#[test]\nfn b() {{ assert_eq!(1, {b}); }}\n"
            )
        };
        let b = bench(&[
            (
                "Cargo.toml",
                "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n[lib]\npath=\"x.rs\"\n",
            ),
            (".gitignore", "target\nCargo.lock\n"),
            ("x.rs", &code(1)),
        ]);
        fs::write(b.copy.dir.join("x.rs"), code(3)).unwrap();
        for _ in 0..2 {
            let (_keep, stopped) = oneshot::channel();
            let mut checks = Checks::default();
            let net = || Net::open(&[], |_| Box::pin(std::future::ready(false)));
            check(&b.copy, &mut checks, stopped, &|_| (), &|_| (), net).unwrap();
            let blame = checks.runs[0].blame.as_ref().unwrap();
            let found = blame.tests().unwrap();
            assert_eq!(
                (&found.broken[..], &found.already[..]),
                (&["b".to_owned()][..], &["a".to_owned()][..]),
                "{checks:#?}"
            );
        }
        assert!(!b.copy.dir.join("../depart-target").exists());
    }

    /// Un test qui réussit une fois sur deux, puis un départ hors d'état.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn an_unstable_test_is_replayed_until_it_shows() {
        // Le fichier ignoré `tour` survit d'un passage à l'autre dans la copie : le test y échoue aux passages impairs.
        let gradle = "#!/bin/sh\n. ./essai.sh\n";
        let b = bench(&[
            ("gradlew", gradle),
            (".gitignore", "tour\n"),
            ("essai.sh", "exit 0\n"),
        ]);
        let go = |script: &str| {
            fs::write(b.copy.dir.join("essai.sh"), script).unwrap();
            let (_keep, stopped) = oneshot::channel();
            let (mut checks, shown) = (Checks::default(), std::cell::RefCell::new(Vec::new()));
            let net = || Net::open(&[], |_| Box::pin(std::future::ready(false)));
            let show = |c: &Checks| shown.borrow_mut().push(c.runs[0].blame.clone());
            check(&b.copy, &mut checks, stopped, &|_| (), &show, net).unwrap();
            (checks.runs[0].blame.clone().unwrap(), shown.into_inner())
        };
        let flaky = "echo x >> tour; [ $(($(wc -l < tour) % 2)) = 0 ] && exit 0\necho 'T > a FAILED'; exit 1\n";
        let (blame, shown) = go(flaky);
        assert_eq!(blame.tests().unwrap().unstable, ["T > a"], "{blame:?}");
        // Montré tout de suite, puis accusé, puis disculpé.
        assert_eq!(shown[0], None);
        assert!(shown[1].as_ref().unwrap().accuses());
        let (blame, _) = go("echo 'T > a FAILED'; exit 1\n");
        assert_eq!(blame.tests().unwrap().broken, ["T > a"]);
        // Le départ n'est pas rejoué à chaque contrôle : ses résultats sont gardés.
        let kept = fs::read_to_string(b.copy.dir.join("../depart.json")).unwrap();
        assert_eq!(kept.matches("\"passed\":true").count(), depart::REPLAYS + 1);
    }
}
