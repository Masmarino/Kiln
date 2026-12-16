//! Ce qu'on demande à Windows hors de Windows Installer : dossiers, Kiln ouvert ou à lancer.

use std::path::{Path, PathBuf};

/// L'exécutable de l'app, dans son dossier (celui des installations existantes).
pub const EXECUTABLE: &str = "rsdev.exe";
/// Le dossier des données de l'app, sous `%APPDATA%` (`platform::data_dir` de Kiln).
pub const DONNEES: &str = "RSDev";
/// `%LOCALAPPDATA%`.
pub fn local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Les données de l'app : `%APPDATA%\RSDev`.
pub fn donnees() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|a| a.join(DONNEES))
}

/// Les dossiers refusés (ceux du .msi : `VerifierDossier`), et ceux qui passent toujours (`permis` : le dossier par défaut,
/// celui où Kiln est déjà).
pub fn interdits(permis: Vec<PathBuf>) -> crate::dossier::Interdits {
    let variable = |nom: &str| {
        std::env::var_os(nom)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let systeme = [
        "SystemRoot",
        "windir",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "ProgramData",
        "CommonProgramFiles",
        "CommonProgramFiles(x86)",
        "CommonProgramW6432",
    ]
    .iter()
    .filter_map(|n| variable(n))
    .collect();
    let donnees = donnees().into_iter().collect();
    crate::dossier::Interdits {
        donnees,
        systeme,
        permis,
    }
}

/// Le dossier par défaut : `%LOCALAPPDATA%\Programs\<nom>`.
pub fn dossier_par_defaut(nom: &str) -> PathBuf {
    local()
        .unwrap_or_else(std::env::temp_dir)
        .join("Programs")
        .join(nom)
}

/// Les programmes ouverts depuis `dossier` (leurs noms) : Kiln, son `rsdev-cli`.
pub fn processus_dans(dossier: &Path) -> Vec<String> {
    #[cfg(windows)]
    {
        processus::dans(dossier)
    }
    #[cfg(not(windows))]
    {
        let _ = dossier;
        Vec::new()
    }
}

/// Lance l'app installée, détachée de l'installeur.
pub fn ouvrir(exe: &Path) -> Result<(), String> {
    let mut commande = std::process::Command::new(exe);
    if let Some(d) = exe.parent() {
        commande.current_dir(d);
    }
    commande
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Kiln ne s'ouvre pas : {e}."))
}

#[cfg(windows)]
mod processus {
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };

    fn chemin(pid: u32) -> Option<PathBuf> {
        // SAFETY: le handle est fermé ; le tampon fait 1024 caractères.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut tampon = [0u16; 1024];
            let mut n = tampon.len() as u32;
            let ok =
                QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, tampon.as_mut_ptr(), &mut n) != 0;
            CloseHandle(h);
            ok.then(|| PathBuf::from(String::from_utf16_lossy(&tampon[..n as usize])))
        }
    }

    pub fn dans(dossier: &Path) -> Vec<String> {
        let mut noms = Vec::new();
        // SAFETY: l'instantané est fermé ; `dwSize` est posé avant le premier appel.
        unsafe {
            let instantane = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if instantane == INVALID_HANDLE_VALUE {
                return noms;
            }
            let mut entree: PROCESSENTRY32W = std::mem::zeroed();
            entree.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut encore = Process32FirstW(instantane, &mut entree) != 0;
            while encore {
                if let Some(c) = chemin(entree.th32ProcessID)
                    && crate::dossier::dans(&c, dossier)
                {
                    let nom = c
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if !noms.contains(&nom) {
                        noms.push(nom);
                    }
                }
                encore = Process32NextW(instantane, &mut entree) != 0;
            }
            CloseHandle(instantane);
        }
        noms
    }
}
