//! Windows Installer par `msi.dll`, sans ses fenêtres.
//!
//! Le .msi est joint en ressources (le fichier, son SHA-256, son nom), vérifié après écriture ; la signature du binaire
//! le couvre.
//!
//! - installer : `INSTALLDIR=<dossier>` ;
//! - mettre à jour : sans `INSTALLDIR` ;
//! - déplacer : nouvel `INSTALLDIR` ;
//! - réparer, désinstaller : comme `msiexec /famus` et `/x`.
//!
//! `KILN_EXTERNE` n'est jamais posée, et jamais de redémarrage forcé.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;
use windows_sys::Win32::System::LibraryLoader::{
    FindResourceW, LoadResource, LockResource, SizeofResource,
};

use crate::produit::{Installe, Produit};
use crate::suivi::{Bilan, Echec, Operation, Suivi};
use crate::systeme;

/// Les ressources posées par `paquet.ps1` (`RT_RCDATA`).
const RESSOURCE_MSI: usize = 101;
const RESSOURCE_EMPREINTE: usize = 102;
const RESSOURCE_NOM: usize = 103;
const RT_RCDATA: usize = 10;

const ERROR_SUCCESS_REBOOT_INITIATED: u32 = 1641;
const ERROR_SUCCESS_REBOOT_REQUIRED: u32 = 3010;

/// Une chaîne pour Windows : UTF-16, terminée par un zéro.
fn large(texte: &str) -> Vec<u16> {
    texte.encode_utf16().chain(std::iter::once(0)).collect()
}

fn chemin_large(chemin: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    chemin
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Une ressource du binaire.
fn ressource(id: usize) -> Option<&'static [u8]> {
    // SAFETY: le module du processus ; une ressource chargée reste en mémoire tant que le module l'est (toute la vie du
    // processus), et LockResource donne un pointeur sur `SizeofResource` octets.
    unsafe {
        let trouvee = FindResourceW(
            std::ptr::null_mut(),
            id as *const u16,
            RT_RCDATA as *const u16,
        );
        if trouvee.is_null() {
            return None;
        }
        let chargee = LoadResource(std::ptr::null_mut(), trouvee);
        let taille = SizeofResource(std::ptr::null_mut(), trouvee) as usize;
        let debut = LockResource(chargee) as *const u8;
        if debut.is_null() || taille == 0 {
            return None;
        }
        Some(std::slice::from_raw_parts(debut, taille))
    }
}

fn hexadecimal(octets: &[u8]) -> String {
    octets.iter().map(|o| format!("{o:02x}")).collect()
}

/// Écrit le .msi joint dans un dossier temporaire et vérifie son empreinte. `Ok(None)` : ce binaire n'en porte pas (il
/// sort de `cargo build`, sans `paquet.ps1`).
pub fn extraire() -> Result<Option<PathBuf>, String> {
    let Some(msi) = ressource(RESSOURCE_MSI) else {
        return Ok(None);
    };
    let attendue = ressource(RESSOURCE_EMPREINTE)
        .map(|e| String::from_utf8_lossy(e).trim().to_ascii_lowercase())
        .ok_or("Le paquet de Kiln est là, mais pas son empreinte : cet installeur est abîmé.")?;
    let nom = ressource(RESSOURCE_NOM)
        .map(|n| String::from_utf8_lossy(n).trim().to_owned())
        .unwrap_or_else(|| "Kiln.msi".into());
    let nom = Path::new(&nom)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Kiln.msi".into());
    let dossier = dossier_temporaire();
    std::fs::create_dir_all(&dossier).map_err(|e| {
        format!(
            "Le dossier temporaire ({}) n'est pas utilisable : {e}.",
            dossier.display()
        )
    })?;
    let chemin = dossier.join(nom);
    std::fs::write(&chemin, msi).map_err(|e| {
        format!(
            "Le paquet de Kiln ne s'écrit pas dans {} : {e}.",
            dossier.display()
        )
    })?;
    let relu =
        std::fs::read(&chemin).map_err(|e| format!("Le paquet de Kiln ne se relit pas : {e}."))?;
    let empreinte = hexadecimal(&Sha256::digest(&relu));
    if empreinte != attendue {
        let _ = std::fs::remove_file(&chemin);
        return Err(format!(
            "Le paquet de Kiln n'a pas l'empreinte attendue ({empreinte} au lieu de {attendue}) : cet installeur est abîmé."
        ));
    }
    Ok(Some(chemin))
}

