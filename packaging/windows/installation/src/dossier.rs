//! Le dossier d'installation choisi et ce qu'on refuse, dossiers
//! de tous les comptes, racine d'un disque, données de Kiln, dossier déjà rempli ou non inscriptible.
//!
//! Kiln s'installe dans `<choisi>\Kiln` : la désinstallation efface les fichiers du haut du dossier.

use std::path::{Path, PathBuf};

/// Le dossier où installer, quand la personne a choisi `choisi` : `<choisi>\<nom>`, ou `choisi` s'il porte déjà ce nom.
pub fn destination(choisi: &Path, nom: &str) -> PathBuf {
    if choisi
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(nom))
    {
        choisi.to_path_buf()
    } else {
        choisi.join(nom)
    }
}

/// `dedans` est `dossier` ou l'un de ses sous-dossiers (sans distinguer majuscules et minuscules, comme Windows).
pub fn dans(dedans: &Path, dossier: &Path) -> bool {
    let bas = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    let (a, b) = (bas(dedans), bas(dossier));
    !b.is_empty() && a.len() >= b.len() && a[..b.len()] == b[..]
}

/// Le même dossier (sans distinguer majuscules et minuscules).
pub fn meme(a: &Path, b: &Path) -> bool {
    dans(a, b) && dans(b, a)
}

/// Les dossiers où l'on n'installe jamais, et ceux qui passent toujours.
#[derive(Default)]
pub struct Interdits {
    /// Les données de Kiln (`%APPDATA%\RSDev`, l'ancien `%APPDATA%\Kiln`).
    pub donnees: Vec<PathBuf>,
    /// Windows, Program Files, ProgramData, les fichiers communs : les dossiers de tous les comptes.
    pub systeme: Vec<PathBuf>,
    /// Le dossier par défaut et celui où Kiln est déjà : toujours permis.
    pub permis: Vec<PathBuf>,
}

/// Le dossier convient-il ? `Err` : la phrase à montrer.
pub fn verifier(destination: &Path, executable: &str, interdits: &Interdits) -> Result<(), String> {
    let texte = destination.to_string_lossy();
    if texte.starts_with(r"\\") || texte.starts_with("//") {
        return Err("Choisissez un dossier de cet ordinateur : Kiln ne s'installe pas sur un partage du réseau.".into());
    }
    if !destination.is_absolute() {
        return Err("Ce dossier n'a pas de chemin complet.".into());
    }
    if interdits.permis.iter().any(|p| meme(destination, p)) {
        return Ok(());
    }
    if destination.parent().is_none() {
        return Err("Choisissez un dossier, pas la racine d'un disque.".into());
    }
    if interdits.systeme.iter().any(|s| dans(destination, s)) {
        return Err(format!(
            "Kiln s'installe pour vous seul, sans droits d'administrateur : il ne peut pas aller dans « {} », un dossier de \
             Windows ou des programmes de tous les comptes. Choisissez un dossier à vous.",
            destination.display()
        ));
    }
    if interdits
        .donnees
        .iter()
        .any(|d| dans(destination, d) || dans(d, destination))
    {
        return Err(format!(
            "« {} » garde vos données Kiln : choisissez un autre dossier.",
            destination.display()
        ));
    }
    match std::fs::metadata(destination) {
        Ok(m) if !m.is_dir() => {
            return Err(format!(
                "« {} » est un fichier : choisissez un dossier.",
                destination.display()
            ));
        }
        Ok(_) => {
            let mut contenu = std::fs::read_dir(destination).map_err(|e| refus_d_ecriture(&e))?;
            let vide = contenu.next().is_none();
            if !vide && !destination.join(executable).is_file() {
                return Err(format!(
                    "« {} » contient déjà d'autres fichiers : à la désinstallation, ceux de sa racine seraient effacés avec \
                     Kiln. Choisissez un dossier vide ou nouveau.",
                    destination.display()
                ));
            }
        }
        Err(_) => {}
    }
    essayer_d_ecrire(destination)
}

