//! L'opération et son avancement, lu dans les messages de Windows Installer (voir « Parsing Windows Installer Messages
//! » chez Microsoft). La préparation vaut 8 %, un déplacement deux moitiés.

use std::path::PathBuf;
use std::sync::Mutex;

/// Ce que la personne a demandé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Une première installation, dans ce dossier.
    Installer(PathBuf),
    /// Une version plus récente, au même endroit.
    MettreAJour,
    /// La même version, au même endroit.
    Reinstaller,
    Reparer,
    /// Retirer l'installation, puis installer dans ce dossier.
    Deplacer(PathBuf),
    /// Retirer l'installation ; `true` : effacer aussi les données.
    Desinstaller(bool),
}

impl Operation {
    /// Le titre de l'écran de progression.
    pub fn en_cours(&self) -> &'static str {
        match self {
            Operation::Installer(_) => "Installation de Kiln",
            Operation::MettreAJour => "Mise à jour de Kiln",
            Operation::Reinstaller => "Réinstallation de Kiln",
            Operation::Reparer => "Réparation de Kiln",
            Operation::Deplacer(_) => "Déplacement de Kiln",
            Operation::Desinstaller(_) => "Désinstallation de Kiln",
        }
    }

    /// Le titre de l'écran de fin.
    pub fn faite(&self) -> &'static str {
        match self {
            Operation::Installer(_) => "Kiln est installé",
            Operation::MettreAJour => "Kiln est à jour",
            Operation::Reinstaller => "Kiln est réinstallé",
            Operation::Reparer => "Kiln est réparé",
            Operation::Deplacer(_) => "Kiln est déplacé",
            Operation::Desinstaller(_) => "Kiln est désinstallé",
        }
    }

    /// Le titre de l'écran d'erreur.
    pub fn echouee(&self) -> &'static str {
        match self {
            Operation::Installer(_) => "L'installation n'a pas abouti",
            Operation::MettreAJour => "La mise à jour n'a pas abouti",
            Operation::Reinstaller => "La réinstallation n'a pas abouti",
            Operation::Reparer => "La réparation n'a pas abouti",
            Operation::Deplacer(_) => "Le déplacement n'a pas abouti",
            Operation::Desinstaller(_) => "La désinstallation n'a pas abouti",
        }
    }

    pub fn retire(&self) -> bool {
        matches!(self, Operation::Desinstaller(_))
    }
}

/// Le bilan d'une opération réussie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bilan {
    /// Où Kiln est maintenant (rien après une désinstallation).
    pub dossier: Option<PathBuf>,
    /// Windows demande de redémarrer l'ordinateur pour finir (3010).
    pub redemarrer: bool,
    /// Les données ont été effacées (désinstallation).
    pub donnees_effacees: bool,
    /// Ce qui n'a pas été fait, à dire sans parler d'échec (des données qui ne s'effacent pas entièrement).
    pub remarque: Option<String>,
}

/// Une opération qui n'a pas abouti.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Echec {
    /// Ce qu'il faut dire à la personne.
    pub message: String,
    /// Le code de Windows Installer (0 : l'erreur ne vient pas de lui).
    pub code: u32,
    /// Le journal de Windows Installer, gardé.
    pub journal: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct Compte {
    total: i64,
    fait: i64,
    en_avant: bool,
    script: bool,
    par_donnee: i64,
    donnees: bool,
}

#[derive(Debug, Default)]
struct Etat {
    compte: Compte,
    /// La part de l'opération en cours (une moitié pour chaque temps d'un déplacement).
    tranche: (f32, f32),
    /// Le plus loin atteint : la barre ne recule pas (sauf annulation par Windows Installer, qui finit en échec).
    fraction: f32,
    action: String,
    dernier_message: Option<String>,
    fin: Option<Result<Bilan, Echec>>,
    /// Les messages reçus, par genre (remise à zéro, pas, avance, ajout, donnée) : le compte rendu de l'essai.
    vus: [u32; 5],
    /// Les remises à zéro reçues (total, sens, préparation, et ce qui était fait avant elles), pour le compte rendu.
    remises: Vec<[i64; 5]>,
    /// Les pourcentages atteints, dans l'ordre (le compte rendu).
    parcours: Vec<u8>,
}

/// L'état partagé d'une opération.
#[derive(Debug, Default)]
pub struct Suivi {
    etat: Mutex<Etat>,
}

/// Ce que l'écran relit.
#[derive(Clone, Debug, PartialEq)]
pub struct Releve {
    pub fraction: f32,
    pub action: String,
    pub fin: Option<Result<Bilan, Echec>>,
}

