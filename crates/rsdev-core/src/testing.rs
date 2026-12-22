//! Les tests du projet : lire la sortie de `cargo test` et retrouver un test dans le code.

use std::path::Path;

use crate::task::{self, Task};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Passed,
    Failed,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// Chemin Rust complet, comme `geometry::tests::area`.
    pub name: String,
    pub status: Status,
    /// Ce que le test a écrit avant d'échouer.
    pub output: Vec<String>,
}

impl Test {
    /// Le module et le nom court.
    pub fn split(&self) -> (&str, &str) {
        self.name.rsplit_once("::").unwrap_or(("", &self.name))
    }

    /// Fichier, ligne et colonne (à partir de 1) où le test a échoué.
    pub fn failure_location(&self) -> Option<(&str, u32, u32)> {
        self.output
            .iter()
            .filter(|line| line.contains("panicked at"))
            .find_map(|line| task::location(line))
    }
}

/// Lit la sortie ligne à ligne.
#[derive(Debug, Default)]
pub struct Report {
    pub tests: Vec<Test>,
    /// Rang du test dont on lit la sortie d'échec.
    capturing: Option<usize>,
}

impl Report {
    /// Rend vrai si la ligne a changé les résultats.
    pub fn feed(&mut self, line: &str) -> bool {
        if let Some(name) = line
            .strip_prefix("---- ")
            .and_then(|l| l.strip_suffix(" stdout ----"))
        {
            self.capturing = self
                .tests
                .iter()
                .rposition(|t| t.name == name && t.status == Status::Failed);
            return false;
        }
        if line == "failures:" || line.starts_with("test result:") {
            self.capturing = None;
            return false;
        }
        if let Some(ix) = self.capturing {
            self.tests[ix].output.push(line.to_owned());
            return true;
        }
        let Some((name, outcome)) = line
            .strip_prefix("test ")
            .and_then(|l| l.rsplit_once(" ... "))
        else {
            return false;
        };
        let status = match outcome.split([',', ' ']).next() {
            Some("ok") => Status::Passed,
            Some("FAILED") => Status::Failed,
            Some("ignored") => Status::Ignored,
            _ => return false,
        };
        // `#[should_panic]` ajoute un suffixe au nom affiché.
        let name = name.strip_suffix(" - should panic").unwrap_or(name);
        self.tests.push(Test {
            name: name.to_owned(),
            status,
            output: Vec::new(),
        });
        true
    }

    pub fn count(&self, status: Status) -> usize {
        self.tests.iter().filter(|t| t.status == status).count()
    }
}

/// `cargo test`, limité à `filter` s'il est donné.
pub fn command(filter: &[&str]) -> Task {
    let mut args = vec!["test", "--no-fail-fast"];
    if !filter.is_empty() {
        args.push("--");
        args.extend(filter);
    }
    Task {
        dir: None,
        label: format!("cargo {}", args.join(" ")),
        program: "cargo".into(),
        args: args.into_iter().map(String::from).collect(),
    }
}

/// Le nom du test `#[test]` qui contient la ligne `line` (à partir de 0).
pub fn test_at(text: &str, line: usize) -> Option<&str> {
    let lines: Vec<&str> = text.lines().collect();
    let last = line.min(lines.len().checked_sub(1)?);
    // La fonction la plus proche au-dessus du curseur, ou juste en dessous de son attribut.
    let start = (0..=last)
        .rev()
        .find(|&i| function_name(lines[i]).is_some())
        .into_iter()
        .chain((last..lines.len().min(last + 4)).find(|&i| function_name(lines[i]).is_some()))
        .find(|&i| has_test_attribute(&lines[..i]))?;
    function_name(lines[start])
}

fn external(program: &str, args: Vec<String>) -> Task {
    Task {
        dir: None,
        label: format!("{program} {}", args.join(" ")),
        program: program.into(),
        args,
    }
}

