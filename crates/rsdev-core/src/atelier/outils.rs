//! De quoi l'atelier a besoin pour lancer Claude Code : Node, Claude Code, l'adaptateur ACP et un jeton.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use super::{Agent, enclos};

/// L'adaptateur entre Claude Code et le protocole, à une version fixe. Sans ses paquets facultatifs : ils portent un second
/// Claude Code de 318 Mo, inutile puisqu'on emploie celui de la machine.
const ADAPTER: &str = "@agentclientprotocol/claude-agent-acp";
const ADAPTER_VERSION: &str = "0.118.1";
const NODE: [u32; 3] = [22, 0, 0];
const CLAUDE: [u32; 3] = [2, 1, 327];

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

fn adapter_dir() -> Result<PathBuf, String> {
    Ok(crate::platform::private_data_dir("atelier")?.join("adaptateur"))
}

fn entry(dir: &Path) -> PathBuf {
    dir.join("node_modules").join(ADAPTER).join("dist/index.js")
}

fn installed(dir: &Path) -> bool {
    let manifest = dir.join("node_modules").join(ADAPTER).join("package.json");
    entry(dir).is_file()
        && fs::read(manifest)
            .ok()
            .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
            .is_some_and(|m| m["version"] == ADAPTER_VERSION)
}

pub(super) fn on_path(name: &str) -> Option<PathBuf> {
    let names = crate::platform::file_names(name);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)).collect::<Vec<_>>())
        .find(|p| p.is_file())
}

