//! Les réglages d'une machine à l'autre, par un fichier dans un dossier que les machines ont en commun (iCloud Drive, Dropbox,
//! Syncthing, un partage réseau…). Kiln n'envoie rien lui-même.
//!
//! Le fichier ne contient que l'apparence, l'éditeur, la qualité du code, les raccourcis et les extraits. Ni clé, ni projet, ni
//! accord, ni adresse n'y entre : ce qui protège une machine se décide sur elle. Ce qui en vient est vérifié comme une saisie.
//!
//! Chaque machine retient ce qu'elle a échangé la dernière fois : seul ce qui a changé depuis voyage, valeur par valeur.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::{
    settings::{self, Category, Value},
    state::State,
    vscode,
};

/// Le nom du fichier dans le dossier commun.
pub const NAME: &str = "kiln-reglages.json";
const VERSION: u32 = 1;
const MAX: u64 = 1024 * 1024;
const SHORTCUTS: &str = "raccourcis";
const SNIPPETS: &str = "extraits/";

/// `reglages/theme`, `raccourcis`, `extraits/rust/tf`.
type Items = BTreeMap<String, Json>;

#[derive(Serialize, Deserialize)]
struct Shared {
    version: u32,
    valeurs: Items,
}

/// Les raccourcis, et le clavier pour lequel ils sont écrits.
#[derive(Serialize, Deserialize)]
struct Keys {
    mac: bool,
    touches: BTreeMap<String, String>,
}

/// Qui l'emporte quand une valeur diffère des deux côtés sans qu'on sache laquelle est la plus récente.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Here,
    Folder,
}

/// Le partage de cette machine : le dossier, et ce qui a été échangé la dernière fois.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub dir: PathBuf,
    /// Le fichier commun tel qu'il était.
    seen: Items,
    /// Les valeurs d'ici au même moment : elles diffèrent quand une police n'existe pas ici, par exemple.
    here: Items,
}

/// Ce qu'un échange a donné.
#[derive(Debug)]
pub struct Exchange {
    /// À enregistrer une fois le fichier commun écrit.
    pub link: Link,
    /// Le nouveau contenu du fichier commun, s'il change.
    pub write: Option<Vec<u8>>,
    /// Les valeurs qui viennent de changer ici.
    pub arrived: BTreeSet<String>,
}

impl Exchange {
    /// Les raccourcis ont-ils changé ?
    pub fn shortcuts(&self) -> bool {
        self.arrived.contains(SHORTCUTS)
    }
}

