//! Les réglages : thème, taille du code, formatage et enregistrement automatiques.

use std::sync::atomic::Ordering;

use lsp_types::TextEdit;
use rsdev_core::lsp::edit;

use gpui_kit::component::checkbox::Checkbox;

use super::{viewers::Viewer, *};
use crate::{appearance, lsp::HINTS};

const DEFAULT_SIZE: f32 = 13.;
const SIZES: std::ops::RangeInclusive<f32> = 9.0..=32.0;

impl Workspace {
    /// Les réglages sont communs : un autre onglet ou une autre fenêtre a pu les changer.
    pub(super) fn sync_settings(&mut self) {
        let Some(store) = self.store.as_ref().filter(|s| s.is_file()) else {
            return;
        };
        let saved = State::load(store);
        self.state.light = saved.light;
        self.state.font_size = saved.font_size;
        self.state.format_on_save = saved.format_on_save;
        self.state.fix_on_save = saved.fix_on_save;
        self.state.lint = saved.lint;
        self.state.autosave = saved.autosave;
        self.state.hide_hints = saved.hide_hints;
    }

    pub(super) fn show_settings(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        self.viewer = Some(Viewer::Settings);
        cx.notify();
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let row = |label: &'static str, help: &'static str, control: AnyElement, cx: &App| {
            h_flex()
                .w(px(560.))
                .py_3()
                .gap_4()
                .justify_between()
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex().child(label).child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(help),
                    ),
                )
                .child(control)
        };
        let theme = |id: &'static str, label: &'static str, light: bool| {
            Button::new(id)
                .label(label)
                .xsmall()
                .when(self.state.light != light, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| this.set_light(light, cx)))
        };
        let zoom = |id: &'static str, label: &'static str, steps: Option<f32>| {
            Button::new(id)
                .label(label)
                .xsmall()
                .ghost()
                .on_click(cx.listener(move |this, _, _, cx| this.zoom(steps, cx)))
        };
        let themes = h_flex()
            .gap_1()
            .child(theme("theme-dark", "Sombre", false))
            .child(theme("theme-light", "Clair", true));
        let sizes = h_flex()
            .gap_1()
            .child(zoom("smaller", "−", Some(-1.)))
            .child(
                div()
                    .w_8()
                    .text_center()
                    .child(format!("{}", f32::from(cx.theme().mono_font_size))),
            )
            .child(zoom("bigger", "+", Some(1.)))
            .child(zoom("default-size", "Par défaut", None));
        let format = Checkbox::new("format-on-save")
            .checked(self.state.format_on_save)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_format_on_save(cx)));
        let fix = Checkbox::new("fix-on-save")
            .checked(self.state.fix_on_save)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_fix_on_save(cx)));
        let lint = Checkbox::new("lint")
            .checked(self.state.lint)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_lint(cx)));
        let autosave = Checkbox::new("autosave")
            .checked(self.state.autosave)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_autosave(cx)));
        let hints = Checkbox::new("hints")
            .checked(!self.state.hide_hints)
            .on_click(cx.listener(|this, _, _, cx| this.toggle_hints(cx)));
        let rows = [
            row(
                "Thème",
                "Pour toute l'application",
                themes.into_any_element(),
                cx,
            ),
            row(
                "Taille du code",
                "⌘+ et ⌘- dans l'éditeur",
                sizes.into_any_element(),
                cx,
            ),
            row(
                "Formater à l'enregistrement",
                "Prettier, Biome, Ruff ou Black s'ils sont configurés, sinon le serveur de langage",
                format.into_any_element(),
                cx,
            ),
            row(
                "Corriger à l'enregistrement",
                "Les corrections automatiques d'ESLint ou de Ruff, avant le formatage",
                fix.into_any_element(),
                cx,
            ),
            row(
                "Analyser avec le linter du projet",
                "ESLint ou Ruff, au chargement et à l'enregistrement : les problèmes sont soulignés",
                lint.into_any_element(),
                cx,
            ),
            row(
                "Enregistrement automatique",
                "Quand la fenêtre perd la main",
                autosave.into_any_element(),
                cx,
            ),
            row(
                "Types inférés dans le code",
                "Et noms de paramètres, donnés par le serveur de langage",
                hints.into_any_element(),
                cx,
            ),
        ];
        v_flex()
            .size_full()
            .items_center()
            .pt_8()
            .text_sm()
            .child(
                h_flex()
                    .w(px(560.))
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child("Réglages"),
                    )
                    .child(
                        Button::new("close-settings")
                            .label("Fermer")
                            .ghost()
                            .xsmall()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_viewer(window, cx)),
                            ),
                    ),
            )
            .children(rows)
            .into_any_element()
    }

    fn save_settings(&mut self, change: impl FnOnce(&mut State), cx: &mut Context<Self>) {
        change(&mut self.state);
        let Some(store) = &self.store else { return };
        // Relire d'abord : une autre fenêtre a pu écrire depuis.
        let mut saved = State::load(store);
        saved.light = self.state.light;
        saved.font_size = self.state.font_size;
        saved.format_on_save = self.state.format_on_save;
        saved.fix_on_save = self.state.fix_on_save;
        saved.lint = self.state.lint;
        saved.autosave = self.state.autosave;
        saved.hide_hints = self.state.hide_hints;
        if let Err(error) = saved.save(store) {
            self.report(format!("Réglages non enregistrés : {error}"), cx);
        }
    }

    /// Grossit ou réduit le code de `steps` points ; `None` revient à la taille d'origine.
    pub(super) fn zoom(&mut self, steps: Option<f32>, cx: &mut Context<Self>) {
        let size = steps.map_or(DEFAULT_SIZE, |steps| {
            let current = f32::from(cx.theme().mono_font_size);
            (current + steps).clamp(*SIZES.start(), *SIZES.end())
        });
        appearance::set_code_size(Some(size), cx);
        self.report(format!("Taille du code : {size}"), cx);
        self.save_settings(|state| state.font_size = steps.map(|_| size), cx);
    }

    pub(super) fn set_light(&mut self, light: bool, cx: &mut Context<Self>) {
        appearance::set_dark(!light, cx);
        appearance::set_code_size(self.state.font_size, cx);
        self.save_settings(|state| state.light = light, cx);
    }

    pub(super) fn toggle_format_on_save(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        let on = !self.state.format_on_save;
        self.save_settings(|state| state.format_on_save = on, cx);
        self.report(
            if on {
                "Formatage à l'enregistrement : activé"
            } else {
                "Formatage à l'enregistrement : désactivé"
            },
            cx,
        );
    }

    pub(super) fn toggle_fix_on_save(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        let on = !self.state.fix_on_save;
        self.save_settings(|state| state.fix_on_save = on, cx);
        self.report(
            if on {
                "Corrections à l'enregistrement : activées"
            } else {
                "Corrections à l'enregistrement : désactivées"
            },
            cx,
        );
    }

    pub(super) fn toggle_lint(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        let on = !self.state.lint;
        self.save_settings(|state| state.lint = on, cx);
        if on {
            let paths: Vec<PathBuf> = self
                .tabs
                .iter()
                .map(|t| t.document.path().to_path_buf())
                .collect();
            for path in paths {
                self.lint_file(path, cx);
            }
        } else {
            self.lint.clear();
            self.refresh_security_marks(cx);
        }
        self.report(
            if on {
                "Analyse du linter : activée"
            } else {
                "Analyse du linter : désactivée"
            },
            cx,
        );
    }

    pub(super) fn toggle_autosave(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        let on = !self.state.autosave;
        self.save_settings(|state| state.autosave = on, cx);
        self.report(
            if on {
                "Enregistrement automatique : activé"
            } else {
                "Enregistrement automatique : désactivé"
            },
            cx,
        );
    }

    pub(super) fn toggle_hints(&mut self, cx: &mut Context<Self>) {
        self.sync_settings();
        let hide = !self.state.hide_hints;
        self.save_settings(|state| state.hide_hints = hide, cx);
        HINTS.store(!hide, Ordering::Relaxed);
        let names: Vec<&str> = self.servers.keys().copied().collect();
        for name in names {
            self.refresh_hints(name, cx);
        }
        cx.notify();
    }

    /// Reformate un fichier qui vient d'être enregistré, puis l'enregistre de nouveau.
    ///
    /// Si la saisie a repris pendant que le serveur travaillait, on ne touche à rien.
    pub(super) fn format_saved(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_settings();
        if !self.state.format_on_save && !self.state.fix_on_save {
            return;
        }
        self.quality_on_save(&path, window, cx);
        if !self.state.format_on_save || self.external_formatter(&path) {
            return;
        }
        let Some(server) = self.server_for(&path).filter(|s| s.ready) else {
            return;
        };
        let version = server.version;
        let response = server.client.request(
            "textDocument/formatting",
            json!({"textDocument": {"uri": uri::from_path(&path)},
                "options": {"tabSize": 4, "insertSpaces": true}}),
        );
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(value)) = response.await else {
                return;
            };
            let Ok(Some(edits)) = serde_json::from_value::<Option<Vec<TextEdit>>>(value) else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let Some(server) = this.server_for(&path).filter(|s| s.version == version) else {
                    return;
                };
                let encoding = server.encoding;
                let Some(ix) = this.tabs.iter().position(|t| t.document.path() == path) else {
                    return;
                };
                if this.tabs[ix].modified || edits.is_empty() {
                    return;
                }
                let editor = this.tabs[ix].editor.clone();
                let text = editor.read(cx).value();
                let Ok(formatted) = edit::apply(&text, &edits, encoding) else {
                    return;
                };
                editor.update(cx, |editor, cx| {
                    let cursor = editor.cursor_position();
                    editor.set_selected_range(0..editor.text().len(), cx);
                    editor.replace(formatted.clone(), window, cx);
                    editor.set_cursor_position(cursor, window, cx);
                });
                match this.tabs[ix].document.save(&formatted, false) {
                    Ok(()) => {
                        this.tabs[ix].modified = false;
                        this.keep_version(&path, &formatted, cx);
                        this.sync_changed(&path, &formatted);
                        this.sync_saved(&path);
                        this.refresh_git(cx);
                        this.load_blame(path.clone(), cx);
                        this.report(format!("{} reformaté et enregistré", path.display()), cx);
                    }
                    Err(error) => this.report(format!("Échec de l'enregistrement : {error}"), cx),
                }
            })
            .ok();
        })
        .detach();
    }
}
