//! Les mises à jour vues d'un projet : la recherche à la demande, le réglage, et l'accord avant de redémarrer
//! ([`crate::updates`] fait le reste).

use rsdev_core::update;

use super::*;

impl Workspace {
    /// Avant de redémarrer : `false` tant qu'un fichier non enregistré n'a pas été abandonné par un second clic.
    pub(crate) fn confirm_update(&mut self, cx: &mut Context<Self>) -> bool {
        let ready = self.confirm_quit(cx);
        if !ready {
            self.report(
                "Des fichiers ne sont pas enregistrés : enregistrez-les, ou mettez à jour de nouveau pour les abandonner",
                cx,
            );
        }
        ready
    }

    pub(crate) fn save_session(&mut self, cx: &mut Context<Self>) {
        self.persist(cx);
    }

    pub(super) fn install_update(&mut self, cx: &mut Context<Self>) {
        if crate::updates::shared(cx).read(cx).newer().is_none() {
            return self.report("Aucune mise à jour connue : cherchez-en d'abord une", cx);
        }
        // Après l'événement : l'installation passe par tous les projets ouverts, dont celui-ci.
        cx.defer(crate::updates::press);
    }

    pub(super) fn toggle_update_check(&mut self, cx: &mut Context<Self>) {
        let off = !self.state.no_update_check;
        self.state.no_update_check = off;
        self.persist(cx);
        crate::updates::shared(cx).update(cx, |updates, _| updates.set_off(off));
        // Les autres projets ouverts enregistrent aussi ce réglage : le leur doit suivre.
        cx.defer(move |cx| {
            for workspace in frame::workspaces(cx) {
                workspace.update(cx, |w, _| w.state.no_update_check = off);
            }
        });
        let state = if off { "coupée" } else { "activée" };
        self.report(format!("Recherche régulière des mises à jour {state}"), cx);
    }

    /// « Chercher une mise à jour » : la réponse se lit dans la barre d'état, et le bouton apparaît s'il y a lieu.
    pub(super) fn check_update(&mut self, cx: &mut Context<Self>) {
        self.report("Recherche d'une mise à jour…", cx);
        let updates = crate::updates::shared(cx);
        updates.update(cx, |updates, _| updates.set_dir(self.store.as_deref()));
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async { update::latest() }).await;
            let message = match result {
                Err(error) => format!("Mise à jour : {error}"),
                Ok(None) => format!(
                    "Kiln {} : aucune publication trouvée (dépôt privé : `gh auth login` donne accès)",
                    update::CURRENT
                ),
                Ok(Some(release)) if !release.newer_than_current() => {
                    format!("Kiln {} est à jour", update::CURRENT)
                }
                Ok(Some(release)) => {
                    let tag = release.tag.clone();
                    updates.update(cx, |updates, cx| updates.found(release, cx));
                    format!("Kiln {tag} est disponible : « Mettre à jour », en haut à droite")
                }
            };
            this.update(cx, |this, cx| this.report(message, cx)).ok();
        })
        .detach();
    }
}
