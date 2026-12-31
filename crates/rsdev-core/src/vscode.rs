//! Reprendre ses habitudes de VS Code et de ses variantes : réglages, raccourcis et extraits personnels, puis les tâches et les
//! extraits d'un projet, lus sur place dans `.vscode`.
//!
//! Rien n'est écrit chez VS Code. Ce que Kiln ne sait pas reprendre est dit, pas ignoré.

mod launch;

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value as Json;

use crate::{
    settings::{self, Kind, Setting, Value},
    snippets::Snippet,
    structured::strip_jsonc,
    task::Task,
};

/// Une installation trouvée, et son dossier `User`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub name: &'static str,
    pub dir: PathBuf,
}

const EDITORS: [(&str, &str); 5] = [
    ("VS Code", "Code"),
    ("VS Code Insiders", "Code - Insiders"),
    ("VSCodium", "VSCodium"),
    ("Cursor", "Cursor"),
    ("Windsurf", "Windsurf"),
];

/// Un réglage à reprendre, avec sa valeur telle qu'on la montre.
#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub id: &'static str,
    pub label: &'static str,
    pub value: Value,
    pub shown: String,
}

/// Une combinaison (`cmd-shift-p`) et le nom de l'action de Kiln.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: String,
    pub action: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Import {
    pub settings: Vec<Picked>,
    /// Les raccourcis que l'utilisateur a changés dans VS Code.
    pub shortcuts: Vec<Shortcut>,
    pub snippets: BTreeMap<String, Vec<Snippet>>,
    /// Ce qui n'est pas repris, et pourquoi.
    pub skipped: Vec<String>,
}

