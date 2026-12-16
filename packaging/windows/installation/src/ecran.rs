//! La fenêtre : le cadre sombre à gauche, l'écran à droite. Avec `--ecran`, rien n'est lu ni installé.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gabarit_gpui::motion::{GMotion, GMotionExt, spring_to};
use gabarit_gpui::theme::{ActiveTheme, GTextExt, alpha, hsla};
use gabarit_gpui::tokens::{palette, radius, text};
use gabarit_gpui::{GBanner, GButton, GCheckbox, GCloseButton, GTone, icon, motion, relief};
use gpui::{
    AnyElement, App, Context, Div, ElementId, IntoElement, PathPromptOptions, Render, Role,
    SharedString, Window, WindowControlArea, div, img, linear_color_stop, linear_gradient,
    prelude::*, px, relative,
};

use crate::dossier::{self, Interdits};
use crate::produit::{Installe, Produit, Remplacement, remplacement};
use crate::suivi::{Bilan, Echec, Operation, Suivi};
use crate::systeme;

/// Les écrans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ecran {
    Accueil,
    Existant,
    Deplacer,
    Desinstaller,
    Progression,
    Fin,
    Erreur,
}

impl Ecran {
    pub const NOMS: [(&'static str, Ecran); 7] = [
        ("accueil", Ecran::Accueil),
        ("existant", Ecran::Existant),
        ("deplacer", Ecran::Deplacer),
        ("desinstaller", Ecran::Desinstaller),
        ("progression", Ecran::Progression),
        ("fin", Ecran::Fin),
        ("erreur", Ecran::Erreur),
    ];

    pub fn depuis(nom: &str) -> Option<Ecran> {
        Self::NOMS.iter().find(|(n, _)| *n == nom).map(|(_, e)| *e)
    }

    fn nom(self) -> &'static str {
        Self::NOMS
            .iter()
            .find(|(_, e)| *e == self)
            .map_or("accueil", |(n, _)| *n)
    }

    /// L'étape du cadre : 0 le choix, 1 l'opération, 2 la fin.
    fn etape(self) -> usize {
        match self {
            Ecran::Accueil | Ecran::Existant | Ecran::Deplacer | Ecran::Desinstaller => 0,
            Ecran::Progression => 1,
            Ecran::Fin | Ecran::Erreur => 2,
        }
    }
}

/// Ce que l'installeur sait en ouvrant sa fenêtre.
pub struct Depart {
    pub produit: Produit,
    pub installe: Option<Installe>,
    /// Le .msi écrit dans le dossier temporaire (absent en mode d'essai).
    pub msi: Option<PathBuf>,
    /// Le mode d'essai des écrans : rien n'est touché.
    pub essai: bool,
    /// L'écran demandé (`--ecran`).
    pub ecran: Option<Ecran>,
    /// Une erreur avant tout (le paquet joint illisible).
    pub erreur: Option<Echec>,
}

pub struct Installation {
    produit: Produit,
    installe: Option<Installe>,
    msi: Option<PathBuf>,
    essai: bool,
    ecran: Ecran,
    /// Le dossier où installer (accueil) ou déplacer.
    choisi: PathBuf,
    refus: Option<String>,
    effacer: bool,
    operation: Option<Operation>,
    suivi: Option<Arc<Suivi>>,
    journal: Option<PathBuf>,
    fraction: f32,
    action: String,
    bilan: Option<Bilan>,
    echec: Option<Echec>,
    ouverture_erreur: Option<String>,
    /// Une opération tourne : la fenêtre ne se ferme pas.
    occupe: Rc<Cell<bool>>,
}

/// Le cyan de la marque (la lueur du « K »).
fn cyan() -> gpui::Hsla {
    hsla(palette::CYAN_400)
}

