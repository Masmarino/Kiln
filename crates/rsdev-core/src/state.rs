//! Ce que Kiln retient d'une fois à l'autre : projets récents, onglets, réglages.

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

const RECENT: usize = 12;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<PathBuf>,
    pub active: usize,
    pub breakpoints: BTreeMap<PathBuf, BTreeSet<u32>>,
    /// La condition des points d'arrêt qui en ont une, par ligne.
    pub conditions: BTreeMap<PathBuf, BTreeMap<u32, String>>,
    pub bookmarks: BTreeMap<PathBuf, BTreeSet<u32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub light: bool,
    /// La taille du code, si elle a été changée.
    pub font_size: Option<f32>,
    /// Reformater à l'enregistrement : avec l'outil que le projet configure (Prettier, Biome, Ruff…), sinon avec le serveur
    /// de langage.
    pub format_on_save: bool,
    /// Appliquer aussi les corrections automatiques du linter (`eslint --fix`, `ruff check --fix`) à l'enregistrement.
    pub fix_on_save: bool,
    /// Souligner les problèmes du linter du projet (ESLint, Ruff) dans l'éditeur.
    pub lint: bool,
    /// Enregistrer quand la fenêtre perd la main.
    pub autosave: bool,
    pub hide_sidebar: bool,
    /// Ne pas afficher les types inférés dans le code.
    pub hide_hints: bool,
    /// Suivre le thème clair ou sombre du système (`light` ne sert alors que d'état de repli).
    pub follow_system: bool,
    /// La police du code, si elle n'est pas celle du thème.
    pub font_family: Option<String>,
    /// La taille de l'interface, si elle a été changée.
    pub ui_font_size: Option<f32>,
    pub tab_size: usize,
    pub hard_tabs: bool,
    pub soft_wrap: bool,
    pub line_numbers: bool,
    pub indent_guides: bool,
    pub folding: bool,
    pub show_whitespace: bool,
    /// Analyser avec le linter pendant la frappe, après une pause de `lint_pause_ms`.
    pub lint_on_type: bool,
    pub lint_pause_ms: u32,
    /// Proposer les outils de qualité et de sécurité qui manquent au projet.
    pub suggest_tools: bool,
    /// Analyser les dépendances et auditer le code à l'ouverture d'un projet.
    pub security_scan_on_open: bool,
    /// Souligner les constats de sécurité dans l'éditeur.
    pub security_marks: bool,
    /// Les dossiers ouverts, le dernier en premier.
    pub recent: Vec<PathBuf>,
    /// Les projets ouverts, à rouvrir au prochain lancement, et celui qui était devant.
    pub open: Vec<PathBuf>,
    pub open_active: usize,
    pub sessions: BTreeMap<PathBuf, Session>,
}

#[allow(clippy::derivable_impls)]
impl Default for State {
    fn default() -> Self {
        Self {
            light: false,
            font_size: None,
            format_on_save: true,
            fix_on_save: false,
            lint: true,
            autosave: false,
            hide_sidebar: false,
            hide_hints: false,
            follow_system: false,
            font_family: None,
            ui_font_size: None,
            tab_size: 4,
            hard_tabs: false,
            soft_wrap: false,
            line_numbers: true,
            indent_guides: true,
            folding: true,
            show_whitespace: false,
            lint_on_type: true,
            lint_pause_ms: 700,
            suggest_tools: true,
            security_scan_on_open: true,
            security_marks: true,
            recent: Vec::new(),
            open: Vec::new(),
            open_active: 0,
            sessions: BTreeMap::new(),
        }
    }
}

/// `RSDEV_STATE`, sinon le dossier de configuration de l'utilisateur.
pub fn default_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("RSDEV_STATE") {
        return Some(path.into());
    }
    let home = PathBuf::from(env::var_os("HOME")?);
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Application Support/RSDev")
    } else {
        home.join(".config/rsdev")
    };
    Some(base.join("state.json"))
}

impl State {
    /// Un fichier absent ou illisible donne un état vide.
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Écrit par remplacement, pour ne jamais laisser un fichier à moitié écrit.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    /// Place un dossier en tête des projets récents et oublie les plus anciens.
    pub fn opened(&mut self, root: &Path) {
        self.recent.retain(|p| p != root);
        self.recent.insert(0, root.to_path_buf());
        self.recent.truncate(RECENT);
        let recent = &self.recent;
        self.sessions.retain(|p, _| recent.contains(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_survives_a_round_trip_and_keeps_recent_projects_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sous/state.json");
        assert_eq!(State::load(&path), State::default());
        let mut state = State::default();
        for i in 0..20 {
            let root = PathBuf::from(format!("/p{i}"));
            state.sessions.insert(root.clone(), Session::default());
            state.opened(&root);
        }
        state.opened(Path::new("/p15"));
        assert_eq!(state.recent[0], PathBuf::from("/p15"));
        assert_eq!(state.recent.len(), RECENT);
        assert_eq!(state.sessions.len(), RECENT);
        state.save(&path).unwrap();
        assert_eq!(State::load(&path), state);
    }
}