/// Commande de VS Code, action de Kiln, puis sa combinaison d'origine sur Mac et ailleurs (vide : aucune).
#[rustfmt::skip]
const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("workbench.action.showCommands", "SearchEverywhere", "cmd-shift-p", "ctrl-shift-p"),
    ("workbench.action.quickOpen", "FindFile", "cmd-p", "ctrl-p"),
    ("workbench.action.gotoSymbol", "FileStructure", "cmd-shift-o", "ctrl-shift-o"),
    ("workbench.action.showAllSymbols", "FindSymbol", "cmd-t", "ctrl-t"),
    ("workbench.action.gotoLine", "GoToLine", "ctrl-g", "ctrl-g"),
    ("workbench.action.openRecent", "RecentFiles", "", ""),
    ("editor.action.revealDefinition", "GoToDefinition", "f12", "f12"),
    ("editor.action.goToTypeDefinition", "GoToType", "", ""),
    ("editor.action.goToImplementation", "FindImplementations", "cmd-f12", "ctrl-f12"),
    ("editor.action.goToReferences", "FindUsages", "shift-f12", "shift-f12"),
    ("references-view.showCallHierarchy", "FindCallers", "shift-alt-h", "shift-alt-h"),
    ("editor.action.rename", "Rename", "f2", "f2"),
    ("editor.action.quickFix", "CodeActions", "cmd-.", "ctrl-."),
    ("editor.action.formatDocument", "Format", "shift-alt-f", "shift-alt-f"),
    ("editor.action.commentLine", "ToggleComment", "cmd-/", "ctrl-/"),
    ("editor.action.addSelectionToNextFindMatch", "SelectNextOccurrence", "cmd-d", "ctrl-d"),
    ("editor.action.selectHighlights", "SelectAllOccurrences", "cmd-shift-l", "ctrl-shift-l"),
    ("editor.action.deleteLines", "DeleteLine", "cmd-shift-k", "ctrl-shift-k"),
    ("editor.action.moveLinesUpAction", "MoveLineUp", "alt-up", "alt-up"),
    ("editor.action.moveLinesDownAction", "MoveLineDown", "alt-down", "alt-down"),
    ("editor.action.copyLinesDownAction", "DuplicateLine", "shift-alt-down", "shift-alt-down"),
    ("editor.action.smartSelect.expand", "ExpandSelection", "ctrl-shift-cmd-right", "shift-alt-right"),
    ("editor.action.smartSelect.shrink", "ShrinkSelection", "ctrl-shift-cmd-left", "shift-alt-left"),
    ("editor.action.triggerParameterHints", "ShowParameters", "cmd-shift-space", "ctrl-shift-space"),
    ("editor.action.insertSnippet", "InsertSnippet", "", ""),
    ("editor.action.marker.nextInFiles", "NextProblem", "f8", "f8"),
    ("editor.action.marker.prevInFiles", "PreviousProblem", "shift-f8", "shift-f8"),
    ("workbench.action.editor.nextChange", "NextChange", "alt-f5", "alt-f5"),
    ("workbench.action.editor.previousChange", "PreviousChange", "shift-alt-f5", "shift-alt-f5"),
    ("workbench.action.navigateBack", "GoBack", "ctrl--", "alt-left"),
    ("workbench.action.navigateForward", "GoForward", "ctrl-shift--", "alt-right"),
    ("workbench.action.findInFiles", "FindText", "cmd-shift-f", "ctrl-shift-f"),
    ("workbench.action.replaceInFiles", "ReplaceInFiles", "cmd-shift-h", "ctrl-shift-h"),
    ("workbench.action.toggleSidebarVisibility", "ToggleSidebar", "cmd-b", "ctrl-b"),
    ("workbench.action.togglePanel", "TogglePanel", "cmd-j", "ctrl-j"),
    ("workbench.action.terminal.toggleTerminal", "ToggleTerminal", "ctrl-`", "ctrl-`"),
    ("workbench.actions.view.problems", "ToggleProblems", "cmd-shift-m", "ctrl-shift-m"),
    ("workbench.view.scm", "ToggleCommit", "ctrl-shift-g", "ctrl-shift-g"),
    ("workbench.action.splitEditor", "SplitEditor", "cmd-\\", "ctrl-\\"),
    ("workbench.action.toggleZenMode", "ToggleFocusMode", "", ""),
    ("workbench.action.closeActiveEditor", "CloseTab", "cmd-w", "ctrl-w"),
    ("workbench.action.closeOtherEditors", "CloseOtherTabs", "", ""),
    ("workbench.action.closeAllEditors", "CloseAllTabs", "", ""),
    ("workbench.action.reopenClosedEditor", "ReopenTab", "cmd-shift-t", "ctrl-shift-t"),
    ("workbench.action.files.save", "Save", "cmd-s", "ctrl-s"),
    ("workbench.action.files.saveAll", "SaveAll", "cmd-alt-s", ""),
    ("workbench.action.files.newUntitledFile", "NewFile", "cmd-n", "ctrl-n"),
    ("workbench.action.files.openFolder", "OpenFolder", "cmd-o", "ctrl-o"),
    ("workbench.action.newWindow", "NewWindow", "cmd-shift-n", "ctrl-shift-n"),
    ("workbench.action.openSettings", "ShowSettings", "cmd-,", "ctrl-,"),
    ("workbench.action.tasks.build", "ChooseTask", "cmd-shift-b", "ctrl-shift-b"),
    ("workbench.action.tasks.runTask", "ChooseTask", "", ""),
    ("workbench.action.debug.start", "StartDebug", "f5", "f5"),
    ("workbench.action.debug.stop", "StopDebug", "shift-f5", "shift-f5"),
    ("workbench.action.debug.stepOver", "StepOver", "f10", "f10"),
    ("workbench.action.debug.stepInto", "StepInto", "f11", "f11"),
    ("workbench.action.debug.stepOut", "StepOut", "shift-f11", "shift-f11"),
    ("workbench.action.debug.continue", "Resume", "", ""),
    ("editor.debug.action.toggleBreakpoint", "ToggleBreakpoint", "f9", "f9"),
    ("testing.runAll", "RunTests", "", ""),
    ("testing.runAtCursor", "RunTestAtCursor", "", ""),
    ("testing.debugAtCursor", "DebugTestAtCursor", "", ""),
    ("markdown.showPreview", "TogglePreview", "cmd-shift-v", "ctrl-shift-v"),
    ("workbench.action.zoomIn", "ZoomIn", "cmd-=", "ctrl-="),
    ("workbench.action.zoomOut", "ZoomOut", "cmd--", "ctrl--"),
    ("git.push", "GitPush", "", ""),
    ("git.pull", "GitPull", "", ""),
    ("git.fetch", "GitFetch", "", ""),
    ("git.checkout", "Branches", "", ""),
];

/// Les raccourcis d'origine de VS Code, pour qui n'a que ceux-là dans les doigts.
pub fn defaults(mac: bool) -> Vec<Shortcut> {
    COMMANDS
        .iter()
        .map(|(_, action, on_mac, other)| (action, if mac { on_mac } else { other }))
        .filter(|(_, keys)| !keys.is_empty())
        .map(|(action, keys)| Shortcut {
            keys: (*keys).to_owned(),
            action,
        })
        .collect()
}

/// La combinaison de `action` sur l'autre clavier : ⌘ devient Ctrl, et Ctrl devient ⌘. Rien si l'action n'est pas de celles
/// qui se règlent, ou si la combinaison emploie les deux touches et n'a pas d'équivalent.
pub fn carried(keys: &str, action: &str, from_mac: bool, to_mac: bool) -> Option<String> {
    let mut rows = COMMANDS
        .iter()
        .filter(|(_, a, _, _)| *a == action)
        .peekable();
    rows.peek()?;
    if from_mac == to_mac {
        return Some(keys.to_owned());
    }
    // VS Code a parfois choisi une tout autre combinaison pour l'autre clavier.
    let usual = rows
        .map(|(_, _, mac, other)| if from_mac { (mac, other) } else { (other, mac) })
        .find(|(from, to)| **from == keys && !to.is_empty());
    if let Some((_, to)) = usual {
        return Some((*to).to_owned());
    }
    let (from, to) = if from_mac {
        ("cmd-", "ctrl-")
    } else {
        ("ctrl-", "cmd-")
    };
    let both = keys.split(' ').any(|k| k.contains(from) && k.contains(to));
    (!both).then(|| keys.replace(from, to))
}

