//! La confiance par projet (`rsdev_core::trust`) : ce qui a été retenu, et la barre qui la demande.

use super::*;

impl Workspace {
    /// Vrai si les outils du projet peuvent être lancés. Sinon `what` est noté, pour que la barre le nomme.
    pub(super) fn allowed(&mut self, what: impl Into<String>, cx: &mut Context<Self>) -> bool {
        if self.trusted || self.root.is_none() {
            return true;
        }
        if self.blocked.insert(what.into()) {
            self.trust_hidden = false;
            cx.notify();
        }
        false
    }

    /// Dit pourquoi un geste n'a rien fait.
    pub(super) fn report_untrusted(&mut self, cx: &mut Context<Self>) {
        self.trust_hidden = false;
        self.report(
            "Projet non approuvé : rien n'est lancé sans votre accord",
            cx,
        );
    }

    /// Approuve le projet ouvert, ou retire l'accord.
    pub(crate) fn set_trust(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        if on {
            rsdev_core::trust::trust(&mut self.state.trusted_projects, &root);
        } else {
            rsdev_core::trust::revoke(&mut self.state.trusted_projects, &root);
        }
        self.persist(cx);
        self.apply_trust(on, cx);
    }

    /// Les greffons ont pu changer depuis l'accord : on le revérifie avant d'exécuter quoi que ce soit.
    pub(super) fn refresh_trust(&mut self, cx: &mut Context<Self>) {
        let Some(root) = &self.root else { return };
        let trusted = rsdev_core::trust::is_trusted(&self.state.trusted_projects, root);
        if trusted != self.trusted {
            self.apply_trust(trusted, cx);
        }
    }

    fn apply_trust(&mut self, trusted: bool, cx: &mut Context<Self>) {
        self.trusted = trusted;
        self.blocked.clear();
        self.trust_hidden = false;
        let suggest = self.state.suggest_tools;
        self.quality_view.update(cx, |quality, cx| {
            quality.set_trusted(trusted);
            if suggest {
                quality.open(cx);
            }
        });
        self.atelier.update(cx, |atelier, cx| {
            atelier.set_trusted(trusted);
            cx.notify();
        });
        if let Some(root) = self.root.clone() {
            rsdev_core::trust::approve_git(&root, trusted);
            if rsdev_core::trust::git_blocked(&root) {
                self.blocked
                    .insert("Git (la configuration du dépôt lance des programmes)".into());
            }
        }
        self.refresh_git(cx);
        self.load_plugins();
        self.lint.clear();
        self.lint_hash.clear();
        if !trusted {
            self.servers.clear();
        }
        for ix in 0..self.tabs.len() {
            let path = self.tabs[ix].document.path().to_path_buf();
            if trusted {
                self.start_server(ix, cx);
            } else {
                self.apply_diagnostics(ix, cx);
            }
            self.lint_file(path, cx);
        }
        cx.notify();
    }

    /// La barre affichée dès que quelque chose n'a pas été lancé faute d'accord.
    pub(super) fn render_trust_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if self.trusted || self.trust_hidden || self.blocked.is_empty() {
            return None;
        }
        let blocked = self.blocked.iter().cloned().collect::<Vec<_>>().join(", ");
        Some(
            h_flex()
                .flex_shrink_0()
                .min_h(px(40.))
                .mx(px(8.))
                .mb(px(6.))
                .px_3()
                .rounded(px(10.))
                .gap_2()
                .items_center()
                // En clair, l'ocre du thème posé en voile sur le châssis bleu donne du beige : un ambre franc, donc.
                .bg(if cx.theme().is_dark() {
                    cx.theme().sidebar
                } else {
                    rgb(0xFBEBC8).into()
                })
                .border_1()
                .border_color(cx.theme().warning.opacity(0.25))
                .text_sm()
                .child(
                    crate::appearance::icon("shield-alert").text_color(cx.theme().warning),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Projet non approuvé"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("Non lancé : {blocked}")),
                )
                .child(
                    Button::new("trust-project")
                        .label("Faire confiance")
                        .tooltip("Ces outils exécutent du code du projet : n'acceptez que si vous en connaissez la source")
                        .small()
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.set_trust(true, cx))),
                )
                .child(
                    Button::new("trust-later")
                        .label("Pas maintenant")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.trust_hidden = true;
                            cx.notify();
                        })),
                ),
        )
    }
}
