//! Quels tests échouent, d'après la sortie de l'outil, et à qui la faute.
//!
//! Une même commande est lancée plusieurs fois, sur la copie et sur le code de départ de la tâche. Chaque passage donne un
//! [`Constat`], et [`judge`] les compare : un test cassé échoue à tous les passages d'un côté, et à aucun de l'autre.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::LazyLock,
};

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::testing::{Report, Status};

/// Au-delà, la fiche de la tâche n'en garde pas le nom.
const NAMES: usize = 500;
/// Un programme de test mort sans rien dire de ses tests.
const CRASH: &str = "(un programme de test s'est arrêté net)";
/// Une erreur qui empêche les tests de se lancer, rangée parmi eux.
const COMPILE: &str = "compilation : ";

/// Les échecs d'une commande, par cause.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tests {
    /// Échouent à cause de la tâche, tests ajoutés compris.
    pub broken: Vec<String>,
    pub already: Vec<String>,
    /// Échouent à un passage et réussissent à un autre, sur le même code.
    pub unstable: Vec<String>,
    /// Ne tournaient pas au départ : le code n'y compilait pas.
    pub idle: Vec<String>,
    /// Ce sont des lignes d'erreur, pas des noms : l'outil n'en donne pas que Kiln sache lire.
    pub lines: bool,
}

/// À qui un échec est dû.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blame {
    Tests(Tests),
    /// La commande n'écrit rien d'utile, mais elle passait au départ.
    Broken,
    /// Elle n'écrit rien d'utile, et ne donne pas toujours le même résultat.
    Unstable,
    /// Rien ne permet de trancher, et pourquoi.
    Unclear(String),
}

impl Blame {
    /// La tâche n'y est pour rien.
    pub fn innocent(&self) -> bool {
        match self {
            Self::Tests(tests) => tests.broken.is_empty() && tests.idle.is_empty(),
            Self::Unstable => true,
            Self::Broken | Self::Unclear(_) => false,
        }
    }

    pub fn tests(&self) -> Option<&Tests> {
        match self {
            Self::Tests(tests) => Some(tests),
            _ => None,
        }
    }

    /// La tâche est accusée : cela mérite un second passage.
    pub(super) fn accuses(&self) -> bool {
        match self {
            Self::Tests(tests) => !tests.broken.is_empty(),
            other => *other == Self::Broken,
        }
    }
}

impl Tests {
    /// Vrai si ces échecs sont tous des tests, et non des lignes ou des erreurs de compilation.
    pub fn named(&self) -> bool {
        !self.lines
            && ![&self.broken, &self.already, &self.unstable, &self.idle]
                .iter()
                .any(|names| names.iter().any(|name| name.starts_with(COMPILE)))
    }
}

/// Ce qu'un passage de la commande a donné.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Constat {
    pub passed: bool,
    names: Vec<String>,
    /// Les lignes qui ressemblent à une erreur, pour un outil que Kiln ne sait pas lire.
    lines: Vec<String>,
    /// Des tests ont tourné.
    ran: bool,
}

impl Constat {
    /// Un passage réussi, ou une commande qui n'existait pas.
    pub(super) fn good() -> Self {
        Self {
            passed: true,
            ran: true,
            ..Self::default()
        }
    }

    fn count(&self, name: &str, lines: bool) -> usize {
        if self.passed {
            return 0;
        }
        let all = if lines { &self.lines } else { &self.names };
        let wanted = key(name, lines);
        all.iter().filter(|n| key(n, lines) == wanted).count()
    }

    /// Ce test a pu tourner : ni son fichier, ni son paquet, ni le projet n'étaient hors d'état.
    fn tried(&self, name: &str, lines: bool) -> bool {
        let blocked = |whole: &String| {
            name.strip_prefix(whole.as_str()).is_some_and(|rest| {
                [" : ", " > ", " › ", "::"]
                    .iter()
                    .any(|s| rest.starts_with(s))
            })
        };
        self.passed
            || lines
            || name.starts_with(COMPILE)
            || (self.ran && !self.names.iter().any(blocked))
    }
}

