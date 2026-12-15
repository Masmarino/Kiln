//! Les serveurs de langage que Kiln sait lancer, et où les trouver.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[derive(Debug, PartialEq)]
pub struct Spec {
    /// Le nom montré à l'utilisateur, qui identifie aussi le serveur.
    pub name: &'static str,
    pub program: &'static str,
    pub args: &'static [&'static str],
    /// Les extensions prises en charge, avec l'identifiant de langage à annoncer.
    pub languages: &'static [(&'static str, &'static str)],
    /// Un fichier que le dossier doit contenir pour que le serveur ait un sens.
    pub marker: Option<&'static str>,
    /// Comment l'obtenir s'il manque.
    pub install: &'static str,
}

pub static SERVERS: &[Spec] = &[
    Spec {
        name: "rust-analyzer",
        program: "rust-analyzer",
        args: &[],
        languages: &[("rs", "rust")],
        marker: Some("Cargo.toml"),
        install: "rustup component add rust-analyzer",
    },
    Spec {
        name: "typescript",
        program: "typescript-language-server",
        args: &["--stdio"],
        languages: &[
            ("ts", "typescript"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("tsx", "typescriptreact"),
            ("js", "javascript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
            ("jsx", "javascriptreact"),
        ],
        marker: None,
        install: "npm install -g typescript-language-server typescript@5",
    },
    // Les modèles d'un projet Angular (`angular.json`) : liaisons, `@if`, composants, pipes.
    Spec {
        name: "angular",
        program: "ngserver",
        args: &["--stdio"],
        languages: &[("html", "html")],
        marker: Some("angular.json"),
        install: "npm install -g @angular/language-server",
    },
    Spec {
        name: "jdtls",
        program: "jdtls",
        args: &[],
        languages: &[("java", "java")],
        marker: None,
        install: "brew install jdtls",
    },
    Spec {
        name: "gopls",
        program: "gopls",
        args: &[],
        languages: &[("go", "go")],
        marker: None,
        install: "go install golang.org/x/tools/gopls@latest",
    },
    Spec {
        name: "pyright",
        program: "pyright-langserver",
        args: &["--stdio"],
        languages: &[("py", "python")],
        marker: None,
        install: "npm install -g pyright",
    },
    Spec {
        name: "clangd",
        program: "clangd",
        args: &[],
        languages: &[
            ("c", "c"),
            ("h", "c"),
            ("cpp", "cpp"),
            ("cc", "cpp"),
            ("hpp", "cpp"),
        ],
        marker: None,
        install: "xcode-select --install",
    },
    Spec {
        name: "sourcekit-lsp",
        program: "sourcekit-lsp",
        args: &[],
        languages: &[("swift", "swift")],
        marker: None,
        install: "xcode-select --install",
    },
];

/// Le serveur d'un fichier, et l'identifiant de son langage.
pub fn server_for(path: &Path) -> Option<(&'static Spec, &'static str)> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    SERVERS.iter().find_map(|spec| {
        let (_, language) = spec.languages.iter().find(|(e, _)| *e == extension)?;
        Some((spec, *language))
    })
}

/// Vrai si le programme répond : le relais de rustup existe même quand le composant manque.
fn works(program: &Path) -> bool {
    Command::new(program)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Les dossiers où chercher : le `PATH`, puis les emplacements usuels, qu'une application
/// lancée depuis le Finder n'a pas dans son `PATH`.
/// Un programme du poste, cherché dans le `PATH` puis aux endroits habituels (nvm, Homebrew…).
pub fn find_program(name: &str) -> Option<PathBuf> {
    directories()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn directories() -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = env::var_os("PATH")
        .map(|path| env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        directories.push(home.join(".cargo/bin"));
        directories.push(home.join("go/bin"));
        directories.extend(sorted(&home.join(".nvm/versions/node"), "v", "bin"));
        directories.extend(sorted(
            &home.join(".vscode/extensions"),
            "rust-lang.rust-analyzer-",
            "server",
        ));
    }
    directories.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    directories
}

/// Les sous-dossiers `child` des entrées commençant par `prefix`, la plus récente d'abord.
fn sorted(parent: &Path, prefix: &str, child: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut found: Vec<(Vec<u64>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with(prefix))
        .map(|e| {
            // Par numéros et non par texte : 0.3.10 vient après 0.3.9.
            let version = e
                .file_name()
                .to_string_lossy()
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            (version, e.path().join(child))
        })
        .collect();
    found.sort();
    found.into_iter().rev().map(|(_, path)| path).collect()
}

/// Où le serveur Angular cherche TypeScript et `@angular/language-service` : le projet d'abord,
/// puis les modules installés globalement.
/// Le dossier d'où le serveur TypeScript charge `@angular/language-service` comme greffon : il sert alors les
/// modèles écrits en ligne dans les `.ts`. Seulement dans un projet Angular.
pub fn angular_plugin(root: &Path) -> Option<String> {
    if !root.join("angular.json").is_file() {
        return None;
    }
    angular_probes(root)
        .into_iter()
        .map(std::path::PathBuf::from)
        .find(|modules| modules.join("@angular/language-service").is_dir())
        .and_then(|modules| modules.parent().map(|p| p.display().to_string()))
}

pub fn angular_probes(root: &Path) -> Vec<String> {
    let mut places = vec![root.join("node_modules")];
    if let Some(program) = SERVERS
        .iter()
        .find(|s| s.name == "angular")
        .and_then(Spec::find)
        && let Some(modules) = program.canonicalize().ok().and_then(|p| {
            // …/lib/node_modules/@angular/language-server/bin/ngserver → …/lib/node_modules
            p.ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "node_modules"))
                .map(Path::to_path_buf)
        })
    {
        places.push(modules);
    }
    // Le serveur embarque lui-même `@angular/language-service` et TypeScript : dernier recours.
    if let Some(program) = SERVERS
        .iter()
        .find(|s| s.name == "angular")
        .and_then(Spec::find)
        && let Some(package) = program.canonicalize().ok().and_then(|p| {
            p.ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "language-server"))
                .map(Path::to_path_buf)
        })
    {
        places.push(package.join("node_modules"));
    }
    places
        .into_iter()
        .map(|p| p.display().to_string())
        .collect()
}