impl Installation {
    pub fn new(depart: Depart, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let occupe = Rc::new(Cell::new(false));
        let garde = occupe.clone();
        window.on_window_should_close(cx, move |_, _| !garde.get());
        let choisi = match &depart.installe {
            // Déplacer : un autre endroit que l'actuel, proposé à côté de lui.
            Some(i) if depart.ecran == Some(Ecran::Deplacer) => i
                .dossier
                .as_deref()
                .and_then(Path::parent)
                .map(|p| p.join("Applications").join(&depart.produit.dossier)),
            _ => None,
        }
        .unwrap_or_else(|| systeme::dossier_par_defaut(&depart.produit.dossier));
        let ecran = match (&depart.erreur, depart.ecran, &depart.installe) {
            (Some(_), _, _) => Ecran::Erreur,
            (None, Some(e), _) => e,
            (None, None, Some(_)) => Ecran::Existant,
            (None, None, None) => Ecran::Accueil,
        };
        let mut me = Installation {
            produit: depart.produit,
            installe: depart.installe,
            msi: depart.msi,
            essai: depart.essai,
            ecran,
            choisi,
            refus: None,
            effacer: false,
            operation: None,
            suivi: None,
            journal: None,
            fraction: 0.,
            action: String::new(),
            bilan: None,
            echec: depart.erreur,
            ouverture_erreur: None,
            occupe,
        };
        if me.essai {
            me.exemple();
        } else if me.ecran == Ecran::Accueil {
            me.verifier();
        }
        me
    }

    /// Les valeurs d'exemple d'un écran demandé (`--ecran`) : ce qu'il montrerait au milieu d'une vraie opération.
    fn exemple(&mut self) {
        let dossier = self.choisi.clone();
        match self.ecran {
            Ecran::Progression => {
                self.operation = Some(Operation::MettreAJour);
                self.fraction = 0.62;
                self.action = "Copie des nouveaux fichiers".into();
                self.occupe.set(true);
            }
            Ecran::Fin => {
                self.operation = Some(Operation::Installer(dossier.clone()));
                self.bilan = Some(Bilan {
                    dossier: Some(dossier),
                    ..Bilan::default()
                });
            }
            Ecran::Erreur if self.echec.is_none() => {
                self.operation = Some(Operation::Installer(dossier));
                self.echec = Some(Echec {
                    message: "Windows Installer s'est arrêté sur une erreur grave. Il n'y a pas assez de place sur le disque C:.".into(),
                    code: 1603,
                    journal: Some(std::env::temp_dir().join("Kiln-installation-20261114-1032.log")),
                });
            }
            _ => {}
        }
    }

    fn interdits(&self) -> Interdits {
        let mut permis = vec![systeme::dossier_par_defaut(&self.produit.dossier)];
        permis.extend(self.installe.as_ref().and_then(|i| i.dossier.clone()));
        systeme::interdits(permis)
    }

    /// Le dossier choisi convient-il ? (Rien n'est vérifié en mode d'essai : on n'écrit nulle part.)
    fn verifier(&mut self) {
        if self.essai {
            self.refus = None;
            return;
        }
        let mut refus =
            dossier::verifier(&self.choisi, systeme::EXECUTABLE, &self.interdits()).err();
        if self.ecran == Ecran::Deplacer
            && let Some(actuel) = self.installe.as_ref().and_then(|i| i.dossier.as_deref())
            && (dossier::dans(&self.choisi, actuel) || dossier::dans(actuel, &self.choisi))
        {
            refus = Some("C'est l'endroit où Kiln est déjà : choisissez-en un autre.".into());
        }
        self.refus = refus;
    }

