//! L'enclos sous Windows : un conteneur de processus du système, ouvert par la bibliothèque MXC de Microsoft.
//!
//! Le conteneur ne s'ouvre pas depuis une simple ligne de commande : Kiln se relance lui-même (`--enclos`), et ce relais tient
//! l'agent, lui passe ses messages et disparaît avec lui. Windows arrête tout ce que contient l'enclos dès que le relais meurt.
//!
//! Aucun droit n'est changé sur les fichiers. Ce que Windows laisse voir quand même : ses dossiers, ceux des programmes
//! installés pour tous, et en lecture le registre de l'utilisateur (dont ses variables d'environnement).

use std::{
    collections::BTreeMap,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
    thread,
    time::Duration,
};

use mxc_sdk::v1::{
    self, ContainerRequest, Containment, FilesystemPolicy, NetworkAction, NetworkEgressPolicy,
    NetworkIngressPolicy, NetworkPolicy, UiPolicy, WaitResult, configs::ProcessContainerConfig,
};
use serde::{Deserialize, Serialize};

use super::{Enclosure, Launch, text};

/// Le premier argument d'un relais.
const ASKED: &str = "--enclos";
/// Le code du relais quand l'enclos n'a pas pu s'ouvrir.
const FAILED: i32 = 125;

/// Les seules variables transmises : de quoi démarrer un programme Windows, ni jeton ni clé.
const KEPT: [&str; 20] = [
    "PATH",
    "PATHEXT",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "ProgramData",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "USERNAME",
    "LANG",
    "TERM",
    "TZ",
];

/// Ce que Kiln demande au relais. Des chemins et des noms, jamais une valeur secrète : cela se lit dans la liste des processus.
#[derive(Serialize, Deserialize)]
struct Contract {
    /// Le processus de Kiln : l'enclos ne lui survit pas.
    keeper: u32,
    copy: String,
    home: String,
    temp: String,
    read: Vec<String>,
    /// Les variables à transmettre, en plus de [`KEPT`].
    names: Vec<String>,
    line: String,
}

/// Le programme qui sert de relais, s'il n'est pas celui en cours (les essais).
static LAUNCHER: OnceLock<PathBuf> = OnceLock::new();

/// Pour les essais, dont le programme ne sait pas être un relais.
#[doc(hidden)]
pub fn set_launcher(program: PathBuf) {
    LAUNCHER.set(program).ok();
}

pub(super) fn available() -> Result<(), String> {
    let support = v1::platform_support();
    if support
        .available_methods
        .iter()
        .any(|m| format!("{m:?}").to_lowercase().contains("processcontainer"))
    {
        return Ok(());
    }
    Err("ce Windows ne sait pas encore enfermer un agent : l'atelier demande Windows 11 24H2 ou plus récent, à jour".into())
}

/// Un argument tel que `cmd` puis le programme le relisent. `cmd` ne sait pas protéger un guillemet : il est refusé.
fn quote(arg: &str) -> Result<String, String> {
    if arg.contains(['"', '\n', '\r', '\0']) {
        return Err(format!(
            "argument impossible à transmettre à l'enclos : {arg}"
        ));
    }
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./\\:=@+".contains(c);
    if !arg.is_empty() && arg.chars().all(plain) {
        return Ok(arg.to_owned());
    }
    // Des `\` avant le guillemet fermant le protégeraient.
    let tail = arg.len() - arg.trim_end_matches('\\').len();
    Ok(format!("\"{arg}{}\"", "\\".repeat(tail)))
}

