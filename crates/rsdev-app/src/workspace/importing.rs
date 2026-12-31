//! Reprendre de VS Code : l'écran, ce qu'il change, et les raccourcis repris.

use std::rc::Rc;

use rsdev_core::{platform, settings, snippets, vscode};

use super::{viewers::Viewer, *};
use crate::import_view::{ImportEvent, ImportView};

/// L'action de ce nom : une de Kiln, ou une de son éditeur (« Aller à la définition »).
fn action(name: &str, cx: &App) -> Option<Box<dyn Action>> {
    ["rsdev", "input"]
        .iter()
        .find_map(|space| cx.build_action(&format!("{space}::{name}"), None).ok())
}

/// Lie les raccourcis repris, après ceux de Kiln : à combinaison égale, le dernier lié l'emporte.
pub fn bind_shortcuts(shortcuts: &std::collections::BTreeMap<String, String>, cx: &mut App) {
    // Aussi dans l'éditeur, qui a ses propres raccourcis et passe sinon avant. Dans le terminal, les touches Ctrl sont
    // celles du shell.
    let contexts = ["RSDev && !Terminal", "RSDev > Input"]
        .map(|context| KeyBindingContextPredicate::parse(context).ok().map(Rc::new));
    let mut bindings = Vec::new();
    for (keys, name) in shortcuts {
        for context in &contexts {
            // Le fichier d'état a pu être écrit à la main, ou par une autre version : l'inconnu est ignoré.
            let Some(action) = action(name, cx) else {
                continue;
            };
            if let Ok(binding) = KeyBinding::load(keys, action, context.clone(), false, None, cx) {
                bindings.push(binding);
            }
        }
    }
    cx.bind_keys(bindings);
    // Les menus montrent la combinaison liée au moment où ils sont posés.
    cx.set_menus(menus());
    cite_shortcuts(shortcuts);
    cx.refresh_windows();
}

/// Ce que « Chercher partout » écrit à côté d'une commande, une fois des raccourcis repris.
pub(super) fn label(
    shortcuts: &std::collections::BTreeMap<String, String>,
    action: &dyn Action,
    original: &'static str,
) -> SharedString {
    let name = action.name().rsplit("::").next().unwrap_or_default();
    let written = |keys: &str| platform::written_keys(&vscode::glyphs(keys), MAC);
    if let Some((keys, _)) = shortcuts.iter().find(|(_, a)| *a == name) {
        return written(keys).into();
    }
    // Celui d'origine a pu être donné à une autre commande.
    let original = platform::shortcut_label(original, MAC);
    let wanted = platform::same_keys(&original);
    let taken = shortcuts
        .keys()
        .any(|keys| platform::same_keys(&written(keys)) == wanted);
    if taken { String::new() } else { original }.into()
}

/// Les combinaisons que citent les bulles, les boutons et les messages, quand l'utilisateur les a changées.
fn cite_shortcuts(shortcuts: &std::collections::BTreeMap<String, String>) {
    // Celles-ci n'ont pas de ligne dans « Chercher partout ».
    let others: [(&str, &str, Box<dyn Action>); 5] = [
        ("Chercher partout", "⇧⌘A", Box::new(SearchEverywhere)),
        ("Continuer", "F9", Box::new(Resume)),
        ("Pas", "F8", Box::new(StepOver)),
        ("Entrer", "F7", Box::new(StepInto)),
        ("Sortir", "⇧F8", Box::new(StepOut)),
    ];
    let own = (super::chrome::commands().into_iter().chain(others))
        .filter(|(_, keys, _)| !keys.is_empty())
        .filter_map(|(name, keys, action)| {
            let mut shown = label(shortcuts, &*action, keys);
            // À l'arrêt, « Déboguer » continue aussi : c'est la touche qui reste quand F9 est pris.
            if shown.is_empty() && action.name() == Resume.name() {
                shown = label(shortcuts, &StartDebug, "⇧⌘D");
            }
            (shown != platform::shortcut_label(keys, MAC))
                .then(|| (platform::same_keys(keys), (name.to_owned(), shown.into())))
        })
        .collect();
    crate::appearance::set_own_keys(own);
}