/// Le vrai programme : sous Windows, npm pose un `claude.cmd`, que l'adaptateur ne sait pas lancer.
fn native(found: PathBuf) -> PathBuf {
    let real = found
        .with_file_name("node_modules")
        .join("@anthropic-ai/claude-code/bin/claude.exe");
    match found.extension() {
        Some(kind) if kind.eq_ignore_ascii_case("cmd") && real.is_file() => real,
        _ => found,
    }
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

fn ask_version(program: &Path) -> Option<[u32; 3]> {
    let out = crate::platform::command(program)
        .arg("--version")
        .output()
        .ok()?;
    version(&String::from_utf8_lossy(&out.stdout))
}

pub fn token_file() -> Option<PathBuf> {
    crate::state::default_path().map(|p| p.with_file_name("atelier-claude.jeton"))
}

fn token() -> Option<String> {
    let text = fs::read_to_string(token_file()?).ok()?;
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Garde le jeton, lisible par son propriétaire seul.
pub fn save_token(token: &str) -> Result<(), String> {
    use std::io::Write as _;
    let token = token.trim();
    if token.is_empty() || token.contains(char::is_whitespace) {
        return Err("ce n'est pas un jeton : collez celui que `claude setup-token` affiche".into());
    }
    let file = token_file().ok_or("dossier de réglages introuvable")?;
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

/// Installe l'adaptateur dans le dossier de Kiln. Long (réseau) : à lancer hors de l'interface.
pub fn install_adapter() -> Result<(), String> {
    let dir = adapter_dir()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let npm = on_path("npm").ok_or("npm introuvable : installez Node")?;
    let out = crate::platform::command(npm)
        .args([
            "install",
            // Aucun script d'installation des paquets n'est exécuté.
            "--ignore-scripts",
            "--omit=optional",
            "--no-fund",
            "--no-audit",
            "--save-exact",
            "--prefix",
        ])
        .arg(&dir)
        .arg(format!("{ADAPTER}@{ADAPTER_VERSION}"))
        .current_dir(&dir)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() && installed(&dir) {
        Ok(())
    } else {
        let said = String::from_utf8_lossy(&out.stderr);
        Err(said.lines().last().unwrap_or("npm a échoué").to_owned())
    }
}

/// L'agent prêt à lancer, ou ce qui manque. Interroge les programmes : à lancer hors de l'interface.
pub fn agent() -> Result<Agent, Vec<Missing>> {
    if let Err(why) = enclos::available() {
        return Err(vec![Missing::Enclosure(why)]);
    }
    let node = on_path("node").filter(|p| ask_version(p) >= Some(NODE));
    // Le vrai fichier, derrière le lien de `~/.local/bin`, pour en ouvrir le dossier à l'agent.
    let claude = on_path("claude")
        // Son installeur pour Windows ne touche pas au `PATH`.
        .or_else(|| crate::lsp::find_program("claude"))
        .and_then(|p| crate::platform::canonical(&native(p)).ok());
    let found = claude.as_deref().and_then(ask_version);
    let dir = adapter_dir().ok().filter(|d| installed(d));
    let token = token();
    let mut missing = Vec::new();
    if node.is_none() {
        missing.push(Missing::Node);
    }
    if found < Some(CLAUDE) {
        missing.push(Missing::Claude(
            found.map(|v| v.map(|n| n.to_string()).join(".")),
        ));
    }
    if dir.is_none() {
        missing.push(Missing::Adapter);
    }
    if token.is_none() {
        missing.push(Missing::Token);
    }
    let (Some(node), Some(claude), Some(dir), Some(token), true) =
        (node, claude, dir, token, missing.is_empty())
    else {
        return Err(missing);
    };
    let read = [Some(dir.clone()), claude.parent().map(Path::to_owned)];
    Ok(Agent {
        program: node,
        args: vec![entry(&dir).to_string_lossy().into_owned()],
        env: BTreeMap::from([
            (
                "CLAUDE_CODE_EXECUTABLE".to_owned(),
                claude.to_string_lossy().into_owned(),
            ),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), token),
            // Enfermé, il ne peut ni se mettre à jour ni rendre compte d'autre chose que de la tâche.
            ("DISABLE_AUTOUPDATER".to_owned(), "1".to_owned()),
            ("DISABLE_TELEMETRY".to_owned(), "1".to_owned()),
            // Propres à Windows, où l'atelier lui retire Bash. Son lanceur, qui garde en vie les commandes de fond, rend dans
            // l'enclos le code 5 pour toutes : l'agent les croirait en échec.
            #[cfg(windows)]
            ("CLAUDE_CODE_USE_POWERSHELL_TOOL".to_owned(), "1".to_owned()),
            #[cfg(windows)]
            (
                "CLAUDE_CODE_DISABLE_WINDOWS_SHELL_LAUNCHER".to_owned(),
                "1".to_owned(),
            ),
        ]),
        read: read.into_iter().flatten().collect(),
        hosts: vec!["api.anthropic.com".to_owned()],
    })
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
        assert!(version("2.1.99") < Some(CLAUDE) && version("2.2.0") > Some(CLAUDE));
        // Un programme absent ou muet n'est jamais assez récent.
        assert!(None < Some(NODE));
    }

    #[test]
    fn the_program_behind_the_npm_command_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let command = dir.path().join("claude.cmd");
        assert_eq!(native(command.clone()), command);
        let bin = dir
            .path()
            .join("node_modules/@anthropic-ai/claude-code/bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("claude.exe"), "").unwrap();
        assert_eq!(native(command), bin.join("claude.exe"));
        let direct = dir.path().join("claude.exe");
        assert_eq!(native(direct.clone()), direct);
    }

    #[test]
    fn only_the_pinned_adapter_counts() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!installed(dir.path()));
        let package = dir.path().join("node_modules").join(ADAPTER);
        fs::create_dir_all(package.join("dist")).unwrap();
        fs::write(package.join("dist/index.js"), "").unwrap();
        fs::write(package.join("package.json"), r#"{"version":"0.1.0"}"#).unwrap();
        assert!(!installed(dir.path()));
        fs::write(
            package.join("package.json"),
            format!(r#"{{"version":"{ADAPTER_VERSION}"}}"#),
        )
        .unwrap();
        assert!(installed(dir.path()));
    }
}
