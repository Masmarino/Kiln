//! `--essai-sans-fenetre` : installe puis désinstalle le .msi **d'essai** sans fenêtre, et vérifie. Refuse le vrai
//! Kiln. Compte rendu dans `rapport.txt`.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crate::dossier;
use crate::msi;
use crate::produit::CODE_ESSAI;
use crate::suivi::{Operation, Suivi};
use crate::systeme;

struct Rapport(std::fs::File);

impl Rapport {
    fn dire(&mut self, ligne: &str) {
        let _ = writeln!(self.0, "{ligne}");
        println!("{ligne}");
    }
}

/// Une opération, sur son fil, l'avancement relevé toutes les 100 ms : (réussie, nombre de valeurs vues, actions vues).
fn suivre(
    rapport: &mut Rapport,
    nom: &str,
    executer: impl FnOnce(&Suivi) -> Result<crate::suivi::Bilan, crate::suivi::Echec> + Send + 'static,
) -> bool {
    let suivi = Arc::new(Suivi::new());
    let debut = std::time::Instant::now();
    let pour_le_fil = suivi.clone();
    let fil = std::thread::spawn(move || {
        let fin = executer(&pour_le_fil);
        pour_le_fil.finir(fin);
    });
    let mut valeurs = Vec::new();
    let mut actions: Vec<String> = Vec::new();
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let r = suivi.relever();
        if valeurs.last() != Some(&r.fraction) {
            valeurs.push(r.fraction);
        }
        if !r.action.is_empty() && !actions.contains(&r.action) {
            actions.push(r.action.clone());
        }
        if let Some(fin) = r.fin {
            let _ = fil.join();
            let pourcents: Vec<String> =
                valeurs.iter().map(|f| format!("{:.0}", f * 100.)).collect();
            rapport.dire(&format!(
                "{nom} : {:.1} s, avancement relevé {} ({} valeurs)",
                debut.elapsed().as_secs_f32(),
                pourcents.join(" "),
                valeurs.len()
            ));
            rapport.dire(&format!("{nom} : actions vues : {}", actions.join(" | ")));
            rapport.dire(&format!(
                "{nom} : messages de Windows Installer : {}",
                suivi.compteurs()
            ));
            return match fin {
                Ok(bilan) => {
                    rapport.dire(&format!("{nom} : RÉUSSI, {bilan:?}"));
                    true
                }
                Err(e) => {
                    rapport.dire(&format!("{nom} : ÉCHEC, {e:?}"));
                    false
                }
            };
        }
    }
}

pub fn sans_fenetre(choisi: &Path) -> i32 {
    if let Err(e) = std::fs::create_dir_all(choisi) {
        eprintln!("{} : {e}", choisi.display());
        return 2;
    }
    let Ok(fichier) = std::fs::File::create(choisi.join("rapport.txt")) else {
        return 2;
    };
    let mut rapport = Rapport(fichier);
    let msi = match msi::extraire() {
        Ok(Some(m)) => m,
        Ok(None) => {
            rapport.dire("REFUS : cet installeur ne porte pas de .msi.");
            return 2;
        }
        Err(e) => {
            rapport.dire(&format!("REFUS : {e}"));
            return 2;
        }
    };
    rapport.dire(&format!(
        "paquet écrit et vérifié (SHA-256) : {}",
        msi.display()
    ));
    let code = (|| {
        let produit = match msi::produit_du_paquet(&msi) {
            Ok(p) => p,
            Err(e) => {
                rapport.dire(&format!("REFUS : {e}"));
                return 2;
            }
        };
        rapport.dire(&format!("produit : {produit:?}"));
        if !produit.code_mise_a_jour.eq_ignore_ascii_case(CODE_ESSAI) || produit.est_kiln() {
            rapport.dire("REFUS : ce n'est pas le paquet d'essai (paquet.ps1 -Essai) ; le vrai Kiln n'est jamais installé ici.");
            return 3;
        }
        if !msi::installes(&produit.code_mise_a_jour).is_empty() {
            rapport.dire(
                "REFUS : le paquet d'essai est déjà installé sur ce compte ; rien n'est touché.",
            );
            return 3;
        }
        let destination = dossier::destination(&choisi.join("installe"), &produit.dossier);
        if let Err(e) = dossier::verifier(
            &destination,
            systeme::EXECUTABLE,
            &systeme::interdits(Vec::new()),
        ) {
            rapport.dire(&format!("REFUS du dossier : {e}"));
            return 3;
        }
        let journal = choisi.join("installation.log");
        let (m, p, d, j) = (
            msi.clone(),
            produit.clone(),
            destination.clone(),
            journal.clone(),
        );
        let installe = suivre(&mut rapport, "installation", move |s| {
            msi::executer(&Operation::Installer(d), Some(&m), &p, None, s, &j)
        });
        let exe = destination.join(systeme::EXECUTABLE);
        let trouves = msi::installes(&produit.code_mise_a_jour);
        rapport.dire(&format!(
            "après l'installation : {} présent : {} ; Windows Installer voit : {trouves:?}",
            exe.display(),
            exe.is_file()
        ));
        if !installe || !exe.is_file() || trouves.is_empty() {
            return 1;
        }
        let Some(installee) = trouves.into_iter().next() else {
            return 1;
        };
        let journal = choisi.join("desinstallation.log");
        let (m, p, j) = (msi.clone(), produit.clone(), journal.clone());
        let retire = suivre(&mut rapport, "désinstallation", move |s| {
            msi::executer(
                &Operation::Desinstaller(false),
                Some(&m),
                &p,
                Some(&installee),
                s,
                &j,
            )
        });
        let reste = msi::installes(&produit.code_mise_a_jour);
        rapport.dire(&format!(
            "après la désinstallation : {} présent : {} ; Windows Installer voit : {reste:?}",
            exe.display(),
            exe.is_file()
        ));
        if retire && !exe.is_file() && reste.is_empty() {
            0
        } else {
            1
        }
    })();
    msi::nettoyer();
    rapport.dire(&format!("FIN : code {code}"));
    code
}
