//! Reprendre de VS Code : ce qui a été trouvé, à cocher avant d'importer.

use std::collections::BTreeSet;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::vscode::{self, Import, Shortcut, Source};

use crate::widgets::empty_state;

const MAC: bool = cfg!(target_os = "macos");

pub enum ImportEvent {
    /// Reprendre ces réglages, ces raccourcis et ces extraits.
    Apply(Import),
    /// Oublier les raccourcis repris.
    ResetShortcuts,
    Close,
}

pub struct ImportView {
    sources: Vec<Source>,
    selected: usize,
    found: Import,
    /// Les réglages décochés, par nom.
    refused: BTreeSet<&'static str>,
    /// Les raccourcis d'origine de VS Code, les siens, et les extraits.
    defaults: bool,
    personal: bool,
    snippets: bool,
    /// Des raccourcis ont déjà été repris.
    imported: bool,
}

impl EventEmitter<ImportEvent> for ImportView {}

impl ImportView {
    pub fn new(imported: bool) -> Self {
        let mut view = Self {
            sources: vscode::sources(),
            selected: 0,
            found: Import::default(),
            refused: BTreeSet::new(),
            defaults: false,
            personal: true,
            snippets: true,
            imported,
        };
        view.choose(0);
        view
    }

    fn choose(&mut self, ix: usize) {
        self.selected = ix;
        self.refused.clear();
        self.found = (self.sources.get(ix)).map_or_else(Import::default, |s| vscode::read(&s.dir));
    }

    /// Ce qui est coché.
    fn picked(&self) -> Import {
        let mut shortcuts: Vec<Shortcut> = Vec::new();
        if self.defaults {
            shortcuts.extend(vscode::defaults(MAC));
        }
        // Les siens après : ils l'emportent sur ceux d'origine.
        if self.personal {
            for own in &self.found.shortcuts {
                shortcuts.retain(|s| s.keys != own.keys);
                shortcuts.push(own.clone());
            }
        }
        Import {
            settings: (self.found.settings.iter())
                .filter(|p| !self.refused.contains(p.id))
                .cloned()
                .collect(),
            shortcuts,
            snippets: if self.snippets {
                self.found.snippets.clone()
            } else {
                Default::default()
            },
            skipped: Vec::new(),
        }
    }

    fn section(title: &str, cx: &App) -> Div {
        div()
            .pt_4()
            .pb_1()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(cx.theme().foreground)
            .child(title.to_owned())
    }

