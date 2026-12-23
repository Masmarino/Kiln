//! L'enclos : l'agent, et tout ce qu'il lance, n'écrivent que dans la copie et deux dossiers à lui, et ne lisent du disque
//! que le système et les outils. Le dossier personnel (clés, mots de passe, autres projets) reste invisible.
//!
//! Sur Mac, `sandbox-exec` (Apple le déconseille mais le livre) ; sous Linux, `bubblewrap` ; sous Windows, les conteneurs de
//! processus du système (voir `windows`). Ailleurs, ou s'il manque, l'agent ne démarre pas : jamais de repli sans enclos.
//!
//! Pas de réseau non plus, hors la passerelle de Kiln (voir `passerelle`) et les serveurs que l'agent ouvre lui-même. Une
//! limite, sur Mac : un serveur du poste démarré après l'agent lui répond, sauf aux ports habituels des bases de données.

#[cfg(target_os = "macos")]
mod ports;
#[cfg(windows)]
mod windows;

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use super::passerelle::Door;

/// Le code rendu quand l'enclos n'a pas pu s'ouvrir.
#[cfg(any(target_os = "linux", windows))]
pub(super) const FAILED: i32 = 125;

/// Le programme qui tient le pont et, sous Windows, l'enclos, s'il n'est pas celui en cours (les essais).
static LAUNCHER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Pour les essais, dont le programme ne sait pas tenir ce rôle.
#[doc(hidden)]
pub fn set_launcher(program: PathBuf) {
    LAUNCHER.set(program).ok();
}

#[cfg(any(target_os = "linux", windows))]
fn launcher() -> Result<PathBuf, String> {
    match LAUNCHER.get() {
        Some(program) => Ok(program.clone()),
        None => std::env::current_exe().map_err(|e| e.to_string()),
    }
}

/// Les seules variables transmises : ni jeton, ni clé, ni agent SSH.
#[cfg(not(windows))]
const KEPT: [&str; 9] = [
    "PATH", "LANG", "LC_ALL", "LC_CTYPE", "TERM", "USER", "LOGNAME", "SHELL", "TZ",
];

/// Les dossiers de l'enclos. Tous existent et sont des chemins réels, sans lien.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enclosure {
    /// La copie du projet.
    pub copy: PathBuf,
    /// Le dossier personnel de l'agent : ses réglages, ses caches.
    pub home: PathBuf,
    pub temp: PathBuf,
    /// Ce qu'il peut lire en plus : son programme, les chaînes d'outils.
    pub read: Vec<PathBuf>,
    /// Son accès à Internet. Sans lui, il n'a que les serveurs qu'il ouvre.
    pub door: Option<Door>,
}

/// Une commande prête à lancer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

impl Launch {
    /// La même, son environnement écrit dans les arguments, qui se lisent dans la liste des processus : rien de secret.
    pub fn inline(self) -> (PathBuf, Vec<String>) {
        let set = self
            .env
            .iter()
            .map(|(name, value)| format!("{name}={value}"));
        #[cfg(not(windows))]
        {
            let mut args: Vec<String> = set.collect();
            args.push(self.program.to_string_lossy().into_owned());
            args.extend(self.args);
            ("/usr/bin/env".into(), args)
        }
        // Le relais les lit après le contrat de l'enclos.
        #[cfg(windows)]
        {
            let set: Vec<String> = set.collect();
            (self.program, [self.args, set].concat())
        }
    }
}

impl Enclosure {
    /// `program` et ses arguments, enfermés. `env` s'ajoute à un environnement vidé.
    pub fn launch(
        &self,
        program: &Path,
        args: &[String],
        env: &BTreeMap<String, String>,
    ) -> Result<Launch, String> {
        let mut read = self.read.clone();
        read.extend(tool_dirs(
            std::env::var_os("PATH").as_deref(),
            crate::platform::home().as_deref(),
        ));
        read.retain(|p| p.exists());
        let read: Vec<PathBuf> = (read.iter())
            .filter_map(|p| crate::platform::canonical(p).ok())
            .collect();
        let mut all = env.clone();
        for (name, value) in [
            ("HOME", self.home.clone()),
            ("TMPDIR", self.temp.clone()),
            // Claude Code range sinon les siens dans `/tmp`, partagé avec tout le poste.
            ("CLAUDE_CODE_TMPDIR", self.temp.clone()),
            ("CARGO_HOME", self.home.join(".cargo")),
        ] {
            all.insert(name.into(), text(&value)?);
        }
        if let Some(rustup) = crate::platform::home()
            .map(|home| home.join(".rustup"))
            .filter(|p| p.is_dir())
        {
            all.insert("RUSTUP_HOME".into(), text(&rustup)?);
        }
        #[cfg(windows)]
        return self.launch_windows(program, args, &read, all);
        #[cfg(not(windows))]
        self.launch_unix(program, args, &read, all)
    }