/// Compare les passages sur la copie, dont le premier a échoué, avec ceux sur le code de départ.
pub(super) fn judge(now: &[Constat], start: &[Constat]) -> Blame {
    let Some(first) = now.first() else {
        return Blame::Unclear("rien à comparer".into());
    };
    let lines = first.names.is_empty();
    let failed = if lines { &first.lines } else { &first.names };
    if failed.is_empty() {
        let good = start.iter().filter(|c| c.passed).count();
        return if now.iter().any(|c| c.passed) || (1..start.len()).contains(&good) {
            Blame::Unstable
        } else if good > 0 {
            Blame::Broken
        } else {
            Blame::Unclear("la commande échouait aussi au départ, sans dire pourquoi".into())
        };
    }
    let mut tests = Tests {
        lines,
        ..Tests::default()
    };
    // Compté, et non cherché : deux tests de deux paquets peuvent porter le même nom.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for name in failed {
        let rank = seen.entry(key(name, lines)).or_default();
        *rank += 1;
        let fails = |c: &Constat| c.count(name, lines) >= *rank;
        let tried: Vec<&Constat> = start.iter().filter(|c| c.tried(name, lines)).collect();
        let before = tried.iter().filter(|c| fails(c)).count();
        let kind = if now.iter().any(|c| c.tried(name, lines) && !fails(c)) {
            &mut tests.unstable
        } else if tried.is_empty() {
            &mut tests.idle
        } else if before == 0 {
            &mut tests.broken
        } else if before == tried.len() {
            &mut tests.already
        } else {
            &mut tests.unstable
        };
        kind.push(name.clone());
    }
    Blame::Tests(tests)
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("motif valide")
}

/// Un nom sans ce qui bouge d'un passage à l'autre : la ligne d'un exemple de documentation, et pour une ligne de sortie, ses
/// positions, sa durée et son rang.
fn key(name: &str, line: bool) -> String {
    static DOC: LazyLock<Regex> = LazyLock::new(|| regex(r" \(line \d+\)$"));
    static MOVING: LazyLock<Regex> = LazyLock::new(|| {
        regex(r":\d+(:\d+)?\b|[(\[]\d+,\s?\d+[)\]]|^\d+:\d+\s+|[(\[]?\d+(\.\d+)?\s?m?s[)\]]?$")
    });
    let moving = if line { &*MOVING } else { &*DOC };
    moving.replace_all(name, "").trim().to_owned()
}

/// Les débuts de chemin à retirer. Sous Windows, Gradle écrit `C:\a\`, Node `C:/a/` et Maven `/C:/a/`.
fn roots(root: &str) -> Vec<String> {
    let root = root.strip_prefix(r"\\?\").unwrap_or(root);
    if !root.contains('\\') {
        return vec![format!("{root}/")];
    }
    let slashed = root.replace('\\', "/");
    vec![
        format!("{root}\\"),
        format!("/{slashed}/"),
        format!("{slashed}/"),
    ]
}

/// Une ligne qui a l'air de dire un échec, quel que soit l'outil.
fn suspect(line: &str) -> Option<&str> {
    static BAD: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            r"^([✘✗✖×✕] |\(fail\)|not ok |FAIL\b|(\[?ERROR\]?|[Ee]rror)\b[:\[ ]|panic: |\d+\) \S|\d+:\d+\s+error\s)|\bFAILED\b|\w*(Error|Exception)( \[\w+\])?: ",
        )
    });
    static RANK: LazyLock<Regex> = LazyLock::new(|| regex(r"^\d+\) "));
    // Les bilans : les mêmes quel que soit l'échec, ils feraient croire à deux échecs semblables.
    static TALLY: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            r"\d+ (problems?|errors?|tests?|specs?|failed|failures?)\b|^error: (test failed|could not compile|\d+ target)|BUILD FAILED|^\[ERROR\]\s*($|->|To see|Re-run|For more|Failed to execute)|Command failed|^npm ",
        )
    });
    let line = line.trim();
    // Son rang dans la liste ne dit rien.
    let bare = RANK.replace(line, "").len();
    (BAD.is_match(line) && !TALLY.is_match(line)).then(|| &line[line.len() - bare..])
}