    fn note(text: impl Into<SharedString>, cx: &App) -> Div {
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(text.into())
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        (self.found.settings.iter().enumerate())
            .map(|(ix, picked)| {
                let id = picked.id;
                h_flex()
                    .py_1()
                    .gap_4()
                    .justify_between()
                    .child(
                        Checkbox::new(("import-setting", ix))
                            .label(picked.label)
                            .checked(!self.refused.contains(id))
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                if *on {
                                    this.refused.remove(id);
                                } else {
                                    this.refused.insert(id);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(picked.shown.clone()),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// Quelques raccourcis pour savoir à quoi s'attendre.
    fn example(shortcuts: &[Shortcut]) -> String {
        const SHOWN: usize = 6;
        let mut text: Vec<String> = (shortcuts.iter().take(SHOWN))
            .map(|s| rsdev_core::platform::written_keys(&vscode::glyphs(&s.keys), MAC))
            .collect();
        if shortcuts.len() > SHOWN {
            text.push("etc".into());
        }
        text.join(", ")
    }
}

impl Render for ImportView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let close = Button::new("import-close")
            .label("Fermer")
            .ghost()
            .small()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ImportEvent::Close)));
        let sources = self.sources.iter().enumerate().map(|(ix, source)| {
            Button::new(("import-source", ix))
                .label(source.name)
                .small()
                .map(|b| {
                    if ix == self.selected {
                        b.outline()
                    } else {
                        b.ghost()
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose(ix);
                    cx.notify();
                }))
        });
        let sources: Vec<_> = sources.collect();
        let settings = self.render_settings(cx);
        let picked = self.picked();
        let nothing =
            picked.settings.is_empty() && picked.shortcuts.is_empty() && picked.snippets.is_empty();
        let snippets: usize = self.found.snippets.values().map(Vec::len).sum();
        let preset = vscode::defaults(MAC);
        let body = v_flex()
            .id("import-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(Self::section("Réglages", cx))
            .when(settings.is_empty(), |d| {
                d.child(Self::note("Aucun réglage que Kiln connaisse.", cx))
            })
            .children(settings)
            .child(Self::section("Raccourcis", cx))
            .child(
                v_flex()
                    .py_1()
                    .child(
                        Checkbox::new("import-defaults")
                            .label(format!("Les raccourcis d'origine de VS Code ({})", preset.len()))
                            .checked(self.defaults)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.defaults = *on;
                                cx.notify();
                            })),
                    )
                    .child(
                        Self::note(
                            format!(
                                "{}. Ils passent avant ceux de Kiln, qui restent quand la combinaison est libre.",
                                Self::example(&preset)
                            ),
                            cx,
                        )
                        .pl(px(24.)),
                    ),
            )
            .when(!self.found.shortcuts.is_empty(), |d| {
                d.child(
                    v_flex()
                        .py_1()
                        .child(
                            Checkbox::new("import-personal")
                                .label(format!("Les miens ({})", self.found.shortcuts.len()))
                                .checked(self.personal)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.personal = *on;
                                    cx.notify();
                                })),
                        )
                        .child(Self::note(Self::example(&self.found.shortcuts), cx).pl(px(24.))),
                )
            })
            .when(self.imported, |d| {
                d.child(
                    h_flex().py_1().child(
                        Button::new("import-reset")
                            .label("Revenir aux raccourcis de Kiln")
                            .xsmall()
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.imported = false;
                                cx.emit(ImportEvent::ResetShortcuts);
                                cx.notify();
                            })),
                    ),
                )
            })
            .child(Self::section("Extraits de code", cx))
            .child(if snippets == 0 {
                Self::note("Aucun extrait personnel.", cx).into_any_element()
            } else {
                let languages: Vec<&str> =
                    self.found.snippets.keys().map(String::as_str).collect();
                Checkbox::new("import-snippets")
                    .label(format!("{snippets} pour {}", languages.join(", ")))
                    .checked(self.snippets)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.snippets = *on;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .child(Self::section("Tâches d'un projet", cx))
            .child(Self::note(
                "Rien à importer : Kiln lit .vscode/tasks.json et les propose avec les autres commandes du projet.",
                cx,
            ))
            .when(!self.found.skipped.is_empty(), |d| {
                d.child(Self::section("Non repris", cx)).children(
                    (self.found.skipped.iter()).map(|line| Self::note(line.clone(), cx).py_0p5()),
                )
            });
        v_flex()
            .size_full()
            .items_center()
            .pt_8()
            .px_6()
            .pb_4()
            .text_sm()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(760.))
                    .h_full()
                    .gap_3()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Reprendre de VS Code"),
                            )
                            .child(close),
                    )
                    .map(|d| {
                        if self.sources.is_empty() {
                            return d.child(empty_state(
                                "download",
                                "VS Code introuvable",
                                "Aucun dossier de réglages de VS Code, VSCodium, Cursor ou Windsurf sur cette machine.",
                                cx,
                            ));
                        }
                        d.when(sources.len() > 1, |d| d.child(h_flex().gap_1().children(sources)))
                            .child(body)
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_3()
                                    .child(
                                        Button::new("import-apply")
                                            .label("Importer ce qui est coché")
                                            .small()
                                            .primary()
                                            .disabled(nothing)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                cx.emit(ImportEvent::Apply(this.picked()))
                                            })),
                                    )
                                    .child(Self::note("VS Code n'est pas modifié.", cx)),
                            )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    // Pas de `super::*` : il ramènerait la macro `test` de GPUI, que `#[test]` appellerait en boucle.
    use super::{Import, ImportView, Shortcut, vscode};

    #[test]
    fn mine_win_over_the_defaults_and_unchecked_things_stay_out() {
        let taken = vscode::defaults(cfg!(target_os = "macos")).remove(0);
        let mut view = ImportView {
            found: Import {
                shortcuts: vec![Shortcut {
                    keys: taken.keys.clone(),
                    action: "Save",
                }],
                ..Import::default()
            },
            ..ImportView::new(false)
        };
        assert_eq!(view.picked().shortcuts.len(), 1);
        view.defaults = true;
        let all = view.picked().shortcuts;
        let same: Vec<_> = all.iter().filter(|s| s.keys == taken.keys).collect();
        assert_eq!((same.len(), same[0].action), (1, "Save"));
        (view.defaults, view.personal) = (false, false);
        assert!(view.picked().shortcuts.is_empty());
    }
}