impl Enclosure {
    pub(super) fn launch_windows(
        &self,
        program: &Path,
        args: &[String],
        read: &[PathBuf],
        mut all: BTreeMap<String, String>,
    ) -> Result<Launch, String> {
        available()?;
        let (local, roaming) = (self.home.join("Local"), self.home.join("Roaming"));
        for dir in [&local, &roaming] {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        for (name, value) in [
            ("USERPROFILE", &self.home),
            ("LOCALAPPDATA", &local),
            ("APPDATA", &roaming),
            ("TEMP", &self.temp),
            ("TMP", &self.temp),
        ] {
            all.insert(name.into(), text(value)?);
        }
        for (name, value) in compilers() {
            all.entry(name.clone()).or_insert_with(|| value.clone());
        }
        let mut read: Vec<String> = read.iter().map(|p| text(p)).collect::<Result<_, _>>()?;
        let path = std::env::var("PATH").unwrap_or_default();
        let lists = [&path].into_iter().chain(compilers().values());
        read.extend(installed_for_all(lists.flat_map(std::env::split_paths)));
        let mut line = vec![quote(&text(program)?)?];
        for arg in args {
            line.push(quote(arg)?);
        }
        let contract = Contract {
            keeper: std::process::id(),
            copy: text(&self.copy)?,
            home: text(&self.home)?,
            temp: text(&self.temp)?,
            read,
            names: all.keys().cloned().collect(),
            line: line.join(" "),
        };
        let contract = serde_json::to_string(&contract).map_err(|e| e.to_string())?;
        let launcher = match LAUNCHER.get() {
            Some(program) => program.clone(),
            None => std::env::current_exe().map_err(|e| e.to_string())?,
        };
        Ok(Launch {
            program: launcher,
            args: vec![ASKED.to_owned(), contract],
            env: all,
        })
    }
}

/// Visual C++ : Rust le cherche par un service de Windows que l'enclos ferme. Kiln le trouve donc avant, et le donne par les
/// variables que ses compilateurs lisent (`PATH`, `LIB`, `INCLUDE`). Vide s'il n'est pas installé.
fn compilers() -> &'static BTreeMap<String, String> {
    static FOUND: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    FOUND.get_or_init(|| {
        // À part : ce service refuse le fil d'une fenêtre.
        let tool = thread::spawn(|| {
            find_msvc_tools::find_tool(
                &format!("{}-pc-windows-msvc", std::env::consts::ARCH),
                "link.exe",
            )
        });
        let Ok(Some(tool)) = tool.join() else {
            return BTreeMap::new();
        };
        (tool.env().into_iter())
            .filter_map(|(k, v)| Some((k.to_str()?.to_uppercase(), v.to_str()?.to_owned())))
            .collect()
    })
}