/// Échappe ce qui compterait dans une expression régulière : Vitest, Jest et Mocha filtrent par expression.
fn escape_regex(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.*+?()[]{}|/".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Le test Python qui contient la ligne : `(classe éventuelle, fonction)`. Une fonction `test_…` ou `async def test_…`.
fn python_test(lines: &[&str], line: usize) -> Option<(Option<String>, String)> {
    let last = line.min(lines.len().checked_sub(1)?);
    let (at, name) = (0..=last).rev().find_map(|i| {
        let rest = lines[i]
            .trim_start()
            .strip_prefix("async ")
            .unwrap_or(lines[i].trim_start());
        let name = rest.strip_prefix("def ")?;
        let end = name.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        name[..end]
            .starts_with("test")
            .then(|| (i, name[..end].to_owned()))
    })?;
    // La classe qui l'entoure : la première `class` au-dessus, d'une indentation moindre.
    let class = (0..at).rev().find_map(|i| {
        let l = lines[i];
        let name = l.trim_start().strip_prefix("class ")?;
        let end = name.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        (indent(l) < indent(lines[at])).then(|| name[..end].to_owned())
    });
    Some((class, name))
}

/// Le projet de `angular.json` dont les tests passent par Vitest et qui contient ce fichier. Vitest seul ne saurait pas les
/// lancer : c'est `ng test` qui compile les composants et connaît les alias du projet.
pub(crate) fn angular_project(root: &Path, relative: &str) -> Option<String> {
    let text = std::fs::read_to_string(root.join("angular.json")).ok()?;
    let config: serde_json::Value = serde_json::from_str(&text).ok()?;
    let folder = |project: &serde_json::Value| {
        project["root"]
            .as_str()
            .unwrap_or_default()
            .trim_matches('/')
            .to_owned()
    };
    config["projects"]
        .as_object()?
        .iter()
        .filter(|(_, project)| {
            let test = ["architect", "targets"]
                .iter()
                .map(|key| &project[*key]["test"])
                .find(|test| test.is_object());
            let inside = folder(project);
            test.is_some_and(|test| {
                test["builder"]
                    .as_str()
                    .is_some_and(|b| b.ends_with(":unit-test"))
                    && test["options"]["runner"] != "karma"
            }) && (inside.is_empty() || relative.starts_with(&format!("{inside}/")))
        })
        .max_by_key(|(_, project)| folder(project).len())
        .map(|(name, _)| name.clone())
}

/// La configuration de Jest qu'un script de `package.json` donne aux tests de bout en bout (`test:e2e` dans un projet NestJS) :
/// celle du projet ne les connaît pas.
pub(crate) fn jest_config(root: &Path, relative: &str) -> Option<String> {
    if !relative.rsplit('/').next()?.contains("e2e") {
        return None;
    }
    let text = std::fs::read_to_string(root.join("package.json")).ok()?;
    let package: serde_json::Value = serde_json::from_str(&text).ok()?;
    package["scripts"]
        .as_object()?
        .values()
        .find_map(|script| {
            let words: Vec<&str> = script.as_str()?.split_whitespace().collect();
            words.iter().find(|word| word.contains("jest"))?;
            words.iter().enumerate().find_map(|(i, word)| match *word {
                "--config" | "-c" => words.get(i + 1).copied(),
                _ => word.strip_prefix("--config="),
            })
        })
        .map(|config| format!("--config={}", config.trim_matches(['"', '\''])))
}

/// Les arguments de `ng` qui lancent une fois un fichier de test, ou l'un de ses tests.
pub(crate) fn angular_arguments(
    project: String,
    relative: &str,
    title: Option<&str>,
) -> Vec<String> {
    let mut args = vec![
        "test".into(),
        project,
        "--no-watch".into(),
        "--no-coverage".into(),
        format!("--include={relative}"),
    ];
    args.extend(title.map(|title| format!("--filter={}", escape_regex(title))));
    args
}

/// Ce qu'il faut lancer pour déboguer avec Vitest, Jest ou Mocha le test où se trouve la ligne `line`, ou tout le fichier s'il n'y en a pas :
/// le dossier du projet, et la demande faite à l'adaptateur de Node. `None` si ce fichier n'est pas un de leurs tests.
pub fn debug_request(
    root: &Path,
    path: &Path,
    text: &str,
    line: usize,
) -> Option<Result<(std::path::PathBuf, serde_json::Value), String>> {
    let extension = path.extension()?.to_str()?;
    let project = task::language_project(root, path);
    let relative = crate::platform::slashed(path.strip_prefix(&project).ok()?);
    let javascript = ["js", "mjs", "cjs", "ts", "mts", "cts", "jsx", "tsx"];
    if !javascript.contains(&extension) || !task::is_javascript_test(&relative) {
        return None;
    }
    let dependencies = task::node_dependencies(&project);
    let runner = ["vitest", "react-scripts", "jest", "mocha"]
        .into_iter()
        .find(|name| dependencies.iter().any(|d| d == name))?;
    let title = javascript_test(&text.lines().collect::<Vec<_>>(), line);
    // Un paquet d'un monorepo trouve souvent ses outils plus haut.
    let tool = |name: &str| {
        project
            .ancestors()
            .map(|dir| dir.join("node_modules").join(name))
            .find(|p| p.is_file())
            .ok_or_else(|| format!("node_modules/{name} manque : installez les paquets du projet"))
    };
    let angular = (runner == "vitest")
        .then(|| angular_project(&project, &relative))
        .flatten();
    let pattern = title.as_deref().map(escape_regex);
    let ng = angular.is_some();
    let filter = |option: &str| {
        pattern
            .iter()
            .flat_map(|p| [option.to_owned(), p.clone()])
            .collect::<Vec<_>>()
    };
    // Un seul processus à déboguer, sans couverture, et qui peut rester arrêté aussi longtemps qu'on veut.
    let (program, args, options) = match (runner, angular) {
        (_, Some(name)) => {
            let mut args = angular_arguments(name, &relative, title.as_deref());
            args.push("--debug".into());
            (tool("@angular/cli/bin/ng.js"), args, vec![])
        }
        ("vitest", None) => {
            let mut args = vec!["run".to_owned(), relative];
            args.extend(filter("-t"));
            args.extend(
                [
                    "--no-file-parallelism",
                    "--coverage.enabled=false",
                    "--testTimeout=0",
                    "--hookTimeout=0",
                ]
                .map(str::to_owned),
            );
            (tool("vitest/vitest.mjs"), args, vec![])
        }
        ("jest" | "react-scripts", _) => {
            let mut args = vec!["--runTestsByPath".to_owned(), relative.clone()];
            args.extend(filter("-t"));
            // Jest n'a pas de délai infini : le plus long qu'accepte `setTimeout`.
            args.extend(
                [
                    "--runInBand",
                    "--coverage=false",
                    "--testTimeout=2147483647",
                ]
                .map(str::to_owned),
            );
            if runner == "jest" {
                args.extend(jest_config(&project, &relative));
                (tool("jest/bin/jest.js"), args, vec!["--inspect-brk=0"])
            } else {
                // Ce qui précède `test` va au processus où `react-scripts` lance Jest.
                let first = ["--inspect-brk=0", "test", "--watchAll=false"].map(str::to_owned);
                args.splice(0..0, first);
                (tool("react-scripts/bin/react-scripts.js"), args, vec![])
            }
        }
        // Mocha donne `--inspect-brk` au processus qu'il lance pour ses tests.
        _ => {
            let mut args = ["--inspect-brk=0", "--timeout", "0"]
                .map(str::to_owned)
                .to_vec();
            args.push(relative);
            args.extend(filter("--grep"));
            (
                tool("mocha/bin/mocha.js").or_else(|_| tool("mocha/bin/mocha")),
                args,
                vec![],
            )
        }
    };
    let request = program.map(|program| {
        serde_json::json!({"test": true, "program": program, "args": args, "options": options, "cwd": project,
            // Vitest accepte un port, qu'il donne au navigateur où il fait tourner le test.
            "port": runner == "vitest" && !ng})
    });
    Some(request.map(|request| (project, request)))
}

/// Le titre du test `it("…")` ou `test("…")` le plus proche au-dessus de la ligne, ou sur elle. Aucun pour un test
/// répété (`it.each`), dont les titres ne sont connus qu'à l'exécution.
fn javascript_test(lines: &[&str], line: usize) -> Option<String> {
    let last = line.min(lines.len().checked_sub(1)?);
    let start = (0..=last).rev().find(|i| {
        let l = lines[*i].trim_start();
        ["it", "test"].iter().any(|k| {
            l.strip_prefix(k)
                .is_some_and(|rest| rest.starts_with(['.', '(', ' ']))
        })
    })?;
    if lines[start]
        .split('(')
        .next()
        .is_some_and(|call| call.contains(".each"))
    {
        return None;
    }
    (0..=start).rev().find_map(|i| {
        let l = lines[i].trim_start();
        let rest = ["it", "test"].iter().find_map(|k| l.strip_prefix(k))?;
        // `it.only(`, `test.skip(`, `it.concurrent(` : un modificateur éventuel avant la parenthèse.
        let rest = rest.trim_start_matches(|c: char| c == '.' || c.is_alphabetic());
        let rest = rest.trim_start().strip_prefix('(')?.trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))?;
        let title = &rest[1..];
        Some(title[..title.find(quote)?].to_owned())
    })
}