/// Le dossier temporaire de ce lancement (effacé à la fin par [`nettoyer`]).
pub fn dossier_temporaire() -> PathBuf {
    std::env::temp_dir().join(format!("Kiln-installation-{}", std::process::id()))
}

pub fn nettoyer() {
    let _ = std::fs::remove_dir_all(dossier_temporaire());
}

/// Un handle de Windows Installer, fermé à la fin.
struct Poignee(MSIHANDLE);

impl Drop for Poignee {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: un handle ouvert par msi.dll, fermé une seule fois.
            unsafe { MsiCloseHandle(self.0) };
        }
    }
}

/// Le texte du champ `champ` d'un enregistrement.
fn champ(enregistrement: MSIHANDLE, champ: u32) -> String {
    // SAFETY: deux appels, le premier pour la taille (ERROR_MORE_DATA), le second dans un tampon assez grand.
    unsafe {
        let mut n = 0u32;
        let mut vide = [0u16; 1];
        let r = MsiRecordGetStringW(enregistrement, champ, vide.as_mut_ptr(), &mut n);
        if r != ERROR_MORE_DATA && r != ERROR_SUCCESS {
            return String::new();
        }
        let mut tampon = vec![0u16; n as usize + 1];
        n += 1;
        if MsiRecordGetStringW(enregistrement, champ, tampon.as_mut_ptr(), &mut n) != ERROR_SUCCESS
        {
            return String::new();
        }
        String::from_utf16_lossy(&tampon[..n as usize])
    }
}

/// Un enregistrement mis en texte (le gabarit de son champ 0, rempli).
fn en_texte(enregistrement: MSIHANDLE) -> String {
    // SAFETY: comme `champ`.
    unsafe {
        let mut n = 0u32;
        let mut vide = [0u16; 1];
        let r = MsiFormatRecordW(0, enregistrement, vide.as_mut_ptr(), &mut n);
        if r != ERROR_MORE_DATA && r != ERROR_SUCCESS {
            return String::new();
        }
        let mut tampon = vec![0u16; n as usize + 1];
        n += 1;
        if MsiFormatRecordW(0, enregistrement, tampon.as_mut_ptr(), &mut n) != ERROR_SUCCESS {
            return String::new();
        }
        String::from_utf16_lossy(&tampon[..n as usize])
    }
}

/// La première colonne de la première ligne d'une requête sur la base du .msi.
fn valeur(base: MSIHANDLE, requete: &str) -> Option<String> {
    // SAFETY: les handles sont fermés par `Poignee`.
    unsafe {
        let mut vue = Poignee(0);
        if MsiDatabaseOpenViewW(base, large(requete).as_ptr(), &mut vue.0) != ERROR_SUCCESS {
            return None;
        }
        if MsiViewExecute(vue.0, 0) != ERROR_SUCCESS {
            return None;
        }
        let mut ligne = Poignee(0);
        if MsiViewFetch(vue.0, &mut ligne.0) != ERROR_SUCCESS {
            return None;
        }
        Some(champ(ligne.0, 1))
    }
}

/// Le produit d'un .msi : son nom, sa version, ses codes, son dossier par défaut.
pub fn produit_du_paquet(msi: &Path) -> Result<Produit, String> {
    // SAFETY: la base est ouverte en lecture seule et fermée par `Poignee`.
    let base = unsafe {
        let mut base = Poignee(0);
        let r = MsiOpenDatabaseW(chemin_large(msi).as_ptr(), MSIDBOPEN_READONLY, &mut base.0);
        if r != ERROR_SUCCESS {
            return Err(format!(
                "Le paquet de Kiln ne s'ouvre pas (Windows Installer, code {r})."
            ));
        }
        base
    };
    let propriete = |nom: &str| {
        valeur(
            base.0,
            &format!("SELECT `Value` FROM `Property` WHERE `Property` = '{nom}'"),
        )
    };
    let manque = |nom: &str| format!("Le paquet de Kiln n'a pas de {nom}.");
    Ok(Produit {
        nom: propriete("ProductName").ok_or_else(|| manque("nom"))?,
        version_msi: propriete("ProductVersion").ok_or_else(|| manque("version"))?,
        code_produit: propriete("ProductCode").ok_or_else(|| manque("code de produit"))?,
        code_mise_a_jour: propriete("UpgradeCode")
            .ok_or_else(|| manque("code de mise à niveau"))?,
        dossier: valeur(
            base.0,
            "SELECT `DefaultDir` FROM `Directory` WHERE `Directory` = 'INSTALLDIR'",
        )
        .map(|d| crate::produit::nom_long(&d))
        .ok_or_else(|| manque("dossier d'installation (INSTALLDIR)"))?,
    })
}

