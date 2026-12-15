//! Les commandes du projet (Cargo, scripts npm) et leur exécution.

#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::{
    fs,
    io::{self, BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

/// Une commande proposée pour un projet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub label: String,
    pub program: String,
    pub args: Vec<String>,
}

impl Task {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            label: format!("{program} {}", args.join(" ")),
            program: program.into(),
            args: args.iter().map(|a| (*a).into()).collect(),
        }
    }
}

/// Les commandes que le contenu de `root` permet de lancer.
pub fn detect(root: &Path) -> Vec<Task> {
    let mut tasks = Vec::new();
    if root.join("Cargo.toml").is_file() {
        for command in ["run", "test", "check", "clippy"] {
            tasks.push(Task::new("cargo", &[command]));
        }
        tasks.push(Task::new("cargo", &["build", "--release"]));
    }
    if let Ok(text) = fs::read_to_string(root.join("package.json"))
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(scripts) = json.get("scripts").and_then(|s| s.as_object())
    {
        tasks.extend(scripts.keys().map(|name| Task::new("npm", &["run", name])));
    }
    if root.join("go.mod").is_file() {
        tasks.push(Task::new("go", &["run", "."]));
        tasks.push(Task::new("go", &["test", "./..."]));
    }
    if root.join("pom.xml").is_file() {
        for phase in ["compile", "test", "package"] {
            tasks.push(Task::new("mvn", &[phase]));
        }
    }
    if root.join("gradlew").is_file() {
        for name in ["build", "test"] {
            tasks.push(Task::new("./gradlew", &[name]));
        }
    }
    if let Ok(text) = fs::read_to_string(root.join("Makefile")) {
        tasks.extend(make_targets(&text).iter().map(|t| Task::new("make", &[t])));
    }
    tasks
}

/// Ce que Node sait faire du fichier JavaScript ou TypeScript ouvert : l'exécuter, et s'il s'agit d'un test, le lancer
/// avec l'outil du projet (Vitest, Jest ou Mocha d'après `package.json`, sinon `node --test`).
pub fn javascript_file(root: &Path, path: &Path) -> Vec<Task> {
    let Ok(relative) = path.strip_prefix(root) else {
        return Vec::new();
    };
    let relative = relative.to_string_lossy().into_owned();
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if !matches!(extension, "js" | "mjs" | "cjs" | "ts" | "mts" | "cts") {
        return Vec::new();
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let is_test = name.contains(".test.")
        || name.contains(".spec.")
        || relative.split('/').any(|part| part == "__tests__");
    let mut tasks = vec![Task::new("node", &[&relative])];
    if is_test {
        let dependencies = fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .map(|json| {
                ["dependencies", "devDependencies"]
                    .iter()
                    .filter_map(|key| json.get(*key)?.as_object())
                    .flat_map(|map| map.keys().cloned().collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let has = |name: &str| dependencies.iter().any(|d| d == name);
        tasks.push(if has("vitest") {
            Task::new("npx", &["vitest", "run", &relative])
        } else if has("jest") {
            Task::new("npx", &["jest", &relative])
        } else if has("mocha") {
            Task::new("npx", &["mocha", &relative])
        } else {
            Task::new("node", &["--test", &relative])
        });
    }
    tasks
}

/// Les cibles écrites en toutes lettres d'un Makefile.
fn make_targets(text: &str) -> Vec<&str> {
    let mut targets = Vec::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        // `nom := valeur` est une variable ; une cible commence par une lettre ou un chiffre.
        let plain = name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        if plain && !rest.starts_with(['=', ':']) && !targets.contains(&name) {
            targets.push(name);
        }
    }
    targets
}

#[derive(Debug, PartialEq, Eq)]
pub enum Output {
    Line(String),
    /// Code de sortie ; `None` si la commande a été interrompue par un signal.
    Exit(Option<i32>),
}

/// Une commande en cours. La libérer l'arrête, avec tous ses processus fils.
pub struct Running {
    group: i32,
    finished: Arc<AtomicBool>,
}

impl Running {
    pub fn stop(&self) {
        if !self.finished.load(Ordering::SeqCst) {
            #[cfg(unix)]
            // SAFETY: `killpg` ne fait qu'envoyer un signal au groupe créé pour cette commande.
            unsafe {
                libc::killpg(self.group, libc::SIGTERM)
            };
            // Windows n'a pas de groupe de processus : `taskkill /T` arrête aussi les fils.
            #[cfg(windows)]
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &self.group.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

fn pump(
    stream: impl Read + Send + 'static,
    sender: UnboundedSender<Output>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = strip_ansi(String::from_utf8_lossy(&line).trim_end_matches(['\n', '\r']));
            if sender.unbounded_send(Output::Line(text)).is_err() {
                break;
            }
            line.clear();
        }
    })
}

/// Retire les séquences de couleur des terminaux.
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
        } else if chars.next() == Some('[') {
            chars.find(|c| c.is_ascii_alphabetic());
        }
    }
    out
}