/// Un bilan : des tests ont tourné.
fn tally(line: &str) -> bool {
    static TALLY: LazyLock<Regex> = LazyLock::new(|| {
        regex(
            r"^test result:|^(ok|FAIL)\s+\S+\s+[\d(]|Tests run: *\d|\d+ tests? completed|(^|\s)\d+ (tests? )?(passed|passing|failed|failing)\b|\d+ specs?, |^(ℹ|#) (pass|fail)\s+\d|^--- FAIL",
        )
    });
    TALLY.is_match(line.trim_start())
}

/// Une erreur de compilation de TypeScript, de Java ou de Kotlin : le fichier et le message.
fn uncompiled(line: &str) -> Option<String> {
    static KINDS: LazyLock<[Regex; 3]> = LazyLock::new(|| {
        [
            regex(r"^(\S.*?)(?:\(\d+,\d+\): |:\d+:\d+ - )error (TS\d+: .+)$"),
            regex(
                r"^(?:\[ERROR\] )?(\S+\.(?:java|kt|groovy|scala)):(?:\[\d+,\d+\]|\d+: error:) *(.+)$",
            ),
            regex(r"^e: (?:file://)?(\S+\.kts?):\d+:\d+:? *(.+)$"),
        ]
    });
    let found = KINDS.iter().find_map(|kind| kind.captures(line))?;
    Some(format!("{COMPILE}{} : {}", &found[1], &found[2]))
}

enum Tool {
    Cargo {
        report: Report,
        /// Le message d'une erreur, dont le fichier vient à la ligne suivante.
        error: Option<String>,
        /// La compilation est finie.
        running: bool,
    },
    /// Les échecs du paquet en cours : Go ne le nomme qu'après eux.
    Go(Vec<String>),
    Java,
    Python,
    Node(Node),
    Other,
}

/// Relève les échecs au fil de la sortie.
pub(super) struct Failures {
    tool: Tool,
    /// Le dossier du projet, qui n'est pas le même d'un passage à l'autre, sous toutes ses écritures.
    roots: Vec<String>,
    names: Vec<String>,
    lines: Vec<String>,
    ran: bool,
}

impl Failures {
    pub(super) fn of(program: &str, root: &Path) -> Self {
        let tool = match program {
            "cargo" => Tool::Cargo {
                report: Report::default(),
                error: None,
                running: false,
            },
            "go" => Tool::Go(Vec::new()),
            "mvn" | "gradle" | "./gradlew" => Tool::Java,
            "python3" => Tool::Python,
            "npm" | "node" => Tool::Node(Node::default()),
            _ => Tool::Other,
        };
        Self {
            tool,
            roots: roots(&root.to_string_lossy()),
            names: Vec::new(),
            lines: Vec::new(),
            ran: false,
        }
    }

