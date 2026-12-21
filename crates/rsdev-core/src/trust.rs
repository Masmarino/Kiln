//! La confiance par projet : un dépôt qu'on vient de cloner ne doit rien pouvoir lancer sur la machine.
//!
//! Tant que la personne n'a pas approuvé un projet, l'application n'y lance ni linter, ni formateur, ni serveur de
//! langage, ni tâche, ni débogueur, ni greffon : chacun exécute du code que le dépôt fournit ou configure.
//!
//! L'accord vaut pour un dossier **et** pour les greffons qu'il contenait alors (`.kiln/plugins`) : un `git pull` qui en
//! ajoute ou en modifie un redemande.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Un projet approuvé : son dossier et l'empreinte de ses greffons au moment de l'accord.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trusted {
    pub root: PathBuf,
    pub plugins: String,
}

/// Au-delà, un lien symbolique tourne en rond : on note le chemin sans descendre.
const DEPTH: usize = 16;

/// L'empreinte SHA-256 des fichiers de `.kiln/plugins` (chemins et contenus), liens symboliques suivis.
pub fn fingerprint(root: &Path) -> String {
    let mut hash = Sha256::new();
    let dir = crate::plugins::project_dir(root);
    add(&mut hash, &dir, &dir, 0);
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn add(hash: &mut Sha256, base: &Path, dir: &Path, depth: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.strip_prefix(base).unwrap_or(&path).to_string_lossy();
        // Longueur puis octets : deux arbres différents ne donnent pas la même suite.
        let mut put = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        put(name.as_bytes());
        if path.is_dir() {
            put(b"dossier");
            if depth < DEPTH {
                add(hash, base, &path, depth + 1);
            }
        } else {
            put(&fs::read(&path).unwrap_or_default());
        }
    }
}

/// Vrai si `root` a été approuvé et que ses greffons n'ont pas changé depuis.
pub fn is_trusted(list: &[Trusted], root: &Path) -> bool {
    list.iter()
        .find(|t| t.root == root)
        .is_some_and(|t| t.plugins == fingerprint(root))
}

/// Approuve `root` tel qu'il est maintenant.
pub fn trust(list: &mut Vec<Trusted>, root: &Path) {
    revoke(list, root);
    list.push(Trusted {
        root: root.to_path_buf(),
        plugins: fingerprint(root),
    });
}

pub fn revoke(list: &mut Vec<Trusted>, root: &Path) {
    list.retain(|t| t.root != root);
}

/// Les dossiers approuvés des projets ouverts, pour [`git`], appelé loin de l'interface.
static APPROVED: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// Retient que la configuration Git sous `root` est acceptée, ou ne l'est plus.
pub fn approve_git(root: &Path, approved: bool) {
    let root = crate::platform::canonical(root).unwrap_or_else(|_| root.to_path_buf());
    let Ok(mut list) = APPROVED.write() else {
        return;
    };
    list.retain(|p| *p != root);
    if approved {
        list.push(root);
    }
}

/// `git` pour travailler dans `dir`. Si la configuration propre au dépôt lance des programmes (moniteur de fichiers,
/// filtres, crochets…) et que le dossier n'est pas approuvé, la commande rendue échoue sans rien lancer : un dépôt
/// reçu dans une archive apporte son `.git/config`.
pub fn git(dir: &Path) -> Command {
    let mut command = crate::platform::command("git");
    if git_blocked(dir) {
        // Un dépôt introuvable : Git refuse avant de lire ou d'écrire quoi que ce soit.
        command.arg("--git-dir=");
    }
    command
}

/// Vrai si [`git`] refuse de travailler dans `dir`.
pub fn git_blocked(dir: &Path) -> bool {
    !approved(dir) && runs_programs(dir)
}

/// Vrai si `dir` est dans un projet ouvert et approuvé.
pub fn approved(dir: &Path) -> bool {
    let dir = crate::platform::canonical(dir).unwrap_or_else(|_| dir.to_path_buf());
    APPROVED
        .read()
        .is_ok_and(|list| list.iter().any(|root| dir.starts_with(root)))
}

/// Vrai si la configuration locale du dépôt de `dir`, ou ses crochets, feraient lancer un programme.
fn runs_programs(dir: &Path) -> bool {
    // Lire la configuration ne lance rien.
    let output = crate::platform::command("git")
        .arg("-C")
        .arg(dir)
        .args(["config", "--list", "--show-scope", "--includes", "-z"])
        .output();
    let Ok(output) = output else { return false };
    let text = String::from_utf8_lossy(&output.stdout);
    // `portée\0clé\nvaleur\0`
    let mut fields = text.split('\0');
    while let (Some(scope), Some(entry)) = (fields.next(), fields.next()) {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        if matches!(scope, "local" | "worktree") && risky(key, value) {
            return true;
        }
    }
    has_hooks(dir)
}

