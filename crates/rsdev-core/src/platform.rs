//! Ce qui change d'un système à l'autre : dossiers, programmes, interpréteur et raccourcis.

use std::{
    env,
    ffi::OsStr,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};

/// Le clavier est un AZERTY français sous Windows. Lu au lancement.
static AZERTY: AtomicBool = AtomicBool::new(false);

/// `layout` : l'identifiant que Windows donne à la disposition du clavier.
pub fn set_keyboard(layout: &str) {
    AZERTY.store(cfg!(windows) && layout == "0000040C", Ordering::Relaxed);
}

pub fn azerty() -> bool {
    AZERTY.load(Ordering::Relaxed)
}

/// L'interpréteur Python : sous Windows, `python3` n'est qu'un relais vers la boutique Microsoft.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// Une commande lancée par Kiln. Sous Windows, sans quoi chaque appel à Git ferait clignoter une console.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

/// Un dossier de Kiln réservé au compte : ce qu'on y écrit pour l'exécuter ensuite ne peut pas avoir été posé ou
/// réécrit par un autre, contrairement à un nom fixe dans `/tmp`, commun à tous sous Linux.
pub fn private_data_dir(name: &str) -> Result<PathBuf, String> {
    let dir = crate::state::default_path()
        .ok_or("dossier de Kiln introuvable")?
        .with_file_name(name);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    Ok(dir)
}

/// La place qu'un programme de fond prend sur la machine, face à ce que la personne fait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Priority {
    #[default]
    Normal,
    /// Un peu en retrait : l'interface passe d'abord, sans que le travail traîne.
    Reduced,
    /// Seulement ce que les autres laissent : les cœurs économes et le moins d'énergie.
    Background,
}

/// Comme [`command`], à la priorité demandée ; les programmes qu'il lance la gardent. Sous macOS et Linux, un petit
/// programme du système lance `program` (`taskpolicy`, `nice`), qui doit donc exister : sinon, voir [`command`].
pub fn command_with_priority(program: impl AsRef<OsStr>, priority: Priority) -> Command {
    #[cfg(windows)]
    {
        let mut command = command(program);
        let class = match priority {
            Priority::Normal => 0,
            Priority::Reduced => 0x0000_4000, // BELOW_NORMAL_PRIORITY_CLASS
            Priority::Background => 0x0000_0040, // IDLE_PRIORITY_CLASS
        };
        if class != 0 {
            std::os::windows::process::CommandExt::creation_flags(
                &mut command,
                0x0800_0000 | class,
            );
        }
        command
    }
    #[cfg(not(windows))]
    {
        let wrapper: &[&str] = match (priority, cfg!(target_os = "macos")) {
            (Priority::Normal, _) => &[],
            (Priority::Reduced, true) => &["taskpolicy", "-c", "utility"],
            (Priority::Background, true) => &["taskpolicy", "-b"],
            (Priority::Reduced, false) => &["nice", "-n", "10"],
            (Priority::Background, false) => &["nice", "-n", "19"],
        };
        match wrapper.split_first() {
            None => command(program),
            Some((first, rest)) => {
                let mut command = Command::new(first);
                command.args(rest).arg(program);
                command
            }
        }
    }
}

/// Le dossier personnel : `HOME`, sinon celui de Windows.
pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Le dossier des données de Kiln, selon l'usage de chaque système.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(home()?.join("Library/Application Support/RSDev"));
    }
    if cfg!(windows) {
        let roaming = env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| Some(home()?.join("AppData/Roaming")))?;
        return Some(roaming.join("RSDev"));
    }
    Some(home()?.join(".config/rsdev"))
}

/// Les noms de fichier sous lesquels chercher un programme : Windows les livre en `.exe`, et npm en `.cmd`.
pub fn file_names(name: &str) -> Vec<String> {
    if !cfg!(windows) || std::path::Path::new(name).extension().is_some() {
        return vec![name.to_owned()];
    }
    ["exe", "cmd", "bat"]
        .iter()
        .map(|extension| format!("{name}.{extension}"))
        .collect()
}