impl Workspace {
    pub(super) fn show_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_settings();
        let imported = !self.state.shortcuts.is_empty();
        let view = cx.new(|_| ImportView::new(imported));
        let subscription =
            cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
                ImportEvent::Apply(import) => this.import(import, window, cx),
                ImportEvent::ResetShortcuts => {
                    this.save_settings(|state| state.shortcuts.clear(), cx);
                    // GPUI ne sait pas retirer un raccourci sans perdre aussi ceux de ses champs de saisie.
                    super::bind_keys(cx);
                    cite_shortcuts(&this.state.shortcuts);
                    cx.refresh_windows();
                    this.report(
                        "Raccourcis de Kiln remis ; ceux de VS Code partent au prochain lancement",
                        cx,
                    );
                }
                ImportEvent::Close => this.close_viewer(window, cx),
            });
        self.commit = None;
        self.review = None;
        self.viewer = Some(Viewer::Import(view, subscription));
        cx.notify();
    }

    fn import(&mut self, import: &vscode::Import, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_settings();
        let mut done = Vec::new();
        for picked in &import.settings {
            if let Err(error) = settings::set(&mut self.state, picked.id, picked.value.clone()) {
                return self.report(error, cx);
            }
        }
        if !import.settings.is_empty() {
            done.push(format!("{} réglage(s)", import.settings.len()));
        }
        if !import.shortcuts.is_empty() {
            self.state.shortcuts = (import.shortcuts.iter())
                .map(|s| (s.keys.clone(), s.action.to_owned()))
                .collect();
            bind_shortcuts(&self.state.shortcuts, cx);
            done.push(format!("{} raccourci(s)", import.shortcuts.len()));
        }
        self.save_settings(|_| {}, cx);
        for picked in &import.settings {
            self.apply_setting(picked.id, window, cx);
        }
        // Les essais n'ont pas de fichier d'état : ils n'écrivent pas dans les vrais extraits.
        if !import.snippets.is_empty()
            && self.store.is_some()
            && let Some(file) = snippets::user_file()
        {
            match vscode::add_snippets(&file, &import.snippets) {
                Ok(added) => done.push(format!("{added} extrait(s)")),
                Err(error) => {
                    return self.report(format!("Extraits non repris : {error}"), cx);
                }
            }
        }
        // Les extraits viennent d'arriver, après l'enregistrement des réglages.
        self.share_settings(cx);
        self.close_viewer(window, cx);
        self.report(format!("Repris de VS Code : {}", done.join(", ")), cx);
    }
}

#[cfg(test)]
mod tests {
    // Pas de `super::*` : il ramènerait la macro `test` de GPUI, que `#[test]` appellerait en boucle.
    use super::{MAC, action, bind_shortcuts, label, vscode};
    use crate::workspace::{DuplicateLine, Save, SelectNextOccurrence};
    use gpui_kit::{Action, TestAppContext};
    use std::collections::BTreeMap;

    fn preset() -> BTreeMap<String, String> {
        (vscode::defaults(MAC).into_iter())
            .map(|s| (s.keys, s.action.to_owned()))
            .collect()
    }

    #[gpui_kit::test]
    fn every_shortcut_names_a_real_action(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for (keys, name) in preset() {
                assert!(action(&name, cx).is_some(), "{keys} {name}");
            }
            let mut odd = preset();
            odd.insert("pas-une-touche-x".into(), "Save".into());
            odd.insert("f6".into(), "ActionDisparue".into());
            bind_shortcuts(&odd, cx);
            let bound = cx.key_bindings();
            let bound = bound.borrow();
            let last = bound
                .bindings_for_action(&SelectNextOccurrence)
                .next_back()
                .unwrap();
            assert!(last.keystrokes()[0].inner().key == "d");
        });
    }

    #[gpui_kit::test]
    fn tooltips_follow_the_imported_shortcuts(cx: &mut TestAppContext) {
        use crate::appearance::keys;
        cx.update(|cx| {
            gpui_kit::init(cx);
            assert_eq!(keys("Continuer (F9)"), "Continuer (F9)");
            let mut own = preset();
            own.insert("cmd-k cmd-r".into(), "RunFirst".into());
            bind_shortcuts(&own, cx);
            assert_eq!(keys("Continuer (F9)"), "Continuer (F5)");
            assert!(
                keys("Lancer (⌘R)").contains("K "),
                "{}",
                keys("Lancer (⌘R)")
            );
            bind_shortcuts(&BTreeMap::new(), cx);
            assert_eq!(keys("Continuer (F9)"), "Continuer (F9)");
        });
    }

    #[test]
    fn labels_follow_the_imported_shortcuts() {
        let shown = |action: &dyn Action, original| label(&preset(), action, original).to_string();
        let next = if MAC { "⌘D" } else { "Ctrl+D" };
        assert_eq!(shown(&SelectNextOccurrence, "⌃G"), next);
        assert_eq!(shown(&Save, "⌘S"), if MAC { "⌘S" } else { "Ctrl+S" });
        // ⌘D a changé de commande : la première ne l'affiche plus.
        let only = BTreeMap::from([("cmd-d".to_owned(), "SelectNextOccurrence".to_owned())]);
        if MAC {
            assert_eq!(label(&only, &DuplicateLine, "⌘D"), "");
        }
        assert_eq!(label(&BTreeMap::new(), &DuplicateLine, "⌘D"), next);
    }
}