impl Spec {
    /// Le programme à lancer. `RSDEV_RUST_ANALYZER` et ses semblables l'emportent.
    pub fn find(&self) -> Option<PathBuf> {
        let variable = format!("RSDEV_{}", self.name.to_uppercase().replace('-', "_"));
        if let Some(path) = env::var_os(variable) {
            return Some(path.into());
        }
        directories()
            .into_iter()
            .map(|d| d.join(self.program))
            .find(|p| p.is_file() && (self.name != "rust-analyzer" || works(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_angular_plugin_is_only_for_angular_projects_that_have_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(angular_plugin(dir.path()), None, "pas de angular.json");
        std::fs::write(dir.path().join("angular.json"), "{}").unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules/@angular/language-service")).unwrap();
        assert_eq!(
            angular_plugin(dir.path()),
            Some(dir.path().display().to_string())
        );
    }

    #[test]
    fn each_extension_has_its_server_and_language() {
        let of = |name: &str| server_for(Path::new(name)).map(|(s, l)| (s.name, l));
        assert_eq!(of("a/b.RS"), Some(("rust-analyzer", "rust")));
        assert_eq!(of("x.tsx"), Some(("typescript", "typescriptreact")));
        assert_eq!(of("Main.java"), Some(("jdtls", "java")));
        assert_eq!(of("app.component.html"), Some(("angular", "html")));
        assert_eq!(of("notes.md"), None);
        assert_eq!(of("Makefile"), None);
    }
}