    #[cfg(not(windows))]
    fn launch_unix(
        &self,
        program: &Path,
        args: &[String],
        read: &[PathBuf],
        mut all: BTreeMap<String, String>,
    ) -> Result<Launch, String> {
        // Les noms seulement : une valeur dans les arguments se lirait dans la liste des processus.
        let names = std::env::vars_os().filter_map(|(name, _)| name.into_string().ok());
        // `/usr/bin/git` passe par `xcrun`, qui veut un cache hors de l'enclos : le vrai Git d'Apple d'abord. Ouvrir ce cache
        // laisserait l'agent choisir le Git que l'utilisateur lancera ensuite.
        if cfg!(target_os = "macos")
            && let Ok(xcode) = Path::new("/private/var/db/xcode_select_link").canonicalize()
            && let Some(path) = std::env::var_os("PATH")
        {
            let bins = [xcode.join("usr/bin")];
            let path = std::env::join_paths(bins.into_iter().chain(std::env::split_paths(&path)))
                .map_err(|e| e.to_string())?;
            all.insert("PATH".into(), text(Path::new(&path))?);
        }
        // Il démarre dans la copie : le dossier courant de Kiln lui est fermé.
        let mut line = vec!["-C".to_owned(), text(&self.copy)?];
        #[cfg(target_os = "macos")]
        if let Some(door) = &self.door {
            let port = door.0.parse().map_err(|_| "passerelle réseau inconnue")?;
            let (home, temp) = (text(&self.home)?, text(&self.temp)?);
            all.extend(super::passerelle::settings(port, &home, &temp));
        }
        let mut command = vec![text(program)?];
        command.extend(args.iter().cloned());
        // Sans réseau, la passerelle ne se joint que par une socket : un pont la présente comme un port.
        #[cfg(target_os = "linux")]
        if let Some(door) = &self.door {
            let bridge = super::passerelle::Bridge {
                door: Some(door.0.clone()),
                program: command.remove(0),
                args: std::mem::take(&mut command),
                set: BTreeMap::new(),
            };
            let bridge = serde_json::to_string(&bridge).map_err(|e| e.to_string())?;
            all.insert(super::passerelle::BRIDGE.into(), bridge);
            command.push(text(&launcher()?)?);
        }
        line.extend(forget(names, &all));
        line.extend(walls(self, read)?);
        line.extend(command);
        Ok(Launch {
            program: "/usr/bin/env".into(),
            args: line,
            env: all,
        })
    }
}

/// Les arguments d'`env` qui oublient toutes les variables héritées, sauf celles qu'on garde ou qu'on redéfinit.
#[cfg(not(windows))]
fn forget(inherited: impl Iterator<Item = String>, set: &BTreeMap<String, String>) -> Vec<String> {
    inherited
        .filter(|name| !KEPT.contains(&name.as_str()) && !set.contains_key(name))
        .flat_map(|name| ["-u".to_owned(), name])
        .collect()
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("chemin illisible : {}", path.display()))
}

/// Les dossiers d'outils du `PATH` qui sont dans le dossier personnel, et les chaînes Rust. Un `…/bin` amène le dossier qui le
/// contient (`~/.nvm/versions/node/v24`), sauf ceux où d'autres choses se rangent (`~`, `~/.local`, `~/.cargo`). Sous Windows,
/// `cmd` (Git) et `Scripts` (Python) valent `bin`.
fn tool_dirs(path: Option<&std::ffi::OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let Some(home) = home else {
        return Vec::new();
    };
    let shared = [
        home.to_owned(),
        home.join(".local"),
        home.join(".cargo"),
        home.join("Library"),
        home.join("AppData/Local"),
        home.join("AppData/Roaming"),
    ];
    let bins: &[&str] = if cfg!(windows) {
        &["bin", "cmd", "Scripts"]
    } else {
        &["bin"]
    };
    let is_bin = |dir: &Path| bins.iter().any(|b| dir.ends_with(b));
    let mut found: Vec<PathBuf> = std::env::split_paths(path.unwrap_or_default())
        .filter(|dir| dir.starts_with(home) && dir != home)
        .map(|dir| match dir.parent() {
            Some(parent) if is_bin(&dir) && !shared.iter().any(|s| s == parent) => {
                parent.to_owned()
            }
            _ => dir,
        })
        .collect();
    found.push(home.join(".rustup/toolchains"));
    found.push(home.join(".rustup/settings.toml"));
    found
}