/// Le chemin à exécuter pour `name`. Windows ne complète que `.exe` : sans cela, `npm` ou `mvn` sont introuvables.
pub fn program(name: &str) -> PathBuf {
    if cfg!(windows)
        && let Some(found) = crate::lsp::find_program(name)
    {
        return found;
    }
    PathBuf::from(name)
}

/// Le shell du terminal, et les arguments qui lui font charger le profil de la personne.
pub fn shell() -> (String, Vec<String>) {
    if cfg!(windows) {
        return ("powershell.exe".into(), vec!["-NoLogo".into()]);
    }
    let fallback = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let shell = env::var("SHELL").unwrap_or_else(|_| fallback.into());
    (shell, vec!["-l".into()])
}

/// Les raccourcis du Mac, écrits pour un autre système : la combinaison à lier. Là où ⌘ devenu Ctrl heurterait un
/// autre raccourci, on reprend celui des IDE JetBrains pour Windows et Linux.
pub fn key_binding(mac_keys: &str, mac: bool) -> String {
    if mac {
        return mac_keys.to_owned();
    }
    let other = match mac_keys {
        "cmd-r" => "shift-f10",
        "cmd-j" => "ctrl-alt-j",
        "ctrl-shift-k" => "ctrl-y",
        "ctrl-cmd-g" => "ctrl-alt-shift-j",
        "ctrl-cmd-up" => "ctrl-alt-home",
        "cmd-shift-b" => "ctrl-shift-`",
        "cmd-alt-shift-up" => "alt-shift-up",
        "cmd-alt-shift-down" => "alt-shift-down",
        keys => return keys.replace("cmd", "ctrl"),
    };
    other.to_owned()
}

/// Le même raccourci sur un AZERTY, quand la combinaison y demande Maj, comme les chiffres, ou ne peut pas s'y taper : les
/// caractères d'AltGr ne se combinent pas avec Ctrl. `true` : elle ne peut pas s'y taper.
/// Ctrl+6 garde Maj : sa touche porte aussi le « - » de Ctrl+-.
pub fn azerty_keys(keys: &str) -> Option<(&'static str, bool)> {
    Some(match keys {
        "ctrl-1" => ("ctrl-&", false),
        "ctrl-8" => ("ctrl-_", false),
        "ctrl-9" => ("ctrl-ç", false),
        "ctrl-0" => ("ctrl-à", false),
        "ctrl-/" => ("ctrl-:", false),
        "ctrl-\\" => ("ctrl-*", true),
        "ctrl-`" => ("ctrl-²", true),
        "ctrl-shift-`" => ("ctrl-alt-²", true),
        "ctrl-alt-]" => ("ctrl-alt-pagedown", true),
        "ctrl-alt-[" => ("ctrl-alt-pageup", true),
        _ => return None,
    })
}

/// Une combinaison sous une forme comparable : l'ordre des signes et le dessin d'Entrée varient d'un texte à l'autre.
pub fn same_keys(keys: &str) -> String {
    let mut signs: Vec<char> = keys.replace('↩', "⏎").chars().collect();
    signs.sort_unstable();
    signs.into_iter().collect()
}

/// La combinaison de touches qui commence `text`, s'il y en a une : « ⇧⌘A », « ⌥F7 », et une touche de fonction seule.
fn leading_keys(text: &str) -> Option<&str> {
    let key = text.trim_start_matches(['⌘', '⌃', '⌥', '⇧']);
    let digits = |s: &str| s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let len = if key.starts_with("Espace") {
        "Espace".len()
    } else {
        match key.strip_prefix('F').map(digits) {
            Some(n @ 1..) => 1 + n,
            _ if key.len() == text.len() => return None,
            _ => key
                .chars()
                .next()
                .filter(|c| !c.is_whitespace())?
                .len_utf8(),
        }
    };
    Some(&text[..text.len() - key.len() + len])
}