impl Suivi {
    pub fn new() -> Self {
        let suivi = Suivi::default();
        suivi.tranche(0., 1.);
        suivi
    }

    fn etat(&self) -> std::sync::MutexGuard<'_, Etat> {
        self.etat
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// La part de la barre que prend l'opération qui commence (de `debut` à `fin`).
    pub fn tranche(&self, debut: f32, fin: f32) {
        let mut e = self.etat();
        e.tranche = (debut, fin);
        e.compte = Compte {
            en_avant: true,
            ..Compte::default()
        };
        e.fraction = e.fraction.max(debut);
    }

    /// Un message `INSTALLMESSAGE_PROGRESS`, ses quatre premiers champs.
    pub fn progression(&self, champs: [i64; 4]) {
        let mut e = self.etat();
        if let Ok(i) = usize::try_from(champs[0])
            && i < 4
        {
            e.vus[i] += 1;
        }
        if champs[0] == 0 && e.remises.len() < 12 {
            let avant = e.compte.fait;
            e.remises
                .push([champs[0], champs[1], champs[2], champs[3], avant]);
        }
        let c = &mut e.compte;
        match champs[0] {
            // Une remise à un total nul, au milieu de l'exécution (vu sur le PC : juste avant la copie des fichiers, dont les
            // avances suivent), ne remet rien à zéro : le total de l'exécution reste le bon.
            0 if champs[1] <= 0 && c.total > 0 => {}
            0 => {
                c.total = champs[1].max(0);
                c.en_avant = champs[2] == 0;
                c.fait = if c.en_avant { 0 } else { c.total };
                c.script = champs[3] == 1;
                c.donnees = false;
            }
            1 => {
                c.par_donnee = champs[1];
                c.donnees = champs[2] == 1;
            }
            2 => {
                if c.total > 0 {
                    c.fait += if c.en_avant { champs[1] } else { -champs[1] };
                }
            }
            3 => c.total += champs[1].max(0),
            _ => return,
        }
        e.recalculer();
    }

    /// Un message `INSTALLMESSAGE_ACTIONDATA` : il avance de ce que valait chaque donnée, si on l'a demandé.
    pub fn donnee(&self) {
        let mut e = self.etat();
        e.vus[4] += 1;
        if e.compte.donnees && e.compte.total > 0 {
            let pas = e.compte.par_donnee;
            e.compte.fait += if e.compte.en_avant { pas } else { -pas };
            e.recalculer();
        }
    }

    /// Une action commence (`INSTALLMESSAGE_ACTIONSTART`, sa description).
    pub fn action(&self, description: &str) {
        let description = sans_gabarit(description.trim());
        if !description.is_empty() {
            self.etat().action = description.to_owned();
        }
    }

    /// L'action dite par l'installeur lui-même (« Préparation… », « Effacement des données… »).
    pub fn dire(&self, texte: &str) {
        self.etat().action = texte.to_owned();
    }

    /// Un message d'erreur de Windows Installer, gardé pour l'écran d'erreur.
    pub fn message(&self, texte: &str) {
        let texte = texte.trim();
        if !texte.is_empty() {
            self.etat().dernier_message = Some(texte.to_owned());
        }
    }

    /// Ce que Windows Installer a envoyé (le compte rendu de l'essai sans fenêtre).
    pub fn compteurs(&self) -> String {
        let e = self.etat();
        format!(
            "remises {}, pas {}, avances {}, ajouts {}, données {} ; remises : {:?} ; parcours : {:?}",
            e.vus[0], e.vus[1], e.vus[2], e.vus[3], e.vus[4], e.remises, e.parcours
        )
    }

    pub fn dernier_message(&self) -> Option<String> {
        self.etat().dernier_message.clone()
    }

    pub fn finir(&self, fin: Result<Bilan, Echec>) {
        let mut e = self.etat();
        if fin.is_ok() {
            e.fraction = 1.;
        }
        e.fin = Some(fin);
    }

    pub fn relever(&self) -> Releve {
        let e = self.etat();
        Releve {
            fraction: e.fraction,
            action: e.action.clone(),
            fin: e.fin.clone(),
        }
    }
}

/// La description d'une action, sans le gabarit de ses données que Windows Installer y colle (« Copie des nouveaux
/// fichiers fichier : [1], répertoire : [9] » : « Copie des nouveaux fichiers »). Les espaces avant les deux-points sont
/// insécables (le français de Windows) : le gabarit commence au premier « [ », précédé de son nom.
fn sans_gabarit(texte: &str) -> &str {
    let Some(i) = texte.find('[') else {
        return texte;
    };
    let avant = texte[..i].trim_end();
    // « Fichier : [1] » : le nom du champ part avec lui ; « Inscription de l'utilisateur [1] » : seul « [1] » part.
    match avant.strip_suffix(':') {
        Some(nom) => {
            let nom = nom.trim_end();
            nom.rfind(char::is_whitespace)
                .map_or(nom, |j| nom[..j].trim_end())
        }
        None => avant,
    }
}