/// Les éditeurs de cette famille installés pour l'utilisateur.
pub fn sources() -> Vec<Source> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        crate::platform::home().map(|home| {
            home.join(if cfg!(target_os = "macos") {
                "Library/Application Support"
            } else {
                ".config"
            })
        })
    };
    base.map_or(Vec::new(), |base| found_in(&base))
}

fn found_in(base: &Path) -> Vec<Source> {
    EDITORS
        .iter()
        .map(|(name, dir)| Source {
            name,
            dir: base.join(dir).join("User"),
        })
        .filter(|s| s.dir.is_dir())
        .collect()
}

fn json(path: &Path) -> Result<Option<Json>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{} : {e}", path.display())),
    };
    let text = strip_jsonc(text.trim_start_matches('\u{feff}'));
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| format!("{} : {e}", path.display()))
}

/// Lit ce qu'on peut reprendre de `dir`, un dossier `User`.
pub fn read(dir: &Path) -> Import {
    let mut import = Import::default();
    match json(&dir.join("settings.json")) {
        Ok(Some(Json::Object(map))) => read_settings(&map, &mut import),
        Ok(_) => {}
        Err(error) => import.skipped.push(error),
    }
    match json(&dir.join("keybindings.json")) {
        Ok(Some(Json::Array(list))) => read_shortcuts(&list, &mut import),
        Ok(_) => {}
        Err(error) => import.skipped.push(error),
    }
    for (path, language) in snippet_files(&dir.join("snippets")) {
        match json(&path) {
            Ok(Some(found)) => {
                for (language, snippet) in read_snippets(&found, language.as_deref()) {
                    import.snippets.entry(language).or_default().push(snippet);
                }
            }
            Ok(None) => {}
            Err(error) => import.skipped.push(error),
        }
    }
    import
}

// — Réglages —

fn read_settings(map: &serde_json::Map<String, Json>, import: &mut Import) {
    let mut unknown = Vec::new();
    // Lu à part, plus bas : suivre le système l'emporte sur le thème nommé.
    let apart = "window.autoDetectColorScheme";
    for (key, value) in map.iter().filter(|(key, _)| *key != apart) {
        match setting(key, value) {
            Some(Ok((id, value))) => match accepted(id, value) {
                Some(picked) => {
                    // Deux clés de VS Code peuvent dire la même chose : la dernière lue compte.
                    import.settings.retain(|p| p.id != picked.id);
                    import.settings.push(picked);
                }
                None => import
                    .skipped
                    .push(format!("{key} : cette valeur n'existe pas dans Kiln")),
            },
            Some(Err(why)) => import.skipped.push(format!("{key} : {why}")),
            None => unknown.push(key.as_str()),
        }
    }
    if !unknown.is_empty() {
        const SHOWN: usize = 12;
        let more = match unknown.len().saturating_sub(SHOWN) {
            0 => String::new(),
            n => format!(", et {n} de plus"),
        };
        unknown.truncate(SHOWN);
        import.skipped.push(format!(
            "Réglages sans équivalent : {}{more}",
            unknown.join(", ")
        ));
    }
    if map.get(apart) == Some(&Json::Bool(true))
        && let Some(picked) = accepted("theme", Value::Text("system".into()))
    {
        import.settings.retain(|p| p.id != "theme");
        import.settings.insert(0, picked);
    }
}