    fn choisir_le_dossier(&mut self, cx: &mut Context<Self>) {
        let reponse = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Installer ici".into()),
        });
        let nom = self.produit.dossier.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(chemins))) = reponse.await
                && let Some(chemin) = chemins.into_iter().next()
            {
                this.update(cx, |me, cx| {
                    me.choisi = dossier::destination(&chemin, &nom);
                    me.verifier();
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn aller(&mut self, ecran: Ecran, cx: &mut Context<Self>) {
        self.ecran = ecran;
        if ecran == Ecran::Deplacer {
            self.choisi = self
                .installe
                .as_ref()
                .and_then(|i| i.dossier.as_deref())
                .and_then(Path::parent)
                .map_or_else(
                    || systeme::dossier_par_defaut(&self.produit.dossier),
                    |p| p.join("Applications").join(&self.produit.dossier),
                );
            self.verifier();
        } else if ecran == Ecran::Accueil {
            self.choisi = systeme::dossier_par_defaut(&self.produit.dossier);
            self.verifier();
        }
        cx.notify();
    }

    /// Lance une opération : sur un fil à part (Windows Installer), ou simulée en mode d'essai.
    fn lancer(&mut self, operation: Operation, cx: &mut Context<Self>) {
        self.operation = Some(operation.clone());
        self.fraction = 0.;
        self.action = "Préparation…".into();
        self.bilan = None;
        self.echec = None;
        self.ecran = Ecran::Progression;
        self.occupe.set(true);
        let suivi = Arc::new(Suivi::new());
        self.suivi = Some(suivi.clone());
        if !self.essai {
            let horodatage = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let journal = std::env::temp_dir().join(format!("Kiln-installation-{horodatage}.log"));
            self.journal = Some(journal.clone());
            self.executer(operation, suivi, journal);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                match this.update(cx, Installation::relever) {
                    Ok(false) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    #[cfg(windows)]
    fn executer(&self, operation: Operation, suivi: Arc<Suivi>, journal: PathBuf) {
        let (msi, produit, installe) = (
            self.msi.clone(),
            self.produit.clone(),
            self.installe.clone(),
        );
        std::thread::spawn(move || {
            let fin = crate::msi::executer(
                &operation,
                msi.as_deref(),
                &produit,
                installe.as_ref(),
                &suivi,
                &journal,
            );
            if fin.is_ok() {
                let _ = std::fs::remove_file(&journal);
            }
            suivi.finir(fin);
        });
    }

    #[cfg(not(windows))]
    fn executer(&self, _operation: Operation, suivi: Arc<Suivi>, _journal: PathBuf) {
        suivi.finir(Err(Echec {
            message: "Windows Installer n'existe que sous Windows.".into(),
            code: 0,
            journal: None,
        }));
    }

    /// Relit le suivi ; `true` quand l'opération est finie.
    fn relever(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(suivi) = self.suivi.clone() else {
            return true;
        };
        if self.essai {
            // La progression simulée : trois secondes, quelques actions.
            let f = (self.fraction + 0.017).min(1.);
            self.fraction = f;
            self.action = match f {
                f if f < 0.15 => "Préparation…",
                f if f < 0.35 => "Retrait de l'ancienne version",
                f if f < 0.85 => "Copie des nouveaux fichiers",
                _ => "Création des raccourcis",
            }
            .into();
            if f >= 1. {
                let dossier = match &self.operation {
                    Some(Operation::Desinstaller(_)) => None,
                    Some(Operation::Installer(d) | Operation::Deplacer(d)) => Some(d.clone()),
                    _ => self.installe.as_ref().and_then(|i| i.dossier.clone()),
                };
                let effacees = matches!(self.operation, Some(Operation::Desinstaller(true)));
                suivi.finir(Ok(Bilan {
                    dossier,
                    donnees_effacees: effacees,
                    ..Bilan::default()
                }));
            }
        }
        let releve = suivi.relever();
        if !self.essai {
            self.fraction = releve.fraction;
            if !releve.action.is_empty() {
                self.action = releve.action;
            }
        }
        let fini = match releve.fin {
            None => false,
            Some(Ok(bilan)) => {
                self.bilan = Some(bilan);
                self.ecran = Ecran::Fin;
                true
            }
            Some(Err(echec)) => {
                self.echec = Some(echec);
                self.ecran = Ecran::Erreur;
                true
            }
        };
        if fini {
            self.occupe.set(false);
            self.suivi = None;
        }
        cx.notify();
        fini
    }

    /// Ferme l'installeur (et efface le .msi écrit dans le dossier temporaire).
    fn fermer(&mut self, cx: &mut Context<Self>) {
        if self.occupe.get() {
            return;
        }
        #[cfg(windows)]
        if !self.essai {
            crate::msi::nettoyer();
        }
        cx.quit();
    }

    fn ouvrir_kiln(&mut self, cx: &mut Context<Self>) {
        let dossier = self.bilan.as_ref().and_then(|b| b.dossier.clone());
        if self.essai {
            return self.fermer(cx);
        }
        match dossier {
            Some(d) => match systeme::ouvrir(&d.join(systeme::EXECUTABLE)) {
                Ok(()) => self.fermer(cx),
                Err(e) => {
                    self.ouverture_erreur = Some(e);
                    cx.notify();
                }
            },
            None => {
                self.ouverture_erreur = Some("Le dossier de Kiln n'est pas connu.".into());
                cx.notify();
            }
        }
    }
}

// MARK: Le dessin

/// Un chemin à montrer : `%LOCALAPPDATA%` abrégé.
fn montrer(chemin: &Path) -> String {
    if let Some(local) = systeme::local()
        && let Ok(reste) = chemin.strip_prefix(&local)
    {
        return format!("{}\\{}", "%LOCALAPPDATA%", reste.display());
    }
    chemin.display().to_string()
}

impl Render for Installation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(colors.background)
            .child(self.cadre(window, cx))
            .child(self.page(window, cx))
    }
}

impl Installation {
    /// Le cadre sombre de gauche : la marque, le nom, la version, les étapes. On y déplace la fenêtre.
    fn cadre(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = cx.theme().frame;
        let logo = div()
            .size(px(92.))
            .rounded(px(24.))
            .shadow(vec![relief::glow(cyan(), 42.)])
            .child(img("marque.png").size_full())
            .g_enter("marque", GMotion::pop(), cx);
        let etape = self.ecran.etape();
        let premiere = if self.installe.is_some()
            && !matches!(self.operation, Some(Operation::Installer(_)))
        {
            "Choix"
        } else {
            "Emplacement"
        };
        let deuxieme = match &self.operation {
            Some(Operation::Desinstaller(_)) => "Désinstallation",
            Some(Operation::Installer(_)) | None if self.installe.is_none() => "Installation",
            _ => "Opération",
        };
        let echoue = self.ecran == Ecran::Erreur;
        let etapes = div().flex().flex_col().gap(px(12.)).w_full().children(
            [
                premiere,
                deuxieme,
                if echoue { "Interrompu" } else { "Terminé" },
            ]
            .into_iter()
            .enumerate()
            .map(|(i, nom)| {
                let faite = i < etape || (i == 2 && etape == 2 && !echoue);
                let courante = i == etape;
                let point = if echoue && courante {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(cx.theme().colors.error)
                } else if faite || courante {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .bg(cyan())
                        .shadow(vec![relief::glow(cyan(), 8.)])
                } else {
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .border_1()
                        .border_color(frame.rim)
                };
                div().flex().items_center().gap(px(10.)).child(point).child(
                    div()
                        .g_text(text::CALLOUT)
                        .text_color(if courante {
                            frame.text
                        } else {
                            frame.text_discret
                        })
                        .child(nom),
                )
            }),
        );
        let cadre = div()
            .id("cadre")
            .flex_none()
            .w(px(216.))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(66.))
            .pb(px(30.))
            .px(px(28.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(hsla(palette::GRAPHITE_850), 0.),
                linear_color_stop(frame.ground, 0.75),
            ))
            .border_r_1()
            .border_color(frame.line)
            .window_control_area(WindowControlArea::Drag)
            .child(logo)
            .child(
                div()
                    .mt(px(20.))
                    .g_text(text::TITLE_3)
                    .text_color(frame.text)
                    .child(self.produit.nom.clone()),
            )
            .child(
                div()
                    .mt(px(2.))
                    .g_text(text::CAPTION)
                    .text_color(frame.text_discret)
                    .child(format!("Version {}", self.produit.numero())),
            )
            .when(!self.produit.est_kiln(), |c| {
                c.child(
                    div()
                        .mt(px(6.))
                        .g_text(text::CAPTION)
                        .text_color(hsla(palette::AMBER_300))
                        .child("Paquet d'essai"),
                )
            })
            .child(div().flex_1())
            .child(etapes);
        gabarit_gpui::bars::window_drag(cadre, "cadre-glisser", window, cx)
    }

    /// La page de droite : l'écran en cours, ses boutons.
    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (contenu, boutons) = match self.ecran {
            Ecran::Accueil => self.accueil(cx),
            Ecran::Existant => self.existant(cx),
            Ecran::Deplacer => self.deplacer(cx),
            Ecran::Desinstaller => self.desinstaller(cx),
            Ecran::Progression => self.progression(cx),
            Ecran::Fin => self.fin(cx),
            Ecran::Erreur => self.erreur(cx),
        };
        let id = ElementId::Name(SharedString::new_static(self.ecran.nom()));
        let occupe = self.occupe.get();
        relief::page_ground(cx)
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .px(px(32.))
            .pt(px(44.))
            .pb(px(24.))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .child(contenu.w_full())
                    .g_enter(id, GMotion::rise(10.), cx),
            )
            .child(div().flex().justify_end().gap(px(10.)).children(boutons))
            // La bande du haut déplace la fenêtre (sous Windows : la zone de titre).
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(36.))
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(!occupe, |page| {
                page.child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .right(px(10.))
                        .occlude()
                        .child(
                            GCloseButton::new("fermer")
                                .label("Fermer l'installeur")
                                .on_click(cx.listener(|me, _, _, cx| me.fermer(cx))),
                        ),
                )
            })
    }

    fn titre(titre: impl Into<SharedString>, resume: impl Into<SharedString>, cx: &App) -> Div {
        let colors = cx.theme().colors;
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id("titre")
                    .role(Role::Heading)
                    .g_text(text::TITLE_2)
                    .text_color(colors.text_primary)
                    .child(titre.into()),
            )
            .child(
                div()
                    .g_text(text::CALLOUT)
                    .text_color(colors.text_secondary)
                    .child(resume.into()),
            )
    }

    /// L'emplacement choisi, « Changer… », et ce qui ne va pas.
    fn emplacement(&self, cx: &mut Context<Self>) -> Div {
        let colors = cx.theme().colors;
        let note: AnyElement = match &self.refus {
            Some(refus) => div()
                .flex()
                .gap(px(6.))
                .child(icon("warning-circle", px(14.), colors.error_text).mt(px(1.)))
                .child(div().flex_1().g_text(text::FOOTNOTE).text_color(colors.error_text).child(refus.clone()))
                .into_any_element(),
            None => div()
                .g_text(text::FOOTNOTE)
                .text_color(colors.text_discret)
                .child("Pour vous seul, sans droits d'administrateur. Vos réglages restent à part, dans %APPDATA%\\RSDev.")
                .into_any_element(),
        };
        relief::card(px(radius::LG), cx)
            .mt(px(22.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .g_text(text::FOOTNOTE)
                    .text_color(colors.text_discret)
                    .child("Emplacement"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon("folder", px(18.), colors.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .g_text(text::BODY)
                            .text_color(colors.text_primary)
                            .child(montrer(&self.choisi)),
                    )
                    .child(
                        GButton::new("changer", "Changer…")
                            .on_click(cx.listener(|me, _, _, cx| me.choisir_le_dossier(cx))),
                    ),
            )
            .child(note)
    }

    fn accueil(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let contenu = div()
            .child(Self::titre(
                "Installer Kiln",
                "L'IDE de SkollN : éditeur, terminal, débogueur, Git, tests et services.",
                cx,
            ))
            .child(self.emplacement(cx));
        let installer = GButton::new("installer", "Installer")
            .primary()
            .regular()
            .disabled(self.refus.is_some())
            .on_click(cx.listener(|me, _, _, cx| {
                let dossier = me.choisi.clone();
                me.lancer(Operation::Installer(dossier), cx);
            }));
        (contenu, vec![installer.into_any_element()])
    }

    /// Une tuile de l'écran « déjà installé ».
    #[allow(clippy::too_many_arguments)]
    fn tuile(
        &self,
        id: &'static str,
        nom_icone: &'static str,
        titre: String,
        detail: String,
        danger: bool,
        active: bool,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let colors = cx.theme().colors;
        let teinte = if danger {
            colors.error_text
        } else {
            colors.text_primary
        };
        let fond_icone = if danger {
            alpha(colors.error, 0.12)
        } else {
            alpha(cyan(), 0.16)
        };
        let couleur_icone = if danger {
            colors.error_text
        } else if cx.theme().is_dark() {
            cyan()
        } else {
            hsla(palette::INDIGO_600)
        };
        relief::card(px(radius::LG), cx)
            .id(id)
            .role(Role::Button)
            .aria_label(SharedString::from(titre.clone()))
            .flex_1()
            .min_w_0()
            .p(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(active, |t| {
                t.cursor_pointer()
                    .hover(move |s| {
                        s.border_color(if danger {
                            alpha(colors.error, 0.5)
                        } else {
                            colors.border
                        })
                    })
                    .on_click(cx.listener(move |me, _, _, cx| action(me, cx)))
            })
            .when(!active, |t| t.opacity(0.45))
            .child(
                div()
                    .size(px(30.))
                    .rounded(px(radius::MD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(fond_icone)
                    .child(icon(nom_icone, px(17.), couleur_icone)),
            )
            .child(div().g_text(text::HEADLINE).text_color(teinte).child(titre))
            .child(
                div()
                    .g_text(text::FOOTNOTE)
                    .text_color(colors.text_secondary)
                    .child(detail),
            )
    }

    fn existant(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let Some(installe) = self.installe.clone() else {
            return self.accueil(cx);
        };
        let ici = self.produit.numero();
        let la = installe.numero();
        let plus_recente = remplacement(&self.produit, &installe) == Remplacement::PlusAncienne;
        let mut resume = match &installe.dossier {
            Some(d) => format!(
                "Version {la}, dans {}. Cet installeur porte la version {ici}.",
                montrer(d)
            ),
            None => format!("Version {la}. Cet installeur porte la version {ici}."),
        };
        if plus_recente {
            resume.push_str(" Elle est plus récente : cet installeur ne peut que la réparer ou la désinstaller.");
        }
        let (titre_maj, detail_maj, active_maj, icone_maj, operation) =
            match remplacement(&self.produit, &installe) {
                Remplacement::MettreAJour => (
                    "Mettre à jour".to_owned(),
                    format!("Vers la version {ici}"),
                    true,
                    "arrow-circle-up-fill",
                    Operation::MettreAJour,
                ),
                Remplacement::Reinstaller => (
                    "Réinstaller".to_owned(),
                    "La même version, au même endroit".to_owned(),
                    true,
                    "arrows-clockwise",
                    Operation::Reinstaller,
                ),
                Remplacement::PlusAncienne => (
                    "Mettre à jour".to_owned(),
                    format!("La version {la}, plus récente, est déjà là"),
                    false,
                    "arrow-circle-up-fill",
                    Operation::MettreAJour,
                ),
            };
        let maj = self.tuile(
            "mettre-a-jour",
            icone_maj,
            titre_maj,
            detail_maj,
            false,
            active_maj,
            move |me, cx| me.lancer(operation.clone(), cx),
            cx,
        );
        let reparer = self.tuile(
            "reparer",
            "hammer",
            "Réparer".into(),
            "Remet les fichiers de Kiln".into(),
            false,
            true,
            |me, cx| me.lancer(Operation::Reparer, cx),
            cx,
        );
        let deplacer = self.tuile(
            "deplacer",
            "folder",
            "Déplacer".into(),
            if plus_recente {
                "Pas avec cette version".into()
            } else {
                "Dans un autre dossier".into()
            },
            false,
            !plus_recente,
            |me, cx| me.aller(Ecran::Deplacer, cx),
            cx,
        );
        let desinstaller = self.tuile(
            "desinstaller",
            "trash",
            "Désinstaller".into(),
            "Vos réglages restent, sauf demande".into(),
            true,
            true,
            |me, cx| {
                me.effacer = false;
                me.aller(Ecran::Desinstaller, cx)
            },
            cx,
        );
        let contenu = div()
            .child(Self::titre("Kiln est déjà installé", resume, cx))
            .child(
                div()
                    .mt(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().flex().gap(px(12.)).child(maj).child(reparer))
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .child(deplacer)
                            .child(desinstaller),
                    ),
            );
        (contenu, Vec::new())
    }

    fn deplacer(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let actuel = self
            .installe
            .as_ref()
            .and_then(|i| i.dossier.as_deref())
            .map_or_else(|| "son dossier".into(), montrer);
        let contenu = div()
            .child(Self::titre(
                "Déplacer Kiln",
                format!("Kiln est retiré de {actuel}, puis installé au nouvel endroit. Vos données ne bougent pas."),
                cx,
            ))
            .child(self.emplacement(cx));
        let retour = GButton::new("retour", "Retour")
            .regular()
            .on_click(cx.listener(|me, _, _, cx| me.aller(Ecran::Existant, cx)));
        let deplacer = GButton::new("deplacer-ici", "Déplacer")
            .primary()
            .regular()
            .disabled(self.refus.is_some())
            .on_click(cx.listener(|me, _, _, cx| {
                let dossier = me.choisi.clone();
                me.lancer(Operation::Deplacer(dossier), cx);
            }));
        (
            contenu,
            vec![retour.into_any_element(), deplacer.into_any_element()],
        )
    }

    fn desinstaller(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let colors = cx.theme().colors;
        let donnees = systeme::donnees().map_or_else(|| "%APPDATA%\\RSDev".into(), |d| montrer(&d));
        // L'essai partage le dossier de données de l'app : jamais effacé par lui.
        let permis = self.produit.est_kiln() || self.essai;
        let detail = if !permis {
            "Jamais pour le paquet d'essai : il partage le dossier de données de Kiln.".to_owned()
        } else if self.effacer {
            "Les réglages, l'état et les outils que Kiln a rangés dans ce dossier seront effacés pour de bon. Vos projets \
             ne sont pas touchés."
                .to_owned()
        } else {
            format!("Ce dossier : {donnees}.")
        };
        let carte = relief::card(px(radius::LG), cx)
            .mt(px(22.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                GCheckbox::new(
                    "effacer",
                    "Effacer aussi mes réglages",
                    self.effacer && permis,
                )
                .disabled(!permis)
                .on_change(cx.listener(|me, oui: &bool, _, cx| {
                    me.effacer = *oui;
                    cx.notify();
                })),
            )
            .child(
                div()
                    .pl(px(26.))
                    .g_text(text::FOOTNOTE)
                    .text_color(if self.effacer && permis {
                        colors.error_text
                    } else {
                        colors.text_discret
                    })
                    .child(detail),
            );
        let contenu = div()
            .child(Self::titre(
                "Désinstaller Kiln ?",
                format!(
                    "Kiln est retiré de cet ordinateur. Vos réglages restent dans {donnees} : vous les retrouvez si vous \
                     réinstallez Kiln."
                ),
                cx,
            ))
            .child(carte);
        let retour = GButton::new("retour", "Retour")
            .regular()
            .on_click(cx.listener(|me, _, _, cx| me.aller(Ecran::Existant, cx)));
        let effacer = self.effacer && permis;
        let desinstaller = GButton::new(
            "desinstaller-oui",
            if effacer {
                "Désinstaller et effacer"
            } else {
                "Désinstaller"
            },
        )
        .danger()
        .regular()
        .on_click(cx.listener(move |me, _, _, cx| me.lancer(Operation::Desinstaller(effacer), cx)));
        (
            contenu,
            vec![retour.into_any_element(), desinstaller.into_any_element()],
        )
    }

    fn progression(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let colors = cx.theme().colors;
        let operation = self.operation.clone().unwrap_or(Operation::MettreAJour);
        let fraction = self.fraction.clamp(0., 1.);
        let remplissage = div()
            .h_full()
            .rounded_full()
            .bg(linear_gradient(
                90.,
                linear_color_stop(cyan(), 0.),
                linear_color_stop(hsla(palette::INDIGO_400), 1.),
            ))
            .shadow(vec![relief::glow(cyan(), 10.)]);
        let remplissage = spring_to(
            remplissage,
            "remplissage",
            motion::SNAPPY,
            fraction,
            cx,
            |el, f| el.w(relative(f.clamp(0., 1.))),
        );
        let barre = div()
            .id("barre")
            .role(Role::ProgressIndicator)
            .aria_label(SharedString::from(format!(
                "{} %",
                (fraction * 100.).round()
            )))
            .mt(px(34.))
            .w_full()
            .h(px(10.))
            .rounded_full()
            .bg(colors.track)
            .shadow(vec![relief::hollow(0.18)])
            .child(remplissage);
        let contenu = div()
            .child(Self::titre(
                format!("{}…", operation.en_cours()),
                "Une minute ou deux. Gardez cette fenêtre ouverte jusqu'à la fin.",
                cx,
            ))
            .child(barre)
            .child(
                div()
                    .mt(px(12.))
                    .flex()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .g_text(text::FOOTNOTE)
                            .text_color(colors.text_secondary)
                            .child(self.action.clone()),
                    )
                    .child(
                        div()
                            .g_text(text::FOOTNOTE)
                            .text_color(colors.text_discret)
                            .child(format!("{} %", (fraction * 100.).round())),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(icon("shield-check", px(16.), colors.text_discret))
                    .child(
                        div()
                            .g_text(text::FOOTNOTE)
                            .text_color(colors.text_discret)
                            .child("Vos réglages et vos projets ne sont pas touchés."),
                    ),
            );
        (contenu.flex().flex_col().flex_1(), Vec::new())
    }

    fn fin(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let colors = cx.theme().colors;
        let operation = self
            .operation
            .clone()
            .unwrap_or(Operation::Installer(self.choisi.clone()));
        let bilan = self.bilan.clone().unwrap_or_default();
        let retire = operation.retire();
        let resume = if retire {
            match (bilan.donnees_effacees, systeme::donnees()) {
                (true, _) => "Kiln et vos réglages sont effacés de cet ordinateur.".to_owned(),
                (false, Some(d)) => format!(
                    "Vos réglages restent dans {} : réinstallez Kiln pour les retrouver.",
                    montrer(&d)
                ),
                (false, None) => "Vos réglages restent sur cet ordinateur.".to_owned(),
            }
        } else {
            match &bilan.dossier {
                Some(d) => format!(
                    "Dans {}. Il est aussi dans le menu Démarrer et sur le Bureau.",
                    montrer(d)
                ),
                None => "Il est dans le menu Démarrer et sur le Bureau.".to_owned(),
            }
        };
        let signe = div()
            .size(px(46.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(colors.success, 0.14))
            .shadow(vec![relief::glow(colors.success, 18.)])
            .child(icon("check-circle-fill", px(30.), colors.success))
            .g_enter("signe", GMotion::pop().on_spring(motion::BOUNCY), cx);
        let mut contenu = div()
            .child(signe)
            .child(
                div()
                    .mt(px(16.))
                    .child(Self::titre(operation.faite(), resume, cx)),
            );
        if bilan.redemarrer {
            contenu = contenu.child(
                div().mt(px(14.)).child(
                    GBanner::new(GTone::Warning, "Redémarrez l'ordinateur")
                        .message("Windows le demande pour finir."),
                ),
            );
        }
        if let Some(remarque) = &bilan.remarque {
            contenu = contenu.child(
                div()
                    .mt(px(14.))
                    .child(GBanner::new(GTone::Info, "À savoir").message(remarque.clone())),
            );
        }
        let mut boutons = Vec::new();
        if !retire {
            if let Some(e) = &self.ouverture_erreur {
                contenu = contenu.child(
                    div()
                        .mt(px(14.))
                        .g_text(text::FOOTNOTE)
                        .text_color(colors.error_text)
                        .child(e.clone()),
                );
            }
            boutons.push(
                GButton::new("fermer-fin", "Fermer")
                    .regular()
                    .on_click(cx.listener(|me, _, _, cx| me.fermer(cx)))
                    .into_any_element(),
            );
            boutons.push(
                GButton::new("ouvrir", "Ouvrir Kiln")
                    .primary()
                    .regular()
                    .on_click(cx.listener(|me, _, _, cx| me.ouvrir_kiln(cx)))
                    .into_any_element(),
            );
        } else {
            boutons.push(
                GButton::new("fermer-fin", "Fermer")
                    .primary()
                    .regular()
                    .on_click(cx.listener(|me, _, _, cx| me.fermer(cx)))
                    .into_any_element(),
            );
        }
        (contenu, boutons)
    }

    fn erreur(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let colors = cx.theme().colors;
        let titre = self
            .operation
            .as_ref()
            .map_or("L'installeur ne peut pas continuer", Operation::echouee);
        let echec = self.echec.clone().unwrap_or(Echec {
            message: "Une erreur inconnue.".into(),
            code: 0,
            journal: None,
        });
        let signe = div()
            .size(px(46.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(alpha(colors.error, 0.12))
            .child(icon("warning-circle", px(28.), colors.error_text))
            .g_enter("signe-erreur", GMotion::pop(), cx);
        let mut contenu = div()
            .child(signe)
            .child(
                div()
                    .mt(px(16.))
                    .child(Self::titre(titre, echec.message.clone(), cx)),
            );
        if let Some(journal) = &echec.journal {
            let chemin = journal.clone();
            contenu = contenu.child(
                relief::card(px(radius::LG), cx)
                    .mt(px(18.))
                    .p(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon("file-text", px(18.), colors.text_secondary))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .g_text(text::FOOTNOTE)
                                    .text_color(colors.text_discret)
                                    .child(if echec.code != 0 {
                                        format!(
                                            "Journal de Windows Installer (code {})",
                                            echec.code
                                        )
                                    } else {
                                        "Journal de Windows Installer".to_owned()
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .g_text(text::MONO)
                                    .text_color(colors.text_primary)
                                    .child(montrer(journal)),
                            ),
                    )
                    .child(
                        GButton::new("journal", "Ouvrir")
                            .on_click(move |_, _, cx| cx.open_with_system(&chemin)),
                    ),
            );
        }
        let mut boutons = Vec::new();
        if self.msi.is_some() || self.essai {
            boutons.push(
                GButton::new("recommencer", "Recommencer")
                    .regular()
                    .on_click(cx.listener(|me, _, _, cx| {
                        me.recommencer(cx);
                    }))
                    .into_any_element(),
            );
        }
        boutons.push(
            GButton::new("fermer-erreur", "Fermer")
                .primary()
                .regular()
                .on_click(cx.listener(|me, _, _, cx| me.fermer(cx)))
                .into_any_element(),
        );
        (contenu, boutons)
    }

    /// Revient au début : ce qui est installé est relu (une opération à moitié faite a pu le changer).
    fn recommencer(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        if !self.essai {
            self.installe = crate::msi::installes(&self.produit.code_mise_a_jour)
                .into_iter()
                .next();
        }
        self.operation = None;
        self.echec = None;
        let ecran = if self.installe.is_some() {
            Ecran::Existant
        } else {
            Ecran::Accueil
        };
        self.aller(ecran, cx);
    }
}