/// `func TestXxx(` le plus proche au-dessus de la ligne, ou juste en dessous.
fn go_test(lines: &[&str], line: usize) -> Option<String> {
    let last = line.min(lines.len().checked_sub(1)?);
    let name = |l: &str| {
        let rest = l.strip_prefix("func Test")?;
        let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
        Some(format!("Test{}", &rest[..end]))
    };
    (0..=last)
        .rev()
        .find_map(|i| name(lines[i]))
        .or_else(|| (last..lines.len().min(last + 3)).find_map(|i| name(lines[i])))
}

/// La méthode Java annotée `@Test` qui contient la ligne : on s'arrête à la première déclaration de méthode au-dessus,
/// annotée ou non, pour ne pas prendre le test d'une méthode voisine.
fn java_test(lines: &[&str], line: usize) -> Option<String> {
    let last = line.min(lines.len().checked_sub(1)?);
    let (at, name) = (0..=last).rev().find_map(|i| {
        let l = lines[i].trim_start();
        // Une déclaration : un mot avant `(`, sur une ligne qui n'est ni une annotation ni un appel (`=`, `.`).
        let before = l.split('(').next()?;
        if l.starts_with('@') || !l.contains('(') || before.contains(['=', '.']) {
            return None;
        }
        let words: Vec<&str> = before.split_whitespace().collect();
        let name = *words.last()?;
        let declared = words.len() >= 2
            && !["if", "for", "while", "switch", "return", "new", "catch"].contains(&words[0]);
        (declared && name.chars().all(|c| c.is_alphanumeric() || c == '_'))
            .then(|| (i, name.to_owned()))
    })?;
    lines[..at]
        .iter()
        .rev()
        .map(|a| a.trim())
        .take_while(|a| a.starts_with('@') || a.is_empty())
        .any(|a| a.starts_with("@Test") || a.starts_with("@ParameterizedTest"))
        .then_some(name)
}

