//! Ce qui est propre à Codex : l'adaptateur ACP, qui vient avec son Codex, et une clé d'API ou un jeton d'accès.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde_json::json;

use super::{Agent, Login, outils::Package};

/// Avec le Codex qui va avec l'adaptateur, et non celui de la machine : ils changent souvent, et ensemble.
pub(super) const PACKAGE: Package = Package {
    folder: "adaptateur-codex",
    adapter: "@agentclientprotocol/codex-acp",
    version: "2.17.0",
    program: Some(("@openai/codex", "0.179.0")),
};
pub(super) const TOKEN_FILE: &str = "atelier-codex.jeton";
const START: &str = include_str!("../../assets/codex.mjs");

fn is_api_key(token: &str) -> bool {
    token.starts_with("sk-")
}

/// Une clé d'API, un jeton d'accès personnel, ou un jeton d'agent (un JWT).
pub(super) fn check_token(token: &str) -> Result<(), String> {
    let known = is_api_key(token)
        || token.starts_with("at-")
        || (token.starts_with("eyJ") && token.split('.').count() == 3);
    known.then_some(()).ok_or_else(|| {
        "ce n'est ni une clé d'API OpenAI (sk-…) ni un jeton d'accès de Codex (at-…)".into()
    })
}

/// Le programme de Kiln qui lance Codex, réécrit s'il a changé : ce qui part est ce que cette version contient.
fn starter(dir: &Path) -> Result<PathBuf, String> {
    let file = dir.join("codex.mjs");
    if fs::read_to_string(&file).ok().as_deref() != Some(START) {
        fs::write(&file, START).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
    }
    Ok(file)
}

pub(super) fn agent(node: PathBuf, dir: &Path, token: String) -> Result<Agent, String> {
    let mut env = BTreeMap::from([
        (
            "CODEX_PATH".to_owned(),
            starter(dir)?.to_string_lossy().into_owned(),
        ),
        // Son propre enclos ne démarre pas dans le nôtre : ce mode, à demander, lui dit qu'il est déjà enfermé.
        ("CODEX_ACP_EXTERNAL_SANDBOX".to_owned(), "true".to_owned()),
        ("NO_BROWSER".to_owned(), "1".to_owned()),
    ]);
    // Le trousseau du Mac est hors de l'enclos : sans ce fichier, Codex ne reconnaît aucun serveur.
    if cfg!(target_os = "macos") {
        env.insert(
            "CODEX_CA_CERTIFICATE".to_owned(),
            "/etc/ssl/cert.pem".to_owned(),
        );
    }
    // La clé passe par le protocole, jamais par l'environnement. Codex ne prend un jeton d'accès que là.
    let login = if is_api_key(&token) {
        let meta = json!({ "api-key": { "apiKey": token } });
        Some(Login {
            method: "api-key".to_owned(),
            meta: meta.as_object().cloned(),
        })
    } else {
        env.insert("CODEX_ACCESS_TOKEN".to_owned(), token);
        None
    };
    Ok(Agent {
        program: node,
        args: vec![PACKAGE.entry(dir).to_string_lossy().into_owned()],
        env,
        read: vec![dir.to_owned()],
        // Même avec une clé d'API, il en demande plus que la première.
        hosts: ["api.openai.com", "chatgpt.com", "auth.openai.com"]
            .map(str::to_owned)
            .into(),
        // Il demande avant chaque commande qu'il ne sait pas sans effet, et avant de changer un fichier.
        mode: "external-sandbox".to_owned(),
        meta: None,
        login,
        temp: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_never_enters_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        let make = |token: &str| agent("node".into(), dir.path(), token.into()).unwrap();
        let keyed = make("sk-proj-xyz789");
        assert!(!keyed.env.values().any(|v| v.contains("xyz789")));
        let login = keyed.login.unwrap();
        assert_eq!(login.meta.unwrap()["api-key"]["apiKey"], "sk-proj-xyz789");
        let access = make("at-xyz789");
        assert_eq!(access.env["CODEX_ACCESS_TOKEN"], "at-xyz789");
        assert!(access.login.is_none());
        // Dans les deux cas, il demande.
        assert_eq!(keyed.mode, "external-sandbox");
        assert_eq!(access.mode, "external-sandbox");
        let started = fs::read_to_string(dir.path().join("codex.mjs")).unwrap();
        assert!(started.contains("ephemeral"));
    }

    #[test]
    fn only_what_codex_accepts_is_kept() {
        for good in ["sk-proj-a", "at-b", "eyJa.b.c"] {
            assert_eq!(check_token(good), Ok(()), "{good}");
        }
        for bad in ["bonjour", "eyJa", "sess-1", "npm"] {
            assert!(check_token(bad).is_err(), "{bad}");
        }
    }
}
