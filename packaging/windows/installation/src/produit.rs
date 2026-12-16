//! Le produit porté et celui installé. Tout ce qui n'est pas le vrai Kiln est traité comme l'essai : ni les données,
//! ni la clé Run, et l'app ouverte sur l'exemple seulement.

use std::cmp::Ordering;
use std::path::PathBuf;

/// Le code de mise à niveau de Kiln : celui des installations existantes (figé, `paquet.ps1`).
pub const CODE_KILN: &str = "{7B1F2C9E-4D3A-4E8B-9C6F-1A2B3C4D5E6F}";
/// Celui du paquet d'essai (`paquet.ps1 -Essai`).
pub const CODE_ESSAI: &str = "{91D4E6B2-3A57-4C1F-B8E0-5F2A7C9D4E13}";

/// Le produit du .msi joint.
#[derive(Clone, Debug)]
pub struct Produit {
    /// `ProductName` : « Kiln », ou « Kiln Essai ».
    pub nom: String,
    /// `ProductVersion`, au format du MSI (`26.11.1404`).
    pub version_msi: String,
    /// `ProductCode` (entre accolades).
    pub code_produit: String,
    /// `UpgradeCode` (entre accolades).
    pub code_mise_a_jour: String,
    /// Le nom du dossier d'installation par défaut, sous `%LOCALAPPDATA%` (`Kiln`, `KilnEssai`).
    pub dossier: String,
}

impl Produit {
    /// Le vrai Kiln (sinon : l'essai, ou un produit inconnu, traités pareil).
    pub fn est_kiln(&self) -> bool {
        self.code_mise_a_jour.eq_ignore_ascii_case(CODE_KILN)
    }

    /// Le numéro de l'app (`20261114.4`), celui que les gens voient.
    pub fn numero(&self) -> String {
        self.version_msi.clone()
    }
}

/// Un produit déjà installé, du même code de mise à niveau.
#[derive(Clone, Debug)]
pub struct Installe {
    pub code_produit: String,
    pub version_msi: String,
    /// `InstallLocation` (posé par `ARPINSTALLLOCATION`) ; absent pour une installation qui ne l'a pas dit.
    pub dossier: Option<PathBuf>,
}

impl Installe {
    pub fn numero(&self) -> String {
        self.version_msi.clone()
    }
}

/// Ce que propose « Mettre à jour » selon les versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remplacement {
    /// Celle-ci est plus récente.
    MettreAJour,
    /// La même version.
    Reinstaller,
    /// Une version plus récente est installée : Windows Installer refuse de revenir en arrière (`MajorUpgrade`).
    PlusAncienne,
}

pub fn remplacement(produit: &Produit, installe: &Installe) -> Remplacement {
    match comparer(&produit.version_msi, &installe.version_msi) {
        Ordering::Greater => Remplacement::MettreAJour,
        Ordering::Equal => Remplacement::Reinstaller,
        Ordering::Less => Remplacement::PlusAncienne,
    }
}

/// Compare deux versions du MSI, champ par champ (`26.11.1404` < `26.11.1501`).
pub fn comparer(a: &str, b: &str) -> Ordering {
    let champs = |v: &str| {
        v.split('.')
            .map(|c| c.trim().parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let (a, b) = (champs(a), champs(b));
    let n = a.len().max(b.len());
    (0..n)
        .map(|i| {
            a.get(i)
                .copied()
                .unwrap_or(0)
                .cmp(&b.get(i).copied().unwrap_or(0))
        })
        .find(|o| o.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// Le nom du dossier dans la valeur `DefaultDir` de la table Directory (`court|long`, ou un seul nom).
pub fn nom_long(default_dir: &str) -> String {
    let nom = default_dir.split(':').next_back().unwrap_or(default_dir);
    nom.split('|').next_back().unwrap_or(nom).to_owned()
}

#[cfg(test)]
mod essais {
    use super::*;

    fn produit(version: &str, code: &str) -> Produit {
        Produit {
            nom: "Kiln".into(),
            version_msi: version.into(),
            code_produit: "{A}".into(),
            code_mise_a_jour: code.into(),
            dossier: "Kiln".into(),
        }
    }

    #[test]
    fn les_versions_se_comparent_champ_par_champ() {
        assert_eq!(comparer("26.11.1404", "26.11.1501"), Ordering::Less);
        assert_eq!(comparer("26.11.1404", "26.11.1404"), Ordering::Equal);
        assert_eq!(comparer("27.1.101", "26.12.3101"), Ordering::Greater);
        let installe = Installe {
            code_produit: "{B}".into(),
            version_msi: "26.11.1404".into(),
            dossier: None,
        };
        assert_eq!(
            remplacement(&produit("26.11.1405", CODE_KILN), &installe),
            Remplacement::MettreAJour
        );
        assert_eq!(
            remplacement(&produit("26.11.1404", CODE_KILN), &installe),
            Remplacement::Reinstaller
        );
        assert_eq!(
            remplacement(&produit("26.11.1301", CODE_KILN), &installe),
            Remplacement::PlusAncienne
        );
    }

    #[test]
    fn seul_le_vrai_code_est_kiln() {
        assert!(produit("1.0.0", "{7b1f2c9e-4d3a-4e8b-9c6f-1a2b3c4d5e6f}").est_kiln());
        assert!(!produit("1.0.0", CODE_ESSAI).est_kiln());
        assert!(!produit("1.0.0", "{00000000-0000-0000-0000-000000000000}").est_kiln());
    }

    #[test]
    fn le_nom_long_du_dossier() {
        assert_eq!(nom_long("Kiln"), "Kiln");
        assert_eq!(nom_long("KILN~1|KilnEssai"), "KilnEssai");
    }
}