impl Link {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            seen: Items::new(),
            here: Items::new(),
        }
    }

    fn file(store: &Path) -> PathBuf {
        store.with_file_name("partage.json")
    }

    /// Le partage choisi sur cette machine, à côté de l'état `store`.
    pub fn load(store: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(Self::file(store)).ok()?).ok()
    }

    pub fn save(&self, store: &Path) -> Result<(), String> {
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        replace(&Self::file(store), &text, false)
    }

    /// Cesse de partager. Le fichier commun reste pour les autres machines.
    pub fn forget(store: &Path) -> Result<(), String> {
        match fs::remove_file(Self::file(store)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// Écrit par remplacement, pour ne jamais laisser un fichier à moitié écrit.
#[cfg_attr(not(unix), allow(unused_mut, unused_variables))]
fn replace(file: &Path, text: &[u8], common: bool) -> Result<(), String> {
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut draft = tempfile::Builder::new();
    // Sur un partage réseau, les autres machines n'ont pas forcément le même utilisateur : les droits habituels du dossier.
    #[cfg(unix)]
    if common {
        use std::os::unix::fs::PermissionsExt as _;
        draft.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut draft = draft.tempfile_in(dir).map_err(|e| e.to_string())?;
    draft.write_all(text).map_err(|e| e.to_string())?;
    draft.persist(file).map_err(|e| e.to_string())?;
    Ok(())
}

/// Le fichier commun, `None` s'il n'y est pas encore. Peut être lent : le dossier est parfois sur le réseau.
pub fn read(dir: &Path) -> Result<Option<Vec<u8>>, String> {
    if !dir.is_dir() {
        return Err(format!("le dossier {} est introuvable", dir.display()));
    }
    let file = dir.join(NAME);
    let meta = match fs::metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        meta => meta.map_err(|e| format!("{} : {e}", file.display()))?,
    };
    if !meta.is_file() || meta.len() > MAX {
        return Err(format!(
            "{} n'est pas un fichier de réglages",
            file.display()
        ));
    }
    fs::read(&file)
        .map(Some)
        .map_err(|e| format!("{} : {e}", file.display()))
}

/// Écrit le fichier commun s'il est encore tel qu'il a été lu. `false` : une autre machine est passée entre-temps.
pub fn write(dir: &Path, before: Option<&[u8]>, text: &[u8]) -> Result<bool, String> {
    if read(dir)?.as_deref() != before {
        return Ok(false);
    }
    replace(&dir.join(NAME), text, true)
        .map(|()| true)
        .map_err(|e| format!("{} : {e}", dir.join(NAME).display()))
}

/// Le contenu du fichier commun. Un fichier abîmé, ou à moitié arrivé, est refusé plutôt que pris pour un fichier vide.
fn parse(bytes: &[u8]) -> Result<Items, String> {
    let shared: Shared = serde_json::from_slice(bytes)
        .map_err(|_| format!("{NAME} est illisible : il arrive peut-être encore"))?;
    if shared.version > VERSION {
        return Err(format!(
            "{NAME} vient d'une version plus récente de Kiln : mettez celle-ci à jour"
        ));
    }
    Ok(shared.valeurs)
}

/// Ce fichier est-il lisible ?
pub fn check(bytes: &[u8]) -> Result<(), String> {
    parse(bytes).map(drop)
}

/// La sécurité et les limites de mémoire ou de cœurs restent propres à chaque machine.
fn travels(category: Category) -> bool {
    match category {
        Category::Appearance | Category::Editor | Category::Quality => true,
        Category::Performance | Category::Security => false,
    }
}

/// Ce que cette machine a à partager.
fn collect(state: &State, snippets: &Json, mac: bool) -> Items {
    let mut items = Items::new();
    for setting in settings::all().iter().filter(|s| travels(s.category)) {
        let value = match settings::get(state, setting.id) {
            Some(Value::Bool(b)) => b.into(),
            Some(Value::Number(n)) => n.into(),
            Some(Value::Text(t)) => t.into(),
            None => continue,
        };
        items.insert(format!("reglages/{}", setting.id), value);
    }
    let touches = state.shortcuts.clone();
    items.extend(
        serde_json::to_value(Keys { mac, touches })
            .ok()
            .map(|keys| (SHORTCUTS.to_owned(), keys)),
    );
    for (language, list) in snippets.as_object().into_iter().flatten() {
        for item in list.as_array().into_iter().flatten() {
            if let Some(prefix) = prefix(item) {
                items.insert(format!("{SNIPPETS}{language}/{prefix}"), item.clone());
            }
        }
    }
    items
}

fn prefix(snippet: &Json) -> Option<&str> {
    let prefix = snippet.get("prefix")?.as_str()?.trim();
    (!prefix.is_empty()).then_some(prefix)
}

/// Pose ici une valeur venue du dossier. Ce que cette version ou cette machine ne connaît pas est laissé.
fn apply(key: &str, value: Option<&Json>, state: &mut State, snippets: &mut Json, mac: bool) {
    if let Some(name) = key.strip_prefix(SNIPPETS) {
        if let Some((language, prefix)) = name.split_once('/') {
            place(snippets, language, prefix, value);
        }
        return;
    }
    let Some(value) = value else { return };
    if key == SHORTCUTS {
        if let Ok(keys) = Keys::deserialize(value) {
            state.shortcuts = (keys.touches.iter())
                .filter_map(|(keys_there, action)| {
                    let here = vscode::carried(keys_there, action, keys.mac, mac)?;
                    commands(&here).then(|| (here, action.clone()))
                })
                .collect();
        }
        return;
    }
    let known = key
        .strip_prefix("reglages/")
        .and_then(settings::find)
        .filter(|s| travels(s.category));
    let value = match value {
        Json::Bool(b) => Some(Value::Bool(*b)),
        Json::Number(n) => n.as_i64().map(Value::Number),
        Json::String(t) => Some(Value::Text(t.clone())),
        _ => None,
    };
    if let (Some(setting), Some(value)) = (known, value) {
        // Refusé : une police que ce système n'a pas, par exemple. La valeur d'ici reste.
        settings::set(state, setting.id, value).ok();
    }
}

/// Une combinaison qui commence par une touche de commande ou de fonction. Une lettre seule empêcherait de taper.
fn commands(keys: &str) -> bool {
    let first = keys.split(' ').next().unwrap_or_default();
    let function = (first.rsplit('-').next())
        .and_then(|key| key.strip_prefix('f'))
        .is_some_and(|n| n.parse::<u8>().is_ok());
    function || ["cmd-", "ctrl-", "alt-"].iter().any(|m| first.contains(m))
}

fn place(snippets: &mut Json, language: &str, name: &str, value: Option<&Json>) {
    let Some(map) = snippets.as_object_mut() else {
        return;
    };
    let Some(value) = value else {
        if let Some(list) = map.get_mut(language).and_then(Json::as_array_mut) {
            list.retain(|s| prefix(s) != Some(name));
        }
        return;
    };
    let body = value.get("body").is_some_and(|body| {
        let lines = |l: &Vec<Json>| l.iter().all(Json::is_string);
        body.is_string() || body.as_array().is_some_and(lines)
    });
    if !body || prefix(value) != Some(name) {
        return;
    }
    let list = map
        .entry(language)
        .or_insert_with(|| Json::Array(Vec::new()));
    if let Some(list) = list.as_array_mut() {
        // De deux extraits de même préfixe, le dernier est celui qui sert.
        match list.iter_mut().rfind(|s| prefix(s) == Some(name)) {
            Some(there) => there.clone_from(value),
            None => list.push(value.clone()),
        }
    }
}

/// Rapproche cette machine et le fichier commun. Rend le nouveau contenu du fichier et le partage à retenir.
fn merge(
    link: &Link,
    folder: Option<&Items>,
    state: &mut State,
    snippets: &mut Json,
    side: Side,
    mac: bool,
) -> (Items, Link) {
    let here = collect(state, snippets, mac);
    // Un fichier qui a disparu n'est pas un fichier vidé : il est réécrit, et rien n'est effacé ici.
    let there = folder.unwrap_or(&link.seen);
    let mut next = there.clone();
    let keys: BTreeSet<&String> = [&here, there, &link.seen, &link.here]
        .into_iter()
        .flat_map(Items::keys)
        .collect();
    for key in keys {
        let (ours, theirs) = (here.get(key), there.get(key));
        if ours == theirs {
            continue;
        }
        let changed_here = ours != link.here.get(key);
        let changed_there = theirs != link.seen.get(key);
        // Entre un effacement et une modification, la modification reste.
        let folder_wins = match (ours, theirs) {
            (None, _) => true,
            (_, None) => false,
            _ => side == Side::Folder,
        };
        if changed_there && (!changed_here || folder_wins) {
            apply(key, theirs, state, snippets, mac);
        } else if changed_here {
            match ours {
                Some(ours) => next.insert(key.clone(), ours.clone()),
                None => next.remove(key),
            };
        }
    }
    let link = Link {
        dir: link.dir.clone(),
        seen: next.clone(),
        here: collect(state, snippets, mac),
    };
    (next, link)
}

/// Échange avec le contenu `folder` du fichier commun : les valeurs reçues sont enregistrées dans l'état `store` et les extraits
/// à côté de lui. Reste à écrire le fichier commun, puis à retenir le partage.
pub fn exchange(
    store: &Path,
    link: &Link,
    folder: Option<&[u8]>,
    side: Side,
) -> Result<Exchange, String> {
    let items = folder.map(parse).transpose()?;
    let mac = cfg!(target_os = "macos");
    let mut state = State::load(store);
    let file = store.with_file_name("snippets.json");
    let mut snippets = match fs::read(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Json::Object(Default::default()),
        Err(e) => return Err(format!("{} : {e}", file.display())),
        // Illisible, il passerait pour vidé, et les extraits s'effaceraient partout.
        Ok(text) => serde_json::from_slice(&text)
            .ok()
            .filter(Json::is_object)
            .ok_or_else(|| format!("{} est illisible", file.display()))?,
    };
    let (old_state, old_snippets) = (state.clone(), snippets.clone());
    let before = collect(&state, &snippets, mac);
    let (next, new) = merge(link, items.as_ref(), &mut state, &mut snippets, side, mac);
    if snippets != old_snippets {
        // La première fois, des extraits d'ici peuvent être remplacés : l'ancien fichier reste à côté.
        if link.here.is_empty() && file.exists() {
            fs::copy(&file, file.with_file_name("snippets.avant-partage.json"))
                .map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_vec_pretty(&snippets).map_err(|e| e.to_string())?;
        replace(&file, &text, false)?;
    }
    if state != old_state {
        state.save(store).map_err(|e| e.to_string())?;
    }
    let arrived = (before.keys().chain(new.here.keys()))
        .filter(|key| before.get(*key) != new.here.get(*key))
        .cloned()
        .collect();
    let write = (items.as_ref() != Some(&next))
        .then(|| {
            serde_json::to_vec_pretty(&Shared {
                version: VERSION,
                valeurs: next,
            })
        })
        .transpose()
        .map_err(|e| e.to_string())?;
    Ok(Exchange {
        link: new,
        write,
        arrived,
    })
}

#[cfg(test)]
mod tests;