/// Écrit (puis efface) un petit fichier dans `destination`, en créant les dossiers qui manquent (et en les retirant
/// ensuite) : la seule façon sûre de savoir si la personne peut y écrire sans droits d'administrateur.
fn essayer_d_ecrire(destination: &Path) -> Result<(), String> {
    let mut crees = Vec::new();
    let mut d = destination.to_path_buf();
    while !d.exists() {
        crees.push(d.clone());
        match d.parent() {
            Some(p) => d = p.to_path_buf(),
            None => break,
        }
    }
    let resultat = (|| {
        for c in crees.iter().rev() {
            std::fs::create_dir(c).map_err(|e| refus_d_ecriture(&e))?;
        }
        let essai = destination.join(".kiln-installation-essai");
        std::fs::write(&essai, b"Kiln").map_err(|e| refus_d_ecriture(&e))?;
        std::fs::remove_file(&essai).map_err(|e| refus_d_ecriture(&e))
    })();
    for c in &crees {
        let _ = std::fs::remove_dir(c);
    }
    resultat
}

fn refus_d_ecriture(erreur: &std::io::Error) -> String {
    if erreur.kind() == std::io::ErrorKind::PermissionDenied {
        "Kiln s'installe pour vous seul, sans droits d'administrateur : vous ne pouvez pas écrire dans ce dossier. \
         Choisissez un dossier à vous."
            .into()
    } else {
        format!("Ce dossier n'est pas utilisable : {erreur}.")
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    fn temporaire(nom: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "kiln-installation-essai-{}-{nom}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn le_dossier_choisi_recoit_kiln() {
        assert_eq!(
            destination(Path::new("/d/Apps"), "Kiln"),
            Path::new("/d/Apps/Kiln")
        );
        assert_eq!(
            destination(Path::new("/d/Apps/kiln"), "Kiln"),
            Path::new("/d/Apps/kiln")
        );
    }

    #[test]
    fn dedans_ou_pas() {
        assert!(dans(Path::new("/a/B/c"), Path::new("/a/b")));
        assert!(dans(Path::new("/a/b"), Path::new("/a/b")));
        assert!(!dans(Path::new("/a/bc"), Path::new("/a/b")));
        assert!(!dans(Path::new("/a"), Path::new("/a/b")));
        assert!(meme(Path::new("/A/b"), Path::new("/a/B")));
    }

    #[test]
    fn un_dossier_neuf_convient_et_n_est_pas_laisse() {
        let racine = temporaire("neuf");
        let d = racine.join("x").join("Kiln");
        assert_eq!(verifier(&d, "Kiln.exe", &Interdits::default()), Ok(()));
        assert!(
            !racine.exists(),
            "les dossiers créés pour l'essai sont retirés"
        );
    }

    #[test]
    fn un_dossier_plein_d_autre_chose_est_refuse() {
        let d = temporaire("plein");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("autre.txt"), b"x").unwrap();
        assert!(verifier(&d, "Kiln.exe", &Interdits::default()).is_err());
        std::fs::write(d.join("Kiln.exe"), b"x").unwrap();
        assert_eq!(verifier(&d, "Kiln.exe", &Interdits::default()), Ok(()));
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Un chemin complet sur ce système : Windows veut une lettre de lecteur.
    fn p(chemin: &str) -> PathBuf {
        if cfg!(windows) {
            format!("C:{chemin}").into()
        } else {
            chemin.into()
        }
    }

    #[test]
    fn le_systeme_les_donnees_et_la_racine_sont_refuses() {
        let interdits = Interdits {
            donnees: vec![p("/u/AppData/Local/RSDev")],
            systeme: vec![p("/Windows"), p("/Program Files")],
            permis: vec![p("/Program Files/Kiln")],
        };
        assert!(verifier(&p("/u/AppData/Local/RSDev/Kiln"), "Kiln.exe", &interdits).is_err());
        assert!(verifier(&p("/Windows/Kiln"), "Kiln.exe", &interdits).is_err());
        assert!(verifier(&p("/program files/Autre/Kiln"), "Kiln.exe", &interdits).is_err());
        assert!(verifier(Path::new("relatif/Kiln"), "Kiln.exe", &interdits).is_err());
        assert!(
            verifier(&p("/"), "Kiln.exe", &interdits).is_err(),
            "la racine d'un disque"
        );
        // Le dossier où Kiln est déjà passe toujours.
        assert_eq!(
            verifier(&p("/program files/kiln"), "Kiln.exe", &interdits),
            Ok(())
        );
    }
}