/// Comme `shortcut_label`, avec les raccourcis de l'utilisateur. `own` donne, pour chaque combinaison de Kiln qui a changé
/// (`same_keys`), le nom de la commande et sa combinaison déjà écrite, vide si elle n'en a plus : la parenthèse qui la citait
/// disparaît alors, ou le nom de la commande la remplace.
pub fn own_shortcut_label(
    text: &str,
    mac: bool,
    own: &std::collections::BTreeMap<String, (String, String)>,
) -> String {
    if own.is_empty() {
        return shortcut_label(text, mac);
    }
    let mut out = String::new();
    let (mut kept, mut at) = (0, 0);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let found = leading_keys(rest).filter(|keys| {
            // « F9 » seul est une touche entre parenthèses, et peut être un nom ailleurs.
            !keys.starts_with('F')
                || *keys == text
                || (text[..at].ends_with('(') && rest[keys.len()..].starts_with(')'))
        });
        let Some(keys) = found else {
            at += c.len_utf8();
            continue;
        };
        let end = at + keys.len();
        if let Some((name, label)) = own.get(&same_keys(keys)) {
            out.push_str(&shortcut_label(&text[kept..at], mac));
            kept = end;
            let group = out.rfind('(').filter(|open| !out[*open..].contains(')'));
            if !label.is_empty() {
                out.push_str(label);
            } else if let (Some(open), Some(close)) = (group, text[end..].find(')')) {
                out.truncate(open);
                out.truncate(out.trim_end().len());
                kept = end + close + 1;
            } else if keys != text {
                out.push_str(&format!("« {} »", name.trim_end_matches('…')));
            }
        }
        at = end.max(kept);
    }
    out.push_str(&shortcut_label(&text[kept..], mac));
    out
}

/// Un texte qui cite des raccourcis (menu, bulle, message), écrit avec les touches du système.
pub fn shortcut_label(text: &str, mac: bool) -> String {
    if mac {
        return text.to_owned();
    }
    label_on(text, azerty())
}

fn label_on(text: &str, azerty: bool) -> String {
    let mut text = text.to_owned();
    if azerty {
        for (from, to) in [("⇧⌘B", "Ctrl+Alt+²"), ("⌘\\", "Ctrl+*"), ("⌃`", "Ctrl+²")] {
            text = text.replace(from, to);
        }
    }
    // Les combinaisons qui changent de touches, avant la traduction signe à signe.
    for (from, to) in [
        ("⌥⇧⌘↑", "Alt+Maj+↑"),
        ("⌥⇧⌘↓", "Alt+Maj+↓"),
        ("⌃⌘G", "Ctrl+Alt+Maj+J"),
        ("⌃⌘↑", "Ctrl+Alt+Début"),
        ("⌃⇧K", "Ctrl+Y"),
        ("⇧⌘B", "Ctrl+Maj+`"),
        ("⌘R", "Maj+F10"),
        ("⌘J", "Ctrl+Alt+J"),
    ] {
        text = text.replace(from, to);
    }
    written_keys(&text, false)
}

/// Une combinaison écrite avec les touches du système, sans passer par celles que Kiln change d'un système à l'autre : pour un
/// raccourci choisi par l'utilisateur.
pub fn written_keys(text: &str, mac: bool) -> String {
    if mac {
        return text.to_owned();
    }
    // Les signes qui se suivent forment une combinaison : « ⇧⌘A » s'écrit « Ctrl+Maj+A ».
    let mut out = String::new();
    let mut held: Vec<&str> = Vec::new();
    for c in text.chars() {
        let modifier = match c {
            '⌘' | '⌃' => Some("Ctrl"),
            '⌥' => Some("Alt"),
            '⇧' => Some("Maj"),
            _ => None,
        };
        if let Some(name) = modifier {
            if !held.contains(&name) {
                held.push(name);
            }
            continue;
        }
        if !held.is_empty() {
            held.sort_by_key(|k| ["Ctrl", "Alt", "Maj"].iter().position(|x| x == k));
            for name in held.drain(..) {
                out.push_str(name);
                out.push('+');
            }
        }
        match c {
            '⏎' | '↩' => out.push_str("Entrée"),
            other => out.push(other),
        }
    }
    out
}