/// Une information d'un produit installé (`VersionString`, `InstallLocation`…).
fn info(code_produit: &str, attribut: &str) -> Option<String> {
    // SAFETY: comme `champ`.
    unsafe {
        let (code, attribut) = (large(code_produit), large(attribut));
        let mut n = 0u32;
        let mut vide = [0u16; 1];
        let r = MsiGetProductInfoW(code.as_ptr(), attribut.as_ptr(), vide.as_mut_ptr(), &mut n);
        if r != ERROR_MORE_DATA && r != ERROR_SUCCESS {
            return None;
        }
        let mut tampon = vec![0u16; n as usize + 1];
        n += 1;
        if MsiGetProductInfoW(
            code.as_ptr(),
            attribut.as_ptr(),
            tampon.as_mut_ptr(),
            &mut n,
        ) != ERROR_SUCCESS
        {
            return None;
        }
        Some(String::from_utf16_lossy(&tampon[..n as usize]))
    }
}

/// Les produits installés de ce code de mise à niveau, le plus récent d'abord.
pub fn installes(code_mise_a_jour: &str) -> Vec<Installe> {
    let code = large(code_mise_a_jour);
    let mut trouves = Vec::new();
    for i in 0.. {
        let mut tampon = [0u16; 39];
        // SAFETY: un tampon de 39 caractères, la taille d'un code de produit et de son zéro.
        let r = unsafe { MsiEnumRelatedProductsW(code.as_ptr(), 0, i, tampon.as_mut_ptr()) };
        if r == ERROR_NO_MORE_ITEMS || r != ERROR_SUCCESS {
            break;
        }
        let code_produit = String::from_utf16_lossy(&tampon[..38]);
        let version_msi = info(&code_produit, "VersionString").unwrap_or_default();
        let dossier = info(&code_produit, "InstallLocation")
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from);
        trouves.push(Installe {
            code_produit,
            version_msi,
            dossier,
        });
    }
    trouves.sort_by(|a, b| crate::produit::comparer(&b.version_msi, &a.version_msi));
    trouves
}

/// Les messages que l'installeur reçoit de Windows Installer.
const FILTRE: u32 = (INSTALLLOGMODE_PROGRESS
    | INSTALLLOGMODE_ACTIONSTART
    | INSTALLLOGMODE_ACTIONDATA
    | INSTALLLOGMODE_ERROR
    | INSTALLLOGMODE_FATALEXIT
    | INSTALLLOGMODE_WARNING
    | INSTALLLOGMODE_USER
    | INSTALLLOGMODE_OUTOFDISKSPACE
    | INSTALLLOGMODE_FILESINUSE
    | INSTALLLOGMODE_RMFILESINUSE) as u32;

/// Ce que le journal garde : tout, en détail (`/l*v`).
const JOURNAL: u32 = (INSTALLLOGMODE_FATALEXIT
    | INSTALLLOGMODE_ERROR
    | INSTALLLOGMODE_WARNING
    | INSTALLLOGMODE_USER
    | INSTALLLOGMODE_INFO
    | INSTALLLOGMODE_RESOLVESOURCE
    | INSTALLLOGMODE_OUTOFDISKSPACE
    | INSTALLLOGMODE_ACTIONSTART
    | INSTALLLOGMODE_ACTIONDATA
    | INSTALLLOGMODE_COMMONDATA
    | INSTALLLOGMODE_PROPERTYDUMP
    | INSTALLLOGMODE_VERBOSE) as u32;

