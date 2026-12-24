//! De quoi l'atelier a besoin pour lancer un agent : Node, l'agent, son adaptateur ACP et un jeton. Ce qui est propre à
//! chacun est dans [`claude`] et [`codex`].

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{Agent, claude, codex, enclos};

const NODE: [u32; 3] = [22, 0, 0];

/// L'agent qui travaille. Une tâche d'avant ce choix est de Claude Code.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Kind {
    #[default]
    Claude,
    Codex,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    /// À qui part le code du projet.
    pub fn provider(self) -> &'static str {
        match self {
            Self::Claude => "Anthropic",
            Self::Codex => "OpenAI",
        }
    }

    fn package(self) -> &'static Package {
        match self {
            Self::Claude => &claude::PACKAGE,
            Self::Codex => &codex::PACKAGE,
        }
    }
}

/// L'adaptateur entre un agent et le protocole, à une version fixe.
pub(super) struct Package {
    /// Son dossier, dans celui de l'atelier.
    pub folder: &'static str,
    pub adapter: &'static str,
    pub version: &'static str,
    /// L'agent lui-même et sa version, s'il s'installe avec. Son vrai programme est un paquet facultatif, un par système.
    pub program: Option<(&'static str, &'static str)>,
}

impl Package {
    fn dir(&self) -> Result<PathBuf, String> {
        Ok(crate::platform::private_data_dir("atelier")?.join(self.folder))
    }

    pub(super) fn entry(&self, dir: &Path) -> PathBuf {
        dir.join("node_modules")
            .join(self.adapter)
            .join("dist/index.js")
    }

    fn installed(&self, dir: &Path) -> bool {
        let modules = dir.join("node_modules");
        let is = |name: &str, version: &str| {
            fs::read(modules.join(name).join("package.json"))
                .ok()
                .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
                .is_some_and(|m| m["version"] == version)
        };
        // npm réussit même quand un paquet facultatif n'a pas pu s'installer.
        let complete = |name: &str| {
            let (folder, name) = name.rsplit_once('/').unwrap_or(("", name));
            let start = format!("{name}-");
            fs::read_dir(modules.join(folder))
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(&start))
        };
        self.entry(dir).is_file()
            && is(self.adapter, self.version)
            && (self.program).is_none_or(|(name, version)| is(name, version) && complete(name))
    }
}

/// Ce qui manque, dans l'ordre où le régler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// Le système ne sait pas enfermer l'agent : rien d'autre ne compte.
    Enclosure(String),
    Node,
    /// Absent, ou trop vieux (sa version).
    Claude(Option<String>),
    Adapter,
    Token,
}

pub fn store() -> Result<PathBuf, String> {
    let dir = crate::platform::private_data_dir("atelier")?.join("taches");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub(super) fn on_path(name: &str) -> Option<PathBuf> {
    let names = crate::platform::file_names(name);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>())
        .find(|p| p.is_file())
}

/// Le premier numéro de version d'un texte (« v26.10.0 », « 2.1.353 (Claude Code) »).
fn version(text: &str) -> Option<[u32; 3]> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let number = text[start..]
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?;
    let mut parts = number.split('.').map(|p| p.parse().ok());
    Some([
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
        parts.next().flatten().unwrap_or(0),
    ])
}

pub(super) fn ask_version(program: &Path) -> Option<[u32; 3]> {
    let out = crate::platform::command(program)
        .arg("--version")
        .output()
        .ok()?;
    version(&String::from_utf8_lossy(&out.stdout))
}

pub fn token_file(kind: Kind) -> Option<PathBuf> {
    let name = match kind {
        Kind::Claude => claude::TOKEN_FILE,
        Kind::Codex => codex::TOKEN_FILE,
    };
    crate::state::default_path().map(|p| p.with_file_name(name))
}

fn token(kind: Kind) -> Option<String> {
    let text = fs::read_to_string(token_file(kind)?).ok()?;
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Garde le jeton, lisible par son propriétaire seul.
pub fn save_token(kind: Kind, token: &str) -> Result<(), String> {
    use std::io::Write as _;
    let token = token.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err("ce n'est pas un jeton : collez-le seul, en entier".into());
    }
    match kind {
        Kind::Claude => claude::check_token(token)?,
        Kind::Codex => codex::check_token(token)?,
    }
    let file = token_file(kind).ok_or("dossier de réglages introuvable")?;
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::remove_file(&file).ok();
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&file)
        .and_then(|mut f| f.write_all(token.as_bytes()))
        .map_err(|e| e.to_string())
}