impl Etat {
    fn recalculer(&mut self) {
        let c = &self.compte;
        // En arrière : Windows Installer défait ce qu'il a fait (une annulation, une erreur) ; la barre reste où elle
        // était, l'écran d'erreur suit.
        if c.total <= 0 || !c.en_avant {
            return;
        }
        let part = (c.fait as f32 / c.total as f32).clamp(0., 1.);
        let dans_la_tranche = if c.script {
            part * 0.08
        } else {
            0.08 + part * 0.92
        };
        let (debut, fin) = self.tranche;
        self.fraction = self
            .fraction
            .max(debut + (fin - debut) * dans_la_tranche)
            .min(1.);
        let pourcent = (self.fraction * 100.) as u8;
        if self.parcours.last() != Some(&pourcent) && self.parcours.len() < 120 {
            self.parcours.push(pourcent);
        }
    }
}

#[cfg(test)]
mod essais {
    use super::*;

    #[test]
    fn l_avancement_suit_les_messages() {
        let s = Suivi::new();
        s.progression([0, 100, 0, 1]);
        s.progression([2, 50, 0, 0]);
        assert!(
            (s.relever().fraction - 0.04).abs() < 1e-4,
            "la préparation : 8 % au plus"
        );
        s.progression([0, 1000, 0, 0]);
        s.progression([1, 10, 1, 0]);
        for _ in 0..50 {
            s.donnee();
        }
        assert!((s.relever().fraction - (0.08 + 0.5 * 0.92)).abs() < 1e-4);
        s.progression([3, 1000, 0, 0]);
        // Le total a doublé : la barre ne recule pas.
        assert!((s.relever().fraction - (0.08 + 0.5 * 0.92)).abs() < 1e-4);
        s.finir(Ok(Bilan::default()));
        assert_eq!(s.relever().fraction, 1.);
    }

    #[test]
    fn l_action_perd_son_gabarit() {
        assert_eq!(
            sans_gabarit(
                "Copie des nouveaux fichiers fichier : [1], répertoire : [9], taille : [6]"
            ),
            "Copie des nouveaux fichiers"
        );
        assert_eq!(
            sans_gabarit("Suppression des fichiers Fichier\u{a0}: [1], Répertoire\u{a0}: [9]"),
            "Suppression des fichiers"
        );
        assert_eq!(
            sans_gabarit("Création de raccourcis Raccourci : [1]"),
            "Création de raccourcis"
        );
        assert_eq!(sans_gabarit("Préparation…"), "Préparation…");
        assert_eq!(
            sans_gabarit("Inscription de l'utilisateur [1]"),
            "Inscription de l'utilisateur"
        );
    }

    #[test]
    fn une_remise_a_zero_au_milieu_ne_perd_pas_le_total() {
        // Ce que Windows Installer envoie sur le PC : l'exécution, puis une remise à zéro, puis la copie des fichiers.
        let s = Suivi::new();
        s.progression([0, 1000, 0, 0]);
        s.progression([0, 0, 0, 0]);
        s.progression([2, 500, 0, 0]);
        assert!((s.relever().fraction - (0.08 + 0.5 * 0.92)).abs() < 1e-4);
    }

    #[test]
    fn deux_temps_ont_chacun_leur_moitie() {
        let s = Suivi::new();
        s.tranche(0., 0.5);
        s.progression([0, 10, 0, 0]);
        s.progression([2, 10, 0, 0]);
        assert!((s.relever().fraction - 0.5).abs() < 1e-4);
        s.tranche(0.5, 1.);
        s.progression([0, 10, 0, 0]);
        s.progression([2, 5, 0, 0]);
        assert!((s.relever().fraction - (0.5 + 0.5 * (0.08 + 0.5 * 0.92))).abs() < 1e-4);
    }

    #[test]
    fn un_retour_en_arriere_ne_bouge_pas_la_barre() {
        let s = Suivi::new();
        s.progression([0, 100, 0, 0]);
        s.progression([2, 50, 0, 0]);
        let avant = s.relever().fraction;
        s.progression([0, 100, 1, 0]);
        s.progression([2, 25, 0, 0]);
        assert_eq!(s.relever().fraction, avant);
    }
}
