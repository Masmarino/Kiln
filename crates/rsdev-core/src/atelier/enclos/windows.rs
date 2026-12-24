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

use super::{
    super::passerelle::{BRIDGE, Bridge},
    Enclosure, FAILED, Launch, launcher, text,
};

/// Le premier argument d'un relais.
const ASKED: &str = "--enclos";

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
    program: String,
    args: Vec<String>,
    /// Le tube de la passerelle.
    door: Option<String>,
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
        let kept = without_store(all.get("PATH").unwrap_or(&path))?;
        all.insert("PATH".into(), kept);
        let lists = [&path].into_iter().chain(compilers().values());
        read.extend(installed_for_all(lists.flat_map(std::env::split_paths)));
        let contract = Contract {
            keeper: std::process::id(),
            copy: text(&self.copy)?,
            home: text(&self.home)?,
            temp: text(&self.temp)?,
            read,
            names: all.keys().cloned().collect(),
            program: text(program)?,
            args: args.to_vec(),
            door: self.door.as_ref().map(|door| door.0.clone()),
        };
        let contract = serde_json::to_string(&contract).map_err(|e| e.to_string())?;
        Ok(Launch {
            program: launcher()?,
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

/// Ce `PATH` sans les raccourcis du Microsoft Store : ils ne démarrent pas dans l'enclos, et un agent qui y trouve `pwsh`
/// le choisit avant le PowerShell de Windows.
fn without_store(path: &str) -> Result<String, String> {
    let store = |dir: &PathBuf| {
        dir.components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case("WindowsApps"))
    };
    let kept = std::env::split_paths(path).filter(|dir| !store(dir));
    let kept = std::env::join_paths(kept).map_err(|e| e.to_string())?;
    text(Path::new(&kept))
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
    // Le pont remet en place les variables que Windows range d'office dans un dossier qu'il ne crée pas, puis lance le
    // programme. Ce qu'il doit savoir passe par une variable : une ligne de commande se relit de trop de façons.
    let set = [
        ("TEMP", var("TEMP")?),
        ("TMP", var("TEMP")?),
        ("LOCALAPPDATA", var("LOCALAPPDATA")?),
    ];
    let bridge = Bridge {
        door: contract.door.clone(),
        program: contract.program.clone(),
        args: contract.args.clone(),
        set: set.map(|(name, value)| (name.to_owned(), value)).into(),
    };
    let bridge = serde_json::to_string(&bridge).map_err(|e| e.to_string())?;
    env.insert(BRIDGE.into(), bridge);
    let this = text(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    let command = format!("\"{this}\"");
    let mut read = contract.read.clone();
    read.push(this);
    let network = NetworkPolicy {
        egress: Some(NetworkEgressPolicy {
            default: Some(NetworkAction::Deny),
            ..NetworkEgressPolicy::default()
        }),
        // Ni Internet, ni le réseau local, ni les serveurs du poste ; ceux que l'agent ouvre lui-même répondent. Le relais que
        // MXC propose les fermerait aussi : la passerelle passe par un tube.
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
            readonly_paths: read,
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