/// Les programmes installés pour tous, et parmi `dirs` ceux qui sont hors du dossier personnel, seuls : leur parent pourrait
/// contenir tout autre chose.
fn installed_for_all(dirs: impl Iterator<Item = PathBuf>) -> Vec<String> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let system = var("SystemRoot");
    let home = crate::platform::home();
    let programs = [var("ProgramFiles"), var("ProgramFiles(x86)")];
    let programs: Vec<PathBuf> = programs.into_iter().flatten().collect();
    let inside = |dir: &Path, parent: &Path| {
        let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        lower(dir).starts_with(lower(parent))
    };
    let others = dirs.filter(|dir| {
        // Ni la racine d'un disque, ni un dossier qui contiendrait le dossier personnel.
        dir.is_absolute()
            && dir.components().count() > 2
            && !(system.iter().chain(&home).chain(&programs)).any(|p| inside(dir, p))
            && !home.as_deref().is_some_and(|h| inside(h, dir))
    });
    let found = programs.iter().cloned().chain(others);
    let mut found: Vec<String> = found
        .filter(|p| p.is_dir())
        .filter_map(|p| text(&p).ok())
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Joue le relais si `args` le demande, et rend le code de sortie du programme enfermé.
pub(super) fn relay(mut args: impl Iterator<Item = String>) -> Option<i32> {
    if args.next()? != ASKED {
        return None;
    }
    let contract = args.next().unwrap_or_default();
    let set: BTreeMap<String, String> = args
        .filter_map(|a| a.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
        .collect();
    let ended = serde_json::from_str::<Contract>(&contract)
        .map_err(|e| e.to_string())
        .and_then(|contract| hold(contract, set));
    Some(ended.unwrap_or_else(|why| {
        eprintln!("L'enclos ne s'est pas ouvert : {why}");
        FAILED
    }))
}

/// La demande faite à Windows. Tout ce qui n'y est pas ouvert est fermé.
fn request(
    contract: &Contract,
    mut env: BTreeMap<String, String>,
) -> Result<ContainerRequest, String> {
    let var = |name: &str| env.get(name).cloned().ok_or(format!("{name} manque"));
    // Windows range d'office TEMP et LOCALAPPDATA d'un conteneur dans un dossier qu'il ne crée pas : `cmd` les remet. Les
    // valeurs passent par des variables, qu'il ne relit pas une seconde fois.
    let (temp, local) = (var("TEMP")?, var("LOCALAPPDATA")?);
    let shell = PathBuf::from(var("SystemRoot")?)
        .join("System32")
        .join("cmd.exe");
    env.insert("KILN_TEMP".into(), temp);
    env.insert("KILN_LOCAL".into(), local);
    env.insert("KILN_LIGNE".into(), contract.line.clone());
    let command = format!(
        "\"{}\" /d /v:off /s /c \"set \"TEMP=%KILN_TEMP%\"&set \"TMP=%KILN_TEMP%\"&set \"LOCALAPPDATA=%KILN_LOCAL%\"&%KILN_LIGNE%\"",
        shell.display()
    );
    let network = NetworkPolicy {
        egress: Some(NetworkEgressPolicy {
            default: Some(NetworkAction::Allow),
            ..NetworkEgressPolicy::default()
        }),
        // Ni les serveurs du poste, ni le réseau local ; ceux que l'agent ouvre lui-même répondent.
        ingress: Some(NetworkIngressPolicy {
            default: Some(NetworkAction::Deny),
            host_loopback: Some(NetworkAction::Deny),
        }),
        ..NetworkPolicy::default()
    };
    Ok(ContainerRequest {
        filesystem: Some(FilesystemPolicy {
            readwrite_paths: vec![
                contract.copy.clone(),
                contract.home.clone(),
                contract.temp.clone(),
            ],
            readonly_paths: contract.read.clone(),
            denied_paths: Vec::new(),
            clear_policy_on_exit: Some(true),
        }),
        network: Some(network),
        // Node ne démarre pas sans le système graphique. Presse-papiers, fenêtres des autres et frappe simulée restent fermés.
        ui: Some(UiPolicy {
            disable: false,
            ..UiPolicy::default()
        }),
        // Sans limite : Kiln arrête lui-même.
        timeout_ms: Some(0),
        containment: Containment::ProcessContainer(ProcessContainerConfig::default()),
        working_directory: Some(contract.copy.clone()),
        environment: Some(env.into_iter().collect()),
        ..ContainerRequest::new(command)
    })
}

fn hold(contract: Contract, set: BTreeMap<String, String>) -> Result<i32, String> {
    let mut env = BTreeMap::new();
    let wanted = KEPT
        .iter()
        .copied()
        .chain(contract.names.iter().map(String::as_str));
    for name in wanted {
        if let Ok(value) = std::env::var(name) {
            env.insert(name.to_owned(), value);
        }
    }
    env.extend(set);
    let request = request(&contract, env)?;
    die_with(contract.keeper)?;
    // Windows arrête tout ce que contient l'enclos quand ce processus finit, quelle qu'en soit la raison.
    let mut inside = v1::spawn(request, Default::default()).map_err(|e| e.message)?;
    if let Some(to) = inside.take_stdin() {
        thread::spawn(move || pass(io::stdin(), to));
    }
    let said = [
        inside
            .take_stdout()
            .map(|from| thread::spawn(move || pass(from, io::stdout()))),
        inside
            .take_stderr()
            .map(|from| thread::spawn(move || pass(from, io::stderr()))),
    ];
    let ended = inside.wait_detailed().map_err(|e| e.message)?;
    for reader in said.into_iter().flatten() {
        reader.join().ok();
    }
    match ended {
        WaitResult::Exited(code) => Ok(code),
        other => Err(format!("{other:?}")),
    }
}

/// Transmet au fil de l'eau : le protocole de l'agent attend chaque message.
fn pass(mut from: impl Read, mut to: impl Write) {
    let mut buffer = [0; 16 * 1024];
    while let Ok(read @ 1..) = from.read(&mut buffer) {
        if to
            .write_all(&buffer[..read])
            .and_then(|()| to.flush())
            .is_err()
        {
            break;
        }
    }
}

/// Arrête le relais, donc l'enclos, dès que le processus `keeper` disparaît. Échoue s'il n'est déjà plus là.
fn die_with(keeper: u32) -> Result<(), String> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let pid = Pid::from_u32(keeper);
    let mut system = System::new().map_err(|e| e.to_string())?;
    let mut born = move || {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing(),
        );
        // Son heure de départ aussi : Windows redonne vite un numéro libéré.
        system.process(pid).map(|p| p.start_time())
    };
    let first = born().ok_or("Kiln s'est arrêté")?;
    thread::spawn(move || {
        while born() == Some(first) {
            thread::sleep(Duration::from_secs(1));
        }
        std::process::exit(FAILED);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_reach_the_program_whole() {
        assert_eq!(quote(r"C:\a\node.exe").unwrap(), r"C:\a\node.exe");
        assert_eq!(
            quote(r"C:\Mes projets\a & b").unwrap(),
            "\"C:\\Mes projets\\a & b\""
        );
        assert_eq!(quote(r"C:\a b\").unwrap(), "\"C:\\a b\\\\\"");
        assert_eq!(quote("").unwrap(), "\"\"");
        assert!(quote("a\" & calc").is_err() && quote("a\nb").is_err());
    }
}