    pub(super) fn feed(&mut self, line: &str) {
        let line = &(self.roots.iter()).fold(line.to_owned(), |line, root| line.replace(root, ""));
        self.ran |= tally(line);
        if self.lines.len() < NAMES {
            let line = suspect(line).map(|l| l.chars().take(200).collect());
            self.lines.extend(line);
        }
        match &mut self.tool {
            Tool::Cargo {
                report,
                error,
                running,
            } => {
                report.feed(line);
                *running |= line.starts_with("running ");
                let place = line.trim_start().strip_prefix("--> ");
                if let (Some(what), Some(place), false) = (error.take(), place, *running) {
                    let file = place.split(':').next().unwrap_or(place);
                    self.names.push(format!("{COMPILE}{file} : {what}"));
                } else if line.starts_with("error") {
                    *error = line.split_once(": ").map(|(_, what)| what.to_owned());
                }
                // 101 : des tests ont échoué, et ils ont été nommés.
                if line.contains("process didn't exit successfully")
                    && *running
                    && !line.contains("(exit status: 101)")
                    && !line.contains("(exit code: 101)")
                {
                    self.names.push(CRASH.into());
                }
            }
            Tool::Go(open) => {
                if let Some(rest) = line.trim_start().strip_prefix("--- FAIL: ") {
                    let name = rest.rsplit_once(" (").map_or(rest, |(name, _)| name);
                    open.push(name.to_owned());
                } else if let Some(rest) = line.strip_prefix("FAIL\t") {
                    let package = rest.split(['\t', ' ']).next().unwrap_or(rest);
                    let tests = std::mem::take(open);
                    // Un test échoue avec ses cas : seuls ceux-ci comptent.
                    let parent = |name: &str| {
                        (tests.iter())
                            .any(|t| t.strip_prefix(name).is_some_and(|r| r.starts_with('/')))
                    };
                    let kept = tests.iter().filter(|name| !parent(name));
                    self.names.extend(kept.map(|t| format!("{package} : {t}")));
                    if tests.is_empty() {
                        self.names.push(package.to_owned());
                    }
                }
            }
            Tool::Java => {
                // Maven, puis Gradle.
                let maven = (line.strip_prefix("[ERROR] "))
                    .filter(|l| l.contains("<<< ") && !l.starts_with("Tests run:"))
                    .and_then(|l| l.split_once("Time elapsed:"))
                    .map(|(name, _)| name.trim_end_matches([' ', '-']));
                let gradle = (line.strip_suffix(" FAILED"))
                    .filter(|l| l.contains(" > ") && !l.starts_with(['>', ' ']));
                let test = maven.or(gradle).map(|n| n.trim().to_owned());
                self.names.extend(test.or_else(|| uncompiled(line)));
            }
            Tool::Python => {
                let name = ["FAILED ", "ERROR "]
                    .iter()
                    .find_map(|p| line.strip_prefix(p))
                    .filter(|l| l.contains(".py"));
                let name = name.map(|l| l.split_once(" - ").map_or(l, |(name, _)| name));
                self.names.extend(name.map(str::to_owned));
            }
            Tool::Node(node) => {
                let name = node.feed(line);
                self.names.extend(name.or_else(|| uncompiled(line)));
            }
            Tool::Other => {}
        }
    }

    /// Le constat, une fois la sortie finie.
    pub(super) fn end(self, passed: bool) -> Constat {
        if passed {
            return Constat::good();
        }
        let (mut names, mut lines) = (self.names, self.lines);
        // Un outil répète volontiers ses échecs à la fin. Cargo, non : deux noms y sont deux tests.
        let cargo = matches!(self.tool, Tool::Cargo { .. });
        let mut seen = HashSet::new();
        names.retain(|name| seen.insert(name.clone()) || (cargo && !name.starts_with(COMPILE)));
        if let Tool::Cargo { report, .. } = &self.tool {
            let failed = report.tests.iter().filter(|t| t.status == Status::Failed);
            names.extend(failed.map(|t| t.name.clone()));
        }
        let mut seen = HashSet::new();
        lines.retain(|line| seen.insert(key(line, true)));
        names.truncate(NAMES);
        // Un test nommé a tourné, même sans bilan.
        let named = names.iter().any(|name| !name.starts_with(COMPILE));
        Constat {
            passed,
            names,
            lines,
            ran: self.ran || named,
        }
    }
}

/// Le script `test` peut lancer n'importe lequel de ces outils : `node --test`, Vitest, Jest, Mocha, AVA ou
/// Tape.
#[derive(Default)]
struct Node {
    /// Les groupes ouverts par `node --test` : retrait, nom, et vrai si un de leurs tests a échoué.
    groups: Vec<(usize, String, bool)>,
    /// `node --test` a commencé à redire ses échecs.
    ended: bool,
    /// Le fichier dont Jest donne les échecs.
    file: Option<String>,
    /// Mocha a commencé la liste de ses échecs ; le nom de celui qu'il écrit, sur plusieurs lignes.
    listing: bool,
    title: Option<Vec<String>>,
}