/// Le réglage de Kiln qui correspond à une clé de VS Code. `None` : aucun.
fn setting(key: &str, value: &Json) -> Option<Result<(&'static str, Value), String>> {
    let toggle = |id, off: &[&str]| {
        let on = match value {
            Json::Bool(on) => *on,
            Json::String(text) => !off.contains(&text.as_str()),
            _ => return Err("valeur illisible".to_owned()),
        };
        Ok((id, Value::Bool(on)))
    };
    let number = |id| match value.as_f64() {
        Some(n) => Ok((id, Value::Number(n.round() as i64))),
        None => Err("valeur illisible".to_owned()),
    };
    Some(match key {
        "workbench.colorTheme" => {
            let name = value.as_str().unwrap_or_default().to_lowercase();
            let light = ["light", "latte", "day", "dawn", "clair", "jour"];
            let light = light.iter().any(|word| name.contains(word));
            let theme = if light { "light" } else { "dark" };
            Ok(("theme", Value::Text(theme.into())))
        }
        "editor.fontFamily" => {
            let known = settings::find("code_font").map(|s| s.kind);
            let wanted = value.as_str().unwrap_or_default().split(',');
            let mut wanted = wanted.map(|f| f.trim().trim_matches(['\'', '"']));
            let first = wanted.clone().next().unwrap_or_default().to_owned();
            // VS Code prend la première installée ; Kiln, la première qu'il propose.
            let found = match known {
                Some(Kind::Choice(fonts)) => {
                    wanted.find(|w| !w.is_empty() && fonts.iter().any(|(name, _)| name == w))
                }
                _ => None,
            };
            match found {
                Some(font) => Ok(("code_font", Value::Text(font.to_owned()))),
                None => Err(format!("Kiln ne propose pas la police {first}")),
            }
        }
        "editor.fontSize" => number("code_size"),
        "editor.tabSize" => match value.as_u64() {
            Some(n) => Ok(("tab_size", Value::Text(n.to_string()))),
            None => Err("valeur illisible".into()),
        },
        "editor.insertSpaces" => match value {
            Json::Bool(spaces) => Ok(("hard_tabs", Value::Bool(!spaces))),
            _ => Err("valeur illisible".into()),
        },
        "editor.wordWrap" => toggle("soft_wrap", &["off"]),
        "editor.lineNumbers" => toggle("line_numbers", &["off"]),
        "editor.guides.indentation" => toggle("indent_guides", &[]),
        "editor.folding" => toggle("folding", &[]),
        "editor.renderWhitespace" => toggle("whitespace", &["none", "selection", "trailing"]),
        "editor.formatOnSave" => toggle("format_on_save", &[]),
        "editor.inlayHints.enabled" => toggle("hints", &["off", "offUnlessPressed"]),
        "files.autoSave" => toggle("autosave", &["off"]),
        "eslint.enable" => toggle("lint", &[]),
        "eslint.run" => toggle("lint_on_type", &["onSave"]),
        "editor.codeActionsOnSave" => {
            // Un objet (`"source.fixAll": "explicit"`) ou une liste de noms.
            let on = |name: &str, value: &Json| {
                name.starts_with("source.fixAll")
                    && !matches!(value.as_str(), Some("never"))
                    && value != &Json::Bool(false)
            };
            let on = match value {
                Json::Object(map) => map.iter().any(|(name, v)| on(name, v)),
                Json::Array(list) => list.iter().any(|v| on(v.as_str().unwrap_or_default(), v)),
                _ => false,
            };
            Ok(("fix_on_save", Value::Bool(on)))
        }
        _ => return None,
    })
}

/// La valeur telle que Kiln la garderait, ou `None` s'il n'en veut pas.
fn accepted(id: &'static str, value: Value) -> Option<Picked> {
    let setting: &'static Setting = settings::find(id)?;
    let mut trial = crate::state::State::default();
    settings::set(&mut trial, id, value).ok()?;
    let value = settings::get(&trial, id)?;
    let shown = match (&value, setting.kind) {
        (Value::Bool(on), _) => if *on { "oui" } else { "non" }.to_owned(),
        (Value::Number(n), Kind::Number { unit, .. }) => format!("{n} {unit}"),
        (Value::Text(text), Kind::Choice(options)) => (options.iter())
            .find(|(v, _)| v == text)
            .map_or(text.clone(), |(_, label)| (*label).to_owned()),
        _ => String::new(),
    };
    Some(Picked {
        id,
        label: setting.label,
        value,
        shown,
    })
}

// — Raccourcis —

/// `cmd+shift+p` devient `cmd-shift-p`, et `cmd+k cmd+s` une suite. `None` : une touche que Kiln ne sait pas nommer.
fn keys(text: &str) -> Option<String> {
    let strokes = text.split_whitespace().map(|stroke| {
        let stroke = stroke.to_lowercase();
        // La touche « + » elle-même finit par « ++ ».
        let (modifiers, key) = match stroke.strip_suffix("++") {
            Some(modifiers) => (modifiers, "+"),
            None => stroke.rsplit_once('+').unwrap_or(("", &stroke)),
        };
        let mut out = Vec::new();
        for modifier in modifiers.split('+').filter(|m| !m.is_empty()) {
            out.push(match modifier {
                "cmd" | "meta" | "win" => "cmd",
                "ctrl" => "ctrl",
                "alt" => "alt",
                "shift" => "shift",
                _ => return None,
            });
        }
        let named = [
            "up",
            "down",
            "left",
            "right",
            "home",
            "end",
            "pageup",
            "pagedown",
            "enter",
            "escape",
            "space",
            "tab",
            "delete",
            "backspace",
            "insert",
        ];
        let function = (key.strip_prefix('f'))
            .is_some_and(|n| n.parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)));
        // Une touche seule qui écrit ne peut pas devenir un raccourci : on ne pourrait plus la taper.
        let single = key.chars().count() == 1 && out.iter().any(|m| *m != "shift");
        let bare = [
            "enter",
            "space",
            "tab",
            "delete",
            "backspace",
            "up",
            "down",
            "left",
            "right",
        ];
        let usable = function
            || single
            || (named.contains(&key) && !(out.is_empty() && bare.contains(&key)));
        if !usable {
            return None;
        }
        out.push(key);
        Some(out.join("-"))
    });
    strokes
        .collect::<Option<Vec<_>>>()
        .filter(|s| !s.is_empty())
        .map(|s| s.join(" "))
}