/// La commande qui lance seul le test où se trouve la ligne `line` (à partir de 0) du fichier `path`, avec l'outil
/// du projet ; `None` si le fichier n'est pas un test reconnu. Rust passe par `test_at` et `cargo test`.
pub fn single(root: &Path, path: &Path, text: &str, line: usize) -> Option<Task> {
    let relative = crate::platform::slashed(path.strip_prefix(root).ok()?);
    let lines: Vec<&str> = text.lines().collect();
    match path.extension()?.to_str()? {
        "py" => {
            let (class, name) = python_test(&lines, line)?;
            let uses_pytest = [
                "pytest.ini",
                "conftest.py",
                "tox.ini",
                "setup.cfg",
                "pyproject.toml",
            ]
            .iter()
            .any(|f| {
                root.join(f).is_file()
                    && (*f != "pyproject.toml" && *f != "setup.cfg" && *f != "tox.ini"
                        || std::fs::read_to_string(root.join(f))
                            .is_ok_and(|t| t.contains("pytest")))
            }) || std::fs::read_to_string(root.join("requirements.txt"))
                .is_ok_and(|t| t.contains("pytest"));
            if uses_pytest {
                let target = match class {
                    Some(class) => format!("{relative}::{class}::{name}"),
                    None => format!("{relative}::{name}"),
                };
                Some(external(
                    crate::platform::PYTHON,
                    vec!["-m".into(), "pytest".into(), target, "-v".into()],
                ))
            } else {
                // unittest veut un nom de module pointé.
                let module = relative.trim_end_matches(".py").replace('/', ".");
                let target = match class {
                    Some(class) => format!("{module}.{class}.{name}"),
                    None => format!("{module}.{name}"),
                };
                Some(external(
                    crate::platform::PYTHON,
                    vec!["-m".into(), "unittest".into(), "-v".into(), target],
                ))
            }
        }
        "go" if relative.ends_with("_test.go") => {
            let name = go_test(&lines, line)?;
            let package = Path::new(&relative)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|p| !p.is_empty())
                .map_or_else(|| ".".to_owned(), |p| format!("./{p}"));
            Some(external(
                "go",
                vec![
                    "test".into(),
                    package,
                    "-run".into(),
                    format!("^{name}$"),
                    "-v".into(),
                ],
            ))
        }
        "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "jsx" | "tsx" => {
            let title = javascript_test(&lines, line)?;
            let dependencies = task::node_dependencies(root);
            let has = |name: &str| dependencies.iter().any(|d| d == name);
            let pattern = escape_regex(&title);
            Some(
                if let Some(project) = has("vitest")
                    .then(|| angular_project(root, &relative))
                    .flatten()
                {
                    let mut args = vec!["ng".into()];
                    args.extend(angular_arguments(project, &relative, Some(&title)));
                    external("npx", args)
                } else if has("vitest") {
                    external(
                        "npx",
                        vec![
                            "vitest".into(),
                            "run".into(),
                            relative,
                            "-t".into(),
                            pattern,
                        ],
                    )
                } else if has("react-scripts") {
                    let mut args: Vec<String> = ["react-scripts", "test", "--watchAll=false"]
                        .map(str::to_owned)
                        .to_vec();
                    args.extend([relative, "-t".into(), pattern]);
                    external("npx", args)
                } else if has("jest") {
                    let config = jest_config(root, &relative);
                    let mut args = vec!["jest".into(), relative, "-t".into(), pattern];
                    args.extend(config);
                    external("npx", args)
                } else if has("mocha") {
                    external(
                        "npx",
                        vec!["mocha".into(), relative, "--grep".into(), pattern],
                    )
                } else {
                    external(
                        "node",
                        vec![
                            "--test".into(),
                            "--test-name-pattern".into(),
                            pattern,
                            relative,
                        ],
                    )
                },
            )
        }
        "java" => {
            let method = java_test(&lines, line)?;
            let class = path.file_stem()?.to_str()?;
            if root.join("pom.xml").is_file() {
                Some(external(
                    "mvn",
                    vec!["test".into(), format!("-Dtest={class}#{method}")],
                ))
            } else if root.join("gradlew").is_file() {
                Some(external(
                    "./gradlew",
                    vec!["test".into(), "--tests".into(), format!("{class}.{method}")],
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn function_name(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    for prefix in ["pub ", "pub(crate) ", "pub(super) ", "async ", "unsafe "] {
        rest = rest.strip_prefix(prefix).unwrap_or(rest);
    }
    let rest = rest.strip_prefix("fn ")?;
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    (end > 0).then(|| &rest[..end])
}

fn has_test_attribute(above: &[&str]) -> bool {
    above
        .iter()
        .rev()
        .map(|l| l.trim())
        .take_while(|l| l.starts_with("#[") || l.starts_with("//"))
        .any(|l| {
            let name = l.trim_start_matches("#[").split(['(', ']']).next();
            name.is_some_and(|n| n == "test" || n.ends_with("::test"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_results_and_failure_output() {
        let mut report = Report::default();
        for line in [
            "running 3 tests",
            "test a::ok ... ok",
            "test a::bad ... FAILED",
            "test a::later ... ignored, lent",
            "",
            "failures:",
            "",
            "---- a::bad stdout ----",
            "thread 'a::bad' panicked at src/a.rs:4:9:",
            "assertion failed",
            "",
            "failures:",
            "    a::bad",
            "test result: FAILED. 1 passed; 1 failed",
        ] {
            report.feed(line);
        }
        assert_eq!(report.count(Status::Passed), 1);
        assert_eq!(report.count(Status::Ignored), 1);
        let bad = &report.tests[1];
        assert_eq!(bad.split(), ("a", "bad"));
        assert_eq!(bad.failure_location(), Some(("src/a.rs", 4, 9)));
        assert!(bad.output.contains(&"assertion failed".to_owned()));
    }

    #[test]
    fn finds_the_test_around_a_line() {
        let code = "fn helper() {}\n\n#[test]\n// note\nfn first() {\n    helper();\n}\n\n#[gpui::test]\nasync fn second(cx: &mut X) {}\n";
        assert_eq!(test_at(code, 5), Some("first"));
        assert_eq!(test_at(code, 2), Some("first"));
        assert_eq!(test_at(code, 9), Some("second"));
        assert_eq!(test_at(code, 0), None);
    }

    fn project(files: &[(&str, &str)]) -> std::path::PathBuf {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "kiln-single-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, content) in files {
            let file = dir.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
        dir
    }

    fn line_of(text: &str, needle: &str) -> usize {
        text.lines().position(|l| l.contains(needle)).unwrap()
    }

    #[test]
    fn a_python_test_runs_alone_with_pytest_or_unittest() {
        let code = "import x\n\nclass TestMath:\n    def helper(self):\n        pass\n\n    def test_add(self):\n        assert x.add(1, 2) == 3\n\ndef test_free():\n    assert True\n";
        let with_pytest = project(&[("tests/test_m.py", code), ("pytest.ini", "")]);
        let path = with_pytest.join("tests/test_m.py");
        let task = single(&with_pytest, &path, code, line_of(code, "assert x.add")).unwrap();
        assert_eq!(task.program, crate::platform::PYTHON);
        assert_eq!(
            task.args,
            ["-m", "pytest", "tests/test_m.py::TestMath::test_add", "-v"]
        );
        let free = single(&with_pytest, &path, code, line_of(code, "assert True")).unwrap();
        assert_eq!(free.args[2], "tests/test_m.py::test_free");
        let plain = project(&[("tests/test_m.py", code)]);
        let task = single(
            &plain,
            &plain.join("tests/test_m.py"),
            code,
            line_of(code, "assert x.add"),
        )
        .unwrap();
        assert_eq!(
            task.args,
            ["-m", "unittest", "-v", "tests.test_m.TestMath.test_add"]
        );
        // Hors d'un test.
        assert!(single(&plain, &plain.join("tests/test_m.py"), code, 0).is_none());
    }

    #[test]
    fn a_go_test_runs_alone_in_its_package() {
        let code = "package calc\n\nimport \"testing\"\n\nfunc TestAdd(t *testing.T) {\n\tif Add(1, 2) != 3 {\n\t\tt.Fatal(\"x\")\n\t}\n}\n";
        let dir = project(&[("calc/calc_test.go", code)]);
        let task = single(
            &dir,
            &dir.join("calc/calc_test.go"),
            code,
            line_of(code, "t.Fatal"),
        )
        .unwrap();
        assert_eq!(task.program, "go");
        assert_eq!(task.args, ["test", "./calc", "-run", "^TestAdd$", "-v"]);
        // Un fichier qui n'est pas `_test.go`.
        assert!(single(&dir, &dir.join("calc/calc.go"), code, 5).is_none());
    }

    #[test]
    fn a_javascript_test_runs_alone_with_the_projects_tool() {
        let code = "describe('maths', () => {\n  it('additionne (1+1)', () => {\n    expect(1 + 1).toBe(2)\n  })\n})\n";
        let at = line_of(code, "expect");
        let vitest = project(&[
            ("src/a.test.ts", code),
            ("package.json", r#"{"devDependencies":{"vitest":"1"}}"#),
        ]);
        let task = single(&vitest, &vitest.join("src/a.test.ts"), code, at).unwrap();
        assert_eq!(task.program, "npx");
        assert_eq!(
            task.args,
            [
                "vitest",
                "run",
                "src/a.test.ts",
                "-t",
                "additionne \\(1\\+1\\)"
            ]
        );
        let jest = project(&[
            ("a.test.js", code),
            ("package.json", r#"{"dependencies":{"jest":"1"}}"#),
        ]);
        assert_eq!(
            single(&jest, &jest.join("a.test.js"), code, at)
                .unwrap()
                .args[0],
            "jest"
        );
        let node = project(&[("a.test.js", code)]);
        let task = single(&node, &node.join("a.test.js"), code, at).unwrap();
        assert_eq!(task.program, "node");
        assert_eq!(task.args[..2], ["--test", "--test-name-pattern"]);
        assert_eq!(task.args.last().map(String::as_str), Some("a.test.js"));
        // Angular compile ses tests lui-même.
        let angular = project(&[
            ("projects/site/src/a.spec.ts", code),
            ("package.json", r#"{"devDependencies":{"vitest":"5"}}"#),
            (
                "angular.json",
                r#"{"projects":{"autre":{"root":"","architect":{"test":{"builder":"@angular/build:karma"}}},
                    "site":{"root":"projects/site","architect":{"test":{"builder":"@angular/build:unit-test"}}}}}"#,
            ),
            ("node_modules/@angular/cli/bin/ng.js", ""),
        ]);
        let spec = angular.join("projects/site/src/a.spec.ts");
        let task = single(&angular, &spec, code, at).unwrap();
        assert_eq!(
            task.args,
            [
                "ng",
                "test",
                "site",
                "--no-watch",
                "--no-coverage",
                "--include=projects/site/src/a.spec.ts",
                "--filter=additionne \\(1\\+1\\)"
            ]
        );
        let (dir, request) = super::debug_request(&angular, &spec, code, at)
            .unwrap()
            .unwrap();
        assert_eq!(dir, angular);
        assert_eq!(request["args"][6], "--debug");
        // Hors d'un test, tout le fichier ; sans l'outil installé, la raison.
        let whole = super::debug_request(&vitest, &vitest.join("src/a.test.ts"), "", 0).unwrap();
        assert!(whole.unwrap_err().contains("vitest.mjs"));
        std::fs::create_dir_all(jest.join("node_modules/jest/bin")).unwrap();
        std::fs::write(jest.join("node_modules/jest/bin/jest.js"), "").unwrap();
        let (_, request) = super::debug_request(&jest, &jest.join("a.test.js"), code, at)
            .unwrap()
            .unwrap();
        assert_eq!(request["options"][0], "--inspect-brk=0");
        assert_eq!(request["args"][3], "additionne \\(1\\+1\\)");
        // Les tests de bout en bout de NestJS ont leur configuration, et `react-scripts` son propre Jest.
        let nest = project(&[
            ("test/app.e2e-spec.ts", code),
            (
                "package.json",
                r#"{"scripts":{"test":"jest","test:e2e":"jest --config ./test/jest-e2e.json"},"devDependencies":{"jest":"30"}}"#,
            ),
            ("node_modules/jest/bin/jest.js", ""),
        ]);
        let spec = nest.join("test/app.e2e-spec.ts");
        let task = single(&nest, &spec, code, at).unwrap();
        assert_eq!(task.args[4], "--config=./test/jest-e2e.json");
        let (_, request) = super::debug_request(&nest, &spec, code, at)
            .unwrap()
            .unwrap();
        let args = request["args"].as_array().unwrap();
        assert_eq!(args.last().unwrap(), "--config=./test/jest-e2e.json");
        let react = project(&[
            ("src/a.test.js", code),
            ("package.json", r#"{"dependencies":{"react-scripts":"5"}}"#),
            ("node_modules/react-scripts/bin/react-scripts.js", ""),
        ]);
        let spec = react.join("src/a.test.js");
        let task = single(&react, &spec, code, at).unwrap();
        assert_eq!(
            task.args[..3],
            ["react-scripts", "test", "--watchAll=false"]
        );
        let (_, request) = super::debug_request(&react, &spec, code, at)
            .unwrap()
            .unwrap();
        assert_eq!(request["args"][0], "--inspect-brk=0");
        assert!(super::debug_request(&node, &node.join("a.test.js"), code, at).is_none());
        // Les titres d'un test répété ne se devinent pas, et ce n'est pas celui d'au-dessus.
        let each = "it('un', () => {})\nit.each([1, 2])('vaut %i', () => {\n  ici\n})\n";
        assert!(single(&node, &node.join("a.test.js"), each, 2).is_none());
        // `it.only(` est reconnu aussi.
        let only = "it.only(\"seul\", () => {})\n";
        assert!(single(&node, &node.join("a.test.js"), only, 0).is_some());
    }

    #[test]
    fn a_java_test_runs_alone_with_maven_or_gradle() {
        let code = "class CalcTest {\n    @Test\n    void adds() {\n        assertEquals(3, 1 + 2);\n    }\n\n    void helper() {\n    }\n}\n";
        let maven = project(&[
            ("src/test/java/CalcTest.java", code),
            ("pom.xml", "<project/>"),
        ]);
        let path = maven.join("src/test/java/CalcTest.java");
        let task = single(&maven, &path, code, line_of(code, "assertEquals")).unwrap();
        assert_eq!(
            (task.program.as_str(), task.args.as_slice()),
            (
                "mvn",
                ["test".to_owned(), "-Dtest=CalcTest#adds".to_owned()].as_slice()
            )
        );
        // Une méthode sans `@Test` n'est pas un test.
        assert!(single(&maven, &path, code, line_of(code, "void helper") + 1).is_none());
        let gradle = project(&[("src/test/java/CalcTest.java", code), ("gradlew", "")]);
        let task = single(
            &gradle,
            &gradle.join("src/test/java/CalcTest.java"),
            code,
            line_of(code, "assertEquals"),
        )
        .unwrap();
        assert_eq!(task.args, ["test", "--tests", "CalcTest.adds"]);
        let none = project(&[("CalcTest.java", code)]);
        assert!(single(&none, &none.join("CalcTest.java"), code, 3).is_none());
    }
}
