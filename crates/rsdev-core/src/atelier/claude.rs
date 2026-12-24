//! Ce qui est propre à Claude Code : celui de la machine, l'adaptateur ACP et un jeton.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde_json::json;

use super::{
    Agent,
    outils::{Missing, Package, ask_version, on_path},
};

/// Sans ses paquets facultatifs : ils portent un second Claude Code de 318 Mo, inutile puisqu'on emploie celui de la machine.
pub(super) const PACKAGE: Package = Package {
    folder: "adaptateur",
    adapter: "@agentclientprotocol/claude-agent-acp",
    version: "0.118.1",
    program: None,
};
pub(super) const TOKEN_FILE: &str = "atelier-claude.jeton";
const CLAUDE: [u32; 3] = [2, 1, 327];

pub(super) fn check_token(_: &str) -> Result<(), String> {
    Ok(())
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

/// Le Claude Code de la machine, s'il est assez récent.
pub(super) fn program() -> Result<PathBuf, Missing> {
    // Le vrai fichier, derrière le lien de `~/.local/bin`, pour en ouvrir le dossier à l'agent.
    let claude = on_path("claude")
        // Son installeur pour Windows ne touche pas au `PATH`.
        .or_else(|| crate::lsp::find_program("claude"))
        .and_then(|p| crate::platform::canonical(&native(p)).ok());
    let found = claude.as_deref().and_then(ask_version);
    claude
        .filter(|_| found >= Some(CLAUDE))
        .ok_or_else(|| Missing::Claude(found.map(|v| v.map(|n| n.to_string()).join("."))))
}

pub(super) fn agent(node: PathBuf, dir: &Path, claude: &Path, token: String) -> Agent {
    // Le bash de Git ne démarre pas dans l'enclos de Windows : l'agent y emploie PowerShell.
    let without: &[&str] = if cfg!(windows) {
        &["Bash", "Monitor"]
    } else {
        &[]
    };
    // Ses permissions et crochets personnels ne valent pas ici : seul le projet compte.
    let meta = json!({ "claudeCode": { "options": {
        "settingSources": ["project"],
        "allowDangerouslySkipPermissions": false,
        "disallowedTools": without,
    } } });
    let read = [Some(dir.to_owned()), claude.parent().map(Path::to_owned)];
    Agent {
        program: node,
        args: vec![PACKAGE.entry(dir).to_string_lossy().into_owned()],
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
        // Il démarre en « auto », où il s'accorde beaucoup lui-même : on impose de demander.
        mode: "default".to_owned(),
        meta: meta.as_object().cloned(),
        login: None,
        // Il range sinon ses fichiers passagers dans `/tmp`, partagé avec tout le poste.
        temp: Some("CLAUDE_CODE_TMPDIR"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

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
}