fn read_shortcuts(list: &[Json], import: &mut Import) {
    // Des conditions qui veulent seulement dire « dans l'éditeur ».
    const EDITING: [&str; 6] = [
        "editorTextFocus",
        "textInputFocus",
        "editorFocus",
        "editorTextFocus && !editorReadonly",
        "editorIsOpen",
        "inputFocus",
    ];
    let mut skipped = Vec::new();
    for item in list {
        let (Some(written), Some(command)) = (item["key"].as_str(), item["command"].as_str())
        else {
            continue;
        };
        // « -commande » retire un raccourci d'origine de VS Code : Kiln n'a pas les mêmes.
        if command.is_empty() || command.starts_with('-') {
            continue;
        }
        let action = COMMANDS.iter().find(|(name, ..)| *name == command);
        let when = item["when"].as_str().unwrap_or_default().trim();
        match (action, keys(written)) {
            (None, _) => skipped.push(format!("{written} ({command})")),
            (_, None) => skipped.push(format!("{written} (touche inconnue)")),
            _ if !when.is_empty() && !EDITING.contains(&when) => {
                skipped.push(format!("{written} (seulement si {when})"));
            }
            (Some((_, action, ..)), Some(keys)) => {
                import.shortcuts.retain(|s| s.keys != keys);
                import.shortcuts.push(Shortcut { keys, action });
            }
        }
    }
    if !skipped.is_empty() {
        import.skipped.push(format!(
            "Raccourcis sans équivalent : {}",
            skipped.join(", ")
        ));
    }
}