/// Le rappel de Windows Installer, sur le fil qui installe. `contexte` : le [`Suivi`].
unsafe extern "system" fn rappel(
    contexte: *mut c_void,
    genre: u32,
    enregistrement: MSIHANDLE,
) -> i32 {
    if contexte.is_null() || enregistrement == 0 {
        return 0;
    }
    // SAFETY: `executer` passe un `&Suivi` qui vit plus longtemps que l'opération (le rappel est retiré avant de rendre).
    let suivi = unsafe { &*(contexte as *const Suivi) };
    let entier = |i: u32| {
        // SAFETY: un enregistrement valide pendant l'appel ; MSI_NULL_INTEGER pour un champ vide.
        let n = unsafe { MsiRecordGetInteger(enregistrement, i) };
        if n == i32::MIN { 0 } else { n as i64 }
    };
    match (genre & 0xFF00_0000) as i32 {
        INSTALLMESSAGE_PROGRESS => suivi.progression([entier(1), entier(2), entier(3), entier(4)]),
        INSTALLMESSAGE_ACTIONDATA => suivi.donnee(),
        INSTALLMESSAGE_ACTIONSTART => {
            let description = champ(enregistrement, 2);
            suivi.action(if description.trim().is_empty() {
                ""
            } else {
                &description
            });
        }
        INSTALLMESSAGE_ERROR | INSTALLMESSAGE_FATALEXIT | INSTALLMESSAGE_OUTOFDISKSPACE => {
            suivi.message(&en_texte(enregistrement))
        }
        _ => {}
    }
    // Rien n'est décidé ici : Windows Installer prend la réponse par défaut, comme sans interface.
    0
}

/// Lance une opération de Windows Installer sans son interface, ses messages vers `suivi`, son journal dans `journal`.
fn sans_fenetre(
    suivi: &Suivi,
    journal: &Path,
    ajouter: bool,
    operation: impl FnOnce() -> u32,
) -> u32 {
    // SAFETY: le rappel et son contexte sont retirés avant de rendre ; `suivi` vit pendant tout l'appel.
    unsafe {
        MsiSetInternalUI(INSTALLUILEVEL_NONE, std::ptr::null_mut());
        let attributs = if ajouter {
            INSTALLLOGATTRIBUTES_APPEND as u32
        } else {
            0
        };
        MsiEnableLogW(JOURNAL, chemin_large(journal).as_ptr(), attributs);
        MsiSetExternalUIRecord(
            Some(rappel),
            FILTRE,
            suivi as *const Suivi as *const c_void,
            None,
        );
        let code = operation();
        MsiSetExternalUIRecord(None, 0, std::ptr::null(), None);
        MsiEnableLogW(0, std::ptr::null(), 0);
        code
    }
}

fn installer_le_paquet(msi: &Path, ligne: &str) -> u32 {
    // SAFETY: deux chaînes terminées par un zéro.
    unsafe { MsiInstallProductW(chemin_large(msi).as_ptr(), large(ligne).as_ptr()) }
}

/// Comme `msiexec /famus {code}` : tous les fichiers remis, les clés de la machine et de la personne, les raccourcis.
fn reinstaller(code_produit: &str) -> u32 {
    let mode = (REINSTALLMODE_FILEREPLACE
        | REINSTALLMODE_MACHINEDATA
        | REINSTALLMODE_USERDATA
        | REINSTALLMODE_SHORTCUT) as u32;
    // SAFETY: une chaîne terminée par un zéro.
    unsafe { MsiReinstallProductW(large(code_produit).as_ptr(), mode) }
}

fn configurer(code_produit: &str, etat: INSTALLSTATE, ligne: &str) -> u32 {
    // SAFETY: deux chaînes terminées par un zéro.
    unsafe {
        MsiConfigureProductExW(
            large(code_produit).as_ptr(),
            INSTALLLEVEL_DEFAULT,
            etat,
            large(ligne).as_ptr(),
        )
    }
}

/// Toujours : pas de redémarrage lancé par Windows Installer.
const SANS_REDEMARRER: &str = "REBOOT=ReallySuppress";

fn dans_le_dossier(dossier: &Path) -> String {
    format!("INSTALLDIR=\"{}\" {SANS_REDEMARRER}", dossier.display())
}