impl Node {
    fn feed(&mut self, line: &str) -> Option<String> {
        let text = line.trim_start();
        let indent = line.len() - text.len();
        if let Some(title) = &mut self.title {
            if text.is_empty() || title.len() > 20 {
                self.title = None;
                return None;
            }
            return self.titled(text);
        }
        // Vitest. Un fichier illisible se répète entre crochets.
        if let Some(name) = line.strip_prefix(" FAIL  ") {
            return Some(name.split(" [ ").next().unwrap_or(name).trim().to_owned());
        }
        // AVA.
        if let Some(name) = text.strip_prefix("✘ [fail]: ") {
            return Some(name.trim().to_owned());
        }
        // Jest.
        if let Some(file) = line.strip_prefix("FAIL ") {
            self.file = Some(file.split(" (").next().unwrap_or(file).trim().to_owned());
            return None;
        }
        if let (Some(file), Some(test)) = (&self.file, line.strip_prefix("  ● ")) {
            return match test {
                "Test suite failed to run" => Some(file.clone()),
                // Ce que le fichier a écrit, présenté comme un test.
                "Console" => None,
                _ => Some(format!("{file} › {test}")),
            };
        }
        // Mocha.
        if let Some(count) = text.strip_suffix(" failing") {
            self.listing = count.parse::<u32>().is_ok();
            return None;
        }
        if self.listing
            && indent == 2
            && let Some((rank, title)) = text.split_once(") ")
            && rank.parse::<u32>().is_ok()
        {
            self.title = Some(Vec::new());
            return self.titled(title);
        }
        self.node(indent, text)
    }

    /// Une ligne du titre d'un échec de Mocha, que `:` termine.
    fn titled(&mut self, text: &str) -> Option<String> {
        let title = self.title.as_mut()?;
        let Some(last) = text.strip_suffix(':') else {
            title.push(text.to_owned());
            return None;
        };
        title.push(last.to_owned());
        Some(self.title.take()?.join(" › "))
    }