/// Oublie le jeton : l'agent en demandera un autre.
pub fn forget_token(kind: Kind) -> Result<(), String> {
    let file = token_file(kind).ok_or("dossier de réglages introuvable")?;
    match fs::remove_file(file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// Installe l'adaptateur dans le dossier de Kiln. Long (réseau) : à lancer hors de l'interface.
pub fn install_adapter(kind: Kind) -> Result<(), String> {
    let package = kind.package();
    let dir = package.dir()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let npm = on_path("npm").ok_or("npm introuvable : installez Node")?;
    let mut command = crate::platform::command(npm);
    command.args([
        "install",
        // Aucun script d'installation des paquets n'est exécuté.
        "--ignore-scripts",
        "--no-fund",
        "--no-audit",
        "--save-exact",
    ]);
    if package.program.is_none() {
        command.arg("--omit=optional");
    }
    let wanted = [(package.adapter, package.version)]
        .into_iter()
        .chain(package.program);
    let out = command
        .arg("--prefix")
        .arg(&dir)
        .args(wanted.map(|(name, version)| format!("{name}@{version}")))
        .current_dir(&dir)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() && package.installed(&dir) {
        Ok(())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        Err(said.lines().last().unwrap_or("npm a échoué").to_owned())
    }
}

/// L'agent prêt à lancer, ou ce qui manque. Interroge les programmes : à lancer hors de l'interface.
pub fn agent(kind: Kind) -> Result<Agent, Vec<Missing>> {
    if let Err(why) = enclos::available() {
        return Err(vec![Missing::Enclosure(why)]);
    }
    let package = kind.package();
    let node = on_path("node")
        .filter(|p| ask_version(p) >= Some(NODE))
        .ok_or(Missing::Node);
    // Codex vient avec son adaptateur.
    let program = match kind {
        Kind::Claude => claude::program(),
        Kind::Codex => Ok(PathBuf::new()),
    };
    let dir = (package.dir().ok())
        .filter(|d| package.installed(d))
        .ok_or(Missing::Adapter);
    match (node, program, dir, token(kind).ok_or(Missing::Token)) {
        (Ok(node), Ok(program), Ok(dir), Ok(token)) => match kind {
            Kind::Claude => Ok(claude::agent(node, &dir, &program, token)),
            // Son programme de lancement n'a pas pu s'écrire : le réinstaller dit pourquoi.
            Kind::Codex => codex::agent(node, &dir, token).map_err(|_| vec![Missing::Adapter]),
        },
        (node, program, dir, token) => Err([node.err(), program.err(), dir.err(), token.err()]
            .into_iter()
            .flatten()
            .collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_compared_as_numbers() {
        assert_eq!(version("v26.10.0\n"), Some([26, 10, 0]));
        assert_eq!(version("2.1.353 (Claude Code)"), Some([2, 1, 353]));
        assert_eq!(version("22"), Some([22, 0, 0]));
        assert_eq!(version("rien"), None);
        let least = Some([2, 1, 327]);
        assert!(version("2.1.99") < least && version("2.2.0") > least);
        // Un programme absent ou muet n'est jamais assez récent.
        assert!(None < Some(NODE));
    }

    #[test]
    fn only_the_pinned_adapter_counts() {
        let write = |dir: &Path, name: &str, version: &str| {
            let package = dir.join("node_modules").join(name);
            fs::create_dir_all(package.join("dist")).unwrap();
            fs::write(package.join("dist/index.js"), "").unwrap();
            let manifest = format!(r#"{{"version":"{version}"}}"#);
            fs::write(package.join("package.json"), manifest).unwrap();
        };
        for kind in Kind::ALL {
            let dir = tempfile::tempdir().unwrap();
            let (dir, package) = (dir.path(), kind.package());
            assert!(!package.installed(dir));
            write(dir, package.adapter, "0.1.0");
            if let Some((name, version)) = package.program {
                write(dir, name, version);
                write(dir, &format!("{name}-ici"), version);
            }
            assert!(!package.installed(dir));
            write(dir, package.adapter, package.version);
            assert!(package.installed(dir));
            // Sans le programme de ce système, il ne partirait pas.
            if let Some((name, _)) = package.program {
                let real = dir.join("node_modules").join(format!("{name}-ici"));
                fs::remove_dir_all(real).unwrap();
                assert!(!package.installed(dir));
            }
        }
    }
}