/// Une opération, du début à la fin (sur un fil à part : elle prend des secondes, voire des minutes).
pub fn executer(
    operation: &Operation,
    msi: Option<&Path>,
    produit: &Produit,
    installe: Option<&Installe>,
    suivi: &Suivi,
    journal: &Path,
) -> Result<Bilan, Echec> {
    let echec = |code: u32| Echec {
        message: expliquer(code, suivi.dernier_message()),
        code,
        journal: Some(journal.to_path_buf()),
    };
    let reussi = |code: u32| {
        code == ERROR_SUCCESS
            || code == ERROR_SUCCESS_REBOOT_REQUIRED
            || code == ERROR_SUCCESS_REBOOT_INITIATED
    };
    let redemarrer =
        |code: u32| code == ERROR_SUCCESS_REBOOT_REQUIRED || code == ERROR_SUCCESS_REBOOT_INITIATED;
    let paquet = || {
        msi.ok_or_else(|| Echec {
            message: "Cet installeur ne porte pas le paquet de Kiln.".into(),
            code: 0,
            journal: None,
        })
    };
    let meme_produit =
        installe.is_some_and(|i| i.code_produit.eq_ignore_ascii_case(&produit.code_produit));
    let plus_installe = || Echec {
        message: "Kiln n'est plus installé sur cet ordinateur.".into(),
        code: 0,
        journal: None,
    };
    // Kiln ouvert : ses fichiers ne se remplacent pas (Windows demanderait de redémarrer). On le dit avant de rien toucher.
    let dossier_actuel = installe.and_then(|i| i.dossier.clone());
    if let Some(d) = &dossier_actuel {
        let ouverts = systeme::processus_dans(d);
        if !ouverts.is_empty() {
            return Err(Echec {
                message: format!(
                    "Kiln est ouvert ({}). Fermez-le, puis réessayez.",
                    ouverts.join(", ")
                ),
                code: 0,
                journal: None,
            });
        }
    }
    suivi.dire("Préparation…");
    let ou_est = |dossier_demande: Option<&Path>| {
        info(&produit.code_produit, "InstallLocation")
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| dossier_demande.map(Path::to_path_buf))
    };
    match operation {
        Operation::Installer(dossier) => {
            let msi = paquet()?;
            let code = sans_fenetre(suivi, journal, false, || {
                installer_le_paquet(msi, &dans_le_dossier(dossier))
            });
            if !reussi(code) {
                return Err(echec(code));
            }
            Ok(Bilan {
                dossier: ou_est(Some(dossier)),
                redemarrer: redemarrer(code),
                ..Bilan::default()
            })
        }
        Operation::MettreAJour | Operation::Reinstaller => {
            let msi = paquet()?;
            // Un autre produit : la mise à niveau du .msi, au dossier qu'il retient lui-même (la valeur `Dossier` de
            // `HKCU\Software\SkollN\Kiln`, sinon l'InstallLocation de l'installée) : INSTALLDIR n'est pas donné. Le même
            // produit (ce .msi-ci déjà installé) : tout remis, depuis ce paquet.
            let ligne = if meme_produit {
                format!("REINSTALL=ALL REINSTALLMODE=vamus {SANS_REDEMARRER}")
            } else {
                SANS_REDEMARRER.to_owned()
            };
            let code = sans_fenetre(suivi, journal, false, || installer_le_paquet(msi, &ligne));
            if !reussi(code) {
                return Err(echec(code));
            }
            Ok(Bilan {
                dossier: ou_est(dossier_actuel.as_deref()),
                redemarrer: redemarrer(code),
                ..Bilan::default()
            })
        }
        Operation::Reparer => {
            let installe = installe.ok_or_else(plus_installe)?;
            // Le même produit : réparé depuis ce paquet (la source d'origine, un dossier temporaire, n'est plus là). Un
            // autre : par son propre paquet, comme `msiexec /famus {code}` (Windows garde son .msi en cache ; s'il lui faut la
            // source et qu'elle n'est plus là, 1612, expliqué).
            let code = match (meme_produit, msi) {
                (true, Some(msi)) => sans_fenetre(suivi, journal, false, || {
                    installer_le_paquet(
                        msi,
                        &format!("REINSTALL=ALL REINSTALLMODE=amus {SANS_REDEMARRER}"),
                    )
                }),
                _ => sans_fenetre(suivi, journal, false, || {
                    reinstaller(&installe.code_produit)
                }),
            };
            if !reussi(code) {
                return Err(echec(code));
            }
            Ok(Bilan {
                dossier: installe.dossier.clone(),
                redemarrer: redemarrer(code),
                ..Bilan::default()
            })
        }
        Operation::Deplacer(dossier) if !meme_produit => {
            // Un autre produit : la mise à niveau dans INSTALLDIR. Le .msi retire
            // l'installée, puis installe au nouvel endroit.
            let msi = paquet()?;
            let code = sans_fenetre(suivi, journal, false, || {
                installer_le_paquet(msi, &dans_le_dossier(dossier))
            });
            if !reussi(code) {
                return Err(echec(code));
            }
            Ok(Bilan {
                dossier: ou_est(Some(dossier)),
                redemarrer: redemarrer(code),
                ..Bilan::default()
            })
        }
        Operation::Deplacer(dossier) => {
            // Ce .msi-ci déjà installé : Windows Installer ne déplace pas un produit installé. Retiré, puis installé au
            // nouvel endroit.
            let installe = installe.ok_or_else(plus_installe)?;
            let msi = paquet()?;
            suivi.tranche(0., 0.45);
            let code = sans_fenetre(suivi, journal, false, || {
                configurer(&installe.code_produit, INSTALLSTATE_ABSENT, SANS_REDEMARRER)
            });
            if !reussi(code) {
                return Err(echec(code));
            }
            suivi.tranche(0.45, 1.);
            suivi.dire("Installation au nouvel endroit…");
            let code2 = sans_fenetre(suivi, journal, true, || {
                installer_le_paquet(msi, &dans_le_dossier(dossier))
            });
            if !reussi(code2) {
                let mut e = echec(code2);
                e.message = format!(
                    "Kiln a été retiré de {}, mais ne s'est pas installé dans {} : {} Vos réglages ne sont pas touchés ; \
                     relancez cet installeur pour installer Kiln.",
                    installe
                        .dossier
                        .as_deref()
                        .map(|d| d.display().to_string())
                        .unwrap_or_else(|| "son ancien dossier".into()),
                    dossier.display(),
                    e.message
                );
                return Err(e);
            }
            let ou = ou_est(Some(dossier));
            Ok(Bilan {
                dossier: ou,
                redemarrer: redemarrer(code) || redemarrer(code2),
                ..Bilan::default()
            })
        }
        Operation::Desinstaller(effacer) => {
            let installe = installe.ok_or_else(plus_installe)?;
            let code = sans_fenetre(suivi, journal, false, || {
                configurer(&installe.code_produit, INSTALLSTATE_ABSENT, SANS_REDEMARRER)
            });
            if !reussi(code) {
                return Err(echec(code));
            }
            let mut bilan = Bilan {
                redemarrer: redemarrer(code),
                ..Bilan::default()
            };
            // Les données de l'app : seulement celles du vrai Kiln, et seulement sur demande. L'essai partage le même
            // dossier de données que l'app (plateforme.rs) : jamais pour lui.
            if *effacer && produit.est_kiln() {
                suivi.dire("Effacement de vos réglages…");
                match systeme::donnees() {
                    Some(d) if d.exists() => match std::fs::remove_dir_all(&d) {
                        Ok(()) => bilan.donnees_effacees = true,
                        Err(e) => {
                            bilan.remarque = Some(format!(
                                "Vos réglages ({}) ne se sont pas tous effacés : {e}.",
                                d.display()
                            ))
                        }
                    },
                    _ => bilan.donnees_effacees = true,
                }
            }
            Ok(bilan)
        }
    }
}

