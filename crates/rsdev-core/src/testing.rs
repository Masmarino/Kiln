//! Les tests du projet : lire la sortie de `cargo test` et retrouver un test dans le code.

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
}