    /// `node --test`, sous ses deux formes : « ▶ groupe » et « ✖ test (1.2ms) », ou TAP.
    fn node(&mut self, indent: usize, text: &str) -> Option<String> {
        self.ended |= text == "✖ failing tests:";
        if self.ended {
            return None;
        }
        let timed = |t: &str| {
            let (name, time) = t.rsplit_once(" (")?;
            time.ends_with("ms)").then(|| name.to_owned())
        };
        if let Some(name) = (text.strip_prefix("▶ ")).or(text.strip_prefix("# Subtest: ")) {
            self.groups.retain(|(at, ..)| *at < indent);
            self.groups.push((indent, name.to_owned(), false));
            return None;
        }
        let failed = match text.strip_prefix("✖ ") {
            Some(rest) => timed(rest),
            None => (text.strip_prefix("not ok "))
                .and_then(|rest| rest.split_once(' '))
                .map(|(_, name)| name.strip_prefix("- ").unwrap_or(name).to_owned()),
        }?;
        self.groups.retain(|(at, ..)| *at <= indent);
        // Un groupe échoue avec ses tests : seuls ceux-ci comptent.
        if let Some((_, _, true)) = self.groups.pop_if(|(at, ..)| *at == indent) {
            return None;
        }
        let mut path: Vec<&str> = Vec::new();
        for (_, name, inside) in &mut self.groups {
            *inside = true;
            path.push(name);
        }
        path.push(&failed);
        Some(path.join(" › "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(program: &str, output: &str) -> Constat {
        let mut failures = Failures::of(program, Path::new("/copie"));
        output.lines().for_each(|line| failures.feed(line));
        failures.end(false)
    }

    /// Des extraits de vraies sorties.
    #[test]
    fn every_tool_names_its_failures() {
        let cases: [(&str, &str, &[&str]); 16] = [
            (
                "cargo",
                "test deux ... ok\ntest un ... FAILED\n\nfailures:\n\n---- un stdout ----\ntest faux ... FAILED\n\nfailures:\n    un\n\ntest result: FAILED. 1 passed; 1 failed\nerror: test failed, to rerun pass `--lib`\ntest src/lib.rs - a (line 1) ... FAILED",
                &["un", "src/lib.rs - a (line 1)"],
            ),
            (
                "cargo",
                "running 1 test\ntest un ... ok\n  process didn't exit successfully: `/x/a-1` (signal: 11, SIGSEGV: invalid memory reference)",
                &[CRASH],
            ),
            (
                "go",
                "--- FAIL: TestUn (0.00s)\n    --- FAIL: TestUn/sous_cas (0.00s)\n        a_test.go:3: non\nFAIL\nFAIL\ta\t0.267s\nok  \tb\t0.1s\nFAIL\tc [build failed]\nFAIL",
                &["a : TestUn/sous_cas", "c"],
            ),
            (
                "mvn",
                "[ERROR] Tests run: 2, Failures: 1, Errors: 0, Skipped: 0, Time elapsed: 0.018 s <<< FAILURE! -- in a.ATest\n[ERROR] a.ATest.un -- Time elapsed: 0.004 s <<< FAILURE!\n[ERROR] deux(a.ATest)  Time elapsed: 0 s  <<< ERROR!",
                &["a.ATest.un", "deux(a.ATest)"],
            ),
            (
                "./gradlew",
                "> Task :test FAILED\n\nATest > un FAILED\n    java.lang.AssertionError at ATest.java:3\n2 tests completed, 1 failed\nBUILD FAILED in 3s",
                &["ATest > un"],
            ),
            (
                "python3",
                "E   assert 2 == 1\nFAILED test_a.py::test_un[2] - assert 2 == 1\nERROR test_b.py\n1 failed, 2 passed in 0.01s",
                &["test_a.py::test_un[2]", "test_b.py"],
            ),
            (
                "node",
                "✔ réussit (0.2ms)\n✖ additionne : deux (0.3ms)\n▶ groupe\n  ✖ dedans (0.05ms)\n✖ groupe (0.4ms)\nℹ fail 2\n\n✖ failing tests:\n\ntest at a.test.mjs:2:28\n✖ additionne : deux (0.3ms)",
                &["additionne : deux", "groupe › dedans"],
            ),
            (
                "node",
                "TAP version 13\n# Subtest: réussit\nok 1 - réussit\n# Subtest: seul\nnot ok 2 - seul\n  ---\n# Subtest: groupe\n    # Subtest: dedans\n    not ok 1 - dedans\n    1..1\nnot ok 3 - groupe\n",
                &["seul", "groupe › dedans"],
            ),
            (
                "npm",
                " ❯ v/a.test.mjs (2 tests | 1 failed) 4ms\n     × additionne 3ms\n FAIL  v/b.test.mjs [ v/b.test.mjs ]\nError: x\n FAIL  v/a.test.mjs > groupe > additionne\n",
                &["v/b.test.mjs", "v/a.test.mjs > groupe > additionne"],
            ),
            (
                "npm",
                "FAIL j/b.test.js (5.2 s)\n  ● Test suite failed to run\n\nFAIL j/a.test.js\n  ● Console\n\n  ● groupe › additionne\n\nSummary of all failing tests\nFAIL j/a.test.js\n  ● groupe › additionne\n",
                &["j/b.test.js", "j/a.test.js › groupe › additionne"],
            ),
            (
                "npm",
                "\n  ✘ [fail]: additionne\n  ✔ ok\n  ─\n\n  1 test failed",
                &["additionne"],
            ),
            (
                "npm",
                "TAP version 13\n# additionne\nnot ok 1 somme\n# fail  1",
                &["somme"],
            ),
            (
                "npm",
                "t.ts(1,7): error TS2322: Type 'string'.\nu.ts:3:4 - error TS1: non",
                &[
                    "compilation : t.ts : TS2322: Type 'string'.",
                    "compilation : u.ts : TS1: non",
                ],
            ),
            (
                "cargo",
                "error[E0425]: cannot find function `absent` in this scope\n --> src/lib.rs:1:14\n  |\nerror: could not compile `a` (lib) due to 2 previous errors",
                &["compilation : src/lib.rs : cannot find function `absent` in this scope"],
            ),
            (
                "mvn",
                "[ERROR] COMPILATION ERROR : \n[ERROR] /copie/src/ATest.java:[2,33] cannot find symbol\n[ERROR] Failed to execute goal x: Compilation failure\n[ERROR] /copie/src/ATest.java:[2,33] cannot find symbol",
                &["compilation : src/ATest.java : cannot find symbol"],
            ),
            (
                "gradle",
                "> Task :compileTestJava FAILED\n/copie/ATest.java:2: error: cannot find symbol\n1 error",
                &["compilation : ATest.java : cannot find symbol"],
            ),
        ];
        for (program, output, wanted) in cases {
            assert_eq!(read(program, output).names, wanted, "{program}\n{output}");
        }
        let mocha = "  1) racine\n  groupe\n    ✔ ok\n      2) additionne\n\n  1 passing (3ms)\n  2 failing\n\n  1) racine:\n     Error: non\n\n  2) groupe\n       sous\n         additionne:\n\n      AssertionError: 1 == 2\n";
        assert_eq!(
            read("npm", mocha).names,
            ["racine", "groupe › sous › additionne"]
        );
        // ESLint, lancé par le même script, compte ses erreurs avec le même signe.
        assert!(
            read("npm", "✖ 3 problems (3 errors, 0 warnings)")
                .names
                .is_empty()
        );
    }

    #[test]
    fn other_tools_are_read_by_their_error_lines() {
        let jasmine = "Randomized with seed 83744\nStarted\n.F\n\nFailures:\n1) groupe additionne\n  Message:\n2 specs, 1 failure\nFinished in 0.002 seconds";
        let found = read("npm", jasmine);
        assert_eq!(found.lines, ["groupe additionne"]);
        assert!(found.ran && found.names.is_empty());
        let lint = read(
            "npm",
            "l.js\n  1:1  error  'foo' is not defined  no-undef\n\n✖ 1 problem (1 error, 0 warnings)",
        );
        assert_eq!(lint.lines, ["1:1  error  'foo' is not defined  no-undef"]);
        assert!(!lint.ran);
        // Le rang et la place changent, pas l'échec.
        let before = read("npm", "7) groupe additionne\n8) autre\n 1 failure");
        let Blame::Tests(tests) = judge(&[found], &[before]) else {
            panic!()
        };
        assert!(tests.lines && !tests.named());
        assert_eq!(tests.already.len(), 1);
        assert_eq!(
            key("12:3  error  x (0.31 ms)", true),
            key("9:1  error  x (2 ms)", true)
        );
        // La valeur, elle, compte.
        let said = |n: u8| read("npm", &format!("AssertionError [ERR]: {n} == 2"));
        assert!(judge(&[said(1)], &[said(1)]).innocent());
        assert!(judge(&[said(1)], &[said(3)]).accuses());
    }

    /// La même erreur dans la copie et au départ, sous chaque écriture d'un chemin de Windows.
    #[test]
    fn a_project_is_recognised_wherever_it_is() {
        let seen = |root: &str, line: &str| {
            let mut failures = Failures::of("mvn", Path::new(root));
            failures.feed(line);
            failures.end(false)
        };
        let error = "src/A.java:[2,33] cannot find symbol";
        for (copy, start) in [
            (
                format!("[ERROR] /C:/t 1/copie/{error}"),
                format!("[ERROR] /C:/t 1/depart/copie/{error}"),
            ),
            (
                r"C:\t 1\copie\A.java:2: error: non".to_owned(),
                r"C:\t 1\depart\copie\A.java:7: error: non".to_owned(),
            ),
        ] {
            for prefix in ["", r"\\?\"] {
                let now = seen(&format!(r"{prefix}C:\t 1\copie"), &copy);
                let before = seen(&format!(r"{prefix}C:\t 1\depart\copie"), &start);
                assert_eq!(now.names.len(), 1, "{now:?}");
                assert!(judge(&[now], &[before]).innocent(), "{copy}");
            }
        }
    }

    fn cargo(names: &[&str]) -> Constat {
        let lines: Vec<_> = names
            .iter()
            .map(|n| format!("test {n} ... FAILED"))
            .collect();
        read(
            "cargo",
            &format!("{}\ntest result: FAILED.", lines.join("\n")),
        )
    }

    #[test]
    fn failures_are_told_apart() {
        // Deux paquets ont un test `a` : un seul échouait. L'exemple a changé de ligne.
        let found = judge(
            &[cargo(&["a", "a", "b", "src/lib.rs - f (line 9)"])],
            &[cargo(&["a", "src/lib.rs - f (line 4)", "réparé"])],
        );
        let tests = found.tests().unwrap();
        assert_eq!(tests.broken, ["a", "b"]);
        assert_eq!(tests.already, ["a", "src/lib.rs - f (line 9)"]);
        assert!(!found.innocent() && found.accuses() && tests.named());
        assert!(judge(&[cargo(&["a"])], &[cargo(&["a", "b"])]).innocent());
    }

    #[test]
    fn an_unstable_test_accuses_nobody() {
        let (good, a, ab) = (Constat::good(), cargo(&["a"]), cargo(&["a", "b"]));
        // `b` réussit au second passage ; `a` a échoué une fois au départ.
        let found = judge(&[ab.clone(), a.clone()], &[good.clone(), a.clone()]);
        assert_eq!(found.tests().unwrap().unstable, ["a", "b"]);
        assert!(found.innocent() && !found.accuses());
        let found = judge(&[ab.clone(), ab], &[a.clone(), a]);
        assert_eq!(found.tests().unwrap().broken, ["b"]);
        // Une commande muette, elle aussi.
        let mute = || read("node", "");
        assert_eq!(judge(&[mute()], std::slice::from_ref(&good)), Blame::Broken);
        assert_eq!(
            judge(&[mute(), good.clone()], std::slice::from_ref(&good)),
            Blame::Unstable
        );
        assert_eq!(judge(&[mute()], &[good, mute()]), Blame::Unstable);
        assert!(matches!(judge(&[mute()], &[mute()]), Blame::Unclear(_)));
    }

    #[test]
    fn a_start_that_did_not_build_is_said() {
        let error = |what: &str| read("cargo", &format!("error[E1]: {what}\n --> src/a.rs:1:1"));
        // Le départ ne compilait pas : rien n'y tournait, et la tâche n'a donc rien cassé.
        let found = judge(&[cargo(&["a"])], &[error("x")]);
        assert_eq!(found.tests().unwrap().idle, ["a"]);
        assert!(!found.innocent() && !found.accuses());
        // La même erreur, une nouvelle, ou un code que la tâche empêche de compiler.
        assert!(judge(&[error("x")], &[error("x")]).innocent());
        assert!(judge(&[error("y")], &[error("x")]).accuses());
        let found = judge(&[error("y")], &[cargo(&["a"])]);
        assert!(found.accuses() && !found.tests().unwrap().named());
        // Un seul paquet, ou un seul fichier, était hors d'état.
        let go = |text: &str| read("go", text);
        let before = go("FAIL\tc [build failed]\nok  \tb\t0.1s");
        let now = go("--- FAIL: T (0.0s)\nFAIL\tc\t0.1s\n--- FAIL: U (0.0s)\nFAIL\tb\t0.1s");
        let found = judge(&[now], &[before]);
        let tests = found.tests().unwrap();
        assert_eq!(
            (&tests.idle[..], &tests.broken[..]),
            (&["c : T".to_owned()][..], &["b : U".to_owned()][..])
        );
    }
}