/// Un chemin écrit avec des « / » partout, comme l'analyse des projets le lit. Windows les accepte aussi.
pub fn slashed(path: &std::path::Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// `canonicalize`, sans le préfixe `\\?\` que Windows ajoute et que la plupart des programmes refusent.
pub fn canonical(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let full = path.canonicalize()?;
    if !cfg!(windows) {
        return Ok(full);
    }
    Ok(full
        .to_str()
        .map_or_else(|| full.clone(), |s| plain(s).into()))
}

fn plain(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_follow_an_azerty_keyboard() {
        assert_eq!(label_on("Terminal (⌃`)", true), "Terminal (Ctrl+²)");
        assert_eq!(label_on("Terminal (⌃`)", false), "Terminal (Ctrl+`)");
        assert_eq!(label_on("⇧⌘B", true), "Ctrl+Alt+²");
        assert_eq!(label_on("⌘\\", true), "Ctrl+*");
        // La touche marquée 1 : le nom qu'on lui donne ne change pas.
        assert_eq!(label_on("⌘1", true), "Ctrl+1");
    }

    #[test]
    fn shortcuts_are_rewritten_outside_the_mac() {
        assert_eq!(key_binding("cmd-s", true), "cmd-s");
        assert_eq!(key_binding("cmd-s", false), "ctrl-s");
        assert_eq!(key_binding("alt-cmd-l", false), "alt-ctrl-l");
        // Ctrl+R lance déjà les tests : « Lancer » prend une autre touche.
        assert_eq!(key_binding("cmd-r", false), "shift-f10");
        let own = [
            ("⇧⌘D", "Déboguer", "F5"),
            ("F9", "Continuer", "F5"),
            ("⌘S", "Enregistrer", ""),
            ("⌃R", "Tests", ""),
            ("⌥⌘⏎", "Envoyer", "⌘K ⌘S"),
            ("⌃⇧K", "Supprimer", "Ctrl+Maj+K"),
        ];
        let own = own
            .map(|(k, n, l)| (same_keys(k), (n.to_owned(), l.to_owned())))
            .into();
        let shown = |text| own_shortcut_label(text, false, &own);
        assert_eq!(shown("Déboguer (⇧⌘D)"), "Déboguer (F5)");
        assert_eq!(shown("Continuer (F9)"), "Continuer (F5)");
        assert_eq!(shown("F9.ts modifié"), "F9.ts modifié");
        assert_eq!(shown("Pas (F8)"), "Pas (F8)");
        assert_eq!(shown("Sortir (⇧F8)"), "Sortir (Maj+F8)");
        assert_eq!(shown("Tests (⌃R les lance)"), "Tests");
        assert_eq!(shown("⌘S"), "");
        assert_eq!(
            shown("Modifié : ⌘S pour l'écraser"),
            "Modifié : « Enregistrer » pour l'écraser"
        );
        // Une combinaison de l'utilisateur n'est pas traduite une seconde fois.
        assert_eq!(
            shown("Requête (⌥⌘↩), puis ⌘P"),
            "Requête (⌘K ⌘S), puis Ctrl+P"
        );
        assert_eq!(shown("Ligne (⌃⇧K)"), "Ligne (Ctrl+Maj+K)");
        assert_eq!(shortcut_label("⇧⌘A", true), "⇧⌘A");
        assert_eq!(shortcut_label("⇧⌘A", false), "Ctrl+Maj+A");
        assert_eq!(
            shortcut_label("Enregistrez (⌥⌘S) d'abord", false),
            "Enregistrez (Ctrl+Alt+S) d'abord"
        );
        assert_eq!(shortcut_label("Lancer (⌘R)", false), "Lancer (Maj+F10)");
        assert_eq!(shortcut_label("⌥⌘↩", false), "Ctrl+Alt+Entrée");
    }

    #[test]
    fn programs_are_found_under_their_windows_names() {
        let expected: &[&str] = if cfg!(windows) {
            &["npm.exe", "npm.cmd", "npm.bat"]
        } else {
            &["npm"]
        };
        assert_eq!(file_names("npm"), expected);
        assert_eq!(file_names("tool.sh"), ["tool.sh"]);
    }

    #[test]
    fn verbatim_windows_prefixes_are_removed() {
        assert_eq!(super::plain(r"\\?\C:\a"), r"C:\a");
        assert_eq!(
            super::plain(r"\\?\UNC\serveur\partage"),
            r"\\serveur\partage"
        );
        assert_eq!(super::plain("/a/b"), "/a/b");
    }
}