/// `cmd-shift-p` écrit comme dans les menus de Kiln : `⇧⌘P`.
pub fn glyphs(keys: &str) -> String {
    keys.split(' ')
        .map(|stroke| {
            // La touche « - » elle-même finit par « -- ».
            let (modifiers, key) = match stroke.strip_suffix("--") {
                Some(modifiers) => (modifiers, "-"),
                None => stroke.rsplit_once('-').unwrap_or(("", stroke)),
            };
            let held: Vec<&str> = modifiers.split('-').collect();
            let mut out = String::new();
            for (name, glyph) in [("ctrl", '⌃'), ("alt", '⌥'), ("shift", '⇧'), ("cmd", '⌘')]
            {
                if held.contains(&name) {
                    out.push(glyph);
                }
            }
            match key {
                "up" => out.push('↑'),
                "down" => out.push('↓'),
                "left" => out.push('←'),
                "right" => out.push('→'),
                "enter" => out.push('⏎'),
                "space" => out.push_str("Espace"),
                "escape" => out.push_str("Échap"),
                key => out.push_str(&key.to_uppercase()),
            }
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

// — Extraits —

/// Les fichiers d'extraits d'un dossier : `rust.json` vaut pour Rust, `*.code-snippets` dit lui-même pour quoi.
fn snippet_files(dir: &Path) -> Vec<(PathBuf, Option<String>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|path| {
            let stem = path.file_stem()?.to_str()?.to_owned();
            match path.extension()?.to_str()? {
                "json" => Some((path, Some(stem))),
                "code-snippets" => Some((path, None)),
                _ => None,
            }
        })
        .collect();
    files.sort();
    files
}

/// Le nom que Kiln donne à un langage de VS Code.
fn language(name: &str) -> &str {
    match name {
        "shellscript" => "bash",
        "typescriptreact" => "tsx",
        "javascriptreact" => "javascript",
        "jsonc" => "json",
        "makefile" => "make",
        "" => "all",
        name => name,
    }
}

fn read_snippets(found: &Json, file: Option<&str>) -> Vec<(String, Snippet)> {
    let lines = |value: &Json| match value {
        Json::String(text) => vec![text.clone()],
        Json::Array(list) => (list.iter())
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for (name, item) in found.as_object().into_iter().flatten() {
        let body = lines(&item["body"]).join("\n");
        if body.is_empty() {
            continue;
        }
        let scope = file.unwrap_or_else(|| item["scope"].as_str().unwrap_or_default());
        for prefix in lines(&item["prefix"]) {
            for scope in scope.split(',') {
                out.push((
                    language(scope.trim()).to_owned(),
                    Snippet {
                        prefix: prefix.trim().to_owned(),
                        description: item["description"].as_str().unwrap_or(name).to_owned(),
                        body: body.clone(),
                    },
                ));
            }
        }
    }
    out.retain(|(_, s)| !s.prefix.is_empty());
    out
}

/// Les extraits du projet (`.vscode/*.code-snippets`) pour ce langage.
pub fn project_snippets(root: &Path, wanted: &str) -> Vec<Snippet> {
    snippet_files(&root.join(".vscode"))
        .into_iter()
        .filter(|(_, language)| language.is_none())
        .filter_map(|(path, _)| json(&path).ok()?)
        .flat_map(|found| read_snippets(&found, None))
        .filter(|(language, _)| language == wanted || language == "all")
        .map(|(_, snippet)| snippet)
        .collect()
}

/// Ajoute des extraits au fichier de l'utilisateur. Les siens restent : un même préfixe n'est pas remplacé. Rend le nombre
/// d'extraits ajoutés.
pub fn add_snippets(
    file: &Path,
    snippets: &BTreeMap<String, Vec<Snippet>>,
) -> Result<usize, String> {
    use std::io::Write as _;
    let mut all = match fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Json::Object(Default::default()),
        Err(e) => return Err(e.to_string()),
        // Illisible, il n'est pas remplacé : ce serait perdre ce qu'il contient.
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{} : {e}", file.display()))?,
    };
    let map =
        (all.as_object_mut()).ok_or("le fichier d'extraits de Kiln n'a pas la forme attendue")?;
    let mut added = 0;
    for (language, list) in snippets {
        let there = map
            .entry(language.clone())
            .or_insert_with(|| Json::Array(Vec::new()))
            .as_array_mut()
            .ok_or("le fichier d'extraits de Kiln n'a pas la forme attendue")?;
        for snippet in list {
            if there.iter().any(|s| s["prefix"] == snippet.prefix.as_str()) {
                continue;
            }
            there.push(serde_json::json!({
                "prefix": snippet.prefix,
                "description": snippet.description,
                "body": snippet.body,
            }));
            added += 1;
        }
    }
    if added > 0 {
        let dir = file.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut draft = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
        draft.write_all(&text).map_err(|e| e.to_string())?;
        draft.persist(file).map_err(|e| e.to_string())?;
    }
    Ok(added)
}

// — Tâches et lancements du projet —

pub use launch::{launch, launches};

/// Les tâches de `.vscode/tasks.json` que Kiln sait lancer. Comme les autres, elles demandent un projet approuvé.
pub fn tasks(root: &Path) -> Vec<Task> {
    let Ok(Some(file)) = json(&root.join(".vscode/tasks.json")) else {
        return Vec::new();
    };
    (file["tasks"].as_array().into_iter().flatten())
        .filter_map(|item| task(root, &file, item))
        .collect()
}

/// La clé des réglages propres à ce système dans les fichiers de VS Code.
fn system() -> &'static str {
    if cfg!(target_os = "macos") {
        "osx"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

/// `None` quand la tâche en appelle d'autres ou emploie une variable que Kiln ne connaît pas : la lancer à moitié tromperait.
fn task(root: &Path, file: &Json, item: &Json) -> Option<Task> {
    let system = system();
    // Le système d'abord, puis la tâche, puis le fichier.
    let get = |name: &str| {
        [
            &item[system][name],
            &item[name],
            &file[system][name],
            &file[name],
        ]
        .into_iter()
        .find(|v| !v.is_null())
    };
    if !item["dependsOn"].is_null() {
        return None;
    }
    let own = |name: &str| {
        [&item[system][name], &item[name]]
            .into_iter()
            .find(|v| !v.is_null())
    };
    let options = get("options").cloned().unwrap_or_default();
    let dir = match options["cwd"].as_str() {
        Some(dir) => root.join(resolve(dir, root, None)?),
        None => root.to_owned(),
    };
    let kind = item["type"]
        .as_str()
        .or(file["type"].as_str())
        .unwrap_or("process");
    let (label, program, args) = if kind == "npm" {
        let script = item["script"].as_str()?;
        let dir = item["path"].as_str().unwrap_or_default();
        let label = item["label"]
            .as_str()
            .map_or(format!("npm run {script}"), str::to_owned);
        let dir = (!dir.is_empty()).then(|| root.join(dir));
        return Some(Task {
            label,
            program: "npm".into(),
            args: vec!["run".into(), script.into()],
            dir,
        });
    } else if kind == "shell" || kind == "process" {
        let command = resolve(own("command").and_then(word)?.as_str(), root, None)?;
        let args = own("args")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        let args: Vec<String> = (args.iter())
            .map(|a| resolve(&word(a)?, root, None))
            .collect::<Option<_>>()?;
        let label = item["label"].as_str().or(item["taskName"].as_str());
        let label = label.map_or_else(|| command.clone(), str::to_owned);
        if kind == "process" {
            (label, command, args)
        } else if cfg!(windows) {
            let line = [vec![command], args].concat().join(" ");
            (label, "cmd".into(), vec!["/D".into(), "/C".into(), line])
        } else {
            // La commande est du shell ; ses arguments, des mots à protéger.
            let args = args.iter().map(|a| quoted(a));
            let line: Vec<String> = std::iter::once(command).chain(args).collect();
            (label, "/bin/sh".into(), vec!["-c".into(), line.join(" ")])
        }
    } else {
        return None;
    };
    let mut task = Task {
        label,
        program,
        args,
        dir: (dir != root).then_some(dir),
    };
    let env = options["env"].as_object().into_iter().flatten();
    let env: Vec<String> = env
        .map(|(name, value)| Some(format!("{name}={}", resolve(value.as_str()?, root, None)?)))
        .collect::<Option<_>>()?;
    if !env.is_empty() {
        // Windows n'a pas `env` : sans ses variables, la tâche ne ferait pas ce qu'elle dit.
        if cfg!(windows) {
            return None;
        }
        let command = std::mem::replace(&mut task.program, "/usr/bin/env".into());
        task.args = [env, vec![command], task.args].concat();
    }
    Some(task)
}

/// Un mot de commande : du texte, ou `{ "value": …, "quoting": … }`.
fn word(value: &Json) -> Option<String> {
    let text = value.as_str().or_else(|| value["value"].as_str())?;
    Some(text.to_owned())
}

fn quoted(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./=:@%+,".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// Remplace les variables que Kiln connaît ; `None` s'il en reste. Celles du fichier ouvert demandent `active`.
fn resolve(text: &str, root: &Path, active: Option<&Path>) -> Option<String> {
    let relative = |path: &Path| path.strip_prefix(root).unwrap_or(path).to_path_buf();
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let end = start + rest[start..].find('}')?;
        out.push_str(&rest[..start]);
        match &rest[start + 2..end] {
            "workspaceFolder" | "workspaceRoot" | "cwd" => out.push_str(root.to_str()?),
            "workspaceFolderBasename" => out.push_str(root.file_name()?.to_str()?),
            "pathSeparator" | "/" => out.push(std::path::MAIN_SEPARATOR),
            "file" => out.push_str(active?.to_str()?),
            "relativeFile" => out.push_str(relative(active?).to_str()?),
            "fileDirname" => out.push_str(active?.parent()?.to_str()?),
            "relativeFileDirname" => out.push_str(relative(active?.parent()?).to_str()?),
            "fileBasename" => out.push_str(active?.file_name()?.to_str()?),
            "fileBasenameNoExtension" => out.push_str(active?.file_stem()?.to_str()?),
            "userHome" => out.push_str(crate::platform::home()?.to_str()?),
            name => out.push_str(&std::env::var(name.strip_prefix("env:")?).unwrap_or_default()),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    #[test]
    fn settings_are_translated_and_the_rest_is_named() {
        let dir = folder(&[(
            "settings.json",
            r#"{
                // Avec des commentaires, et une virgule finale.
                "workbench.colorTheme": "Quiet Light",
                "editor.fontSize": 200,
                "editor.tabSize": 2,
                "editor.insertSpaces": false,
                "editor.wordWrap": "bounded",
                "editor.fontFamily": "Police Absente, monospace",
                "editor.codeActionsOnSave": { "source.fixAll.eslint": "explicit" },
                "files.autoSave": "off",
                "editor.minimap.enabled": false,
            }"#,
        )]);
        let import = read(dir.path());
        let shown = |id: &str| {
            let found = import.settings.iter().find(|p| p.id == id);
            found.map(|p| p.shown.clone()).unwrap_or_default()
        };
        assert!(
            import
                .settings
                .iter()
                .any(|p| p.value == Value::Text("light".into()))
        );
        assert_eq!(shown("tab_size"), "2");
        assert_eq!(
            (shown("hard_tabs"), shown("soft_wrap")),
            ("oui".into(), "oui".into())
        );
        assert_eq!(
            (shown("fix_on_save"), shown("autosave")),
            ("oui".into(), "non".into())
        );
        // Hors bornes : ramené à ce que Kiln accepte.
        let Kind::Number { max, unit, .. } = settings::find("code_size").unwrap().kind else {
            panic!()
        };
        assert_eq!(shown("code_size"), format!("{max} {unit}"));
        assert!(import.skipped.iter().any(|s| s.contains("Police Absente")));
        assert!(
            import
                .skipped
                .iter()
                .any(|s| s.contains("editor.minimap.enabled"))
        );
    }

    #[test]
    fn a_broken_file_is_reported_and_the_others_are_read() {
        let dir = folder(&[
            ("settings.json", "{ pas du json"),
            (
                "keybindings.json",
                r#"[{"key": "f12", "command": "editor.action.rename"}]"#,
            ),
        ]);
        let import = read(dir.path());
        assert_eq!((import.settings.len(), import.shortcuts.len()), (0, 1));
        assert!(import.skipped[0].contains("settings.json"));
        assert_eq!(read(Path::new("/nulle/part")), Import::default());
    }

    #[test]
    fn personal_shortcuts_are_read_and_removals_ignored() {
        let dir = folder(&[(
            "keybindings.json",
            r#"[
                {"key": "ctrl+alt+R", "command": "editor.action.rename", "when": "editorTextFocus"},
                {"key": "cmd+k cmd+f", "command": "editor.action.formatDocument"},
                {"key": "ctrl+shift+-", "command": "workbench.action.navigateForward"},
                {"key": "cmd++", "command": "workbench.action.zoomIn"},
                {"key": "cmd+d", "command": "-editor.action.addSelectionToNextFindMatch"},
                {"key": "x", "command": "editor.action.deleteLines"},
                {"key": "f7", "command": "git.push", "when": "scmRepository"},
                {"key": "f6", "command": "extension.inconnue"}
            ]"#,
        )]);
        let import = read(dir.path());
        let found: Vec<_> = (import.shortcuts.iter())
            .map(|s| (s.keys.as_str(), s.action))
            .collect();
        assert_eq!(
            found,
            [
                ("ctrl-alt-r", "Rename"),
                ("cmd-k cmd-f", "Format"),
                ("ctrl-shift--", "GoForward"),
                ("cmd-+", "ZoomIn"),
            ]
        );
        let skipped = &import.skipped[0];
        for part in [
            "x (touche",
            "f7 (seulement si scmRepository)",
            "extension.inconnue",
        ] {
            assert!(skipped.contains(part), "{skipped}");
        }
    }

    #[test]
    fn default_shortcuts_never_share_keys() {
        for mac in [true, false] {
            let all = defaults(mac);
            let unique: std::collections::BTreeSet<_> = all.iter().map(|s| &s.keys).collect();
            assert_eq!(unique.len(), all.len());
            assert!(all.iter().all(|s| mac || !s.keys.contains("cmd")));
        }
        assert_eq!(glyphs("cmd-shift-p"), "⇧⌘P");
        assert_eq!(glyphs("ctrl-shift--"), "⌃⇧-");
        assert_eq!(glyphs("cmd-k cmd-s"), "⌘K ⌘S");
        assert_eq!(glyphs("f12"), "F12");
    }

    #[test]
    fn snippets_join_mine_without_replacing_them() {
        let dir = folder(&[
            (
                "User/snippets/shellscript.json",
                r#"{"Boucle": {"prefix": ["for", "boucle"], "body": ["for x in $1; do", "\t$0", "done"]}}"#,
            ),
            (
                "User/snippets/a.code-snippets",
                r#"{"Log": {"scope": "javascript,typescript", "prefix": "log", "body": "console.log($1)"}}"#,
            ),
            (
                "snippets.json",
                r#"{"bash": [{"prefix": "for", "body": "le mien"}]}"#,
            ),
        ]);
        let import = read(&dir.path().join("User"));
        assert_eq!(import.snippets["bash"].len(), 2);
        assert_eq!(
            import.snippets["bash"][0].body,
            "for x in $1; do\n\t$0\ndone"
        );
        let file = dir.path().join("snippets.json");
        assert_eq!(add_snippets(&file, &import.snippets), Ok(3));
        assert_eq!(
            add_snippets(&file, &import.snippets),
            Ok(0),
            "deux fois sans doublon"
        );
        let mine = crate::snippets::from_file(&file, "bash");
        assert_eq!(
            mine.iter().find(|s| s.prefix == "for").unwrap().body,
            "le mien"
        );
        assert_eq!(crate::snippets::from_file(&file, "typescript").len(), 1);
        fs::write(&file, "cassé").unwrap();
        assert!(add_snippets(&file, &import.snippets).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "cassé");
    }

    #[cfg(unix)]
    #[test]
    fn project_tasks_run_as_written_or_not_at_all() {
        let dir = folder(&[(
            ".vscode/tasks.json",
            r#"{
                "version": "2.0.0",
                "tasks": [
                    {"type": "npm", "script": "start"},
                    {"label": "salut", "type": "shell", "command": "echo un && echo",
                     "args": ["l'été", "${workspaceFolderBasename}"], "options": {"env": {"A": "1"}}},
                    {"label": "ailleurs", "command": "make", "args": ["x"], "options": {"cwd": "${workspaceFolder}/sous"}},
                    {"label": "tout", "dependsOn": ["salut"]},
                    {"label": "demande", "type": "shell", "command": "echo ${input:nom}"},
                    {"label": "autre", "type": "gulp", "task": "x"},
                ]
            }"#,
        )]);
        let root = dir.path();
        let tasks = tasks(root);
        let labels: Vec<_> = tasks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["npm run start", "salut", "ailleurs"]);
        assert_eq!(tasks[2].dir, Some(root.join("sous")));
        let out = std::process::Command::new(&tasks[1].program)
            .args(&tasks[1].args)
            .output()
            .unwrap();
        let name = root.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!("un\nl'été {name}\n")
        );
    }

    #[test]
    fn every_known_editor_is_found() {
        let dir = folder(&[("Code/User/settings.json", "{}"), ("Cursor/User/x", "")]);
        let found: Vec<_> = found_in(dir.path()).into_iter().map(|s| s.name).collect();
        assert_eq!(found, ["VS Code", "Cursor"]);
    }
}
