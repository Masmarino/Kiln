//! Retrouver ses réglages d'une machine à l'autre : choisir le dossier commun, et voir où en est le partage.

use std::path::PathBuf;

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rsdev_core::partage::{self, Side};

use crate::sharing::{self, Sharing};

pub struct Close;

pub struct ShareView {
    store: PathBuf,
    sharing: Entity<Sharing>,
    /// Un dossier qui contient déjà des réglages : reste à dire lesquels garder.
    found: Option<PathBuf>,
    /// Pourquoi le dossier choisi ne convient pas.
    refused: Option<String>,
    _watch: Subscription,
}

impl EventEmitter<Close> for ShareView {}

impl ShareView {
    pub fn new(store: PathBuf, cx: &mut Context<Self>) -> Self {
        let sharing = sharing::shared(cx);
        Self {
            store,
            _watch: cx.observe(&sharing, |_, _, cx| cx.notify()),
            sharing,
            found: None,
            refused: None,
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            if let Some(dir) = paths.into_iter().next() {
                this.update(cx, |this, cx| this.pick(dir, cx)).ok();
            }
        })
        .detach();
    }

    /// Un dossier vide reçoit les réglages d'ici ; s'il en a déjà, on demande.
    pub fn pick(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        (self.found, self.refused) = (None, None);
        let there = dir.clone();
        let look = cx.background_executor().spawn(async move {
            partage::read(&there)?
                .map(|bytes| partage::check(&bytes))
                .transpose()
        });
        cx.spawn(async move |this, cx| {
            let look = look.await;
            this.update(cx, |this, cx| {
                match look {
                    Ok(Some(())) => this.found = Some(dir),
                    Ok(None) => sharing::join(&this.store, dir, Side::Here, cx),
                    Err(error) => this.refused = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn join(&mut self, side: Side, cx: &mut Context<Self>) {
        if let Some(dir) = self.found.take() {
            sharing::join(&self.store, dir, side, cx);
        }
        cx.notify();
    }

    fn line(title: &str, text: &str, cx: &App) -> Div {
        v_flex()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(text.to_owned()),
            )
    }

    fn render_choice(&self, dir: &std::path::Path, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .p_4()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .child(Self::line(
                "Ce dossier contient déjà des réglages de Kiln",
                &format!(
                    "{}. Lesquels garder là où ils diffèrent ? Les extraits présents d'un seul côté sont gardés dans les deux cas.",
                    dir.display()
                ),
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("share-take")
                            .label("Prendre ceux du dossier")
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.join(Side::Folder, cx))),
                    )
                    .child(
                        Button::new("share-give")
                            .label("Y mettre ceux de cette machine")
                            .small()
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.join(Side::Here, cx))),
                    )
                    .child(
                        Button::new("share-cancel")
                            .label("Annuler")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.found = None;
                                cx.notify();
                            })),
                    ),
            )
    }
}

impl Render for ShareView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sharing = self.sharing.read(cx);
        let (dir, busy) = (sharing.dir.clone(), sharing.busy);
        let problem = self.refused.clone().or_else(|| sharing.problem.clone());
        let state = match (&dir, busy, &problem) {
            (_, true, _) => "Échange en cours…".to_owned(),
            (Some(_), _, Some(_)) => "Le dernier échange n'a pas abouti".to_owned(),
            (Some(_), ..) => "À jour".to_owned(),
            (None, ..) => "Aucun dossier choisi".to_owned(),
        };
        let place = dir.as_ref().map_or_else(
            || "Choisissez un dossier que vos machines ont en commun : iCloud Drive, Dropbox, Syncthing, un partage réseau…".to_owned(),
            |dir| dir.display().to_string(),
        );
        v_flex()
            .size_full()
            .items_center()
            .pt_8()
            .px_6()
            .pb_4()
            .text_sm()
            .child(
                v_flex()
                    .id("share-body")
                    .w_full()
                    .max_w(px(760.))
                    .h_full()
                    .overflow_y_scroll()
                    .gap_5()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Réglages entre vos machines"),
                            )
                            .child(
                                Button::new("share-close")
                                    .label("Fermer")
                                    .ghost()
                                    .small()
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(Close))),
                            ),
                    )
                    .child(Self::line(&state, &place, cx))
                    .when_some(problem, |d, problem| {
                        d.child(div().text_color(cx.theme().danger).child(problem))
                    })
                    .map(|d| match &self.found {
                        Some(found) => d.child(self.render_choice(found, cx)),
                        None => d.child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("share-choose")
                                        .label(if dir.is_some() {
                                            "Changer de dossier…"
                                        } else {
                                            "Choisir un dossier…"
                                        })
                                        .small()
                                        .disabled(busy)
                                        .map(|b| if dir.is_some() { b.outline() } else { b.primary() })
                                        .on_click(cx.listener(|this, _, _, cx| this.choose(cx))),
                                )
                                .when(dir.is_some(), |d| {
                                    d.child(
                                        Button::new("share-now")
                                            .label("Échanger maintenant")
                                            .small()
                                            .outline()
                                            .disabled(busy)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                sharing::sync(&this.store, cx)
                                            })),
                                    )
                                    .child(
                                        Button::new("share-stop")
                                            .label("Ne plus partager")
                                            .small()
                                            .ghost()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                sharing::stop(&this.store, cx)
                                            })),
                                    )
                                }),
                        ),
                    })
                    .child(Self::line(
                        "Ce qui voyage",
                        "L'apparence, l'éditeur, la qualité du code, les raccourcis repris de VS Code et vos extraits. ⌘ devient Ctrl d'un Mac à un PC, et l'inverse.",
                        cx,
                    ))
                    .child(Self::line(
                        "Ce qui reste sur chaque machine",
                        "Les clés, les projets, ceux que vous avez approuvés, les accords donnés aux agents, les adresses permises, les réglages de sécurité et de performances.",
                        cx,
                    ))
                    .child(Self::line(
                        "Quand",
                        "Au lancement, au retour dans Kiln et après chaque réglage changé. Kiln n'envoie rien lui-même : c'est votre dossier commun qui fait le voyage.",
                        cx,
                    )),
            )
    }
}