/// Le premier emplacement `fichier:ligne:colonne` d'une ligne de sortie (lignes et colonnes à partir de 1).
pub fn location(line: &str) -> Option<(&str, u32, u32)> {
    line.split_whitespace().find_map(|word| {
        let word = word
            .trim_start_matches('(')
            .trim_end_matches([':', ')', ',']);
        let mut parts = word.rsplitn(3, ':');
        let column = parts.next()?.parse().ok()?;
        let row = parts.next()?.parse().ok()?;
        let path = parts.next()?;
        path.contains('.').then_some((path, row, column))
    })
}

pub fn run(task: &Task, dir: &Path) -> io::Result<(Running, UnboundedReceiver<Output>)> {
    let mut command = Command::new(&task.program);
    command
        .args(&task.args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn()?;
    let (sender, receiver) = unbounded();
    let pumps = [
        child.stdout.take().map(|s| pump(s, sender.clone())),
        child.stderr.take().map(|s| pump(s, sender.clone())),
    ];
    let finished = Arc::new(AtomicBool::new(false));
    let running = Running {
        group: child.id() as i32,
        finished: finished.clone(),
    };
    thread::spawn(move || {
        for pump in pumps.into_iter().flatten() {
            pump.join().ok();
        }
        let code = child.wait().ok().and_then(|s| s.code());
        finished.store(true, Ordering::SeqCst);
        sender.unbounded_send(Output::Exit(code)).ok();
    });
    Ok((running, receiver))
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{StreamExt, executor::block_on};

    #[test]
    fn a_javascript_file_runs_and_its_tests_use_the_project_runner() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let labels = |file: &str| {
            javascript_file(root, &root.join(file))
                .into_iter()
                .map(|t| t.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("src/app.js"), ["node src/app.js"]);
        assert!(labels("notes.md").is_empty());
        assert_eq!(
            labels("src/app.test.js"),
            ["node src/app.test.js", "node --test src/app.test.js"]
        );
        fs::write(
            root.join("package.json"),
            r#"{"devDependencies": {"vitest": "^3"}}"#,
        )
        .unwrap();
        assert_eq!(
            labels("a/__tests__/x.ts")[1],
            "npx vitest run a/__tests__/x.ts"
        );
        fs::write(
            root.join("package.json"),
            r#"{"dependencies": {"jest": "1"}}"#,
        )
        .unwrap();
        assert_eq!(labels("x.spec.mjs")[1], "npx jest x.spec.mjs");
        fs::write(
            root.join("package.json"),
            r#"{"devDependencies": {"mocha": "1"}}"#,
        )
        .unwrap();
        assert_eq!(labels("x.test.cjs")[1], "npx mocha x.test.cjs");
        assert!(javascript_file(root, Path::new("/ailleurs/x.js")).is_empty());
    }

    #[test]
    fn detects_cargo_and_npm_scripts() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Cargo.toml"), "").unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"scripts":{"build":"ng build"}}"#,
        )
        .unwrap();
        let labels: Vec<_> = detect(dir.path()).into_iter().map(|t| t.label).collect();
        assert_eq!(
            labels,
            [
                "cargo run",
                "cargo test",
                "cargo check",
                "cargo clippy",
                "cargo build --release",
                "npm run build"
            ]
        );
    }

    #[test]
    fn reads_makefile_targets_but_not_variables() {
        let text = "CC := gcc\n.PHONY: all\nall: build\n\techo a:b\nbuild:\n%.o: %.c\nURL ::= x\n";
        assert_eq!(make_targets(text), ["all", "build"]);
    }

    #[test]
    fn finds_compiler_locations() {
        assert_eq!(
            location("  --> src/main.rs:12:5"),
            Some(("src/main.rs", 12, 5))
        );
        assert_eq!(
            location("thread panicked at src/a.rs:3:9:"),
            Some(("src/a.rs", 3, 9))
        );
        assert_eq!(location("Finished in 0:01:02"), None);
    }

    #[test]
    fn streams_output_then_the_exit_code() {
        let task = Task::new("sh", &["-c", "printf '\\033[31mrouge\\033[0m\\n'; exit 3"]);
        let (_running, output) = run(&task, Path::new("/")).unwrap();
        let output: Vec<_> = block_on(output.collect());
        assert_eq!(
            output,
            [Output::Line("rouge".into()), Output::Exit(Some(3))]
        );
    }

    #[test]
    fn stopping_ends_the_whole_process_group() {
        let task = Task::new("sh", &["-c", "sleep 30 & wait"]);
        let (running, output) = run(&task, Path::new("/")).unwrap();
        running.stop();
        let output: Vec<_> = block_on(output.collect());
        assert_eq!(output, [Output::Exit(None)]);
    }
}
