//! L'installeur Windows : une app GPUI qui porte le .msi et le pilote sans les fenêtres de Windows Installer.
//!
//! | Option | Effet |
//! |---|---|
//! | (aucune) | l'installeur (Windows) |
//! | `--ecran <nom>` | un écran d'exemple (accueil, existant, deplacer, desinstaller, progression, fin, erreur) |
//! | `--clair`, `--sombre` | l'apparence |
//! | `--capture <png>` | l'écran en image (fonction `captures`) |
//! | `--essai-sans-fenetre <dossier>` | installe et désinstalle le .msi d'essai |

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
// Hors de Windows, seuls les écrans d'essai tournent : la mécanique (Windows Installer, le suivi) y reste sans usage.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(feature = "captures")]
mod captures;
mod dossier;
mod ecran;
#[cfg(windows)]
mod essai;
#[cfg(windows)]
mod msi;
mod produit;
mod ressources;
mod suivi;
mod systeme;

use gabarit_gpui::theme::{self, GAppearance};
use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};

use crate::ecran::{Depart, Ecran, Installation};
use crate::produit::{Installe, Produit};

struct Options {
    ecran: Option<Ecran>,
    apparence: Option<GAppearance>,
    essai_sans_fenetre: Option<std::path::PathBuf>,
    #[cfg_attr(not(feature = "captures"), allow(dead_code))]
    capture: Option<std::path::PathBuf>,
}

impl Options {
    fn lire() -> Result<Options, String> {
        let mut options = Options {
            ecran: None,
            apparence: None,
            essai_sans_fenetre: None,
            capture: None,
        };
        let mut arguments = std::env::args().skip(1);
        while let Some(a) = arguments.next() {
            match a.as_str() {
                "--ecran" => {
                    let nom = arguments.next().unwrap_or_default();
                    options.ecran = Some(Ecran::depuis(&nom).ok_or_else(|| {
                        format!(
                            "--ecran : {nom} ? ({})",
                            Ecran::NOMS
                                .iter()
                                .map(|(n, _)| *n)
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    })?);
                }
                "--clair" => options.apparence = Some(GAppearance::Light),
                "--sombre" => options.apparence = Some(GAppearance::Dark),
                "--essai-sans-fenetre" => {
                    options.essai_sans_fenetre = Some(
                        arguments
                            .next()
                            .ok_or("--essai-sans-fenetre <dossier>")?
                            .into(),
                    );
                }
                "--capture" => {
                    options.capture =
                        Some(arguments.next().ok_or("--capture <fichier.png>")?.into())
                }
                autre => return Err(format!("option inconnue : {autre}")),
            }
        }
        Ok(options)
    }
}

/// Le produit et l'installation d'exemple des écrans d'essai.
fn exemple(ecran: Ecran) -> (Produit, Option<Installe>) {
    let produit = Produit {
        nom: "Kiln".into(),
        version_msi: "0.2.0".into(),
        code_produit: "{00000000-0000-0000-0000-000000000001}".into(),
        code_mise_a_jour: produit::CODE_KILN.into(),
        dossier: "Kiln".into(),
    };
    let installe = matches!(
        ecran,
        Ecran::Existant | Ecran::Deplacer | Ecran::Desinstaller | Ecran::Progression
    )
    .then(|| Installe {
        code_produit: "{00000000-0000-0000-0000-000000000002}".into(),
        version_msi: "0.1.0".into(),
        dossier: Some(systeme::dossier_par_defaut("Kiln")),
    });
    (produit, installe)
}

/// Ce que sait l'installeur au départ : le .msi porté (écrit, vérifié, lu) et ce qui est installé.
#[cfg(windows)]
fn depart_reel() -> Depart {
    use crate::suivi::Echec;
    let vide = Produit {
        nom: "Kiln".into(),
        version_msi: String::new(),
        code_produit: String::new(),
        code_mise_a_jour: String::new(),
        dossier: "Kiln".into(),
    };
    let erreur = |message: String| Depart {
        produit: vide.clone(),
        installe: None,
        msi: None,
        essai: false,
        ecran: None,
        erreur: Some(Echec {
            message,
            code: 0,
            journal: None,
        }),
    };
    let msi =
        match msi::extraire() {
            Ok(Some(m)) => m,
            Ok(None) => return erreur(
                "Cet installeur ne porte pas le paquet de Kiln (il n'est pas sorti de paquet.ps1)."
                    .into(),
            ),
            Err(e) => return erreur(e),
        };
    match msi::produit_du_paquet(&msi) {
        Ok(produit) => {
            let installe = msi::installes(&produit.code_mise_a_jour).into_iter().next();
            Depart {
                produit,
                installe,
                msi: Some(msi),
                essai: false,
                ecran: None,
                erreur: None,
            }
        }
        Err(e) => erreur(e),
    }
}

fn main() {
    let options = match Options::lire() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    #[cfg(windows)]
    if let Some(dossier) = &options.essai_sans_fenetre {
        std::process::exit(essai::sans_fenetre(dossier));
    }
    let depart = match options.ecran {
        Some(ecran) => {
            let (produit, installe) = exemple(ecran);
            Depart {
                produit,
                installe,
                msi: None,
                essai: true,
                ecran: Some(ecran),
                erreur: None,
            }
        }
        None => {
            #[cfg(windows)]
            {
                depart_reel()
            }
            #[cfg(not(windows))]
            {
                eprintln!("L'installeur n'agit que sous Windows ; ici, seulement --ecran <nom>.");
                std::process::exit(2);
            }
        }
    };
    #[cfg(feature = "captures")]
    if let Some(fichier) = &options.capture {
        if let Err(e) = captures::capturer(depart, options.apparence, fichier) {
            eprintln!("la capture : {e}");
            std::process::exit(1);
        }
        return;
    }
    let apparence = options.apparence;
    gpui_platform::application()
        .with_assets(ressources::Ressources)
        .run(move |cx: &mut App| {
            gabarit_gpui::init(cx);
            let bornes = Bounds::centered(None, size(px(640.), px(440.)), cx);
            let ouverte = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bornes)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Installation de Kiln".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(14.), px(14.))),
                    }),
                    is_resizable: false,
                    is_minimizable: true,
                    app_id: Some("kiln-installation".into()),
                    ..Default::default()
                },
                move |window, cx| {
                    match apparence {
                        Some(a) => theme::set_appearance(a, cx),
                        None => theme::follow_system_appearance(window, cx),
                    }
                    cx.new(|cx| Installation::new(depart, window, cx))
                },
            );
            cx.spawn(async move |cx| {
                if let Err(e) = ouverte.await {
                    eprintln!("la fenêtre ne s'ouvre pas : {e}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            // La fenêtre fermée (par Windows, Alt + F4 hors d'une opération) : l'installeur aussi, son .msi temporaire effacé.
            cx.on_window_closed(|cx, _| {
                #[cfg(windows)]
                msi::nettoyer();
                cx.quit();
            })
            .detach();
            cx.activate(true);
        });
}