/// Ce que veut dire un code de Windows Installer, en français, avec son dernier message s'il en a dit un.
pub fn expliquer(code: u32, dernier: Option<String>) -> String {
    let phrase = match code {
        1601 => "Le service Windows Installer ne répond pas.".to_owned(),
        1602 => "L'opération a été annulée.".to_owned(),
        1603 => "Windows Installer s'est arrêté sur une erreur grave.".to_owned(),
        1605 => "Kiln n'est plus installé sur cet ordinateur.".to_owned(),
        1612 => "Windows ne retrouve plus le paquet d'origine de cette version. « Mettre à jour » ou « Réinstaller » \
                 remet Kiln depuis cet installeur."
            .to_owned(),
        1618 => "Une autre installation est en cours sur cet ordinateur : attendez qu'elle finisse, puis réessayez.".to_owned(),
        1619 | 1620 => "Le paquet de Kiln ne s'ouvre pas.".to_owned(),
        1625 | 1643 => "Une règle de cet ordinateur interdit cette installation.".to_owned(),
        1632 => "Le dossier temporaire de Windows n'est pas utilisable.".to_owned(),
        1633 => "Ce paquet n'est pas fait pour ce processeur.".to_owned(),
        1638 => "Une autre version de Kiln est déjà installée.".to_owned(),
        1925 => "Il faudrait des droits d'administrateur pour cette opération.".to_owned(),
        _ => format!("Windows Installer s'est arrêté (code {code})."),
    };
    match dernier {
        Some(m) if !m.trim().is_empty() => format!("{phrase} {}", m.trim()),
        _ => phrase,
    }
}