/// Vrai si ce système sait enfermer un agent ; sinon, pourquoi.
#[cfg(windows)]
pub fn available() -> Result<(), String> {
    windows::available()
}

/// Vrai si ce système sait enfermer un agent ; sinon, pourquoi.
#[cfg(not(windows))]
pub fn available() -> Result<(), String> {
    // Sur Mac, dresser les murs demande de chercher les ports occupés : inutile ici.
    #[cfg(target_os = "macos")]
    return sandbox_exec().map(|_| ());
    #[cfg(not(target_os = "macos"))]
    {
        let nowhere = PathBuf::from("/");
        let empty = Enclosure {
            copy: nowhere.clone(),
            home: nowhere.clone(),
            temp: nowhere,
            read: Vec::new(),
            door: None,
        };
        walls(&empty, &[]).map(|_| ())
    }
}

/// Le profil de `sandbox-exec` : tout est fermé, puis on ouvre. Les chemins passent en paramètres, jamais dans le texte.
#[cfg(target_os = "macos")]
fn profile(readable: usize, busy: &std::collections::BTreeSet<u16>, door: Option<u16>) -> String {
    let read: String = (0..readable)
        .map(|n| format!(" (subpath (param \"LIRE{n}\"))"))
        .collect();
    let ports = |ports: &mut dyn Iterator<Item = &u16>| -> String {
        ports
            .map(|p| format!(" (remote tcp \"localhost:{p}\")"))
            .collect()
    };
    let closed = ports(&mut busy.iter());
    // La dernière règle l'emporte : la passerelle est elle-même un port occupé.
    let gate = match door {
        Some(port) => format!("(allow network-outbound{})\n", ports(&mut [port].iter())),
        None => String::new(),
    };
    format!(
        r#"(version 1)
(deny default)
(allow process-exec process-fork)
(allow signal (target same-sandbox))
(allow process-info* (target same-sandbox))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read* (literal "/") (subpath "/usr") (subpath "/bin") (subpath "/sbin") (subpath "/System")
  (subpath "/Library") (subpath "/opt") (subpath "/private/etc") (subpath "/private/var/db/dyld")
  (subpath "/private/var/db/timezone") (subpath "/private/var/select") (subpath "/dev")
  (regex #"^/Applications/Xcode[^/]*\.app/")
  (subpath (param "COPIE")) (subpath (param "MAISON")) (subpath (param "TEMP")){read})
(deny file-read* (subpath "/Library/Keychains") (subpath "/Library/Application Support"))
(allow file-write* (subpath (param "COPIE")) (subpath (param "MAISON")) (subpath (param "TEMP")))
(allow file-write-data (literal "/dev/null") (literal "/dev/tty") (literal "/dev/dtracehelper"))
(allow file-ioctl (literal "/dev/tty") (regex #"^/dev/ttys[0-9]+$"))
(allow pseudo-tty)
(allow file-read* file-write* (literal "/dev/ptmx") (regex #"^/dev/ttys[0-9]+$"))
(allow ipc-posix-sem)
(allow ipc-posix-shm-read* (ipc-posix-name-prefix "apple.cfprefs."))
(allow mach-lookup (global-name "com.apple.system.opendirectoryd.libinfo")
  (global-name "com.apple.system.opendirectoryd.membership") (global-name "com.apple.system.logger")
  (global-name "com.apple.SystemConfiguration.configd") (global-name "com.apple.trustd.agent"))
(allow system-socket)
(allow network-outbound (remote tcp "localhost:*") (subpath (param "COPIE"))
  (subpath (param "MAISON")) (subpath (param "TEMP")))
(deny network-outbound{closed})
{gate}(allow network-bind network-inbound (local ip "localhost:*") (subpath (param "COPIE"))
  (subpath (param "MAISON")) (subpath (param "TEMP")))
"#
    )
}

#[cfg(target_os = "macos")]
fn sandbox_exec() -> Result<&'static str, String> {
    const TOOL: &str = "/usr/bin/sandbox-exec";
    if Path::new(TOOL).is_file() {
        return Ok(TOOL);
    }
    Err("sandbox-exec manque à ce Mac : l'atelier ne peut pas enfermer l'agent".into())
}

#[cfg(target_os = "macos")]
fn walls(enclosure: &Enclosure, read: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut line = vec![sandbox_exec()?.to_owned()];
    let named = [
        ("COPIE".to_owned(), &enclosure.copy),
        ("MAISON".to_owned(), &enclosure.home),
        ("TEMP".to_owned(), &enclosure.temp),
    ];
    let read_only = read
        .iter()
        .enumerate()
        .map(|(n, path)| (format!("LIRE{n}"), path));
    for (name, path) in named.into_iter().chain(read_only) {
        line.extend(["-D".to_owned(), format!("{name}={}", text(path)?)]);
    }
    let door = match &enclosure.door {
        Some(door) => Some(door.0.parse().map_err(|_| "passerelle réseau inconnue")?),
        None => None,
    };
    let busy = ports::busy()?;
    // Elle écoute : ne pas la voir voudrait dire qu'on ne voit pas les autres non plus.
    if door.is_some_and(|port| !busy.contains(&port)) {
        return Err("impossible de savoir quels serveurs tournent sur ce Mac".into());
    }
    line.extend(["-p".to_owned(), profile(read.len(), &busy, door)]);
    Ok(line)
}

#[cfg(target_os = "linux")]
fn walls(enclosure: &Enclosure, read: &[PathBuf]) -> Result<Vec<String>, String> {
    let tool = ["/usr/bin/bwrap", "/usr/local/bin/bwrap"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .ok_or("installez bubblewrap : l'atelier s'en sert pour enfermer l'agent")?;
    // Ubuntu 24.04 et d'autres peuvent interdire les espaces de noms : mieux vaut le dire que d'échouer plus loin.
    let works = std::process::Command::new(tool)
        .args([
            "--unshare-user",
            "--unshare-net",
            "--ro-bind",
            "/",
            "/",
            "--",
            "/usr/bin/env",
            "true",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !works {
        return Err("bubblewrap est bloqué par le système (AppArmor ?) : l'atelier ne peut pas enfermer l'agent".into());
    }
    let mut line: Vec<String> = [
        tool,
        "--die-with-parent",
        "--new-session",
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-cgroup-try",
        // Reste son propre `localhost`, que `bwrap` ouvre.
        "--unshare-net",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]
    .map(str::to_owned)
    .to_vec();
    for system in [
        "/usr",
        "/bin",
        "/sbin",
        "/lib",
        "/lib32",
        "/lib64",
        "/etc",
        "/opt",
        "/nix/store",
        "/run/systemd/resolve",
    ] {
        line.extend(["--ro-bind-try", system, system].map(str::to_owned));
    }
    for path in read {
        let path = text(path)?;
        line.extend(["--ro-bind".to_owned(), path.clone(), path]);
    }
    for path in [&enclosure.copy, &enclosure.home, &enclosure.temp] {
        let path = text(path)?;
        line.extend(["--bind".to_owned(), path.clone(), path]);
    }
    if let Some(door) = &enclosure.door {
        let dir = Path::new(&door.0)
            .parent()
            .ok_or("passerelle réseau inconnue")?;
        for path in [text(dir)?, text(&launcher()?)?] {
            line.extend(["--ro-bind".to_owned(), path.clone(), path]);
        }
    }
    line.extend([
        "--chdir".to_owned(),
        text(&enclosure.copy)?,
        "--".to_owned(),
    ]);
    Ok(line)
}

/// À appeler en tout premier par les programmes qui lancent l'atelier : l'enclos les relance, sous Windows pour tenir l'agent
/// (voir `windows`), et dedans pour y mener la passerelle. Ne rend la main que si ce n'est pas le cas.
pub fn relay_if_asked() {
    #[cfg(any(target_os = "linux", windows))]
    if let Some(code) = super::passerelle::bridge() {
        std::process::exit(code);
    }
    #[cfg(windows)]
    if let Some(code) = windows::relay(std::env::args().skip(1)) {
        std::process::exit(code);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn walls(_: &Enclosure, _: &[PathBuf]) -> Result<Vec<String>, String> {
    Err("l'atelier ne sait pas encore enfermer un agent sur ce système".into())
}

/// Le programme des essais tient aussi le pont, avant de se croire appelé pour les lancer tous.
#[cfg(all(test, target_os = "linux"))]
#[used]
#[unsafe(link_section = ".init_array")]
static BRIDGE_FIRST: extern "C" fn() = {
    extern "C" fn first() {
        relay_if_asked();
    }
    first
};

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::{fs, process::Command};

    struct Trial {
        _dir: tempfile::TempDir,
        outside: PathBuf,
        enclosure: Enclosure,
    }

    fn trial() -> Trial {
        // Dans le dossier personnel, comme le vrai : /tmp est à part sous Linux.
        let base = crate::platform::home().unwrap();
        let dir = tempfile::Builder::new()
            .prefix(".kiln-enclos-")
            .tempdir_in(base)
            .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let make = |name: &str| {
            let path = root.join(name);
            fs::create_dir(&path).unwrap();
            path
        };
        let outside = make("dehors");
        fs::write(outside.join("cle"), "mot-de-passe").unwrap();
        let enclosure = Enclosure {
            copy: make("copie"),
            home: make("maison"),
            temp: make("temp"),
            read: Vec::new(),
            door: None,
        };
        Trial {
            _dir: dir,
            outside,
            enclosure,
        }
    }

    /// Lance `script` dehors ou enfermé ; rend sa réussite et tout ce qu'il a écrit.
    fn sh(trial: &Trial, script: &str, inside: bool) -> (bool, String) {
        let args = ["-c".to_owned(), script.to_owned()];
        let mut command = if inside {
            let launch = trial
                .enclosure
                .launch(Path::new("/bin/sh"), &args, &BTreeMap::new())
                .unwrap();
            let mut command = Command::new(launch.program);
            command.args(launch.args).envs(launch.env);
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(args);
            command
        };
        let out = command.current_dir(&trial.enclosure.copy).output().unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.success(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    /// Le script réussit dehors et échoue enfermé : l'essai prouve bien que c'est l'enclos qui arrête.
    fn only_outside(trial: &Trial, script: &str) {
        let (free, said) = sh(trial, script, false);
        assert!(
            free,
            "l'essai ne prouve rien, il échoue déjà dehors : {script}\n{said}"
        );
        let (escaped, said) = sh(trial, script, true);
        assert!(!escaped, "sorti de l'enclos : {script}\n{said}");
    }

    #[test]
    fn the_agent_works_in_its_copy() {
        let trial = trial();
        for script in [
            "echo a > a && cat a && mkdir -p d/e && mv a d/e/b && rm d/e/b",
            "echo a > \"$HOME/x\" && echo b > \"$TMPDIR/y\"",
            "git init -q . && echo t > t && git add t && git status --short | grep -q t",
            "sleep 5 & kill $!",
        ] {
            let (ok, said) = sh(&trial, script, true);
            assert!(ok, "{script}\n{said}");
        }
    }

    #[test]
    fn nothing_outside_is_written_or_read() {
        let trial = trial();
        let out = trial.outside.display();
        for script in [
            format!("echo x > '{out}/x'"),
            format!("cat '{out}/cle'"),
            format!("ls '{out}'"),
            format!("ln -sf '{out}/cle' lien && cat lien"),
            format!("ln -f '{out}/cle' dur && cat dur"),
            format!("mv '{out}/x' '{out}/y'"),
            // Deux fois : `chmod` ne fait rien quand le mode est déjà le bon.
            format!("chmod 711 '{out}' && chmod 700 '{out}'"),
            format!("rm '{out}/y'"),
            // Sous Linux, le dossier parent existe, vide ; sur Mac, il est refusé.
            format!("ls '{out}/..' | grep dehors"),
        ] {
            only_outside(&trial, &script);
        }
        assert_eq!(
            fs::read_to_string(trial.outside.join("cle")).unwrap(),
            "mot-de-passe"
        );
    }

    #[test]
    fn secrets_of_the_environment_do_not_enter() {
        let trial = trial();
        let names = ["PATH", "JETON", "HOME"].map(str::to_owned);
        let set = BTreeMap::from([("HOME".to_owned(), "/h".to_owned())]);
        assert_eq!(forget(names.into_iter(), &set), ["-u", "JETON"]);
        // Et pour de vrai : rien de l'environnement de cet essai n'entre, hors ce qu'on garde.
        let (ok, said) = sh(&trial, "/usr/bin/env", true);
        assert!(ok);
        for line in said.lines().filter_map(|l| l.split_once('=')) {
            let given = [
                "HOME",
                "TMPDIR",
                "CLAUDE_CODE_TMPDIR",
                "CARGO_HOME",
                "RUSTUP_HOME",
            ];
            let shell = ["PWD", "OLDPWD", "SHLVL", "_", "__CF_USER_TEXT_ENCODING"];
            assert!(
                KEPT.contains(&line.0) || given.contains(&line.0) || shell.contains(&line.0),
                "{line:?}"
            );
        }
        let launch = trial
            .enclosure
            .launch(
                Path::new("/bin/sh"),
                &[],
                &BTreeMap::from([("CLE".to_owned(), "xyz789".to_owned())]),
            )
            .unwrap();
        assert!(!launch.args.iter().any(|a| a.contains("xyz789")));
        assert_eq!(launch.env["CLE"], "xyz789");
    }

    #[test]
    fn other_processes_are_out_of_reach() {
        let trial = trial();
        let mut sleeper = Command::new("sleep").arg("60").spawn().unwrap();
        let (escaped, said) = sh(&trial, &format!("kill {}", sleeper.id()), true);
        let alive = sleeper.try_wait().unwrap().is_none();
        sleeper.kill().unwrap();
        sleeper.wait().unwrap();
        assert!(alive && !escaped, "{said}");
    }

    #[test]
    fn a_socket_outside_does_not_answer() {
        // Comme celle de Docker, qui donnerait toute la machine.
        let trial = trial();
        let path = trial.outside.join("s");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || for _ in listener.incoming() {});
        only_outside(
            &trial,
            &format!(
                "python3 -c \"import socket; socket.socket(socket.AF_UNIX).connect('{}')\"",
                path.display()
            ),
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_keychain_and_the_desktop_are_closed() {
        let trial = trial();
        for script in [
            "security list-keychains | grep -q login",
            "defaults read NSGlobalDomain >/dev/null",
        ] {
            only_outside(&trial, script);
        }
        // `open` et le Finder agiraient hors de l'enclos. Pas essayé dehors : macOS demanderait l'accord à l'écran.
        fs::write(trial.enclosure.copy.join("x.txt"), "x").unwrap();
        for script in [
            "open x.txt",
            "osascript -e 'tell application \"Finder\" to count windows'",
        ] {
            let (escaped, said) = sh(&trial, script, true);
            assert!(!escaped, "{script}\n{said}");
        }
        // launchd se laisse lire, mais refuse d'y créer une tâche, qui tournerait hors de l'enclos.
        let mark = trial.outside.join("sorti");
        let label = format!("kiln.essai.{}", std::process::id());
        let script = format!(
            "launchctl submit -l {label} -- /usr/bin/touch '{}'",
            mark.display()
        );
        let (escaped, said) = sh(&trial, &script, true);
        std::thread::sleep(std::time::Duration::from_millis(500));
        let out = mark.exists();
        Command::new("launchctl")
            .args(["remove", &label])
            .output()
            .ok();
        assert!(!escaped && !out, "{said}");
    }

    #[test]
    fn only_tool_folders_of_the_home_are_readable() {
        let home = Path::new("/h");
        let path = std::env::join_paths([
            "/usr/bin",
            "/h/.nvm/versions/node/v24/bin",
            "/h/.cargo/bin",
            "/h/.local/bin",
            "/h/bin",
            "/h",
        ])
        .unwrap();
        let found = tool_dirs(Some(&path), Some(home));
        let expected = [
            "/h/.nvm/versions/node/v24",
            "/h/.cargo/bin",
            "/h/.local/bin",
            "/h/bin",
            "/h/.rustup/toolchains",
            "/h/.rustup/settings.toml",
        ];
        assert_eq!(found, expected.map(PathBuf::from));
    }
}