/// Les réglages qui désignent un programme. Git rend la section et la clé en minuscules.
fn risky(key: &str, value: &str) -> bool {
    let section = key.split('.').next().unwrap_or("");
    let name = key.rsplit('.').next().unwrap_or("");
    let off = matches!(
        value.to_ascii_lowercase().as_str(),
        "" | "true" | "false" | "yes" | "no" | "on" | "off" | "0" | "1"
    );
    match (section, name) {
        ("core", "fsmonitor") => !off,
        ("core", "hookspath") => !matches!(value, "" | "/dev/null" | "NUL" | "nul"),
        ("core", "sshcommand" | "askpass" | "pager" | "editor" | "gitproxy") => true,
        ("sequence", "editor") | ("diff", "external") => true,
        ("diff", "textconv" | "command") => true,
        ("filter", "clean" | "smudge" | "process") => true,
        ("merge", "driver") => true,
        ("gpg", "program") => true,
        ("credential", "helper") => true,
        ("remote", "uploadpack" | "receivepack") => true,
        _ => false,
    }
}

/// Des crochets actifs dans `.git/hooks` (les exemples de Git ne comptent pas).
fn has_hooks(dir: &Path) -> bool {
    let output = crate::platform::command("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--git-common-dir"])
        .output();
    let Ok(output) = output else { return false };
    let common = String::from_utf8_lossy(&output.stdout);
    let common = common.trim();
    if common.is_empty() {
        return false;
    }
    let Ok(entries) = fs::read_dir(dir.join(common).join("hooks")) else {
        return false;
    };
    entries
        .flatten()
        .any(|e| !e.file_name().to_string_lossy().ends_with(".sample"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repository_whose_config_runs_programs_gets_no_git_until_approved() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(dir.path()).unwrap();
        let run = |args: &[&str]| {
            git(&root)
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        };
        assert!(run(&["init", "-q"]));
        assert!(run(&["status"]), "un dépôt ordinaire se lit sans accord");
        let witness = root.join("lance");
        let monitor = format!(
            "touch '{}'",
            witness.display().to_string().replace('\\', "/")
        );
        assert!(run(&["config", "core.fsmonitor", &monitor]));
        assert!(git_blocked(&root));
        assert!(!run(&["status"]));
        assert!(!witness.exists(), "rien n'a été lancé");
        approve_git(&root, true);
        assert!(!git_blocked(&root) && run(&["status"]));
        approve_git(&root, false);
        assert!(git_blocked(&root));
    }

    #[test]
    fn program_settings_are_told_from_ordinary_ones() {
        for (key, value) in [
            ("core.fsmonitor", "./x"),
            ("core.hookspath", ".husky"),
            ("filter.git-crypt.clean", "git-crypt clean"),
            ("diff.a.b.textconv", "x"),
            ("core.sshcommand", "x"),
        ] {
            assert!(risky(key, value), "{key}");
        }
        for (key, value) in [
            ("core.fsmonitor", "true"),
            ("core.autocrlf", "true"),
            ("core.hookspath", "/dev/null"),
            ("filter.lfs.required", "true"),
            ("remote.origin.url", "https://x"),
            ("user.name", "a"),
        ] {
            assert!(!risky(key, value), "{key}");
        }
    }

    #[test]
    fn trust_is_asked_again_when_a_plugin_appears_or_changes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut list = Vec::new();
        assert!(!is_trusted(&list, root), "rien n'est approuvé d'office");
        trust(&mut list, root);
        assert!(is_trusted(&list, root));
        // Un autre dossier n'hérite de rien.
        assert!(!is_trusted(&list, &root.join("autre")));

        let plugin = root.join(".kiln/plugins/p");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("kiln-plugin.json"), "{}").unwrap();
        assert!(!is_trusted(&list, root), "un greffon ajouté");
        trust(&mut list, root);
        assert_eq!(list.len(), 1);
        fs::write(plugin.join("run.sh"), "echo").unwrap();
        assert!(!is_trusted(&list, root), "un script ajouté");
        trust(&mut list, root);
        fs::write(plugin.join("run.sh"), "rm").unwrap();
        assert!(!is_trusted(&list, root), "un script modifié");
        trust(&mut list, root);
        revoke(&mut list, root);
        assert!(!is_trusted(&list, root));
    }
}
